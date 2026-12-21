//! One selection and clipboard range for a rendered message.
#[path = "agent_selection_source.rs"] mod source;

use std::{
	cell::{OnceCell, RefCell},
	ops::Range,
	path::PathBuf,
	rc::Rc,
};

use gpui::{
	AnyElement, AnyWindowHandle, App, DispatchPhase, Div, Entity, IntoElement, KeyDownEvent,
	MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, RenderOnce,
	StatefulInteractiveElement as _, TextLayout, TextRun,
};

use crate::{
	composer_input::{Copy, SelectAll},
	shell::agent_surface::selectable_text::{
		ClipboardItem, FocusHandle, InteractiveElement, ParentElement, SelectableText,
		SharedString, Styled, TextBlock, Window,
	},
	ui_motion,
	ui_theme::{self, COMPACT_BODY_SIZE, POPOVER_PADDING, typography},
};

pub(in crate::shell::agent_surface) type AskSelection = Rc<dyn Fn(String, &mut Window, &mut App)>;

#[derive(Default)]
pub(in crate::shell::agent_surface) struct Document {
	text: String,
	blocks: Vec<usize>,
	separator: Option<&'static str>,
	scope: Rc<OnceCell<Scope>>,
	source: source::Source,
	ask: Option<AskSelection>,
	supports_ask: bool,
	pub(in crate::shell::agent_surface) preview_link_hosts: bool,
}
impl Document {
	pub(in crate::shell::agent_surface) fn on_ask(mut self, ask: Option<AskSelection>) -> Self {
		self.ask = ask;
		self.supports_ask = true;

		self
	}

	pub(in crate::shell::agent_surface) fn push(
		&mut self,
		text: SelectableText,
	) -> impl IntoElement + use<> {
		self.push_mapped(text, Vec::new(), Vec::new())
	}

	pub(in crate::shell::agent_surface) fn markdown(original: Rc<str>) -> Self {
		Self {
			source: source::Source { original: Some(original), spans: Vec::new() },
			..Default::default()
		}
	}

	pub(in crate::shell::agent_surface) fn checkpoint(&self) -> usize {
		self.blocks.len()
	}

	pub(in crate::shell::agent_surface) fn mark(
		&mut self,
		start: usize,
		source: Option<Range<usize>>,
	) {
		if let (Some(start), Some(source)) = (self.blocks.get(start), source) {
			self.source.spans.push((*start..self.text.len(), source));
		}
	}

	pub(in crate::shell::agent_surface) fn push_mapped(
		&mut self,
		text: SelectableText,
		spans: Vec<(Range<usize>, Range<usize>)>,
		code_spans: Vec<Range<usize>>,
	) -> impl IntoElement + use<> {
		let separator = self.separator.take().unwrap_or("\n\n");

		if !self.text.is_empty() {
			let trailing = self.text.chars().rev().take_while(|c| *c == '\n').count();

			self.text.push_str(if separator.starts_with('\n') {
				&separator[trailing.min(separator.len())..]
			} else {
				separator
			});
		}

		let start = self.text.len();

		self.blocks.push(start);
		self.text.push_str(&text.text);
		self.source.spans.extend(
			spans
				.into_iter()
				.map(|(visible, source)| (start + visible.start..start + visible.end, source)),
		);

		TextBlock { text, code_spans, range: start..self.text.len(), scope: self.scope.clone() }
	}

	pub(in crate::shell::agent_surface) fn separate(&mut self, separator: &'static str) {
		self.separator = Some(separator);
	}

	pub(in crate::shell::agent_surface) fn finish(self, key: &str, child: Div) -> AnyElement {
		DocumentView { document: self, key: key.into(), child }.into_any_element()
	}
}

