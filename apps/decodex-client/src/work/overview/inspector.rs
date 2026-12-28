use std::cell::Cell;

use decodex_protocol::work::{InputState, WorkPortfolio};
use nsh_core::{
	RevealOptions, ScrollAlignment,
	prelude::{
		AccessibilityRole, AccessibilityState, Accessible, Bounds, ComponentBuilder, Element,
		FluentBuilder, FontWeight, Interactive, IntoElement, Memo, ParentElement, Points, Signal,
		Styled, View, computed, dynamic, global, px, rgb, rgba, signal, use_context, view, when,
	},
};

use super::{
	Client, Context, Inspection, Page, WorkCard, WorkMap, WorkNext, color, inspect, status, tasks,
};
use crate::{
	Section, settings,
	timeline::Outline,
	work::{
		action, actions, body, collaboration, control, disclosure_with, evidence, files, group,
		heading, inputs, keep,
		list::{Group, group as section},
		muted, note, open_work, owner_label, review, rows, tint,
	},
};

pub(super) fn row(title: &str, subtitle: &str, color: u32, press: impl Fn() + 'static) -> View {
	let label = if subtitle.is_empty() { title.into() } else { format!("{title} ({subtitle})") };
	view().min_w_0().child(
		control(label, press)
			.flex_row()
			.items_start()
			.gap(px(7.))
			.px(px(6.))
			.py(px(5.))
			.child(view().size(px(6.)).mt(px(6.)).flex_none().rounded_full().bg(rgb(color)))
			.child(
				view()
					.flex_1()
					.min_w_0()
					.gap(px(1.))
					.child(body(title).number_of_lines(2))
					.when(!subtitle.is_empty(), |v| v.child(note(subtitle).number_of_lines(2))),
			)
			.child(view().mt(px(3.)).child(crate::icon("chevron-right", 11., muted))),
	)
}

pub(super) fn subtitle(card: &WorkCard, map: &WorkMap) -> String {
	if let Some(question) = &card.question {
		return question.clone();
	}
	if let Some(date) = &card.review_due_on
		&& card.next != WorkNext::Inputs
	{
		return format!("Review due {date}");
	}
	let mut checks = Vec::new();
	let mut waiting = Vec::new();
	let mut downstream = Vec::new();
	let mut changed = false;
	let mut answer_in_use = false;
	for edge in &map.links {
		// An open source can supply an answer. Only a completed source can supply
		// an accepted Result. Do not mistake the answer for completed Work.
		if matches!(card.next, WorkNext::Ready | WorkNext::Assigned | WorkNext::Saved)
			&& edge.input_work_id == card.id
			&& matches!(edge.state, InputState::Checked | InputState::Review)
		{
			answer_in_use = true;
		}
		if edge.input_work_id == card.id
			&& edge.state == InputState::Waiting
			&& let Some(next) = map.page.works.iter().find(|w| w.id == edge.work_id)
		{
			downstream.push(next.title.as_str());
		}
		if edge.work_id == card.id
			&& matches!(edge.state, InputState::Review | InputState::Waiting)
			&& let Some(input) = map.page.works.iter().find(|w| w.id == edge.input_work_id)
		{
			if edge.state == InputState::Review {
				changed |= edge.changed;
				checks.push(input.title.as_str());
			} else {
				waiting.push(input.title.as_str());
			}
		}
	}
	let describe = |verb: &str, titles: &[&str]| match titles {
		[one] => format!("{verb} “{one}”"),
		[a, b] if a.chars().count() + b.chars().count() <= 30 => format!("{verb} “{a}” and “{b}”"),
		_ => format!("{verb} {} inputs", titles.len()),
	};
	if card.next == WorkNext::Inputs && !checks.is_empty() {
		return describe(if changed { "Recheck" } else { "Check" }, &checks);
	}
	if card.next == WorkNext::Waiting && !waiting.is_empty() {
		return describe("Waiting for", &waiting);
	}
	if matches!(card.next, WorkNext::Ready | WorkNext::Assigned | WorkNext::Saved)
		&& !downstream.is_empty()
	{
		return match downstream.as_slice() {
			[one] => format!("Needed by “{one}”"),
			_ => format!("{} items depend on this", downstream.len()),
		};
	}
	if answer_in_use {
		return "Answer recorded".to_owned();
	}
	card.resume_condition
		.as_ref()
		.or(card.reason.as_ref())
		.cloned()
		.unwrap_or_else(|| status(card).to_owned())
}

pub(super) fn waiting_on(card: &WorkCard, map: &WorkMap) -> String {
	match card.next {
		WorkNext::Ready => "Ready to proceed".into(),
		WorkNext::Inputs | WorkNext::Waiting | WorkNext::Decision => subtitle(card, map),
		_ => status(card).into(),
	}
}

fn verb(work: &WorkCard) -> &'static str {
	if work.review_due_on.is_some() && !matches!(work.next, WorkNext::Decision | WorkNext::Inputs) {
		return "Compare outcome";
	}
	match work.next {
		WorkNext::Decision => "Answer",
		WorkNext::Inputs => "Check inputs",
		_ => "View details",
	}
}

