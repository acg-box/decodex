//! Search native messages and retained local activity in the current conversation.
use std::{
	cell::{Cell, RefCell},
	collections::{BTreeSet, HashSet},
	f32::consts::PI,
	iter,
	ops::Range,
	rc::Rc,
	time::{Duration, Instant},
};

use futures_util::future::{self, Either};
use gpui::{
	Anchor, AnyElement, AnyWindowHandle, App, AppContext as _, Bounds, DefiniteLength, Div, Entity,
	FocusHandle, Focusable as _, FontWeight, HighlightStyle, KeyDownEvent, MouseDownEvent, Pixels,
	RenderOnce, Role, SharedString, StatefulInteractiveElement as _, StyledText, Task, Toggled,
	Transformation, Window,
};
use tokio::runtime::Builder;

use crate::{
	composer_input::{ComposerEvent, ComposerInput},
	shell::{
		CloseFind, NextMatch, PreviousMatch, agent_surface,
		agent_surface::{
			AgentWorkItemDto, markdown,
			native_timeline::{
				self, AgentSurface, AgentTimelineContent, AgentTimelineEntry, Binding, Context,
				FluentBuilder, InteractiveElement, IntoElement, ParentElement, Styled,
			},
			voice::history,
			workspace_size,
		},
		workspace_symbols::{self, Symbol},
	},
	ui_feedback::Feedback,
	ui_motion::{self, HoverHint as _},
	ui_theme::{
		self, ACCENT, ACTION_GROUP_GAP, COMPACT_BODY_SIZE, CONTROL_INSET, CONTROL_MARGIN,
		CONTROL_RADIUS, CONVERSATION_INSET, FIELD_MATERIAL, POPOVER_CONTENT_PADDING,
		POPOVER_PADDING, SELECTED_FILL, SMALL_CONTROL_RADIUS, TEXT, TEXT_MUTED, typography,
	},
};
use decodex_protocol::{
	AgentClient, ConversationMatch, ConversationMatches, ConversationSearchMatcher,
	ConversationSearchOptions, EntityId, ItemContextRequest, WireText,
};

pub(super) type Key = (u64, u8, String);

type MatchIdentity<'a> = (&'a str, &'a str, &'a str);

const CONTEXT_STEP_COUNT: usize = 3;
const CONTEXT_REVEAL_DURATION: Duration = Duration::from_millis(150);

/// Animate only batches added by the context arrows. Layout uses their full height from the start.
#[derive(Default)]
pub(in crate::shell::agent_surface) struct ContextReveal {
	batches: Vec<ContextBatch>,
}
impl ContextReveal {
	pub(in crate::shell::agent_surface) fn reveal(
		&mut self,
		earlier: bool,
		keys: impl IntoIterator<Item = String>,
		now: Instant,
	) {
		self.batches.retain(|batch| batch.motion.moving(now));

		let mut motion = ui_motion::Tween::new(0.).duration(CONTEXT_REVEAL_DURATION);

		motion.target(1., now);

		if motion.moving(now) {
			self.batches.push(ContextBatch { keys: keys.into_iter().collect(), earlier, motion });
		}
	}

	pub(in crate::shell::agent_surface) fn rows<K>(
		&self,
		rows: impl IntoIterator<Item = (K, AnyElement)>,
		gap: impl Into<DefiniteLength>,
		now: Instant,
	) -> Vec<AnyElement>
	where
		K: AsRef<str>,
	{
		let moving: Vec<_> = self
			.batches
			.iter()
			.filter_map(|batch| {
				let progress = batch.motion.sample(now);

				(progress < 1.).then_some((batch, progress))
			})
			.collect();
		let mut rows = rows.into_iter().peekable();
		let gap = gap.into();

		iter::from_fn(|| {
			let (key, row) = rows.next()?;
			let Some(&(batch, progress)) =
				moving.iter().find(|(batch, _)| batch.keys.contains(key.as_ref()))
			else {
				return Some(row);
			};
			let mut block =
				gpui::div().w_full().min_w_0().flex_none().flex().flex_col().gap(gap).child(row);

			while let Some((_, row)) = rows.next_if(|(key, _)| batch.keys.contains(key.as_ref())) {
				block = block.child(row);
			}

			Some(
				ContextRevealBlock {
					earlier: batch.earlier,
					progress,
					child: block.opacity(progress).into_any_element(),
				}
				.into_any_element(),
			)
		})
		.collect()
	}
}

#[derive(Default)]
pub(super) struct Panel {
	pub open: bool,
	input: Option<Entity<ComposerInput>>,
	query: String,
	options: ConversationSearchOptions,
	options_open: bool,
	option_focus: Option<[FocusHandle; 2]>,
	options_parent: Option<AnyWindowHandle>,
	options_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
	search: Search,
	targets: RefCell<Option<Rc<[Target]>>>,
	pub current: Option<Key>,
	context_steps: [usize; 2],
	pub(super) context_reveal: ContextReveal,
	retained: Option<Retained>,
	return_focus: Option<ReturnFocus>,
}
impl Panel {
	pub(super) fn context_limit(&self, earlier: bool) -> usize {
		self.context_steps[usize::from(!earlier)]
	}

	pub(super) fn expand_context(&mut self, earlier: bool, now: Instant) {
		let limit = &mut self.context_steps[usize::from(!earlier)];
		let previous = *limit;

		*limit += CONTEXT_STEP_COUNT;

		self.context_reveal.reveal(
			earlier,
			(previous + 1..=*limit).map(|distance| context_step_key(earlier, distance)),
			now,
		);
	}

	pub(super) fn invalidate_targets(&mut self) {
		*self.targets.get_mut() = None;
	}

	fn apply_search_page(&mut self, page: Option<ConversationMatches>) {
		if let Some(page) = page {
			self.search.failed = false;

			self.search.hits.extend(page.data);

			self.search.cursor = page.next_cursor;

			self.invalidate_targets();
		} else {
			self.search.failed = true;
		}
	}
}

struct ContextBatch {
	keys: BTreeSet<String>,
	earlier: bool,
	motion: ui_motion::Tween,
}

#[derive(gpui::IntoElement)]
struct ContextRevealBlock {
	earlier: bool,
	progress: f32,
	child: AnyElement,
}
impl RenderOnce for ContextRevealBlock {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		ui_motion::request_frame(window, cx);

		ui_motion::reveal_vertically(self.earlier, self.progress, self.child)
	}
}

#[derive(Default)]
struct Search {
	hits: Vec<ConversationMatch>,
	cursor: Option<WireText>,
	selected: Option<usize>,
	task: Option<SearchTask>,
	failed: bool,
}
impl Search {
	fn request_mut(&mut self, id: &Rc<()>) -> Option<&mut SearchTask> {
		self.task.as_mut().filter(|request| Rc::ptr_eq(&request.id, id))
	}

	fn finish(&mut self, id: &Rc<()>) -> bool {
		if self.request_mut(id).is_none() {
			return false;
		}

		self.task = None;

		true
	}
}

struct SearchTask {
	id: Rc<()>,
	show_pending: bool,
	_task: Task<()>,
}

struct ReturnFocus {
	window: AnyWindowHandle,
	handle: Option<FocusHandle>,
	panel: Option<crate::shell::agent_surface::workspace_size::Panel>,
}

struct Retained {
	key: Key,
	thread: Option<String>,
	turn: String,
	text: String,
	truncated: bool,
	excerpt: Option<Excerpt>,
}

struct Excerpt {
	text: SharedString,
	highlights: Vec<(Range<usize>, HighlightStyle)>,
	visible_at_row_start: bool,
}
impl Excerpt {
	fn from_source(
		content: &AgentTimelineContent,
		text: &str,
		matcher: &ConversationSearchMatcher,
	) -> Option<Self> {
		let matched = matcher.find(text)?;
		let prose = match content {
			AgentTimelineContent::Item { kind, activity, .. } =>
				matches!(kind.as_str(), "agentMessage" | "userMessage" | "agentInput")
					|| (activity.is_none() && matches!(kind.as_str(), "plan" | "reasoning")),
			AgentTimelineContent::Speech { .. } => true,
			_ => false,
		};

		if prose
			&& let Some((visible, highlights)) = markdown::match_prose(text, &matched)
			&& let Some(visible_match) = matcher.find(&visible)
		{
			let (start, end, before, after) = excerpt_bounds(&visible, visible_match);
			let prefix = if before { "…" } else { "" };
			let suffix = if after { "…" } else { "" };

			return Some(Self {
				text: format!("{prefix}{}{suffix}", &visible[start..end]).into(),
				highlights: highlights
					.into_iter()
					.filter_map(|(range, mut style)| {
						let left = range.start.max(start);
						let right = range.end.min(end);

						// Excerpts are passive, including text from Markdown links.
						style.color = None;

						(left < right).then(|| {
							(left - start + prefix.len()..right - start + prefix.len(), style)
						})
					})
					.collect(),
				visible_at_row_start: matched.end <= 180
					&& text[..matched.end].lines().count() <= 3,
			});
		}

		Some(Self::literal(match_excerpt(text, matched)))
	}

	fn literal(text: String) -> Self {
		Self { text: text.into(), highlights: Vec::new(), visible_at_row_start: false }
	}

	fn render(&self) -> StyledText {
		StyledText::new(self.text.clone()).with_highlights(self.highlights.iter().cloned())
	}
}