pub(super) struct Scope {
	pub(super) preview_link_hosts: bool,
	pub state: Entity<Selection>,
	pub text: SharedString,
	pub layouts: RefCell<Vec<(Range<usize>, TextLayout)>>,
	source: source::Source,
	ask: Option<AskSelection>,
}
impl Scope {
	pub(super) fn context_menu(&self, _file: Option<PathBuf>, _window: &Window, cx: &mut App) {
		let range = self.state.read(cx).range(&self.text);

		if !range.is_empty() {
			#[cfg(all(target_os = "macos", not(test)))]
			{
				enum Choice {
					Copy(String),
					Ask(String),
					Reveal(PathBuf),
				}

				let mut items = vec![
					crate::ui_native_menu::Item::bound(
						"Copy Markdown",
						&crate::composer_input::Copy,
						cx,
						true,
						Choice::Copy(self.source.copy(&self.text, range.clone())),
					),
					crate::ui_native_menu::Item::command(
						"Copy Text",
						"",
						true,
						Choice::Copy(self.text[range.clone()].into()),
					),
				];

				if let Some(path) = _file {
					items.push(crate::ui_native_menu::Item::Separator);
					items.push(crate::ui_native_menu::Item::command(
						"Show in Finder",
						"",
						true,
						Choice::Reveal(path),
					));
				}

				let ask = self.ask.clone();

				if ask.is_some() {
					items.push(crate::ui_native_menu::Item::Separator);
					items.push(crate::ui_native_menu::Item::bound(
						"Ask in side chat",
						&crate::shell::OpenSideChat,
						cx,
						true,
						Choice::Ask(self.text[range].into()),
					));
				}

				let parent = _window.window_handle();

				crate::ui_native_menu::show(_window, cx, items, move |choice, cx| match choice {
					Choice::Reveal(path) => cx.reveal_path(&path),
					Choice::Copy(text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
					Choice::Ask(text) =>
						if let Some(ask) = ask {
							let _ = parent.update(cx, |_, w, cx| ask(text, w, cx));
						},
				});
			}
		}
	}

	fn copy(&self, cx: &mut App) {
		let range = self.state.read(cx).range(&self.text);

		if !range.is_empty() {
			cx.write_to_clipboard(ClipboardItem::new_string(self.source.copy(&self.text, range)));
		}
	}

	fn index(&self, position: Point<Pixels>) -> Option<usize> {
		self.layouts
			.borrow()
			.iter()
			.min_by_key(|(_, layout)| {
				let bounds = layout.bounds();
				let dx =
					(bounds.left() - position.x).max(position.x - bounds.right()).max(gpui::px(0.));
				let dy =
					(bounds.top() - position.y).max(position.y - bounds.bottom()).max(gpui::px(0.));

				(f32::from(dx).powi(2) + f32::from(dy).powi(2)).to_bits()
			})
			.map(|(range, layout)| {
				range.start
					+ layout.index_for_position(position).unwrap_or_else(|ix| ix).min(range.len())
			})
	}
}

pub(super) struct Selection {
	pub anchor: usize,
	pub head: usize,
	pub dragging: bool,
	pub focus: FocusHandle,
	pub action_position: Option<Point<Pixels>>,
}
impl Selection {
	pub fn range(&self, text: &str) -> Range<usize> {
		text.floor_char_boundary(self.anchor.min(self.head).min(text.len()))
			..text.floor_char_boundary(self.anchor.max(self.head).min(text.len()))
	}
}

#[derive(IntoElement)]
struct DocumentView {
	document: Document,
	key: String,
	child: Div,
}
impl RenderOnce for DocumentView {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		if ui_motion::measuring_disclosure() {
			return self
				.child
				.id(SharedString::from(format!("text-document-{}", self.key)))
				.relative();
		}

