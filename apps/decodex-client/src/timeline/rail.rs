//! Jump among questions in the loaded transcript. A single native hover
//! surface stays mounted while the reader moves between adjacent ticks.

use std::{rc::Rc, time::Instant};

use nsh_base::text_view::Parser;
use nsh_core::prelude::{
	self, AccessibilityRole, AccessibilityState, Accessible as _, Bounds, ClaimRequest,
	Element as _, ElementRef, FontWeight, HintReason, Interactive as _, IntoElement, Memo,
	MouseEvent, ParentElement as _, Percentage, Placement, PointerEvents, Points, ResponderEvent,
	Signal, Styled as _, TouchClaim, View, view,
};

use crate::{
	motion::{self, HOVER_DELAY},
	overlay::{self, Overlay},
	settings::{self},
	timeline::{Body, Key, Kind, Row, activity::Status, metrics},
};

type Range = Option<(usize, usize)>;

pub(super) const LATEST_CLEARANCE: f32 = LATEST_SIZE + 2. * LATEST_INSET;

const LATEST_SIZE: f32 = 28.;
const LATEST_INSET: f32 = 8.;

#[derive(Clone, PartialEq)]
pub(crate) struct Mark {
	row: usize,
	pub title: String,
	reply: Option<(String, String, String)>,
}

// The inspector publishes no history of its own. Both entry points navigate
// the very same rows, including prepended pages and expanded tool groups.
#[derive(Clone, Copy)]
pub(crate) struct Outline {
	pub entries: Signal<Option<Questions>>,
	pub current: Signal<Option<usize>>,
}
impl Outline {
	pub(crate) fn reply(self) -> Option<(String, String, String)> {
		let index = self.current.get()?;

		self.entries.with(|page| page.as_ref()?.marks.get(index)?.reply.clone())
	}

	fn bind(self, questions: Memo<Questions>, current: Memo<Option<usize>>, target: ElementRef) {
		prelude::effect(move || self.entries.set(Some(questions.get())));
		prelude::effect(move || self.current.set(current.get()));
		prelude::cleanup(move || {
			if self.entries.try_get().flatten().is_some_and(|q| q.target == target) {
				self.entries.try_set(None);
				self.current.try_set(None);
			}
		});
	}
}

#[derive(Clone, PartialEq)]
pub(crate) struct Questions {
	pub marks: Rc<Vec<Mark>>,
	target: ElementRef,
	chosen: Signal<Option<usize>>,
}
impl Questions {
	pub fn jump(&self, index: usize) {
		if let Some(mark) = self.marks.get(index) {
			self.chosen.set(Some(index));
			self.target.scroll_to_index(
				mark.row as u32,
				Percentage(0.),
				prelude::px(0.),
				!settings::reduced_motion(),
			);
		}
	}
}

#[derive(Clone, Copy)]
pub(super) struct Viewport {
	pub visible: Signal<Range>,
	pub away: Signal<bool>,
	pub extent: Signal<f32>,
	pub chosen: Signal<Option<usize>>,
}
impl Viewport {
	pub fn new() -> Self {
		Self {
			visible: prelude::signal(None),
			away: prelude::signal(false),
			extent: prelude::signal(0.),
			chosen: prelude::signal(None),
		}
	}
}

/// Mount the material only while it is visible. The working indicator owns its frame loop.
pub(super) fn latest(
	offset: Memo<f32>,
	target: ElementRef,
	viewport: Viewport,
	busy: Memo<Option<Status>>,
) -> impl IntoElement {
	let working = prelude::computed(move || busy.get().is_some_and(Status::sweeps));
	let opacity = motion::extent(move || if viewport.away.get() { 1. } else { 0. }, 200.);
	let progress = motion::extent(move || if working.get() { 1. } else { 0. }, 200.);

	// Keep the centered glass button in its own space. Let the list reclaim
	// the space as the button fades out at the end of the conversation.
	view().flex_none().h(move || prelude::px(LATEST_CLEARANCE * opacity.get())).child(
		prelude::when(
			move || opacity.get() > 0.001,
			move || {
				let surface = super::control("Jump to latest message")
					.test_id("jump-to-latest")
					.label(move || {
						if working.get() {
							"Working. Jump to latest message"
						} else {
							"Jump to latest message"
						}
					})
					.translate_x(move || prelude::px(-offset.get() / 2.))
					.absolute()
					.self_center()
					.bottom(prelude::px(LATEST_INSET))
					.w(move || prelude::px(LATEST_SIZE * (1. + progress.get())))
					.h(prelude::px(LATEST_SIZE))
					.rounded(prelude::px(LATEST_SIZE / 2.))
					.opacity(opacity)
					.on_press(move || {
						viewport.chosen.set(None);
						target.scroll_to_end(!settings::reduced_motion());
					});

				overlay::backdrop(surface)
					.child(prelude::when(
						move || progress.get() > 0.001,
						move || {
							view()
								.w(move || prelude::px(18. * progress.get()))
								.overflow_hidden()
								.opacity(progress)
								.child(prelude::dynamic(dots))
						},
					))
					.child(crate::icon("arrow-down", 14., settings::ink))
			},
		),
	)
}

