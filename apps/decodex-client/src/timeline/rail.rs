//! Jump among questions in the loaded transcript. A single native hover
//! surface stays mounted while the reader moves between adjacent ticks.
use super::{Body, Kind, Row, activity::Status, metrics};
use crate::{
	material,
	motion::extent,
	settings::{self, accent, ink, muted, reduced_motion},
};
use nsh_core::prelude::{
	AccessibilityRole, Accessible, Element, ElementRef, FontWeight, HintReason, Interactive,
	IntoElement, Memo, MouseEvent, ParentElement, Percentage, Placement, PointerEvents, Signal,
	Styled, View, computed, dynamic, element_ref, next_frame, overlay, px, rgb, rgba, signal,
	spawn, text, view, when,
};
use std::{rc::Rc, time::Instant};

type Range = Option<(usize, usize)>;

#[derive(Clone, PartialEq)]
struct Mark {
	row: usize,
	title: String,
}

fn marks(rows: &[Rc<Row>]) -> Vec<Mark> {
	rows.iter()
		.enumerate()
		.filter_map(|(row, entry)| {
			let Body::Message(item) = &entry.body else { return None };
			if item.kind != Kind::User {
				return None;
			}
			let question = if item.text.trim().is_empty() {
				item.attachments.first().map_or("Message", String::as_str)
			} else {
				item.text.trim()
			};
			Some(Mark { row, title: excerpt(question) })
		})
		.collect()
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

fn influence(index: usize, hover: Option<usize>) -> f32 {
	hover.map_or(0., |pos| (1. - index.abs_diff(pos) as f32 / 3.).max(0.).powi(2))
}

const LATEST_SIZE: f32 = 28.;
const LATEST_INSET: f32 = 8.;
pub(super) const LATEST_CLEARANCE: f32 = LATEST_SIZE + 2. * LATEST_INSET;

/// Mount the material only while it is visible. The working indicator owns its frame loop.
pub(super) fn latest(
	offset: Memo<f32>,
	target: ElementRef,
	away: Signal<bool>,
	busy: Memo<Option<Status>>,
) -> impl IntoElement {
	let working = computed(move || busy.get().is_some_and(Status::sweeps));
	let opacity = extent(move || if away.get() { 1. } else { 0. }, 200.);
	let progress = extent(move || if working.get() { 1. } else { 0. }, 200.);
	// Keep the centered glass button in its own space. Let the list reclaim
	// the space as the button fades out at the end of the conversation.
	view().flex_none().h(move || px(LATEST_CLEARANCE * opacity.get())).child(when(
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
				.translate_x(move || px(-offset.get() / 2.))
				.absolute()
				.self_center()
				.bottom(px(LATEST_INSET))
				.w(move || px(LATEST_SIZE * (1. + progress.get())))
				.h(px(LATEST_SIZE))
				.rounded(px(LATEST_SIZE / 2.))
				.opacity(opacity)
				.on_press(move || target.scroll_to_end(!reduced_motion()));
			material(surface, settings::overlay_material(), settings::overlay_clear_glass())
				.child(when(
					move || progress.get() > 0.001,
					move || {
						view()
							.w(move || px(18. * progress.get()))
							.overflow_hidden()
							.opacity(progress)
							.child(dynamic(dots))
					},
				))
				.child(crate::icon("arrow-down", 14., ink))
		},
	))
}

fn dots() -> View {
	let phase = signal(0.);
	let reduced = reduced_motion();
	if !reduced {
		let started = Instant::now();
		spawn(async move {
			loop {
				let elapsed = next_frame().await.saturating_duration_since(started);
				phase.set(elapsed.as_secs_f32() * 4.);
			}
		});
	}
	view().flex_row().items_center().gap(px(2.)).children((0..3).map(move |index| {
		view().flex_none().size(px(3.)).rounded_full().bg(|| rgb(accent())).opacity(move || {
			if reduced {
				1.
			} else {
				0.35 + 0.65 * ((phase.get() - index as f32 * 0.7).sin() + 1.) / 2.
			}
		})
	}))
}