impl AgentSurface {
	pub(crate) fn open_conversation_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if !self.conversation_find_available() {
			self.feedback = Feedback::neutral("Wait for conversation history before searching.");

			cx.notify();

			return;
		}
		if self.timeline.native.find.input.is_none() {
			let input = cx.new(|cx| {
				ComposerInput::search("Find in conversation", "Find in conversation", cx)
			});

			cx.subscribe(&input, |s, source, event, cx| {
				if s.timeline
					.native
					.find
					.input
					.as_ref()
					.is_none_or(|input| input.entity_id() != source.entity_id())
				{
					return;
				}
				if matches!(event, ComposerEvent::Changed) {
					s.timeline.native.find.query = s
						.timeline
						.native
						.find
						.input
						.as_ref()
						.map(|input| input.read(cx).content().to_owned())
						.unwrap_or_default();

					s.refresh_conversation_find(cx);
				}
			})
			.detach();
			self.timeline.native.find.input = Some(input);
		}
		if !self.timeline.native.find.open {
			self.reset_item_context();

			ui_motion::begin_interaction();

			let origin = (window.window_handle(), window.focused(cx));
			#[cfg(all(target_os = "macos", not(test)))]
			let origin = self.native_composer_focus_origin(cx).unwrap_or(origin);

			self.timeline.native.find.return_focus = Some(ReturnFocus {
				window: origin.0,
				handle: origin.1,
				panel: self.workspace.focused_panel,
			});
			self.timeline.native.find.open = true;

			if self.timeline.native.find.search.hits.is_empty()
				&& self.timeline.native.find.search.task.is_none()
			{
				self.read_conversation_matches(cx);
			}
		}

		if let Some(input) = &self.timeline.native.find.input {
			self.timeline.native.find.options_open = false;

			window.activate_window();

			#[cfg(all(target_os = "macos", not(test)))]
			crate::composer_input::claim_native_text_focus(window);

			window.focus(&input.focus_handle(cx), cx);
		}