pub(super) fn navigation(
	rows: Memo<Vec<Rc<Row>>>,
	viewport: Viewport,
	busy: Memo<Option<Status>>,
	target: ElementRef,
	main: bool,
) -> impl IntoElement {
	let questions = observe_questions(rows, viewport, target);
	let range =
		prelude::computed(move || questions.with(|q| highlight(&q.marks, viewport.visible.get())));
	let current =
		prelude::computed(move || focus(range.get(), viewport.chosen.get(), viewport.away.get()));

	if main && let Some(outline) = prelude::use_context::<Outline>() {
		outline.bind(questions, current, target);
	}

	let active = prelude::computed(move || busy.get().is_some());
	let scrollable = prelude::computed(move || viewport.extent.get() > 0.);

	prelude::dynamic(move || {
		let items = questions.get();
		let count = items.marks.len();

		if count == 0 || (count == 1 && !scrollable.get()) {
			return view().absolute().size(prelude::px(0.));
		}

		let anchor = prelude::element_ref();
		let hover = prelude::signal(None::<f32>);
		let showing = prelude::signal(false);
		let height = prelude::signal(0_f32);
		let dragging = prelude::signal(false);
		let ticks = prelude::computed(move || count.min(((height.get() / 6.) as usize).max(2)));
		let visible = prelude::computed(move || {
			let (first, last) = range.get()?;

			Some((project(first, count, ticks.get()), project(last, count, ticks.get())))
		});
		let selected =
			prelude::computed(move || current.get().map(|i| project(i, count, ticks.get())));
		let pointer = move |e: &MouseEvent| {
			let n = ticks.get_untracked() as f32;
			let local = e.position.y.0 * n / height.get_untracked().max(1.) - 0.5;

			hover.set(Some(local.clamp(0., n - 1.)));
		};
		let scrub = move |event: &ResponderEvent| {
			let offset = scrub_offset(
				event.location.y.0,
				height.get_untracked(),
				viewport.extent.get_untracked(),
			);

			target.scroll_to_offset(prelude::px(offset), false);
		};
		let scale = view()
			.element_ref(&anchor)
			.test_id("conversation-history-ticks")
			.w_full()
			.min_h_0()
			.h_full()
			.max_h(prelude::px(count.max(3) as f32 * 12.))
			.on_layout(move |bounds: &Bounds<Points>| height.set(bounds.size.height.0))
			.on_mouse_enter(pointer)
			.on_mouse_move(pointer)
			.on_mouse_leave(move |_: &MouseEvent| hover.set(None))
			// Defer the claim so a click still activates the native button.
			.claim_touches(TouchClaim::on_move().capture().ask(|r: &ClaimRequest| {
				if r.event.gesture.delta.y.abs() >= prelude::px(3.) {
					r.claim();
				}
			}))
			.keep_touches(true)
			.on_responder_grant(move |e: &ResponderEvent| {
				dragging.set(true);
				viewport.chosen.set(None);

				scrub(e);
			})
			.on_responder_move(scrub)
			.on_responder_release(move |e: &ResponderEvent| {
				scrub(e);

				dragging.set(false);
				showing.set(false);
			})
			.on_responder_terminate(move |_: &ResponderEvent| dragging.set(false))
			.child(prelude::dynamic(move || {
				draw_ticks(&items, ticks.get(), visible, selected, active, hover, showing)
			}));

		view()
			.absolute()
			.top(prelude::px(20.))
			.bottom(prelude::px(20.))
			.right(prelude::px(0.))
			.w(prelude::px(22.))
			.justify_center()
			.test_id("conversation-history-rail")
			.child(scale)
			.child(
				prelude::overlay()
					.anchor(&anchor)
					.placement(Placement::Left)
					.margin(prelude::px(8.))
					.offset(prelude::px(5.))
					.hint(HOVER_DELAY)
					.pointer_events(PointerEvents::None)
					.on_hint_show(move |_: &HintReason| showing.set(true))
					.on_hint_hide(move |_: &HintReason| showing.set(false))
					.child(prelude::when(
						move || showing.get() && !dragging.get(),
						move || hovered_preview(ticks, hover, questions, rows),
					)),
			)
	})
}