fn request(client: Client, work: &WorkCard, map: &WorkMap) -> View {
	let id = work.id.clone();
	let action = verb(work);
	let detail = subtitle(work, map);
	let question = work.question.is_some();
	let caption = super::scoped_caption(client, work.project_id.as_deref(), &work.title);
	let detail = (detail != status(work) || question).then_some(detail);
	pending_card(caption, detail, question, action, move || inspect(client, &id))
}

fn prompt_card(client: Client, context: Context, prompt: crate::attention::Prompt) -> View {
	let question = context.titles.with(|names| names.get(&prompt.key).cloned());
	let verb = if question.is_some() { "Answer" } else { prompt.kind.verb() };
	let has_question = question.is_some();
	let global = context.scope.get().project_id().is_none();
	pending_card(prompt.caption(global), question, has_question, verb, move || prompt.open(client))
}

fn pending_card(
	caption: String,
	detail: Option<String>,
	question: bool,
	action: &str,
	press: impl Fn() + 'static,
) -> View {
	let label = match detail.as_ref() {
		Some(text) => format!("{caption} — {text} ({action})"),
		None => format!("{caption} ({action})"),
	};
	view().min_w_0().child(
		control(label, press)
			.px(px(9.))
			.py(px(9.))
			.rounded(px(10.))
			.gap(px(5.))
			.bg(rgba(tint()))
			.hover(|v| v.bg(rgba(settings::accent() << 8 | 0x19)))
			.child(if question {
				note(caption).number_of_lines(2)
			} else {
				heading(caption).number_of_lines(2)
			})
			.when_some(detail, |v, detail| {
				v.child(if question {
					body(detail).font_weight(FontWeight::MEDIUM).number_of_lines(4)
				} else {
					note(detail).number_of_lines(3)
				})
			})
			.child(
				view()
					.flex_row()
					.items_center()
					.gap(px(4.))
					.pt(px(2.))
					.child(
						body(action)
							.text_color(|| rgb(settings::accent()))
							.font_weight(FontWeight::MEDIUM)
							.flex_1()
							.min_w_0(),
					)
					.child(crate::icon("chevron-right", 11., settings::accent)),
			),
	)
}

fn other(
	client: Client,
	map: &std::rc::Rc<WorkMap>,
	kind: Group,
	expanded: Signal<bool>,
) -> Option<View> {
	let count = map.page.works.iter().filter(|w| section(w) == kind).count();
	if count == 0 {
		return None;
	}
	let label = kind.heading();
	let title = format!("{label} ({count})");
	let map = map.clone();
	Some(disclosure_with(title, expanded, move || {
		view().gap(px(2.)).children(map.page.works.iter().filter(|w| section(w) == kind).map(
			|work| {
				let id = work.id.clone();
				let detail = subtitle(work, &map);
				let context = if detail == label {
					client
						.snapshot
						.with(|s| s.as_ref().and_then(|s| crate::work::list::context(s, work)))
						.unwrap_or_default()
				} else {
					detail
				};
				row(&work.title, &context, color(work), move || inspect(client, &id))
			},
		))
	}))
}

fn outline_page(height: f32, row_height: f32) -> usize {
	// Leave room for the heading and the reply action to wrap on narrow panels.
	((height - 56.) / row_height).floor().clamp(2., 8.) as usize
}