pub(super) fn navigation(
	rows: Memo<Vec<Rc<Row>>>,
	visible: Signal<Range>,
	busy: Memo<Option<Status>>,
	target: ElementRef,
) -> impl IntoElement {
	let questions = computed(move || rows.with(|items| marks(items)));
	let range = computed(move || questions.with(|items| highlight(items, visible.get())));
	let active = computed(move || busy.get().is_some());
	let hover = signal(None::<usize>);
	let showing = signal(false);
	dynamic(move || {
		let items = questions.get();
		let count = items.len();
		if count < 2 {
			return view().absolute().size(px(0.));
		}
		let anchor = element_ref();
		let ticks = view()
			.element_ref(&anchor)
			.test_id("conversation-history-ticks")
			.w_full()
			.min_h_0()
			.h(px(count as f32 * 11.))
			.on_mouse_leave(move |_: &MouseEvent| hover.set(None))
			.children(items.into_iter().enumerate().map(move |(index, mark)| {
				let visible = move || range.get().is_some_and(|(a, b)| (a..=b).contains(&index));
				let strength = move || influence(index, hover.get());
				let row = mark.row;
				view()
					.flex_1()
					.min_h_0()
					.max_h(px(11.))
					.items_center()
					.justify_center()
					.focusable(true)
					.role(AccessibilityRole::Button)
					.cursor_pointer()
					.label(format!("Jump to: {}", mark.title))
					.focus_visible(|s| s.bg(rgba(0x719bdf60)))
					.on_mouse_enter(move |_: &MouseEvent| hover.set(Some(index)))
					.on_press(move || {
						showing.set(false);
						target.scroll_to_index(
							row as u32,
							Percentage(0.),
							px(0.),
							!reduced_motion(),
						);
					})
					.child(
						view()
							.w(px(7.))
							.h(px(2.))
							.flex_none()
							.bg(move || {
								rgb(if index + 1 == count && active.get() {
									accent()
								} else {
									ink()
								})
							})
							.opacity(move || if visible() { 1_f32 } else { 0.4 })
							.transition_all()
							.duration(|| if reduced_motion() { 0. } else { 180_f32 })
							.ease_out()
							.scale_x(move || 1. + strength())
							.scale_y(move || 1. + strength() / 2.)
							.pointer_events(PointerEvents::None),
					)
			}));
		view()
			.absolute()
			.top(px(36.))
			.bottom(px(0.))
			.right(px(-4.))
			.w(px(16.))
			.pb(px(16.))
			.justify_center()
			.test_id("conversation-history-rail")
			.child(ticks)
			.child(
				overlay()
					.anchor(&anchor)
					.placement(Placement::Left)
					.margin(px(8.))
					.offset(px(6.))
					.hint(crate::motion::HOVER_DELAY)
					.pointer_events(PointerEvents::None)
					.on_hint_show(move |_: &HintReason| showing.set(true))
					.on_hint_hide(move |_: &HintReason| showing.set(false))
					.child(when(showing, move || {
						dynamic(move || {
							let Some(pos) = hover.get() else { return view() };
							questions.with(|marks| {
								let Some(mark) = marks.get(pos) else { return view() };
								rows.with(|items| {
									let end = marks.get(pos + 1).map_or(items.len(), |m| m.row);
									preview(mark, &items[mark.row..end])
								})
							})
						})
					})),
			)
	})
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
	let mut card = crate::workspace::material(
		view().test_id("history-hover-preview").w(px(320.)).rounded(px(12.)).p(px(10.)).shadow_sm(),
		crate::settings::Material::Thin,
		false,
	)
	.text_size(px(12.))
	.line_height(px(18.))
	.text_color(|| rgb(ink()))
	.child(text(mark.title.clone()).number_of_lines(2).font_weight(FontWeight::MEDIUM));
	if let Some(answer) = answer
		&& !answer.text.trim().is_empty()
	{
		let plain =
			nsh_base::text_view::Parser::new().markdown(&excerpt(&answer.text)).plain_text();
		card = card
			.child(view().h(px(0.5)).my(px(7.)).bg(rgb(muted()).alpha(0.35)))
			.child(text(plain).number_of_lines(3));
	}
	card.child(metrics::preview(result, steps))
}

#[cfg(test)]
mod tests {
	use super::*;
	#[test]
	fn the_latest_button_makes_room_only_while_visible() {
		use nsh_core::{ApproxTextEngine, Core, MountItem, element::Root, prelude::*};
		struct Reader<const AWAY: bool>;
		impl<const AWAY: bool> Component for Reader<AWAY> {
			type Event = NoEvent;
			type Props = ();

			fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
				let list = element_ref();
				view()
					.flex_1()
					.child(view().flex_1().element_ref(&list).label("Reading area"))
					.child(super::latest(computed(|| 0.), list, signal(AWAY), computed(|| None)))
			}
		}
		fn height<const AWAY: bool>() -> f32 {
			let mut core = Core::new(ApproxTextEngine, size(px(480.), px(300.)));
			core.mount_root(&Root::new::<Reader<AWAY>>(|| ()));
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
		let questions = [2, 5, 8].map(|row| Mark { row, title: String::new() });
		assert_eq!(highlight(&questions, Some((0, 1))), None);
		assert_eq!(highlight(&questions, Some((0, 3))), Some((0, 0)));
		assert_eq!(highlight(&questions, Some((4, 7))), Some((0, 1)));
		assert_eq!(highlight(&questions, Some((6, 7))), Some((1, 1)));
		assert_eq!(highlight(&questions, Some((10, 15))), Some((2, 2)));
		assert_eq!(highlight(&questions, None), None);
	}
	#[test]
	fn hover_only_magnifies_close_neighbours() {
		assert_eq!(influence(0, None), 0.);
		assert_eq!(influence(2, Some(2)), 1.);
		assert_eq!(influence(1, Some(2)), influence(3, Some(2)));
		assert_eq!(influence(5, Some(2)), 0.);
	}
}