pub(crate) fn install_outline() {
	prelude::provide_context(Outline {
		entries: prelude::signal(None),
		current: prelude::signal(None),
	});
}

fn observe_questions(
	rows: Memo<Vec<Rc<Row>>>,
	viewport: Viewport,
	target: ElementRef,
) -> Memo<Questions> {
	let questions = prelude::computed(move || Questions {
		marks: rows.with(|items| Rc::new(marks(items))),
		target,
		chosen: viewport.chosen,
	});

	prelude::effect(move || {
		questions.with(|_| ());
		viewport.chosen.set(None);
	});

	questions
}

fn marks(rows: &[Rc<Row>]) -> Vec<Mark> {
	let mut questions = Vec::<Mark>::new();

	for (row, entry) in rows.iter().enumerate() {
		let Body::Message(item) = &entry.body else { continue };

		if item.kind == Kind::User {
			let title = if item.text.trim().is_empty() {
				item.attachments.first().map_or("Message", |part| part.label.as_str())
			} else {
				item.text.trim()
			};

			questions.push(Mark { row, title: excerpt(title), reply: None });
		} else if item.kind == Kind::Answer
			&& !item.streaming
			&& let Some(mark) = questions.last_mut()
			&& let Key::Native(turn, id) = &item.key
			&& !id.is_empty()
			&& !item.text.trim().is_empty()
			&& matches!(&rows[mark.row].key, Key::Native(question, _) if question == turn)
			&& item
				.metrics
				.as_ref()
				.is_some_and(|m| m.status.as_deref().is_none_or(|s| s == "completed"))
		{
			mark.reply = Some((turn.thread.clone(), turn.turn.clone(), id.clone()));
		}
	}

	questions
}

fn excerpt(text: &str) -> String {
	let mut chars = text.chars();
	let mut content = chars.by_ref().take(180).collect::<String>().replace(['\n', '\r'], " ");

	if chars.next().is_some() {
		content.push('…');
	}

	content
}

fn highlight(marks: &[Mark], visible: Range) -> Range {
	let (first, last) = visible?;
	let start = marks.partition_point(|m| m.row <= first).saturating_sub(1);
	let end = marks.partition_point(|m| m.row <= last).checked_sub(1)?;

	Some((start, end))
}

fn focus(range: Range, chosen: Option<usize>, away: bool) -> Option<usize> {
	let (first, last) = range?;

	// Several short replies may share the final viewport. Keep a clicked
	// question selected even when it cannot reach the top of the list.
	Some(chosen.filter(|i| (first..=last).contains(i)).unwrap_or(if away { first } else { last }))
}

// Keep distinct, usable ticks when the transcript is taller than the rail.
// Only the visual scale is sampled. The outline still contains every question.
fn project(index: usize, from: usize, to: usize) -> usize {
	let span = from.saturating_sub(1).max(1);

	(index * to.saturating_sub(1) + span / 2) / span
}

fn influence(index: usize, hover: Option<f32>) -> f32 {
	hover.map_or(0., |pos| (1. - (index as f32 - pos).abs() / 3.).max(0.).powi(2))
}

fn dots() -> View {
	let phase = prelude::signal(0.);
	let reduced = settings::reduced_motion();

	if !reduced {
		let started = Instant::now();

		prelude::spawn(async move {
			loop {
				let elapsed = prelude::next_frame().await.saturating_duration_since(started);

				phase.set(elapsed.as_secs_f32() * 4.);
			}
		});
	}

	view().flex_row().items_center().gap(prelude::px(2.)).children((0..3).map(move |index| {
		view()
			.flex_none()
			.size(prelude::px(3.))
			.rounded_full()
			.bg(|| prelude::rgb(settings::accent()))
			.opacity(move || {
				if reduced {
					1.
				} else {
					0.35 + 0.65 * ((phase.get() - index as f32 * 0.7).sin() + 1.) / 2.
				}
			})
	}))
}