fn outline(
	index: Outline,
	client: Client,
	follow_up: Memo<Option<keep::FollowUp>>,
	has_requests: Memo<bool>,
	limit: usize,
) -> Option<View> {
	let questions = index.entries.get()?;
	let count = questions.marks.len();
	let last = count.checked_sub(1)?;
	// A long transcript can have hundreds of questions. Follow the reader's
	// page, but allow independent browsing while the conversation stays put.
	let active_page =
		computed(move || (last.saturating_sub(index.current.get().unwrap_or(last))) / limit);
	let page = signal(active_page.get_untracked());
	let navigation =
		view().flex_row().items_center().child(heading("Chat outline")).when(count > limit, |h| {
			h.child(
				control("Earlier questions", move || page.update(|n| *n += 1))
					.w(px(20.))
					.min_h(px(24.))
					.px(px(0.))
					.items_center()
					.disabled(move || page.get() >= last / limit)
					.child(crate::icon("chevron-left", 11., muted)),
			)
			.child(
				control("Later questions", move || page.update(|n| *n = n.saturating_sub(1)))
					.w(px(20.))
					.min_h(px(24.))
					.px(px(0.))
					.items_center()
					.disabled(move || page.get() == 0)
					.child(crate::icon("chevron-right", 11., muted)),
			)
		});
	let section = nsh_core::element::element_ref();
	let previous = Cell::new(None);

	// Open at the top so requests and live work stay visible. Follow subsequent questions.
	nsh_core::prelude::effect(move || {
		let current = index.current.get();

		page.set(active_page.get());

		// Moving through a transcript should not scroll its pending decisions out of view.
		if previous.replace(current).is_some() && current.is_some() && !has_requests.get_untracked()
		{
			nsh_core::element::after_render(move || {
				section.reveal(
					RevealOptions::default()
						.vertical(ScrollAlignment::Nearest)
						.animated(!settings::reduced_motion()),
				)
			});
		}
	});

	let header = view()
		.flex_row()
		.items_center()
		.flex_wrap()
		.justify_between()
		.min_h(px(28.))
		.pl(px(5.))
		.child(navigation)
		.child(dynamic(move || {
			if page.get() != active_page.get() {
				return None;
			}

			Some(reply_action(client, index, index.current.get()?, follow_up.get()?))
		}));

	Some(view().element_ref(&section).gap(px(3.)).min_w_0().child(header).child(dynamic(
		move || {
			let end = count.saturating_sub(page.get() * limit);
			let start = end.saturating_sub(limit);

			view().min_w_0().children((start..end).map(|i| {
				let selected = computed(move || index.current.get() == Some(i));
				let source = questions.clone();
				let title = &questions.marks[i].title;

				view()
					.role(AccessibilityRole::Button)
					.label(format!("Go to: {title}"))
					.accessibility_state(move || AccessibilityState {
						selected: selected.get(),
						..Default::default()
					})
					.focusable(true)
					.cursor_pointer()
					.min_w_0()
					.flex_row()
					.items_center()
					.min_h(px(28.))
					.py(px(4.))
					.transition_colors()
					.duration(|| if settings::reduced_motion() { 0. } else { 125_f32 })
					.bg(move || rgba(if selected.get() { settings::accent_fill(0x22) } else { 0 }))
					.tooltip(crate::overlay::hint(title.clone()))
					.pr(px(5.))
					.rounded(px(7.))
					.hover(|v| v.bg(|| rgba(settings::accent_fill(0x18))))
					.focus_visible(|v| v.bg(|| rgba(settings::accent_fill(0x42))))
					.on_press(move || source.jump(i))
					.child(
						view().w(px(2.)).h(px(14.)).ml(px(4.)).mr(px(6.)).rounded_full().bg(
							move || if selected.get() { rgb(settings::accent()) } else { rgba(0) },
						),
					)
					.child(
						body(title.clone())
							.flex_1()
							.min_w_0()
							.number_of_lines(2)
							.text_size(px(12.))
							.line_height(px(16.)),
					)
			}))
		},
	)))
}

fn reply_action(
	client: Client,
	index: Outline,
	i: usize,
	next: keep::FollowUp,
) -> impl IntoElement {
	let title = match next {
		keep::FollowUp::Quote => "Quote reply",
		keep::FollowUp::Save => "Save as Work…",
	};

	control(next.label(), move || {
		if index.current.get_untracked() == Some(i) {
			next.open(client);
		}
	})
	.flex_none()
	.px(px(6.))
	.tooltip(crate::overlay::hint(next.label()))
	.child(note(title).font_weight(FontWeight::MEDIUM).text_color(|| rgb(settings::accent())))
}

fn link(
	title: &'static str,
	detail: Option<&'static str>,
	name: &'static str,
	press: impl Fn() + 'static,
) -> impl IntoElement {
	let label = detail.map_or_else(|| title.to_owned(), |hint| format!("{title} ({hint})"));

	control(label, press)
		.flex_row()
		.items_center()
		.gap(px(7.))
		.min_h(px(30.))
		.px(px(5.))
		.child(crate::icon(name, 14., muted))
		.child(
			view()
				.flex_1()
				.min_w_0()
				.flex_row()
				.flex_wrap()
				.items_center()
				.justify_between()
				.child(body(title).mr(px(4.)).number_of_lines(2))
				.when_some(detail, |row, hint| row.child(note(hint))),
		)
		.child(crate::icon("chevron-right", 11., muted))
}

fn shortcuts(client: Client, context: Context) -> View {
	let can_map = computed(move || {
		!work_home(client)
			&& !super::map_visible(client)
			&& matches!(context.page.get(),Page::Ready(map) if !map.links.is_empty() ||map.more_links)
	});
	let exchanges = computed(move || {
		client.snapshot.with(|s| {
			s.as_ref().is_some_and(|s| {
				client.surface.get() == Section::Work
					|| !s.pending_events.is_empty()
					|| s.agents.len() > 1
					|| s.work_items.iter().any(|item| item.parent_goal_id.is_some())
			})
		})
	});
	view()
		.flex_none()
		.gap(px(1.))
		.px(px(12.))
		.py(px(8.))
		.border_t_1()
		.border_color(rgba(tint()))
		.child(when(can_map, move || {
			link("View work map", None, "graph", move || super::show_map(client))
		}))
		.child(when(
			move || !work_home(client),
			move || {
				dynamic(move || {
					let project = context.scope.get().project_id().map(str::to_owned);
					let label = if project.is_some() { "Project work" } else { "All work" };
					// The map describes this scope, not the global list an owner can open.
					let empty = project.is_some()
						&& context.cursors.with(Vec::is_empty)
						&& matches!(context.page.get(), Page::Ready(data)
							if data.page.works.is_empty() && data.page.next_after.is_none()
								&& data.proposals.is_empty());

					link(label, empty.then_some("None saved"), "activity-work", move || {
						nsh_core::prelude::batch(|| {
							context.project.set(project.clone());

							crate::work::open_list(client);
						});
					})
				})
			},
		))
		.child(when(exchanges, || {
			link("Agent messages", None, "agents", || {
				global::<Inspection>().set(Inspection::Collaboration)
			})
		}))
}