		cx.notify();
	}

	pub(in super::super) fn dismiss_conversation_search(&mut self) {
		self.clear_find_selection(false);

		self.timeline.native.find = Panel::default();
	}

	fn refresh_conversation_find(&mut self, cx: &mut Context<Self>) {
		self.clear_find_selection(true);

		self.timeline.native.find.search = Search::default();

		self.read_conversation_matches(cx);
		cx.notify();
	}

	fn clear_find_selection(&mut self, preserve_position: bool) {
		let scroll = self
			.timeline
			.native
			.binding
			.as_ref()
			.filter(|binding| {
				preserve_position
					&& self.selected.as_ref() == Some(&binding.work)
					&& self.timeline.navigation.is_none()
					&& self.timeline.wheel_scroll.is_none()
					&& !self.item_context_matches_source()
			})
			.and_then(|binding| self.timeline.scroll.get(&binding.work));
		let native = &mut self.timeline.native;

		if let Some(key) = native.find.current.take() {
			native.viewport.clear_find(&key, scroll);
		}

		native.find.retained = None;
		native.find.context_steps = [0; 2];
		native.find.context_reveal = ContextReveal::default();

		if let Some(index) = native.find.search.selected.take()
			&& let Some(hit) = native.find.search.hits.get(index)
			&& let Some(binding) = &native.binding
			&& self.nearby_history.cancel_pending_find_match(&binding.work, hit)
			&& self.feedback.message == "Locating message…"
		{
			self.feedback = Default::default();
		}

		native.find.invalidate_targets();
	}

	pub(super) fn close_conversation_find(&mut self, cx: &mut Context<Self>) {
		if !self.timeline.native.find.open {
			return;
		}

		ui_motion::begin_interaction();

		self.clear_find_selection(true);

		let find = &mut self.timeline.native.find;

		find.open = false;
		find.options_open = false;
		find.search = Search::default();

		if let Some(origin) = find.return_focus.take() {
			self.workspace.focused_panel = origin.panel;
			cx.defer(move |cx| {
				let _ = origin.window.update(cx, |_, window, cx| {
					if let Some(handle) = origin.handle {
						window.focus(&handle, cx);
					} else {
						window.blur(cx);
					}

					window.activate_window();
				});
			});
		}

		cx.notify();
	}

	pub(crate) fn conversation_find_open(&self) -> bool {
		self.timeline.native.find.open && self.conversation_find_available()
	}

	fn conversation_find_available(&self) -> bool {
		let native = &self.timeline.native;
		let Some(binding) = native.binding.as_ref().filter(|binding| {
			!native.summary_only() && self.selected.as_ref() == Some(&binding.work)
		}) else {
			return false;
		};

		self.conversation_record(&binding.work).is_some_and(|work| {
			match &self.native_agents.selected {
				Some((owner, thread)) => owner == &work.id && thread == &binding.thread,
				None => work.codex_thread_id.as_ref() == Some(&binding.thread),
			}
		})
	}

	fn find_match_status(&self, matches: &[Target]) -> (String, bool) {
		let find = &self.timeline.native.find;

		if find.query.trim().is_empty() {
			return (String::new(), false);
		}

		let index = if matches.is_empty() { None } else { self.selected_find_index(matches) };
		let count = if matches.is_empty() && find.search.failed {
			"No loaded matches".into()
		} else if let Some(task) = find.search.task.as_ref().filter(|_| matches.is_empty()) {
			if task.show_pending { "Searching…" } else { "" }.into()
		} else if matches.is_empty() {
			if find.search.cursor.is_some() { "No matches yet" } else { "No matches" }.into()
		} else if let Some(index) = index {
			format!(
				"{} / {}{}",
				index + 1,
				matches.len(),
				if find.search.cursor.is_some() { "+" } else { "" }
			)
		} else if matches.len() == 1 {
			"1 match".into()
		} else {
			format!("{} matches", matches.len())
		};

		(count, index.is_some())
	}

	pub(in super::super) fn conversation_find_region(
		&self,
		window: &Window,
		cx: &mut Context<Self>,
	) -> impl IntoElement {
		let owner = cx.entity();
		let find = &self.timeline.native.find;
		let visible = self.conversation_find_open();
		let input_focused = window.is_window_active()
			&& find.input.as_ref().is_some_and(|input| input.focus_handle(cx).is_focused(window));

		gpui::div()
			.relative()
			.flex_none()
			.child(ui_motion::disclosure_lazy("conversation-find-region", visible, move |cx| {
				owner.update(cx, |s, cx| {
					if (visible || s.conversation_find_available())
						&& let Some(bar) = s.conversation_find_bar(input_focused, cx)
					{
						return bar;
					}

					gpui::div().into_any_element()
				})
			}))
			.child(self.find_options_popover(visible, cx))
	}

	fn conversation_find_header(&self, input_focused: bool, cx: &mut Context<Self>) -> Option<Div> {
		let find = &self.timeline.native.find;
		let input = find.input.as_ref()?;
		let matches = (!find.query.trim().is_empty()).then(|| self.conversation_targets());
		let matches = matches.as_deref().unwrap_or_default();
		let can_navigate = find.open && !matches.is_empty();
		let (count, has_selection) = self.find_match_status(matches);
		let muted = ui_theme::rgb(TEXT_MUTED);
		let accent = ui_theme::rgb(ACCENT);
		let previous = workspace_symbols::icon_with_color(Symbol::ChevronDown, 12., muted)
			.with_transformation(Transformation::rotate(gpui::radians(PI)));
		let navigation = ui_theme::inline_action_group()
			.child(Self::find_icon_button(
				"find-previous",
				"Previous match",
				previous,
				can_navigate,
				cx,
				|s, cx| s.select_conversation_match(true, cx),
			))
			.child(Self::find_icon_button(
				"find-next",
				"Next match",
				workspace_symbols::icon(Symbol::ChevronDown),
				can_navigate,
				cx,
				|s, cx| s.select_conversation_match(false, cx),
			));
		// Reserve the count even while a search is pending so the editor never resizes.
		let status = gpui::div()
			.id("conversation-find-status")
			.debug_selector(|| "conversation-find-status".into())
			.w(gpui::px(104.))
			.h(gpui::px(20.))
			.flex_none()
			.flex()
			.items_center()
			.justify_end()
			.when(!count.is_empty(), |slot| {
				slot.role(Role::Status).aria_label(count.clone()).child(
					gpui::div()
						.max_w_full()
						.px_1()
						.rounded(gpui::px(SMALL_CONTROL_RADIUS))
						.text_size(typography::text_size(COMPACT_BODY_SIZE))
						.truncate()
						.when(has_selection, |label| {
							label
								.bg(ui_theme::rgba(SELECTED_FILL))
								.text_color(ui_theme::rgb(TEXT))
								.font_weight(FontWeight::MEDIUM)
						})
						.child(count),
				)
			});
		let field = gpui::div()
			.flex_1()
			.min_w_0()
			.h(gpui::px(32.))
			.flex()
			.items_center()
			.pl(gpui::px(9.))
			.pr(gpui::px(CONTROL_INSET))
			.gap(gpui::px(ACTION_GROUP_GAP))
			.rounded(gpui::px(CONTROL_RADIUS))
			.border_1()
			.border_color(if input_focused { accent.opacity(0.62) } else { muted.opacity(0.26) })
			.bg(ui_theme::rgba(FIELD_MATERIAL))
			.text_color(muted)
			.child(workspace_symbols::icon_sized(Symbol::ActivitySearch, 14.))
			.child(
				gpui::div()
					.debug_selector(|| "conversation-find-input-slot".into())
					.flex_1()
					.min_w_0()
					.h_full()
					.child(input.clone()),
			)
			.child(status)
			.child(gpui::div().flex_none().w(gpui::px(1.)).h(gpui::px(14.)).bg(muted.opacity(0.26)))
			.child(navigation);
		let header = gpui::div()
			.debug_selector(|| "conversation-find-header".into())
			.w_full()
			.flex()
			.items_center()
			.gap(gpui::px(ACTION_GROUP_GAP))
			.child(field)
			.child(self.find_options_button(cx))
			.child(Self::find_icon_button(
				"find-close",
				"Close find",
				workspace_symbols::icon_sized(Symbol::Close, 12.),
				true,
				cx,
				Self::close_conversation_find,
			));

		Some(header)
	}

	fn conversation_find_bar(
		&self,
		input_focused: bool,
		cx: &mut Context<Self>,
	) -> Option<AnyElement> {
		let find = &self.timeline.native.find;
		let header = self.conversation_find_header(input_focused, cx)?;
		let can_search_more = find.search.cursor.is_some() && !find.search.failed;
		let has_older =
			self.timeline.native.older_cursor.is_some() && !self.item_context_window_active();
		let earlier_available = find.open && self.timeline.native.task.is_none();

		Some(
			workspace_size::conversation_column(
				gpui::div()
					.debug_selector(|| "conversation-find".into())
					.flex_none()
					.px(gpui::px(CONVERSATION_INSET))
					.pt(gpui::px(6.))
					.pb(gpui::px(8.))
					.flex()
					.flex_col()
					.gap_1()
					.key_context("ConversationFind")
					.on_action(
						cx.listener(|s, _: &NextMatch, _, cx| {
							s.select_conversation_match(false, cx)
						}),
					)
					.on_action(cx.listener(|s, _: &PreviousMatch, _, cx| {
						s.select_conversation_match(true, cx)
					}))
					.on_action(cx.listener(|s, _: &CloseFind, _, cx| s.close_conversation_find(cx)))
					.child(header)
					.child(
						gpui::div()
							.h(gpui::px(28.))
							.flex_none()
							.flex()
							.items_center()
							.gap_2()
							.when(has_older, |row| {
								row.child(self.workspace_action_with_availability(
									"find-earlier".into(),
									"Search earlier activity".into(),
									earlier_available,
									|s, cx| {
										if s.conversation_find_open()
											&& let Some(binding) = s.timeline.native.binding.clone()
										{
											s.load_native_timeline(
												&binding.work,
												&binding.thread,
												true,
												cx,
											);
										}
									},
									cx,
								))
							})
							.when(can_search_more, |row| {
								row.child(self.workspace_action(
									"find-more".into(),
									"More matches".into(),
									Self::read_conversation_matches,
									cx,
								))
							})
							.when(find.search.failed, |row| {
								row.child(agent_surface::muted("Message search unavailable."))
									.child(self.workspace_action(
										"find-retry".into(),
										"Retry".into(),
										Self::read_conversation_matches,
										cx,
									))
							}),
					),
			)
			.into_any_element(),
		)
	}

	fn find_options_button(&self, cx: &Context<Self>) -> AnyElement {
		let find = &self.timeline.native.find;
		let open = find.options_open;
		let active = find.options != ConversationSearchOptions::default();
		let bounds = find.options_bounds.clone();

		ui_theme::inline_icon_button("find-options", "Find options")
			.relative()
			.w(gpui::px(20.))
			.aria_expanded(open)
			.hover_hint("Find options")
			.when(active, |button| {
				button.bg(ui_theme::rgba(SELECTED_FILL)).text_color(ui_theme::rgb(ACCENT))
			})
			.child(workspace_symbols::icon_sized(Symbol::Settings, 14.))
			.child(
				gpui::canvas(move |rect, _, _| bounds.set(Some(rect)), |_, _, _, _| {})
					.absolute()
					.inset_0(),
			)
			.on_click(cx.listener(|s, _, window, cx| {
				s.toggle_find_options(window, cx);
				cx.stop_propagation();
			}))
			.on_key_down(cx.listener(|s, event: &KeyDownEvent, window, cx| {
				if !event.is_held
					&& ["enter", "space", "down"].contains(&event.keystroke.key.as_str())
				{
					s.toggle_find_options(window, cx);
					cx.stop_propagation();
				}
			}))
			.into_any_element()
	}

	fn toggle_find_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let find = &mut self.timeline.native.find;

		if find.options_open {
			self.dismiss_find_options(cx);

			return;
		}

		find.options_open = true;
		find.options_parent = Some(window.window_handle());

		let focus = find.option_focus.get_or_insert_with(|| [cx.focus_handle(), cx.focus_handle()]);

		window.focus(&focus[0], cx);
		cx.notify();
	}

	fn find_options_popover(&self, visible: bool, cx: &Context<Self>) -> impl IntoElement {
		let find = &self.timeline.native.find;
		let bounds = find.options_bounds.clone();
		let trigger = bounds.get().unwrap_or_default();
		let owner = cx.entity().downgrade();
		let dismiss = owner.clone();
		let popup = ui_motion::popover_lazy(
			"find-options-popover",
			visible && find.options_open,
			move |_, cx| {
				owner
					.update(cx, |s, cx| s.find_options_menu(cx))
					.unwrap_or_else(|_| gpui::div().into_any_element())
			},
		)
		.trigger(bounds)
		.focus(find.option_focus.as_ref().map(|focus| focus[0].clone()))
		.on_dismiss(move |cx| {
			let _ = dismiss.update(cx, |s, cx| {
				s.timeline.native.find.options_open = false;

				cx.notify();
			});
		});

		gpui::deferred(
			gpui::anchored()
				.anchor(Anchor::TopRight)
				.position(gpui::point(
					trigger.right() + gpui::px(POPOVER_PADDING),
					trigger.bottom(),
				))
				.snap_to_window_with_margin(gpui::px(CONTROL_MARGIN))
				.child(gpui::div().w(gpui::px(184.)).child(popup)),
		)
		.priority(3)
	}

	fn find_options_menu(&self, cx: &mut Context<Self>) -> AnyElement {
		let find = &self.timeline.native.find;
		let Some(focus) = &find.option_focus else { return gpui::div().into_any_element() };
		let navigation = focus.clone();
		let options = find.options;
		let mut menu = gpui::div()
			.id("find-options-menu")
			.role(Role::Menu)
			.aria_label("Find options")
			.tab_group()
			.occlude()
			.p(gpui::px(POPOVER_CONTENT_PADDING))
			.on_action(cx.listener(|s, _: &CloseFind, _, cx| {
				s.dismiss_find_options(cx);
				cx.stop_propagation();
			}))
			.on_key_down(cx.listener(move |s, event: &KeyDownEvent, window, cx| {
				match event.keystroke.key.as_str() {
					"up" | "down" => {
						let next = usize::from(navigation[0].is_focused(window));

						window.focus(&navigation[next], cx);
					},
					"escape" => s.dismiss_find_options(cx),
					_ => return,
				}

				cx.stop_propagation();
			}))
			.on_mouse_down_out(cx.listener(|s, event: &MouseDownEvent, _, cx| {
				let find = &mut s.timeline.native.find;

				if !find.options_bounds.get().is_some_and(|bounds| bounds.contains(&event.position))
				{
					find.options_open = false;

					cx.notify();
				}
			}));

		for (index, (id, label, checked)) in [
			("find-match-case", "Match case", options.case_sensitive),
			("find-whole-word", "Whole word", options.whole_word),
		]
		.into_iter()
		.enumerate()
		{
			let row = ui_theme::menu_row(id, true)
				.debug_selector(move || id.into())
				.role(Role::MenuItemCheckBox)
				.aria_label(label)
				.aria_toggled(if checked { Toggled::True } else { Toggled::False })
				.track_focus(&focus[index])
				.flex()
				.items_center()
				.gap_2()
				.child(gpui::div().flex_1().child(label))
				.child(workspace_symbols::menu_check(checked));

			menu = menu.child(agent_surface::catalog_action(row, cx, move |s, _, cx| {
				let options = &mut s.timeline.native.find.options;
				let option =
					if index == 0 { &mut options.case_sensitive } else { &mut options.whole_word };

				*option = !*option;

				s.refresh_conversation_find(cx);
			}));
		}

		menu.into_any_element()
	}

	fn dismiss_find_options(&mut self, cx: &mut Context<Self>) {
		let find = &mut self.timeline.native.find;

		find.options_open = false;

		if let (Some(parent), Some(input)) = (find.options_parent.take(), &find.input) {
			let focus = input.focus_handle(cx);

			cx.defer(move |cx| {
				let _ = parent.update(cx, |_, window, cx| {
					window.activate_window();
					window.focus(&focus, cx);
				});
			});
		}

		cx.notify();
	}

	fn find_icon_button(
		id: &'static str,
		label: &'static str,
		icon: impl IntoElement,
		enabled: bool,
		cx: &Context<Self>,
		action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
	) -> AnyElement {
		if enabled {
			agent_surface::catalog_action(
				ui_theme::inline_icon_button(id, label)
					.w(gpui::px(20.))
					.hover_hint(label)
					.child(icon),
				cx,
				move |s, _, cx| action(s, cx),
			)
		} else {
			ui_theme::inline_action_slot()
				.w(gpui::px(20.))
				.id(id)
				.debug_selector(move || id.into())
				.role(Role::Label)
				.aria_label(format!("{label} (unavailable)"))
				.text_color(ui_theme::rgb(TEXT_MUTED))
				.opacity(0.42)
				.child(icon)
				.into_any_element()
		}
	}

	fn read_conversation_matches(&mut self, cx: &mut Context<Self>) {
		let find = &self.timeline.native.find;
		let query = find.query.trim();

		if query.is_empty() || find.search.task.is_some() || !self.conversation_find_open() {
			return;
		}

		let Some(binding) = self.timeline.native.binding.clone() else { return };
		let Some(profile) = self.profile.clone() else { return };
		let source = self.snapshot.as_ref().and_then(|s| s.runtime_source.clone());
		let query = query.to_owned();
		let cursor = find.search.cursor.clone();
		let options = find.options;
		let id = Rc::new(());
		let request_id = id.clone();
		let task = cx.spawn(async move |surface, cx| {
			let executor = cx.background_executor().clone();

			if cursor.is_none() {
				executor.timer(Duration::from_millis(180)).await;
			}

			let expected = binding.clone();
			let term = query.clone();
			let read = executor.spawn(async move {
				let runtime = Builder::new_current_thread().enable_all().build().ok()?;

				runtime
					.block_on(AgentClient::new(profile).search_conversation_with_options(
						EntityId::new(binding.work).ok()?,
						EntityId::new(binding.thread).ok()?,
						WireText::new(term).ok()?,
						options,
						cursor,
					))
					.ok()
					.flatten()
			});
			let page = match future::select(read, executor.timer(Duration::from_millis(250))).await
			{
				Either::Left((page, _)) => page,
				Either::Right(((), read)) => {
					let _ = surface.update(cx, |s, cx| {
						if s.find_search_scope_matches(&expected, source.as_ref(), &query, options)
							&& let Some(request) =
								s.timeline.native.find.search.request_mut(&request_id)
						{
							request.show_pending = true;

							cx.notify();
						}
					});

					read.await
				},
			};
			let _ = surface.update(cx, |s, cx| {
				if !s.timeline.native.find.search.finish(&request_id) {
					return;
				}
				if s.find_search_scope_matches(&expected, source.as_ref(), &query, options) {
					s.timeline.native.find.apply_search_page(page);
				}

				cx.notify();
			});
		});

		self.timeline.native.find.search.task =
			Some(SearchTask { id, show_pending: false, _task: task });
	}

	fn find_search_scope_matches(
		&self,
		binding: &Binding,
		source: Option<&EntityId>,
		query: &str,
		options: ConversationSearchOptions,
	) -> bool {
		self.conversation_find_open()
			&& self.timeline.native.binding.as_ref() == Some(binding)
			&& self.snapshot.as_ref().and_then(|s| s.runtime_source.as_ref()) == source
			&& self.timeline.native.find.query.trim() == query
			&& self.timeline.native.find.options == options
	}

	fn selected_find_index(&self, targets: &[Target]) -> Option<usize> {
		let native = &self.timeline.native;
		let find = &native.find;

		if let Some(index) = find.search.selected {
			let identity = indexed_match_identity(find.search.hits.get(index)?);

			return targets.iter().position(|target| match target {
				Target::Message(candidate) => *candidate == index,
				Target::Loaded((position, kind, id)) if id == identity.2 => {
					let key = (*position, *kind, id.as_str());

					native
						.entries
						.binary_search_by(|entry| native_timeline::key(entry).cmp(&key))
						.ok()
						.and_then(|i| self.loaded_match_identity(&native.entries[i]))
						== Some(identity)
				},
				_ => false,
			});
		}

		let current = find.current.as_ref()?;
		let identity = find.retained.as_ref().filter(|retained| &retained.key == current).and_then(
			|retained| {
				Some((retained.thread.as_deref()?, retained.turn.as_str(), current.2.as_str()))
			},
		);

		targets.iter().position(|target| match target {
			Target::Loaded(key) => key == current,
			Target::Message(index) => identity.is_some_and(|identity| {
				find.search
					.hits
					.get(*index)
					.is_some_and(|hit| indexed_match_identity(hit) == identity)
			}),
		})
	}

	fn loaded_match_identity<'a>(
		&'a self,
		entry: &'a AgentTimelineEntry,
	) -> Option<MatchIdentity<'a>> {
		match &entry.content {
			AgentTimelineContent::Item { turn_id, item_id, .. } =>
				Some((self.entry_thread(entry)?, turn_id.as_str(), item_id.as_str())),
			_ => None,
		}
	}

	fn conversation_targets(&self) -> Rc<[Target]> {
		let find = &self.timeline.native.find;
		// Streamed drafts can change without a timeline page update.
		let saved_text_only = self
			.conversation_work()
			.as_ref()
			.and_then(|work| self.native_live_messages(work))
			.is_none_or(|messages| messages.is_empty());

		if saved_text_only && let Some(targets) = find.targets.borrow().as_ref() {
			return targets.clone();
		}

		let loaded = self.matching_entries();
		let mut seen: HashSet<_> =
			loaded.iter().filter_map(|entry| self.loaded_match_identity(entry)).collect();
		let mut targets: Vec<_> =
			loaded.into_iter().map(|entry| Target::Loaded(entry_key(entry))).collect();

		targets.extend(
			self.timeline
				.native
				.find
				.search
				.hits
				.iter()
				.enumerate()
				.filter(|(_, hit)| seen.insert(indexed_match_identity(hit)))
				.map(|(i, _)| Target::Message(i)),
		);

		let targets: Rc<[Target]> = targets.into();

		if saved_text_only {
			*find.targets.borrow_mut() = Some(targets.clone());
		}

		targets
	}

	fn matching_entries(&self) -> Vec<&AgentTimelineEntry> {
		let find = &self.timeline.native.find;
		let query = find.query.trim();

		if query.is_empty() {
			return Vec::new();
		}

		let matcher = ConversationSearchMatcher::new(query, find.options);
		let work = self.conversation_work();
		let hidden: BTreeSet<_> = history::groups(&self.timeline.native.entries)
			.into_iter()
			.filter(|group| group.hidden())
			.flat_map(|group| group.indices)
			.collect();

		self.timeline
			.native
			.entries
			.iter()
			.enumerate()
			.filter(|(index, entry)| {
				if hidden.contains(index) {
					return false;
				}

				let text = self.find_entry_text(entry, work.as_ref());

				matcher.is_match(text)
			})
			.map(|(_, entry)| entry)
			.collect()
	}

	fn find_entry_text<'a>(
		&'a self,
		entry: &'a AgentTimelineEntry,
		work: Option<&AgentWorkItemDto>,
	) -> &'a str {
		match &entry.content {
			AgentTimelineContent::Item { kind, turn_id, item_id, text, .. } => self
				.find_retained_text(turn_id, item_id)
				.map(|(text, _)| text)
				.unwrap_or_else(|| {
					work.and_then(|work| self.native_item_draft(work, kind, turn_id, item_id))
						.map_or(text, |message| &message.text)
				}),
			AgentTimelineContent::Speech { text, .. } => text,
			AgentTimelineContent::TurnBoundary { error: Some(error), .. } => &error.message,
			_ => "",
		}
	}

	pub(super) fn select_conversation_match(&mut self, previous: bool, cx: &mut Context<Self>) {
		if !self.conversation_find_open() {
			return;
		}

		let matches = self.conversation_targets();
		let index = self.selected_find_index(&matches);
		let next = match (index, previous, matches.len()) {
			(_, _, 0) => None,
			(Some(index), true, count) => Some((index + count - 1) % count),
			(Some(index), false, count) => Some((index + 1) % count),
			(None, true, count) => Some(count - 1),
			(None, false, _) => Some(0),
		};

		self.clear_find_selection(false);

		match next.map(|index| &matches[index]) {
			Some(Target::Message(index)) => {
				let Some(binding) = self.timeline.native.binding.as_ref() else { return };
				let Ok(work_id) = EntityId::new(&binding.work) else { return };

				self.timeline.native.find.search.selected = Some(*index);

				let hit = &self.timeline.native.find.search.hits[*index];

				self.locate_find_match(
					ItemContextRequest {
						work_id,
						thread_id: hit.thread_id.clone(),
						turn_id: hit.turn_id.clone(),
						item_id: hit.item_id.clone(),
						cursor: None,
						before: false,
					},
					cx,
				);

				return;
			},
			Some(Target::Loaded(key)) => {
				self.reset_item_context();

				self.timeline.native.find.current = Some(key.clone());
			},
			None => {},
		}

		if let Some(entry) =
			self.timeline.native.entries.iter().find(|entry| self.is_conversation_match(entry))
			&& let AgentTimelineContent::Item { turn_id, item_id, kind, text, truncated, .. } =
				&entry.content
		{
			let work = self.conversation_work();
			let live =
				work.as_ref().and_then(|work| self.native_item_draft(work, kind, turn_id, item_id));
			let text = live.map_or(text, |message| &message.text);
			let find = &self.timeline.native.find;
			let matcher = ConversationSearchMatcher::new(find.query.trim(), find.options);

			self.timeline.native.find.retained = Some(Retained {
				key: entry_key(entry),
				thread: self.entry_thread(entry).map(str::to_owned),
				turn: turn_id.clone(),
				text: text.clone(),
				truncated: live.map_or(*truncated, |message| message.truncated),
				excerpt: Excerpt::from_source(&entry.content, text, &matcher),
			});
		}
		if let Some(key) = &self.timeline.native.find.current {
			self.timeline.latest_follow_work = None;
			self.timeline.navigation = None;

			if let Some(work) = &self.selected {
				self.timeline.follow_paused.insert(work.clone());
			}

			self.timeline.native.viewport.find(key.clone());
		}

		cx.notify();
	}

	fn located_match(&self) -> Option<&ConversationMatch> {
		let find = &self.timeline.native.find;

		find.search.hits.get(find.search.selected?)
	}

	pub(in super::super) fn located_find_excerpt(
		&self,
		content: &AgentTimelineContent,
	) -> (bool, Option<StyledText>) {
		let Some(hit) = self.located_match() else { return (false, None) };
		let find = &self.timeline.native.find;
		let matcher = ConversationSearchMatcher::new(find.query.trim(), find.options);
		let excerpt = match content {
			AgentTimelineContent::Item { text, .. } =>
				Excerpt::from_source(content, text, &matcher),
			_ => None,
		}
		.unwrap_or_else(|| Excerpt::literal(hit.snippet.clone()));

		(true, (!excerpt.visible_at_row_start).then(|| excerpt.render()))
	}

	pub(super) fn is_conversation_match(&self, entry: &AgentTimelineEntry) -> bool {
		let find = &self.timeline.native.find;

		find.open
			&& find.current.as_ref().is_some_and(|(position, kind, id)| {
				native_timeline::key(entry) == (*position, *kind, id.as_str())
			})
	}

	pub(super) fn find_retained_text(&self, turn: &str, item: &str) -> Option<(&str, bool)> {
		self.timeline
			.native
			.find
			.retained
			.as_ref()
			.filter(|retained| {
				retained.turn == turn
					&& retained.key.2 == item
					&& self.timeline.native.find.current.as_ref() == Some(&retained.key)
					&& self.conversation_find_open()
			})
			.map(|retained| (retained.text.as_str(), retained.truncated))
	}

	pub(super) fn find_current_excerpt(
		&self,
		entry: &AgentTimelineEntry,
		folded: bool,
	) -> Option<StyledText> {
		if !self.is_conversation_match(entry) {
			return None;
		}

		let find = &self.timeline.native.find;

		if let Some(excerpt) = find.retained.as_ref().and_then(|retained| retained.excerpt.as_ref())
		{
			return (folded || !excerpt.visible_at_row_start).then(|| excerpt.render());
		}

		let work = self.conversation_work();
		let text = self.find_entry_text(entry, work.as_ref());
		let matcher = ConversationSearchMatcher::new(find.query.trim(), find.options);
		let excerpt = Excerpt::from_source(&entry.content, text, &matcher)
			.unwrap_or_else(|| Excerpt::literal(match_excerpt(text, 0..0)));

		(folded || !excerpt.visible_at_row_start).then(|| excerpt.render())
	}

	pub(super) fn find_result_row(
		&self,
		entry: &AgentTimelineEntry,
		body: AnyElement,
	) -> AnyElement {
		if !self.is_conversation_match(entry) {
			return body;
		}

		gpui::div()
			.debug_selector(|| "conversation-find-current".into())
			.w_full()
			.min_w_0()
			.border_l_2()
			.border_color(ui_theme::rgb(ACCENT))
			.pl_2()
			.children(self.find_current_excerpt(entry, false).map(|line| {
				gpui::div()
					.text_color(ui_theme::rgb(ACCENT))
					.text_size(typography::text_size(12.))
					.child(line)
			}))
			.child(body)
			.into_any_element()
	}
}