fn scrub_offset(y: f32, height: f32, extent: f32) -> f32 {
	(y / height.max(1.)).clamp(0., 1.) * extent
}

fn hovered_preview(
	ticks: Memo<usize>,
	hover: Signal<Option<f32>>,
	questions: Memo<Questions>,
	rows: Memo<Vec<Rc<Row>>>,
) -> impl IntoElement {
	let hovered = prelude::computed(move || {
		let n = ticks.get();
		let tick = (hover.get()?.round() as usize).min(n.saturating_sub(1));

		Some(project(tick, n, questions.with(|q| q.marks.len())))
	});

	prelude::dynamic(move || {
		let Some(pos) = hovered.get() else { return view() };

		questions.with(|q| {
			let Some(mark) = q.marks.get(pos) else { return view() };

			rows.with(|items| {
				let end = q.marks.get(pos + 1).map_or(items.len(), |m| m.row);

				items.get(mark.row..end).map_or_else(view, |range| preview(mark, range))
			})
		})
	})
}

fn draw_ticks(
	items: &Questions,
	n: usize,
	visible: Memo<Range>,
	selected: Memo<Option<usize>>,
	active: Memo<bool>,
	hover: Signal<Option<f32>>,
	showing: Signal<bool>,
) -> View {
	let count = items.marks.len();

	view().flex_1().min_h_0().children((0..n).map(|index| {
		let position = project(index, n, count);
		let mark = &items.marks[position];
		let source = items.clone();
		let visible = move || visible.get().is_some_and(|(a, b)| (a..=b).contains(&index));
		let selected = move || selected.get() == Some(index);
		let strength = move || influence(index, hover.get());

		view()
			.flex_1()
			.min_h_0()
			.items_end()
			.pr(prelude::px(4.))
			.justify_center()
			.focusable(true)
			.role(AccessibilityRole::Button)
			.cursor_pointer()
			.label(format!("Jump to: {}", mark.title))
			.accessibility_state(move || AccessibilityState {
				selected: selected(),
				..Default::default()
			})
			.focus_visible(|s| s.bg(|| prelude::rgba(settings::accent_fill(0x48))))
			.on_press(move || {
				showing.set(false);
				source.jump(position);
			})
			.child(
				view()
					.w(prelude::px(6.))
					.h(prelude::px(2.))
					.rounded_full()
					.flex_none()
					.bg(move || {
						prelude::rgb(if selected() || (index + 1 == n && active.get()) {
							settings::accent()
						} else {
							settings::ink()
						})
					})
					.opacity(move || {
						if selected() {
							1.
						} else {
							let rest = if visible() { 0.68 } else { 0.31 };

							rest + (1. - rest) * strength()
						}
					})
					.origin_right()
					.transition_all()
					.duration(|| if settings::reduced_motion() { 0. } else { 125_f32 })
					.ease_out()
					.scale_x(move || {
						let base = if selected() {
							2.15
						} else if visible() {
							1.32
						} else {
							1.
						};

						base + (2.75 - base) * strength()
					})
					.scale_y(move || if selected() { 1.65 } else { 1. + strength() * 0.42 })
					.pointer_events(PointerEvents::None),
			)
	}))
}

fn preview(mark: &Mark, items: &[Rc<Row>]) -> View {
	let mut steps = 0;
	let mut result = None;
	let mut answer = None;

	for item in items {
		match &item.body {
			Body::Steps(group) | Body::Tools { items: group, .. } => steps += group.len(),
			Body::Message(item) => {
				if matches!(item.kind, Kind::Answer | Kind::Error) {
					answer = Some(item);
				}
				if item.metrics.is_some() {
					result = item.metrics.as_deref();
				}
				if matches!(item.kind, Kind::Tool | Kind::Comment | Kind::Reasoning) {
					steps += 1;
				}
			},
		}
	}

	let mut card = Overlay::Menu
		.view()
		.test_id("history-hover-preview")
		.w(prelude::px(320.))
		.p(prelude::px(10.))
		.text_size(prelude::px(12.))
		.line_height(prelude::px(18.))
		.text_color(|| prelude::rgb(settings::ink()))
		.child(
			prelude::text(mark.title.clone()).number_of_lines(2).font_weight(FontWeight::MEDIUM),
		);

	if let Some(answer) = answer
		&& !answer.text.trim().is_empty()
	{
		let plain = Parser::new().markdown(&excerpt(&answer.text)).plain_text();

		card = card
			.child(
				view()
					.h(prelude::px(0.5))
					.my(prelude::px(7.))
					.bg(prelude::rgb(settings::muted()).alpha(0.35)),
			)
			.child(prelude::text(plain).number_of_lines(3));
	}

	card.child(metrics::preview(result, steps))
}