fn close(client: Client) -> View {
	super::relations::dock_button("Close sidebar", move || {
		crate::workspace::toggle_overview(client)
	})
	.child(crate::icon("close", 12., muted))
}

fn all_pending(client: Client, count: usize) -> impl IntoElement {
	let label = crate::attention::pending_label("All pending", count);
	control(crate::attention::pending_label("View all pending items", count), move || {
		super::show_pending(client)
	})
	.px(px(4.))
	.child(note(label).font_weight(FontWeight::MEDIUM).text_color(|| rgb(settings::accent())))
}

fn delivered(client: Client, map: &WorkMap, all: Signal<bool>) -> Option<View> {
	let items: Vec<_> = map.page.works.iter().filter(|w| section(w) == Group::Done).collect();
	if items.is_empty() {
		return None;
	}
	let snapshot = client.snapshot.get();
	let count = items.len();
	let limit = if all.get() { count } else { 3 };
	Some(
		view()
			.gap(px(2.))
			.child(heading(format!("Completed ({count})")).px(px(4.)))
			.children(items.into_iter().take(limit).map(|work| {
				let id = work.id.clone();
				let context = work
					.accepted_at_micros
					.and_then(|at| crate::catalog::reply_end(at, false))
					.or_else(|| snapshot.as_ref().and_then(|s| crate::work::list::context(s, work)))
					.unwrap_or_default();
				row(&work.title, &context, settings::palette().status_success, move || {
					inspect(client, &id)
				})
			}))
			.when(count > 3, |v| {
				let label =
					if all.get() { "Show less".to_owned() } else { format!("Show all ({count})") };
				v.child(
					control(label.clone(), move || all.update(|open| *open = !*open))
						.child(note(label)),
				)
			}),
	)
}

fn work_home(client: Client) -> bool {
	client.surface.get() == Section::Work
		&& client.work_detail.get().is_none()
		&& !super::reviewing()
}

// The list already has the queue. The map only shows saved Work, so keep
// native requests and live chats reachable alongside the dependencies.
fn work_inspector(
	client: Client,
	context: Context,
	prompts: &[crate::attention::Prompt],
) -> Option<View> {
	let mut pane = view().gap(px(12.));
	let mut empty = true;
	if super::mapping() {
		let scope = context.scope.get();
		if !prompts.is_empty() {
			empty = false;
			pane = pane.child(
				view()
					.gap(px(6.))
					.child(heading("Needs you"))
					.children(prompts.iter().cloned().map(|p| prompt_card(client, context, p))),
			);
		}
		if let Some(s) = client.snapshot.get().filter(|_| client.connected.get()) {
			let active = tasks::active_chats(&s, &scope, prompts);
			if !active.is_empty() {
				empty = false;
				pane = pane.child(view().gap(px(2.)).child(heading("Active chats")).children(
					active.into_iter().map(|chat| {
						row(&chat.title, chat.status, settings::accent(), move || {
							crate::workspace::reveal_request(client, chat.id.clone());
						})
					}),
				));
			}
		}
	}
	match context.page.get() {
		Page::Loading => Some(pane.child(note("Reading Work…"))),
		Page::Error(message) => Some(pane.child(context.error(message))),
		Page::Ready(map) => {
			if let Some(recent) = delivered(client, &map, context.show_all_results) {
				Some(pane.child(recent))
			} else if !empty {
				Some(pane)
			} else if !map.page.works.is_empty() || !map.proposals.is_empty() || !prompts.is_empty()
			{
				Some(pane.child(note("Select a task to see its details.")))
			} else {
				None
			}
		},
	}
}