#[derive(Clone, Eq, PartialEq)]
enum Target {
	Loaded(Key),
	Message(usize),
}

pub(in crate::shell::agent_surface) fn context_expand_control(
	id: &'static str,
	earlier: bool,
	label: &'static str,
	cx: &Context<AgentSurface>,
	action: impl Fn(&mut AgentSurface, &mut Window, &mut Context<AgentSurface>) + 'static,
) -> AnyElement {
	let color = ui_theme::rgb(TEXT_MUTED);
	let icon = workspace_symbols::icon_with_color(Symbol::ChevronDown, 12., color)
		.with_transformation(Transformation::rotate(gpui::radians(if earlier { PI } else { 0. })));
	let rule = || gpui::div().w(gpui::px(24.)).h(gpui::px(1.)).bg(color.opacity(0.18));

	agent_surface::catalog_action(
		ui_theme::inline_icon_button(id, label)
			.w_full()
			.min_w_0()
			.gap(gpui::px(ACTION_GROUP_GAP))
			.hover_hint(label)
			.child(rule())
			.child(
				gpui::div().flex_none().debug_selector(move || format!("{id}-arrow")).child(icon),
			)
			.child(rule()),
		cx,
		action,
	)
}

pub(super) fn context_step_key(earlier: bool, distance: usize) -> String {
	if earlier { format!("-{distance}") } else { distance.to_string() }
}