		let parent = window.window_handle();
		let popup_id = SharedString::from(format!("selection-action-{}", self.key));
		let release_id = popup_id.clone();
		let state = window.use_keyed_state(
			SharedString::from(format!("selection-{}", self.key)),
			cx,
			|_, cx| {
				cx.on_release(move |_: &mut Selection, cx| {
					ui_motion::dismiss_popover(parent, release_id.into(), cx);
				})
				.detach();
				Selection {
					anchor: 0,
					head: 0,
					dragging: false,
					focus: cx.focus_handle(),
					action_position: None,
				}
			},
		);
		let focus = state.read(cx).focus.clone();
		let has_ask = self.document.ask.is_some();
		let action = self.document.supports_ask.then(|| {
			let action = self.document.ask.clone().and_then(|ask| {
				let selection = state.read(cx);
				let range = selection.range(&self.document.text);

				if range.is_empty() || selection.dragging || !focus.is_focused(window) {
					return None;
				}

				let position = selection.action_position?;
				let quote = self.document.text[range].to_owned();

				Some((position, quote, ask))
			});

			selection_action(popup_id, action, parent, state.clone(), window)
		});
		let text: SharedString = self.document.text.into();
		let scope = self.document.scope;
		let _ = scope.set(Scope {
			preview_link_hosts: self.document.preview_link_hosts,
			state: state.clone(),
			text: text.clone(),
			layouts: RefCell::new(Vec::new()),
			source: self.document.source,
			ask: self.document.ask,
		});
		let up = state.clone();
		let outside = state.clone();
		let keys = scope.clone();
		let ask_scope = scope.clone();
		let menu = scope.clone();

		self.child
			.id(SharedString::from(format!("text-document-{}", self.key)))
			.relative()
			.track_focus(&focus)
			.on_mouse_up(MouseButton::Left, move |event, _, cx| {
				up.update(cx, |s, cx| {
					if s.dragging {
						s.dragging = false;

						if has_ask {
							s.action_position = Some(event.position);

							cx.notify();
						}
					}
				})
			})
			.on_mouse_up_out(MouseButton::Left, move |event, _, cx| {
				dismiss_outside_selection(has_ask, &outside, event, cx);
			})
			.on_mouse_down(MouseButton::Right, move |_, window, cx| {
				menu.get().expect("selection scope").context_menu(None, window, cx);
				cx.stop_propagation();
			})
			.key_context("MessageSelection")
			.on_action(move |_: &Copy, _, cx| {
				keys.get().expect("selection scope").copy(cx);
			})
			.on_action(move |_: &SelectAll, _, cx| {
				state.update(cx, |s, cx| {
					s.anchor = 0;
					s.head = text.len();

					cx.notify();
				});
			})
			.on_action(move |_: &crate::shell::OpenSideChat, w, cx| {
				let scope = ask_scope.get().expect("selection scope");
				let range = scope.state.read(cx).range(&scope.text);

				if let Some(ask) = &scope.ask
					&& !range.is_empty()
				{
					ask(scope.text[range].to_owned(), w, cx);
				} else {
					cx.propagate();
				}
			})
			.child(drag(scope))
			.children(action)
	}
}

fn dismiss_outside_selection(
	has_ask: bool,
	outside: &Entity<Selection>,
	event: &MouseUpEvent,
	cx: &mut App,
) {
	outside.update(cx, |s, cx| {
		if s.dragging {
			s.dragging = false;

			if has_ask {
				s.action_position = Some(event.position);

				cx.notify();
			}
		}
	})
}

fn selection_action(
	id: SharedString,
	action: Option<(Point<Pixels>, String, AskSelection)>,
	parent: AnyWindowHandle,
	state: Entity<Selection>,
	window: &Window,
) -> impl IntoElement {
	const LABEL: &str = "Ask in side chat";

	let visible = action.is_some();
	let width = if visible {
		let line = window.text_system().shape_line(
			LABEL.into(),
			typography::text_size(COMPACT_BODY_SIZE),
			&[TextRun {
				len: LABEL.len(),
				font: gpui::font(typography::text_family()),
				..Default::default()
			}],
			None,
		);

		// The one-row panel needs just the row insets and its half-point outline.
		gpui::px(f32::from(line.width).ceil() + 2. * POPOVER_PADDING + 1.)
	} else {
		gpui::px(0.)
	};
	let position = action.as_ref().map(|(position, _, _)| *position).unwrap_or_default();
	let dismiss = state.downgrade();

	gpui::deferred(
		gpui::anchored()
			.position(position)
			.offset(gpui::point(gpui::px(0.), gpui::px(8.)))
			.snap_to_window_with_margin(gpui::px(8.))
			.child(
				gpui::div().w(width).child(
					ui_motion::popover_lazy(id, visible, move |_, _| {
						let Some((_, quote, ask)) = &action else {
							return gpui::div().into_any_element();
						};
						let mouse_ask = ask.clone();
						let mouse_quote = quote.clone();
						let key_ask = ask.clone();
						let key_quote = quote.clone();

						ui_theme::menu_row("ask-selected-text", true)
							.debug_selector(|| "ask-selected-text".into())
							.aria_label(LABEL)
							.whitespace_nowrap()
							.child(LABEL)
							.on_mouse_down(MouseButton::Left, move |_, window, cx| {
								ask_from_selection(&mouse_ask, &mouse_quote, parent, window, cx);

								cx.stop_propagation();
							})
							.on_key_down(move |event: &KeyDownEvent, window, cx| {
								if ["enter", "space"].contains(&event.keystroke.key.as_str()) {
									ask_from_selection(&key_ask, &key_quote, parent, window, cx);

									cx.stop_propagation();
								}
							})
							.into_any_element()
					})
					// The selection keeps keyboard focus while the pointer action is visible.
					.preview()
					.on_dismiss(move |cx| {
						let _ = dismiss.update(cx, |state, cx| {
							state.action_position = None;

							cx.notify();
						});
					}),
				),
			),
	)
	.with_priority(4)
}