fn queue(
	client: Client,
	context: Context,
	pending: tasks::Pending,
	has_requests: bool,
) -> Option<View> {
	let Context { blocked, waiting, ready, assigned, paused, assessment, show_all_results, .. } =
		context;
	let tasks::Pending { prompts: native, total } = pending;
	let scope = context.scope.get();
	let activity = tasks::activity(client, &scope, &native);
	if work_home(client) {
		return work_inspector(client, context, &native);
	}
	let page = context.page.get();
	let more = scope != super::WorkScope::All
		&& matches!(&page, Page::Ready(map)
		if total > native.len() + map.proposals.len() + map.page.works.iter().filter(|w| section(w) == Group::Attention).count());
	let mut pane = view().gap(px(12.));
	// Native controls remain available during a Work refresh or read failure.
	if has_requests {
		let title = if scope == super::WorkScope::All && total > 0 {
			crate::attention::pending_label("Needs you", total)
		} else {
			"Needs you".into()
		};
		let mut actions = view()
			.gap(px(7.))
			.child(
				view()
					.flex_row()
					.flex_wrap()
					.items_center()
					.justify_between()
					.child(heading(title).px(px(4.)))
					.when(more, |v| v.child(all_pending(client, total))),
			)
			.children(native.into_iter().map(|p| prompt_card(client, context, p)));
		if let Page::Ready(map) = &page {
			actions = actions
				.children(
					map.page
						.works
						.iter()
						.filter(|w| section(w) == Group::Attention)
						.map(|w| request(client, w, map)),
				)
				.children(map.proposals.iter().map(|plan| {
					let id = plan.id.clone();
					let caption =
						super::scoped_caption(client, plan.project_id.as_deref(), &plan.title);
					pending_card(
						caption,
						Some(format!("{} outcomes", plan.outcomes)),
						false,
						"Review plan",
						move || super::plans::open(client, Some(id.clone())),
					)
				}));
		}
		pane = pane.child(actions);
	} else if more {
		pane = pane.child(view().flex_row().child(all_pending(client, total)));
	}
	let map = match page {
		Page::Loading => return Some(pane.child(note("Reading Work…")).children(activity)),
		Page::Error(message) => return Some(pane.child(context.error(message)).children(activity)),
		Page::Ready(data) => data,
	};
	if activity.is_none() && map.page.works.is_empty() && !has_requests && !more {
		return None;
	}
	let mut ids = std::collections::HashSet::new();
	let saved = map
		.page
		.works
		.iter()
		.filter(|w| section(w) == Group::Saved)
		.filter_map(|w| w.plan.as_ref())
		.filter(|p| ids.insert(&p.id))
		.collect::<Vec<_>>();
	if !has_requests
		&& !more
		&& map.page.works.iter().all(|w| section(w) == Group::Cancelled)
		&& context.cursors.with(Vec::is_empty)
		&& map.page.next_after.is_none()
		&& activity.is_none()
	{
		pane = pane.child(note("No decisions or reviews pending.").px(px(4.)));
	}
	Some(
		pane.children(other(client, &map, Group::Blocked, blocked))
			.children(other(client, &map, Group::Waiting, waiting))
			.children(activity)
			.children(other(client, &map, Group::Assessment, assessment))
			.children(other(client, &map, Group::Assigned, assigned))
			.children(other(client, &map, Group::Ready, ready))
			.children(other(client, &map, Group::Paused, paused))
			.when(!saved.is_empty(), |v| {
				v.child(
					view()
						.gap(px(4.))
						.child(heading(Group::Saved.heading()))
						.children(saved.iter().map(|plan| super::plans::link(client, plan))),
				)
			})
			.children(delivered(client, &map, show_all_results)),
	)
}

fn overview_title(client: Client) -> &'static str {
	if client.surface.get() == Section::Work && !work_home(client) { "Up next" } else { "Overview" }
}

pub(in crate::work) fn overview(client: Client) -> View {
	let Some(context) = use_context::<Context>() else { return collaboration(client) };
	let title = computed(move || context.title(client));
	let pending = context.pending;
	let has_requests = computed(move || {
		pending.with(|rows| !rows.prompts.is_empty())
			|| matches!(context.page.get(), Page::Ready(map) if !map.proposals.is_empty()
				|| map.page.works.iter().any(|w| section(w) == Group::Attention))
	});
	let follow_up = computed(move || keep::follow_up(client));
	let room = signal(0_f32);
	let limit = computed(move || outline_page(room.get(), settings::control_size(40.)));
	let index = use_context::<Outline>();
	let can_create = computed(move || !work_home(client) && keep::can_create(client));
	let observations = use_context::<crate::islands::Observations>();
	let citations = computed(move || {
		if client.surface.get() == Section::Work || client.browser.reading() {
			return None;
		}
		let id = client.selected.get()?;
		let snapshot = client.snapshot.get()?;
		let item = snapshot.work_items.iter().find(|i| i.id == id)?;
		let thread = item.codex_thread_id.as_ref()?;
		let paths = observations?.0.with(|map| Some(map.get(thread)?.citations.clone()))?;
		Some(paths)
	});
	view()
		.flex_1()
		.min_h_0()
		.min_w_0()
		.child(
			view()
				.flex_row()
				.items_center()
				.gap(px(4.))
				.px(px(13.))
				.pt(px(10.))
				.pb(px(9.))
				.flex_none()
				.child(
					view()
						.flex_1()
						.gap(px(1.))
						.min_w_0()
						.child(dynamic(move || {
							let heading = overview_title(client);
							body(heading).text_size(px(14.)).font_weight(FontWeight::SEMIBOLD)
						}))
						.child(dynamic(move || {
							let scope = title.get();
							(scope != "All work").then(|| note(scope).truncate())
						})),
				)
				.child(when(can_create, move || super::add(client)))
				.child(close(client)),
		)
		.child(when(move || !super::map_visible(client), move || context.pagination()))
		.child(
			view()
				.flex_1()
				.min_h_0()
				.px(px(12.))
				.on_layout(move |bounds: &Bounds<Points>| room.set(bounds.size.height.0))
				.child(rows(
					view()
						.gap(px(12.))
						.child(dynamic(move || {
							queue(client, context, pending.get(), has_requests.get())
						}))
						.child(dynamic(move || {
							let paths = citations.get()?;

							(!paths.is_empty()).then(|| files::citations(client, &paths))
						}))
						.child(dynamic(move || {
							outline(index?, client, follow_up, has_requests, limit.get())
						}))
						.child(dynamic(move || {
							let Page::Ready(page) = context.page.get() else { return None };

							if has_requests.get()
								|| !page.page.works.is_empty()
								|| client.selected.get().is_some()
									&& client.surface.get() == Section::Chat
							{
								return None;
							}
							if can_create.get() {
								Some(
									actions()
										.child(action("New Work…", move || keep::create(client))),
								)
							} else {
								Some(view().child(note("No saved work here.")))
							}
						})),
				)),
		)
		.child(shortcuts(client, context))
}