fn entry_key(entry: &AgentTimelineEntry) -> Key {
	let (position, kind, id) = native_timeline::key(entry);

	(position, kind, id.into())
}

fn indexed_match_identity(hit: &ConversationMatch) -> MatchIdentity<'_> {
	(hit.thread_id.as_str(), hit.turn_id.as_str(), hit.item_id.as_str())
}

/// Retain the complete match even on one long output line.
fn match_excerpt(text: &str, matched: Range<usize>) -> String {
	let (start, end, before, after) = excerpt_bounds(text, matched);

	format!(
		"{}{}{}",
		if before { "…" } else { "" },
		&text[start..end],
		if after { "…" } else { "" }
	)
}

fn excerpt_bounds(text: &str, matched: Range<usize>) -> (usize, usize, bool, bool) {
	let line_start = text[..matched.start].rfind('\n').map_or(0, |offset| offset + 1);
	let line_end = text[matched.end..].find('\n').map_or(text.len(), |offset| matched.end + offset);
	let start = text[line_start..matched.start]
		.char_indices()
		.rev()
		.nth(79)
		.map_or(line_start, |(offset, _)| line_start + offset);
	let end = text[matched.end..line_end]
		.char_indices()
		.nth(180)
		.map_or(line_end, |(offset, _)| matched.end + offset);

	(start, end, start > line_start, end < line_end)
}

#[cfg(test)]
mod tests {
	use std::{cell::RefCell, future, rc::Rc, time::Duration};

	use gpui::{
		AppContext as _, Focusable as _, InteractiveElement as _, IntoElement as _,
		ParentElement as _, Styled as _,
	};

	use crate::shell::agent_surface::native_timeline::{
		Binding, Timeline,
		find::{self, AgentSurface, AgentTimelineContent, AgentTimelineEntry},
	};
	use decodex_protocol::AgentTimelinePage;

	struct FocusFixture {
		surface: gpui::Entity<AgentSurface>,
		pane: gpui::FocusHandle,
	}
	impl gpui::Render for FocusFixture {
		fn render(
			&mut self,
			_: &mut gpui::Window,
			_: &mut gpui::Context<Self>,
		) -> impl gpui::IntoElement {
			gpui::div()
				.size_full()
				.track_focus(&self.pane)
				.on_action(|_: &crate::shell::FocusNext, window, cx| {
					window.focus_next(cx);
					cx.stop_propagation();
				})
				.child(self.surface.clone())
		}
	}

	#[derive(Clone, Copy)]
	enum FocusSource {
		Unfocused,
		Pane,
		Composer,
	}

	enum FindClose {
		InputEscape,
		ToolbarEscape,
		Button,
	}

	#[gpui::test]
	fn context_reveal_clips_both_directions_at_the_final_row_positions(
		cx: &mut gpui::TestAppContext,
	) {
		const ROWS: [&str; 5] = ["earlier-1", "earlier-2", "hit", "later-1", "later-2"];

		type Sample = (gpui::Bounds<gpui::Pixels>, gpui::Bounds<gpui::Pixels>);

		struct Probe {
			reveal: super::ContextReveal,
			samples: Rc<RefCell<[Option<Sample>; ROWS.len()]>>,
		}

		impl gpui::Render for Probe {
			fn render(
				&mut self,
				_: &mut gpui::Window,
				cx: &mut gpui::Context<Self>,
			) -> impl gpui::IntoElement {
				let rows = ROWS.into_iter().enumerate().map(|(i, key)| {
					let samples = self.samples.clone();
					let row = gpui::canvas(
						|_, _, _| (),
						move |bounds, (), window, _| {
							samples.borrow_mut()[i] = Some((bounds, window.content_mask().bounds));
						},
					)
					.h(gpui::px(20.))
					.w_full();

					(key, row.into_any_element())
				});
				let gap = gpui::px(4.);

				gpui::div().w_full().flex().flex_col().gap(gap).children(self.reveal.rows(
					rows,
					gap,
					cx.background_executor().now(),
				))
			}
		}

		let samples = Rc::new(RefCell::new([None; ROWS.len()]));
		let (_, visual) = cx.add_window_view(|_, cx| {
			let now = cx.background_executor().now();
			let mut reveal = super::ContextReveal::default();

			reveal.reveal(true, ROWS[..2].iter().map(|key| key.to_string()), now);
			reveal.reveal(false, ROWS[3..].iter().map(|key| key.to_string()), now);

			Probe { reveal, samples: samples.clone() }
		});

		visual.executor().advance_clock(Duration::from_millis(45));
		visual.update(crate::ui_frame::draw_frame);

		let moving = samples.borrow().map(Option::unwrap);
		let (above_first, above_mask) = moving[0];
		let (below_first, below_mask) = moving[3];

		assert!(above_mask.top() > above_first.top());
		assert_eq!(above_mask.bottom(), moving[1].0.bottom());
		assert_eq!(below_mask.top(), below_first.top());
		assert!(below_mask.bottom() < moving[4].0.bottom());
		assert!(moving[2].1.contains(&moving[2].0.center()));

		visual.executor().advance_clock(Duration::from_millis(150));
		visual.update(crate::ui_frame::draw_frame);

		let settled = samples.borrow().map(Option::unwrap);

		assert_eq!(moving.map(|(row, _)| row), settled.map(|(row, _)| row));
		assert_eq!(settled[0].1, settled[2].1);
		assert_eq!(settled[4].1, settled[2].1);
	}