fn ask_from_selection(
	ask: &AskSelection,
	quote: &str,
	parent: AnyWindowHandle,
	window: &mut Window,
	cx: &mut App,
) {
	if parent == window.window_handle() {
		ask(quote.to_owned(), window, cx);
	} else {
		let _ = parent.update(cx, |_, window, cx| ask(quote.to_owned(), window, cx));
	}
}

fn drag(scope: Rc<OnceCell<Scope>>) -> impl IntoElement {
	gpui::canvas(
		|_, _, _| (),
		move |_, _, window, _| {
			let down = scope.clone();

			window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
				let scope = down.get().expect("selection scope");
				let extend = event.modifiers.shift
					&& scope
						.layouts
						.borrow()
						.iter()
						.any(|(_, layout)| layout.bounds().contains(&event.position));

				if phase == DispatchPhase::Capture
					&& event.button == MouseButton::Left
					&& !extend
					&& !scope.state.read(cx).range(&scope.text).is_empty()
				{
					scope.state.update(cx, |s, cx| {
						s.anchor = 0;
						s.head = 0;
						s.dragging = false;

						cx.notify();
					});
				}
			});

			let scope = scope.clone();

			window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
				let scope = scope.get().expect("selection scope");

				if phase == DispatchPhase::Capture
					&& scope.state.read(cx).dragging
					&& event.pressed_button == Some(MouseButton::Left)
					&& let Some(index) = scope.index(event.position)
					&& scope.state.read(cx).head != index
				{
					scope.state.update(cx, |s, cx| {
						s.head = index;

						cx.notify();
					});
				}
			});
		},
	)
	.absolute()
	.inset_0()
}

#[cfg(test)]
mod tests {
	use std::cell::Cell;

	use gpui::{AppContext as _, Context, Render};

	use crate::shell::agent_surface::selectable_text::selection::{
		self, AskSelection, IntoElement, Rc, Window,
	};

	struct Empty;
	impl Render for Empty {
		fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
			gpui::div()
		}
	}

	#[gpui::test]
	fn selection_popup_runs_the_question_in_its_source_window(cx: &mut gpui::TestAppContext) {
		let parent =
			cx.update(|cx| cx.open_window(Default::default(), |_, cx| cx.new(|_| Empty))).unwrap();
		let popup =
			cx.update(|cx| cx.open_window(Default::default(), |_, cx| cx.new(|_| Empty))).unwrap();
		let observed = Rc::new(Cell::new(None));
		let observed_window = observed.clone();
		let ask: AskSelection = Rc::new(move |quote, window, _| {
			assert_eq!(quote, "selected excerpt");

			observed_window.set(Some(window.window_handle().window_id()));
		});

		cx.update(|cx| {
			popup.update(cx, |_, window, cx| {
				selection::ask_from_selection(&ask, "selected excerpt", parent.into(), window, cx);
			})
		})
		.unwrap();

		assert_eq!(observed.get(), Some(parent.window_id()));
	}
}