pub(in crate::work) fn selected(client: Client, id: String, trail: Vec<String>) -> View {
	let target = trail.last().cloned();
	let context = use_context::<Context>();
	let title = computed(move || {
		let Some(prior) = target.as_ref() else { return overview_title(client).to_owned() };
		if let Some(context) = context
			&& let Page::Ready(map) = context.page.get()
			&& let Some(w) = map.page.works.iter().find(|w| w.id == *prior)
		{
			return w.title.clone();
		}
		"Back".into()
	});
	let back = control(
		move || {
			if title.get() == "Back" { "Back".into() } else { format!("Back to {}", title.get()) }
		},
		move || global::<Inspection>().set(super::previous(trail.clone())),
	)
	.flex_row()
	.flex_1()
	.min_w_0()
	.items_center()
	.px(px(4.))
	.gap(px(5.))
	.child(crate::icon("chevron-left", 12., muted))
	.child(dynamic(move || note(title.get()).flex_1().min_w_0().truncate()));
	view()
		.flex_1()
		.min_w_0()
		.min_h_0()
		.child(
			view()
				.flex_row()
				.items_center()
				.flex_none()
				.gap(px(5.))
				.px(px(12.))
				.py(px(7.))
				.child(back)
				.child(close(client)),
		)
		.child(view().flex_1().min_h_0().px(px(16.)).child(evidence::preview(client, id)))
}

pub(in crate::work) fn preview(client: Client, data: &WorkPortfolio) -> View {
	let Some(work) = data.works.first() else {
		return view().child(note("This Work is unavailable."));
	};
	let id = work.id.clone();
	let owner = work.owner_agent_id.clone();
	let title = work.title.clone();
	let snapshot = client.snapshot.get_untracked();
	let mut page = view()
		.gap(px(8.))
		.child(
			body(&work.title).text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).selectable(true),
		)
		.when_some(data.next, |v, next| {
			v.child(
				note(crate::work::list::status(next, work.state))
					.text_color(|| rgb(settings::accent())),
			)
		})
		.when_some(snapshot, |v, s| {
			let project =
				work.project_id.as_ref().and_then(|id| s.projects.iter().find(|p| p.id == *id));
			let owner = if Client::chat_available(&s, &owner) {
				owner_label(&s, &owner)
			} else if s.archived_work_ids.contains(&owner) {
				"Archived owner".into()
			} else {
				"Owner unavailable".into()
			};
			let caption = project
				.filter(|p| p.name != owner)
				.map_or_else(|| owner.clone(), |p| format!("{} / {}", p.name, owner));
			v.child(
				view()
					.flex_row()
					.items_center()
					.gap(px(5.))
					.min_w_0()
					.child(crate::cloudlet::portrait(work.owner_agent_id.clone(), 19.))
					.child(note(caption).flex_1().min_w_0().number_of_lines(2)),
			)
		})
		.when_some(
			data.plan.as_ref().filter(
				|label| !matches!(super::current_scope(),super::WorkScope::Plan(id) if id==label.id),
			),
			|v, label| v.child(super::plans::link(client, label)),
		)
		.children(review::current(client, work, data))
		.children(evidence::reason(work));
	if data.review_points.iter().any(|r| r.due) {
		page = page.children(crate::work::feedback::pending(client, work, data, true));
	} else {
		page = page.children(crate::work::assessment::preview(client, work, data));
	}
	let page = dependencies(client, work, data, page);

	page.child(
		group()
			.child(heading("What counts as done"))
			.child(body(&work.requirements.criteria).selectable(true)),
	)
	.when(work.user_hold, |v| {
		v.child(note(
			"New assignments and completion are on hold. Running tasks can still return results.",
		))
	})
	.children(inputs::add_input(client, work, data))
	.child(
		group().child(
			actions()
				.child(action(
					if client.surface.get() == Section::Work {
						"Full details"
					} else if data.next == Some(WorkNext::Review) {
						"Review in Work"
					} else {
						"Open in Work"
					},
					move || {
						if client.surface.get_untracked() == Section::Work {
							crate::workspace::toggle_overview(client);
						}
						open_work(client, id.clone());
					},
				))
				.child(crate::work::owner_action(client, owner, Some(title)))
				.when_some(evidence::hold_control(client, work, data), |v, button| v.child(button)),
		),
	)
}