	#[gpui::test]
	fn find_escape_and_close_restore_the_original_focus_even_after_reopening(
		cx: &mut gpui::TestAppContext,
	) {
		cx.update(crate::shell::bind_keys);

		for source in [FocusSource::Unfocused, FocusSource::Pane, FocusSource::Composer] {
			for close in [FindClose::InputEscape, FindClose::ToolbarEscape, FindClose::Button] {
				let (fixture, visual) = cx.add_window_view(|_, cx| {
					let surface = cx.new(AgentSurface::new);

					surface.update(cx, prepare);

					FocusFixture { surface, pane: cx.focus_handle() }
				});
				let (surface, pane) =
					fixture.read_with(visual, |f, _| (f.surface.clone(), f.pane.clone()));
				let original = match source {
					FocusSource::Unfocused => None,
					FocusSource::Pane => Some(pane),
					FocusSource::Composer =>
						Some(surface.read_with(visual, |s, cx| s.composer.focus_handle(cx))),
				};

				visual.update(|window, cx| {
					if let Some(focus) = &original {
						window.focus(focus, cx);
					} else {
						window.blur(cx);
					}

					surface.update(cx, |s, cx| {
						s.workspace.focused_panel =
							Some(crate::shell::agent_surface::workspace_size::Panel::Right);

						s.open_conversation_find(window, cx);
						s.open_conversation_find(window, cx);
					});
				});

				visual.run_until_parked();
				visual.update(crate::ui_frame::draw_current_frame);

				match close {
					FindClose::InputEscape => visual.simulate_keystrokes("escape"),
					FindClose::ToolbarEscape => {
						surface.update(visual, |s, cx| {
							s.timeline.native.find.input.as_ref().unwrap().update(
								cx,
								|input, cx| {
									input.set_content("needle", cx);
								},
							);
						});
						visual.run_until_parked();
						visual.executor().advance_clock(std::time::Duration::from_millis(220));
						visual.update(crate::ui_frame::draw_frame);

						let input_focus = visual.update(|window, cx| window.focused(cx));

						visual.simulate_keystrokes("tab");

						let toolbar_focus = visual.update(|window, cx| window.focused(cx));

						assert!(toolbar_focus.is_some() && toolbar_focus != input_focus);

						visual.simulate_keystrokes("escape");
					},
					FindClose::Button => {
						visual.executor().advance_clock(std::time::Duration::from_millis(220));
						visual.update(crate::ui_frame::draw_frame);

						let close = visual.debug_bounds("find-close").expect("find close button");

						visual.simulate_click(close.center(), Default::default());
					},
				}

				visual.run_until_parked();

				assert_eq!(visual.update(|window, cx| window.focused(cx)), original);

				surface.read_with(visual, |s, cx| {
					assert!(!s.conversation_find_open());
					assert_eq!(s.composer.read(cx).content(), "Keep this draft");
					assert_eq!(
						s.workspace.focused_panel,
						Some(crate::shell::agent_surface::workspace_size::Panel::Right)
					);
				});
			}
		}
	}

	#[gpui::test]
	fn find_returns_focus_to_the_originating_renderer(cx: &mut gpui::TestAppContext) {
		let mut child_cx = cx.clone();
		let (fixture, child) = child_cx.add_window_view(|_, cx| FocusFixture {
			surface: cx.new(AgentSurface::new),
			pane: cx.focus_handle(),
		});
		let focus = fixture.read_with(child, |fixture, _| fixture.pane.clone());
		let origin = child.update(|window, cx| {
			window.activate_window();
			window.focus(&focus, cx);

			window.window_handle()
		});
		let (surface, main) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(main, prepare);

		main.update(|window, cx| {
			surface.update(cx, |s, cx| {
				s.open_conversation_find(window, cx);

				// The embedded editor holds its GPUI focus in a separate renderer.
				s.timeline.native.find.return_focus = Some(super::ReturnFocus {
					window: origin,
					handle: Some(focus.clone()),
					panel: None,
				});
			})
		});

		main.run_until_parked();
		main.update(|window, cx| assert_eq!(cx.active_window(), Some(window.window_handle())));
		child.update(|window, cx| window.blur(cx));
		surface.update(main, |s, cx| s.close_conversation_find(cx));
		main.run_until_parked();
		child.update(|window, cx| {
			assert_eq!(cx.active_window(), Some(origin));
			assert_eq!(window.focused(cx), Some(focus));
		});
	}