#[cfg(test)]
mod tests {
	use nsh_core::{
		ApproxTextEngine, Core, MountItem,
		element::{Accessible, Element, Interactive, ParentElement, Root, Styled},
		prelude::{self, Component, EventKind, EventPayload, NoEvent, Scope},
	};

	use crate::timeline::{
		Item, Turn,
		model::Metrics,
		rail::{
			self, Body, IntoElement, Key, Kind, LATEST_CLEARANCE, Mark, Outline, Questions, Rc,
			Row, Viewport, view,
		},
	};

	struct ReadersFixture;
	impl Component for ReadersFixture {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let outline =
				Outline { entries: prelude::signal(None), current: prelude::signal(None) };
			let step = prelude::signal(0);
			let reader = move |id: &str| {
				let target = prelude::element_ref();
				let rows = [
					message(id, "a", "q", Kind::User, None),
					message(id, "a", "reply", Kind::Answer, Some("completed")),
				];
				let data = Questions {
					target,
					chosen: prelude::signal(None),
					marks: Rc::new(rail::marks(&rows)),
				};

				outline.bind(
					prelude::computed(move || data.clone()),
					prelude::computed(|| Some(0)),
					target,
				);

				view().element_ref(&target)
			};

			view()
				.label("Navigate")
				.on_press(move || step.update(|n| *n += 1))
				.child(prelude::when(move || step.get() < 2, move || reader("first")))
				.child(prelude::when(
					move || (1..3).contains(&step.get()),
					move || reader("second"),
				))
				.child(prelude::text(move || {
					format!(
						"{} {}",
						step.get(),
						outline.reply().map_or_else(|| "empty".to_owned(), |reply| reply.0)
					)
				}))
		}
	}

	struct ReaderFixture<const AWAY: bool>;
	impl<const AWAY: bool> Component for ReaderFixture<AWAY> {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let list = prelude::element_ref();
			let viewport = Viewport::new();

			viewport.away.set(AWAY);

			view().flex_1().child(view().flex_1().element_ref(&list).label("Reading area")).child(
				super::latest(prelude::computed(|| 0.), list, viewport, prelude::computed(|| None)),
			)
		}
	}

	fn message(thread: &str, turn: &str, id: &str, kind: Kind, status: Option<&str>) -> Rc<Row> {
		let key = Key::Native(Turn { thread: thread.into(), turn: turn.into() }, id.into());
		let mut item = Item::new(key.clone(), kind, "Repeated text");

		item.streaming = status == Some("streaming");
		item.metrics =
			status.map(|s| Box::new(Metrics { status: Some(s.into()), ..Metrics::default() }));

		Rc::new(Row { key, body: Body::Message(Rc::new(item)), compact: false })
	}

	#[test]
	fn a_question_only_offers_a_finished_answer_from_its_exact_thread_and_turn() {
		let question = |turn| message("main", turn, "q", Kind::User, None);
		let answer = |turn, id, status| message("main", turn, id, Kind::Answer, Some(status));
		let result = rail::marks(&[
			question("a"),
			answer("a", "first", "completed"),
			question("b"),
			message("other", "b", "foreign", Kind::Answer, Some("completed")),
			message("main", "b", "progress", Kind::Comment, Some("completed")),
			answer("a", "late", "completed"),
			answer("b", "draft", "streaming"),
			question("c"),
			answer("c", "stopped", "interrupted"),
			question("d"),
			answer("d", "last", "completed"),
		]);

		assert_eq!(result.len(), 4);
		assert_eq!(result[0].reply, Some(("main".into(), "a".into(), "first".into())));
		assert!(result[1].reply.is_none());
		assert!(result[2].reply.is_none());
		assert_eq!(result[3].reply, Some(("main".into(), "d".into(), "last".into())));
	}

	#[test]
	fn replacing_then_closing_a_reader_never_leaves_an_old_action_available() {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(480.), prelude::px(360.)));

		core.mount_root(&Root::new::<ReadersFixture>(|| ()));

		let first = core.commit().expect("first reader");
		let next = first
			.items
			.iter()
			.find_map(|item| match item {
				MountItem::ViewProps { id, props }
					if props.accessibility.label.as_deref() == Some("Navigate") =>
					Some(*id),
				_ => None,
			})
			.unwrap();

		for expected in ["1 second", "2 second", "3 empty"] {
			assert!(core.component_event(next, EventKind::Press, &EventPayload::None));

			let update = core.commit().expect("reader changed");

			assert!(
				update
					.items
					.iter()
					.any(|item| matches!(item,MountItem::Text{text,..} if text.text==expected)),
				"{expected}"
			);
		}
	}

	#[test]
	fn a_dense_rail_preserves_both_ends_and_each_visible_tick_round_trips() {
		for (count, n) in [(1, 1), (2, 2), (12, 12), (95, 24), (1_400, 62)] {
			assert_eq!(rail::project(0, n, count), 0);
			assert_eq!(rail::project(n - 1, n, count), count - 1);

			for i in 0..n {
				let mark = rail::project(i, n, count);

				assert_eq!(rail::project(mark, count, n), i);
			}
		}
	}

	#[test]
	fn focus_respects_a_clicked_question_sharing_the_last_viewport() {
		let range = Some((5, 9));

		assert_eq!(rail::focus(None, Some(8), false), None);
		assert_eq!(rail::focus(range, None, true), Some(5));
		assert_eq!(rail::focus(range, None, false), Some(9));
		assert_eq!(rail::focus(range, Some(8), false), Some(8));
		assert_eq!(rail::focus(range, Some(3), true), Some(5));
	}

	#[test]
	fn the_latest_button_makes_room_only_while_visible() {
		fn height<const AWAY: bool>() -> f32 {
			let mut core =
				Core::new(ApproxTextEngine, prelude::size(prelude::px(480.), prelude::px(300.)));

			core.mount_root(&Root::new::<ReaderFixture<AWAY>>(|| ()));

			let batch = core.commit().expect("reading area");
			let reader = batch
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::ViewProps { id, props }
						if props.accessibility.label.as_deref() == Some("Reading area") =>
						Some(*id),
					_ => None,
				})
				.expect("reader");

			batch
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::Frame { id, frame } if *id == reader => Some(frame.size.height.0),
					_ => None,
				})
				.expect("bounds")
		}

		assert_eq!(height::<false>(), 300.);
		assert_eq!(height::<true>(), 300. - LATEST_CLEARANCE);
	}

	#[test]
	fn tall_answers_and_multiple_visible_questions_keep_their_ticks() {
		let questions = [2, 5, 8].map(|row| Mark { row, title: String::new(), reply: None });

		assert_eq!(rail::highlight(&questions, Some((0, 1))), None);
		assert_eq!(rail::highlight(&questions, Some((0, 3))), Some((0, 0)));
		assert_eq!(rail::highlight(&questions, Some((4, 7))), Some((0, 1)));
		assert_eq!(rail::highlight(&questions, Some((6, 7))), Some((1, 1)));
		assert_eq!(rail::highlight(&questions, Some((10, 15))), Some((2, 2)));
		assert_eq!(rail::highlight(&questions, None), None);
	}

	#[test]
	fn hover_only_magnifies_close_neighbours() {
		assert_eq!(rail::influence(0, None), 0.);
		assert_eq!(rail::influence(2, Some(2.)), 1.);
		assert_eq!(rail::influence(1, Some(2.)), rail::influence(3, Some(2.)));
		assert_eq!(rail::influence(5, Some(2.)), 0.);
		assert_eq!(rail::influence(1, Some(1.5)), rail::influence(2, Some(1.5)));
	}

	#[test]
	fn dragging_the_rail_covers_the_whole_transcript_without_overscroll() {
		assert_eq!(super::scrub_offset(-2., 120., 720.), 0.);
		assert_eq!(super::scrub_offset(60., 120., 720.), 360.);
		assert_eq!(super::scrub_offset(128., 120., 720.), 720.);
		assert_eq!(super::scrub_offset(64., 0., 0.), 0.);
	}
}