fn dependencies(
	client: Client,
	work: &decodex_protocol::work::Work,
	data: &WorkPortfolio,
	mut page: View,
) -> View {
	let context = use_context::<Context>();
	let checking = signal(inputs::pending(&data.links));
	for (label, downstream, reference) in [
		("Depends on", false, false),
		("Needed by", true, false),
		("References", false, true),
		("Referenced by", true, true),
	] {
		let mut links = data
			.links
			.iter()
			.filter(|l| {
				l.downstream == downstream && (l.state == InputState::Reference) == reference
			})
			.peekable();
		if links.peek().is_none() {
			continue;
		}
		page = page.child(group().child(heading(label)).children(links.map(|link| {
			let next = link.related_work_id.clone();
			let p = settings::palette();
			let color = match link.state {
				InputState::Review => p.amber,
				InputState::Waiting => p.status_warning,
				InputState::Checked => p.status_success,
				InputState::Reference => p.text_muted,
			};
			if !link.downstream && link.state == InputState::Review && !work.user_hold {
				let id = link.id.clone();
				let key = id.clone();
				let open = computed(move || checking.with(|v| v.as_ref() == Some(&key)));
				let link = link.clone();
				let work = work.clone();
				let title = link.related_title.clone();
				let toggle = control(format!("{title} ({})", inputs::status(&link)), move || {
					checking.set((!open.get_untracked()).then(|| id.clone()))
				})
				.flex_row()
				.items_center()
				.gap(px(6.))
				.child(body(title).flex_1().min_w_0().number_of_lines(2))
				.child(dynamic(move || {
					crate::icon(
						if open.get() { "chevron-down" } else { "chevron-right" },
						11.,
						muted,
					)
				}));
				return view()
					.gap(px(4.))
					.child(toggle)
					.when(link.changed_feedback_id.is_some(), |v| {
						v.child(note("Check new evidence"))
					})
					.child(when(open, move || {
						view().gap(px(6.)).children(inputs::review(client, &work, &link)).child(
							actions().child(action("View source", {
								let id = next.clone();
								move || super::follow(&id)
							})),
						)
					}));
			}
			let checked = data.input_checks.iter().find(|c| {
				c.link_id == link.id && link.state == InputState::Checked && !link.downstream
			});
			if let Some(check) = checked {
				return view()
					.gap(px(2.))
					.child(row(&link.related_title, "Checked", color, move || super::follow(&next)))
					.child(body(&check.assessment).selectable(true).pl(px(19.)));
			}
			if link.state == InputState::Waiting
				&& !link.downstream
				&& let Some(context) = context
			{
				let title = link.related_title.clone();
				let fallback = inputs::status(link);
				return view().child(dynamic(move || {
					let id = next.clone();
					let detail = match context.page.get() {
						Page::Ready(map) => map
							.page
							.works
							.iter()
							.find(|w| w.id == next)
							.map(|work| waiting_on(work, &map)),
						_ => None,
					};
					row(&title, detail.as_deref().unwrap_or(fallback), color, move || {
						super::follow(&id)
					})
				}));
			}
			row(&link.related_title, inputs::status(link), color, move || super::follow(&next))
		})));
	}
	page
}

#[cfg(test)]
mod tests {
	use super::{
		super::tests::card, Client, Context, Group, Page, WorkMap, WorkNext, queue, section, tasks,
	};
	use decodex_protocol::work::{PlanLabel, WorkState};

	#[test]
	fn the_same_travel_tasks_have_one_priority_in_the_list_sidebar_and_map() {
		let mut work = card("Budget", WorkNext::Waiting);
		work.plan = Some(PlanLabel { id: "jp".into(), title: "Japan".into(), started: false });
		assert_eq!(section(&work), Group::Saved);
		work.plan.as_mut().unwrap().started = true;
		for (next, group) in [
			(WorkNext::Decision, Group::Attention),
			(WorkNext::Inputs, Group::Attention),
			(WorkNext::Blocked, Group::Blocked),
			(WorkNext::Waiting, Group::Waiting),
			(WorkNext::Review, Group::Assessment),
			(WorkNext::Assigned, Group::Assigned),
			(WorkNext::Ready, Group::Ready),
			(WorkNext::Paused, Group::Paused),
		] {
			work.next = next;
			assert_eq!(section(&work), group);
		}
		work.next = WorkNext::Finished;
		work.state = WorkState::Completed;
		work.draft_preview = Some("Compare peak fares".into());
		assert_eq!(section(&work), Group::Done);
		work.review_due_on = Some("2026-12-28".into());
		assert_eq!(section(&work), Group::Attention);
	}