	#[gpui::test]
	fn find_toolbar_moves_the_transcript_continuously_in_both_directions(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_300.), gpui::px(840.)));
		surface.update(visual, prepare);
		surface.read_with(visual, |s, _| assert!(s.native_composer_requested(true, true)));

		let top = |visual: &mut gpui::VisualTestContext| {
			visual.update(crate::ui_frame::draw_frame);

			visual.debug_bounds("workspace-transcript").unwrap().top()
		};
		let closed = top(visual);

		visual
			.update(|window, cx| surface.update(cx, |s, cx| s.open_conversation_find(window, cx)));
		surface.read_with(visual, |s, cx| {
			assert!(s.conversation_find_open());
			assert!(s.native_composer_requested(true, true));
			assert_eq!(s.conversation_composer().read(cx).content(), "Keep this draft");
		});

		assert_eq!(top(visual), closed);

		visual.executor().advance_clock(Duration::from_millis(80));

		let opening = top(visual);

		visual.executor().advance_clock(Duration::from_millis(160));

		let open = top(visual);

		assert!(closed < opening && opening < open);

		surface.update(visual, |s, cx| s.close_conversation_find(cx));

		assert_eq!(top(visual), open);

		visual.executor().advance_clock(Duration::from_millis(80));

		let closing = top(visual);

		visual.executor().advance_clock(Duration::from_millis(160));

		assert!(closed < closing && closing < open);
		assert_eq!(top(visual), closed);
	}

	#[gpui::test]
	fn find_results_and_background_reads_leave_the_toolbar_and_transcript_in_place(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(854.), gpui::px(840.)));

		surface.update(visual, |s, cx| {
			prepare(s, cx);

			s.timeline.native.older_cursor = None;
		});

		visual
			.update(|window, cx| surface.update(cx, |s, cx| s.open_conversation_find(window, cx)));
		visual.update(crate::ui_frame::draw_frame);
		visual.executor().advance_clock(std::time::Duration::from_millis(220));

		let bounds = |visual: &mut gpui::VisualTestContext| {
			visual.update(crate::ui_frame::draw_frame);

			[
				"conversation-find-header",
				"conversation-find-input-slot",
				"conversation-find-status",
				"find-previous",
				"find-next",
				"find-close",
				"conversation-find",
				"workspace-transcript",
			]
			.map(|id| visual.debug_bounds(id).unwrap())
		};
		let initial = bounds(visual);

		surface
			.read_with(visual, |s, _| assert!(s.timeline.native.find.targets.borrow().is_none()));

		let transcript = visual.debug_bounds("conversation-content").unwrap();
		let gutter = gpui::px(crate::ui_theme::CONVERSATION_INSET);

		assert_eq!(initial[0].left(), transcript.left() + gutter);
		assert_eq!(initial[0].right(), transcript.right() - gutter);

		for (query, more, failed) in [
			("needle", false, false),
			("missing", false, false),
			("missing", true, false),
			("missing", false, true),
		] {
			surface.update(visual, |s, cx| {
				let find = &mut s.timeline.native.find;

				find.query = query.into();

				find.invalidate_targets();

				find.search.cursor = more.then(|| decodex_protocol::WireText::new("more").unwrap());
				find.search.failed = failed;

				cx.notify();
			});

			assert_eq!(bounds(visual), initial);
		}

		surface.update(visual, |s, cx| {
			s.timeline.native.older_cursor = Some("older".into());

			cx.notify();
		});

		assert_eq!(bounds(visual), initial);

		let earlier = visual.debug_bounds("find-earlier").unwrap();

		surface.update(visual, |s, cx| {
			s.timeline.native.task = Some(cx.spawn(async |_, _| future::pending::<()>().await));

			cx.notify();
		});

		assert_eq!(bounds(visual), initial);
		assert_eq!(visual.debug_bounds("find-earlier"), Some(earlier));
	}

	#[gpui::test]
	fn find_menu_applies_both_options_in_place(cx: &mut gpui::TestAppContext) {
		cx.update(crate::shell::bind_keys);

		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(854.), gpui::px(840.)));

		surface.update(visual, |s, cx| {
			prepare(s, cx);

			s.workspace.agent_tree_visible = false;
		});
		visual.update(|window, cx| {
			surface.update(cx, |s, cx| {
				s.open_conversation_find(window, cx);

				let input = s.timeline.native.find.input.as_ref().unwrap().clone();

				input.update(cx, |input, cx| input.set_content("NEEDLE", cx));
			});
		});

		visual.update(crate::ui_frame::draw_frame);
		visual.executor().advance_clock(std::time::Duration::from_millis(220));

		let click = |visual: &mut gpui::VisualTestContext, name: &'static str| {
			visual.update(crate::ui_frame::draw_frame);

			let bounds = visual.debug_bounds(name).expect(name);

			visual.simulate_click(bounds.center(), Default::default());
			visual.run_until_parked();
		};

		surface.read_with(visual, |s, _| assert_eq!(s.conversation_targets().len(), 2));

		click(visual, "find-options");

		surface.read_with(visual, |s, _| assert!(s.timeline.native.find.options_open));
		visual.executor().advance_clock(std::time::Duration::from_millis(180));

		click(visual, "find-match-case");

		surface.read_with(visual, |s, _| {
			assert!(s.timeline.native.find.options.case_sensitive);
			assert!(s.timeline.native.find.options_open);
			assert!(s.conversation_targets().is_empty());
		});

		click(visual, "find-whole-word");
		click(visual, "find-match-case");

		visual.simulate_keystrokes("escape");

		surface.update(visual, |s, cx| {
			assert!(s.conversation_find_open());

			let find = &s.timeline.native.find;

			assert!(!find.options_open);
			assert!(find.options.whole_word);

			let input = find.input.as_ref().unwrap().clone();

			input.update(cx, |input, cx| input.set_content("need", cx));
		});

		surface.read_with(visual, |s, _| assert!(s.conversation_targets().is_empty()));
	}

	fn item(position: u64, kind: &str, text: &str) -> AgentTimelineEntry {
		AgentTimelineEntry {
			position,
			content: AgentTimelineContent::Item {
				turn_id: "turn".into(),
				item_id: format!("item-{position}"),
				kind: kind.into(),
				text: text.into(),
				truncated: false,
				phase: None,

				activity: None,
				attachments: vec![],
				collaboration: None,
			},
		}
	}

	fn page(entries: Vec<AgentTimelineEntry>, next: Option<&str>) -> AgentTimelinePage {
		AgentTimelinePage {
			scheduled_followup_turns: Default::default(),
			terminal_turns: Default::default(),
			thread_token_total: None,
			thread_token_breakdown: None,
			thread_metrics: None,
			safety_buffering_turn_id: None,
			source_threads: Default::default(),
			thread_id: "thread".into(),
			entries,
			next_cursor: next.map(str::to_owned),
			weather: Default::default(),
			observed_activities: Vec::new(),
			active_realtime_session_at_page_start: None,
		}
	}

	fn prepare(s: &mut AgentSurface, cx: &mut gpui::Context<AgentSurface>) {
		s.visual_workspace_fixture(cx);
		s.composer.update(cx, |input, cx| input.set_content("Keep this draft", cx));

		s.snapshot
			.as_mut()
			.unwrap()
			.work_items
			.iter_mut()
			.find(|work| work.id == "agent")
			.unwrap()
			.codex_thread_id = Some("thread".into());

		let mut state = Timeline::default();
		let mut entries = vec![
			item(10, "userMessage", "Question"),
			item(11, "commandExecution", "构建 needle in hidden activity"),
			item(12, "agentMessage", "Second needle"),
		];

		entries.push(AgentTimelineEntry {
			position: 13,
			content: AgentTimelineContent::TurnBoundary {
				started_at_micros: None,
				turn_id: "turn".into(),
				completed: true,
				status: Some("completed".into()),
				error: None,
				usage: None,
				usage_summary: None,
				duration_ms: None,
				timing: None,
			},
		});

		assert!(state.replace(
			Binding { work: "agent".into(), thread: "thread".into(), account: "account".into() },
			page(entries, Some("older"))
		));

		state.expanded_turns.insert("manual-other-turn".into());

		state.requested = Some(("agent".into(), "thread".into()));
		s.timeline.native = state;
	}

	#[gpui::test]
	fn native_matches_keep_the_source_context_and_merge_with_loaded_activity(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, prepare);

		surface.update(visual, |s, cx| {
			let snapshot = s.snapshot.as_mut().unwrap();

			snapshot.assistant.agent_id = Some("agent".into());
			snapshot.assistant.previous_thread_ids = vec!["previous".into()];
			snapshot.runtime_source = Some(super::EntityId::new("runtime").unwrap());

			let find = &mut s.timeline.native.find;

			find.open = true;
			find.query = "needle".into();

			let data = ["thread", "previous"]
				.map(|thread| super::ConversationMatch {
					thread_id: super::EntityId::new(thread).unwrap(),
					turn_id: super::WireText::new("turn").unwrap(),
					item_id: super::WireText::new("item-12").unwrap(),
					snippet: "Earlier needle".into(),
				})
				.to_vec();

			find.apply_search_page(Some(super::ConversationMatches { data, next_cursor: None }));

			assert_eq!(s.conversation_targets().len(), 3);
			assert_eq!(s.find_match_status(&s.conversation_targets()).0, "3 matches");
			assert!(s.selected_find_index(&s.conversation_targets()).is_none());
			assert!(!s.item_context_matches_source());

			s.select_conversation_match(true, cx);

			assert_eq!(s.located_match().map(|hit| hit.snippet.as_str()), Some("Earlier needle"));
			assert!(s.is_located_item(Some("previous"), &s.timeline.native.entries[2].content));
			assert!(!s.is_located_item(Some("thread"), &s.timeline.native.entries[2].content));
		});
	}

	#[gpui::test]
	fn find_keeps_the_selected_occurrence_when_saved_pages_change_its_representation(
		cx: &mut gpui::TestAppContext,
	) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			prepare(s, cx);

			s.snapshot.as_mut().unwrap().runtime_source =
				Some(super::EntityId::new("runtime").unwrap());

			let binding = s.timeline.native.binding.clone().unwrap();
			let find = &mut s.timeline.native.find;

			find.open = true;
			find.query = "needle".into();

			let data = ["previous", "thread"].map(|thread| super::ConversationMatch {
				thread_id: super::EntityId::new(thread).unwrap(),
				turn_id: super::WireText::new("turn").unwrap(),
				item_id: super::WireText::new("item-5").unwrap(),
				snippet: "Indexed needle".into(),
			});

			find.apply_search_page(Some(super::ConversationMatches {
				data: data.to_vec(),
				next_cursor: None,
			}));
			s.select_conversation_match(true, cx);

			assert_eq!(s.selected_find_index(&s.conversation_targets()), Some(3));
			assert_eq!(s.timeline.native.find.search.selected, Some(1));

			s.reset_item_context();

			let older = page(
				vec![
					item(4, "agentMessage", "Previous loaded needle"),
					item(5, "agentMessage", "Indexed needle"),
				],
				None,
			);

			assert!(s.timeline.native.prepend(&binding, "older", older));

			let saved = s.conversation_targets();

			assert_eq!(saved.len(), 5, "the other thread's occurrence remains distinct");
			assert_eq!(s.selected_find_index(&saved), Some(1));
			assert!(matches!(&saved[4], super::Target::Message(0)));

			s.select_conversation_match(false, cx);

			assert_eq!(s.timeline.native.find.current.as_ref().unwrap().0, 11);

			s.select_conversation_match(true, cx);

			assert_eq!(s.timeline.native.find.current.as_ref().unwrap().0, 5);

			let new_window = page(vec![item(20, "agentMessage", "A recent needle")], None);

			assert!(s.timeline.native.replace(binding, new_window));

			let indexed = s.conversation_targets();

			assert_eq!(s.selected_find_index(&indexed), Some(2));
			assert!(matches!(&indexed[2], super::Target::Message(1)));
		});
	}

	#[test]
	fn find_excerpt_keeps_a_late_unicode_match_on_original_boundaries() {
		let text = format!("İ{}目标 ABC{}", "长".repeat(500), "尾".repeat(500));
		let matcher = super::ConversationSearchMatcher::new("目标 abc", Default::default());
		let excerpt = find::match_excerpt(&text, matcher.find(&text).unwrap());

		assert!(excerpt.contains("目标 ABC"));
		assert!(excerpt.starts_with('…') && excerpt.ends_with('…'));
		assert!(excerpt.chars().count() < 300);
	}

	#[test]
	fn find_excerpt_formats_prose_and_preserves_literal_output() {
		let text = "# **Needle** in `code` and \\*literal\\*";
		let matcher = super::ConversationSearchMatcher::new("needle", Default::default());
		let message = item(1, "agentMessage", text);
		let excerpt = super::Excerpt::from_source(&message.content, text, &matcher).unwrap();

		assert_eq!(excerpt.text.as_ref(), "Needle in code and *literal*");
		assert_eq!(excerpt.highlights[0].0, 0..6);
		assert!(excerpt.highlights[0].1.font_weight.is_some());
		assert!(excerpt.visible_at_row_start);

		let text = "Paragraph\n\n```sh\n**Needle** \\*literal\\*\n```";
		let message = item(1, "agentMessage", text);
		let excerpt = super::Excerpt::from_source(&message.content, text, &matcher).unwrap();

		assert_eq!(excerpt.text.as_ref(), "**Needle** \\*literal\\*");
		assert!(excerpt.highlights.is_empty());

		let text = "**Needle** in output";
		let command = item(2, "commandExecution", text);
		let excerpt = super::Excerpt::from_source(&command.content, text, &matcher).unwrap();

		assert_eq!(excerpt.text.as_ref(), text);
		assert!(excerpt.highlights.is_empty());

		let text = "[link label](/path/to/Needle)";
		let message = item(3, "agentMessage", text);
		let excerpt = super::Excerpt::from_source(&message.content, text, &matcher).unwrap();

		assert_eq!(excerpt.text.as_ref(), text);
		assert!(!excerpt.visible_at_row_start);
	}

	#[gpui::test]
	fn find_keeps_fast_reads_quiet_and_ignores_a_superseded_search(cx: &mut gpui::TestAppContext) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			prepare(s, cx);

			let id = super::Rc::new(());
			let stale = super::Rc::new(());
			let request =
				|id| super::SearchTask { id, show_pending: false, _task: gpui::Task::ready(()) };

			s.timeline.native.find.query = "not present".into();
			s.timeline.native.find.search.task = Some(request(id.clone()));

			assert_eq!(s.find_match_status(&s.conversation_targets()).0, "");
			assert!(!s.timeline.native.find.search.finish(&stale));

			s.timeline.native.find.search.request_mut(&id).unwrap().show_pending = true;

			assert_eq!(s.find_match_status(&s.conversation_targets()).0, "Searching…");
			assert!(s.timeline.native.find.search.finish(&id));

			s.timeline.native.find.apply_search_page(None);

			assert_eq!(s.find_match_status(&s.conversation_targets()).0, "No loaded matches");

			s.timeline.native.find.search.task = Some(request(id.clone()));

			assert_eq!(s.find_match_status(&s.conversation_targets()).0, "No loaded matches");
			assert!(s.timeline.native.find.search.finish(&id));

			s.timeline.native.find.apply_search_page(Some(super::ConversationMatches {
				data: vec![],
				next_cursor: None,
			}));

			assert_eq!(s.find_match_status(&s.conversation_targets()).0, "No matches");
		});
	}

	#[gpui::test]
	fn find_reuses_targets_until_saved_rows_change(cx: &mut gpui::TestAppContext) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			prepare(s, cx);

			s.timeline.native.find.query = "needle".into();

			let initial = s.conversation_targets();

			assert_eq!(initial.len(), 2);
			assert!(super::Rc::ptr_eq(&initial, &s.conversation_targets()));

			let binding = s.timeline.native.binding.clone().unwrap();
			let mut updated = s.timeline.native.entries.clone();

			updated[2] = item(12, "agentMessage", "Replaced with no match");

			assert!(s.timeline.native.refresh(binding.clone(), page(updated, Some("older"))));

			let refreshed = s.conversation_targets();

			assert_eq!(refreshed.len(), 1);
			assert!(!super::Rc::ptr_eq(&initial, &refreshed));

			let older = page(vec![item(8, "agentMessage", "Older needle")], None);

			assert!(s.timeline.native.prepend(&binding, "older", older));

			let expanded = s.conversation_targets();

			assert_eq!(expanded.len(), 2);
			assert!(!super::Rc::ptr_eq(&refreshed, &expanded));
		});
	}

	#[gpui::test]
	fn find_reads_folded_text_keeps_manual_disclosures_and_owns_enter(
		cx: &mut gpui::TestAppContext,
	) {
		cx.update(crate::shell::bind_keys);

		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, prepare);
		visual.update(crate::ui_frame::draw_current_frame);
		visual
			.update(|window, cx| surface.update(cx, |s, cx| s.open_conversation_find(window, cx)));
		surface.update(visual, |s, cx| {
			s.timeline
				.native
				.find
				.input
				.as_ref()
				.unwrap()
				.update(cx, |input, cx| input.set_content("needle", cx));
		});
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_current_frame);
		visual.executor().advance_clock(std::time::Duration::from_millis(200));
		visual.update(crate::ui_frame::draw_current_frame);
		surface.read_with(visual, |s, _| {
			assert_eq!(s.matching_entries().len(), 2);
			assert_eq!(s.find_match_status(&s.conversation_targets()).0, "2 matches");
			assert!(s.selected_find_index(&s.conversation_targets()).is_none());
			assert_eq!(
				s.timeline.native.expanded_turns.iter().map(String::as_str).collect::<Vec<_>>(),
				["manual-other-turn"]
			);
		});

		assert!(visual.debug_bounds("conversation-find").is_some());
		assert!(visual.debug_bounds("conversation-find-current").is_none());

		visual.simulate_keystrokes("enter");
		surface.read_with(visual, |s, _| {
			assert_eq!(
				s.timeline.native.find.current,
				Some(find::entry_key(&s.timeline.native.entries[1]))
			);
			assert_eq!(s.find_match_status(&s.conversation_targets()).0, "1 / 2");
		});
		visual.simulate_keystrokes("enter");
		visual.simulate_resize(gpui::size(gpui::px(1_300.), gpui::px(840.)));
		visual.update(crate::ui_frame::draw_current_frame);
		surface.read_with(visual, |s, cx| {
			assert_eq!(s.composer.read(cx).content(), "Keep this draft");
			assert!(!s.sending && s.submission.command.is_none());
			assert_eq!(
				s.timeline.native.find.current,
				Some(find::entry_key(&s.timeline.native.entries[2]))
			);
			assert_eq!(s.find_match_status(&s.conversation_targets()).0, "2 / 2");
		});
		visual.simulate_keystrokes("shift-enter");
		surface.read_with(visual, |s, _| {
			assert_eq!(
				s.timeline.native.find.current,
				Some(find::entry_key(&s.timeline.native.entries[1]))
			);
		});
		surface.update(visual, |s, cx| {
			s.timeline.native.find.input.as_ref().unwrap().update(cx, |input, cx| {
				input.set_content("NEEDLE", cx);
			});
		});
		visual.run_until_parked();
		surface.read_with(visual, |s, _| {
			assert!(s.selected_find_index(&s.conversation_targets()).is_none());
			assert_eq!(s.find_match_status(&s.conversation_targets()).0, "2 matches");
		});
		visual.simulate_keystrokes("shift-enter");
		surface.read_with(visual, |s, _| {
			assert_eq!(
				s.timeline.native.find.current,
				Some(find::entry_key(&s.timeline.native.entries[2]))
			);
		});
		visual.simulate_keystrokes("escape");
		surface.read_with(visual, |s, _| {
			assert!(!s.conversation_find_open());
			assert!(s.timeline.native.find.current.is_none());
			assert_eq!(s.timeline.native.expanded_turns.len(), 1);
		});
	}

	#[gpui::test]
	fn find_retains_the_matched_live_revision_through_refresh_and_resize(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			prepare(s, cx);

			s.timeline.native.entries.pop();

			if let Some((_, decodex_protocol::AgentHistoryResult::Available { live, .. })) =
				&mut s.history
			{
				live.push(decodex_protocol::AgentLiveMessageDto {
					kind: Default::default(),
					turn_id: "turn".into(),
					item_id: "item-12".into(),
					text: "Original live needle".into(),
					truncated: false,
				});
			}
		});

		visual
			.update(|window, cx| surface.update(cx, |s, cx| s.open_conversation_find(window, cx)));

		surface.update(visual, |s, cx| {
			s.timeline.native.find.query = "needle".into();

			s.select_conversation_match(true, cx);

			assert_eq!(
				s.find_retained_text("turn", "item-12"),
				Some(("Original live needle", false))
			);

			if let Some((_, decodex_protocol::AgentHistoryResult::Available { live, .. })) =
				&mut s.history
			{
				live[0].text = "New live revision after refresh".into();
			}
		});

		visual.simulate_resize(gpui::size(gpui::px(1_300.), gpui::px(840.)));
		visual.update(crate::ui_frame::draw_current_frame);
		surface.read_with(visual, |s, _| {
			assert_eq!(
				s.find_retained_text("turn", "item-12"),
				Some(("Original live needle", false))
			);
			assert_eq!(s.matching_entries().len(), 2);
		});

		surface.update(visual, |s, _| {
			s.timeline.native.find.open = false;

			assert!(s.find_retained_text("turn", "item-12").is_none());
		});
	}

	#[gpui::test]
	fn find_uses_the_existing_older_page_and_rejects_a_changed_source(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, prepare);
		visual
			.update(|window, cx| surface.update(cx, |s, cx| s.open_conversation_find(window, cx)));

		surface.update(visual, |s, cx| {
			s.timeline.native.find.query = "earlier needle".into();

			assert!(s.matching_entries().is_empty());

			s.finish_native_timeline_read(
				Some(decodex_protocol::AgentTimelineResult::Available {
					work_id: decodex_protocol::EntityId::new("agent").unwrap(),
					account_id: decodex_protocol::EntityId::new("account").unwrap(),
					page: page(vec![item(1, "agentMessage", "Earlier needle")], None),
				}),
				("agent".into(), "thread".into()),
				Some("older".into()),
				false,
				cx,
			);

			assert_eq!(s.matching_entries().len(), 1);
			assert_eq!(s.find_match_status(&s.conversation_targets()).0, "1 match");
			assert!(s.selected_find_index(&s.conversation_targets()).is_none());
			assert!(s.timeline.native.older_cursor.is_none());

			s.select_conversation_match(false, cx);

			assert_eq!(
				s.timeline.native.find.current,
				Some(find::entry_key(&s.timeline.native.entries[0]))
			);

			s.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|work| work.id == "agent")
				.unwrap()
				.codex_thread_id = Some("different-thread".into());

			assert!(!s.conversation_find_open());
		});
	}
}