	#[test]
	fn work_list_sidebar_keeps_recent_results_without_copying_the_queue() {
		use nsh_core::{ApproxTextEngine, Core, MountItem, element::Root, prelude::*};
		struct Sidebar;
		impl Component for Sidebar {
			type Event = NoEvent;
			type Props = ();

			fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
				let client = Client::new();
				client.surface.set(crate::Section::Work);
				super::super::install(client, computed(|| true));
				let mut context = use_context::<Context>().unwrap();
				let mut map = WorkMap::default();
				map.page.works = vec![
					card("Hotel", WorkNext::Finished),
					card("Train tickets", WorkNext::Blocked),
					card("Dates", WorkNext::Decision),
				];
				map.page.works[0].state = WorkState::Completed;
				map.page.works[2].question = Some("Which weekend?".into());
				let map = std::rc::Rc::new(map);
				context.page = computed(move || Page::Ready(map.clone()));
				queue(client, context, tasks::Pending::default(), true).unwrap()
			}
		}
		let mut core = Core::new(ApproxTextEngine, size(px(226.), px(660.)));
		core.mount_root(&Root::new::<Sidebar>(|| ()));
		let mounted = core.commit().unwrap();
		let has = |label: &str| {
			mounted
				.items
				.iter()
				.any(|item| matches!(item, MountItem::Text {text,..} if text.text == label))
		};
		assert!(has("Completed (1)") && has("Hotel"));
		assert!(!has("Which weekend?") && !has("Train tickets"));
	}

	#[test]
	fn a_narrow_sidebar_shows_decisions_and_blockers_before_results_and_collapses_them_separately()
	{
		use nsh_core::{ApproxTextEngine, Core, MountItem, element::Root, prelude::*};
		struct Sidebar;
		impl Component for Sidebar {
			type Event = NoEvent;
			type Props = ();

			fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
				let client = Client::new();
				client.surface.set(crate::Section::Chat);
				super::super::install(client, computed(|| false));
				let mut context = use_context::<Context>().unwrap();
				let mut map = WorkMap::default();
				map.page.works = vec![
					card("Hotel", WorkNext::Finished),
					card("Fares", WorkNext::Waiting),
					card("Train tickets", WorkNext::Blocked),
					card("Dates", WorkNext::Decision),
				];
				map.page.works[0].state = WorkState::Completed;
				map.page.works[2].reason = Some("Booking opens in March".into());
				map.page.works[3].question = Some("Which weekend?".into());
				let map = std::rc::Rc::new(map);
				context.page = computed(move || Page::Ready(map.clone()));
				queue(client, context, tasks::Pending::default(), true).unwrap()
			}
		}
		let mut core = Core::new(ApproxTextEngine, size(px(226.), px(660.)));
		core.mount_root(&Root::new::<Sidebar>(|| ()));
		let mounted = core.commit().unwrap();
		let position = |label: &str| {
			let id = mounted
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::Text { id, text, .. } if text.text == label => Some(*id),
					_ => None,
				})
				.unwrap_or_else(|| panic!("missing {label}"));
			let rect = core.measure(id).unwrap();
			assert!(rect.page.x.0 + rect.frame.size.width.0 <= 226., "{label} overflows");
			rect.page.y.0
		};
		assert!(position("Which weekend?") < position("Blocked (1)"));
		assert!(position("Booking opens in March") < position("Waiting (1)"));
		assert!(position("Waiting (1)") < position("Completed (1)"));
		let button = |label: &str| {
			mounted
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::ViewProps { id, props }
						if props.accessibility.label.as_deref() == Some(label) =>
					{
						assert_eq!(props.accessibility.state.expanded, Some(true));
						Some(*id)
					},
					_ => None,
				})
				.unwrap()
		};
		let blocked = button("Blocked (1)");
		let waiting = button("Waiting (1)");
		assert!(core.component_event(blocked, EventKind::Press, &EventPayload::None));
		let collapse = core.commit().unwrap();
		let closed = |id| {
			collapse.items.iter().any(|item| matches!(item,
			MountItem::ViewProps { id: target, props } if *target == id && props.accessibility.state.expanded == Some(false)
		))
		};
		assert!(closed(blocked));
		assert!(!closed(waiting));
	}

	#[test]
	fn the_outline_limits_two_line_questions_to_the_available_panel() {
		for (height, line_pair, expected) in
			[(0., 40., 2), (140., 40., 2), (216., 40., 4), (216., 50., 3), (720., 40., 8)]
		{
			assert_eq!(super::outline_page(height, line_pair), expected);
		}
	}
}
