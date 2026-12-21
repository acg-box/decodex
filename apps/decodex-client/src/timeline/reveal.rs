//! The transcript measures its real content. The list follows the visible edge of a
//! reveal, so a line wrap or an expanded tool can never move it by a full row at once.
use std::{rc::Rc, time::Instant};

use nsh_core::{
	element::{LayoutCurve, LayoutTransition},
	prelude::{
		Bounds, Element, Interactive, IntoElement, Memo, ParentElement, Points, Signal, Styled,
		View, auto, cleanup, computed, effect, element_ref, next_frame, px, signal, spawn, stored,
		view, when,
	},
};

use super::{
	model::{Item, Kind},
	pacing::TextReveal,
	transition::Track,
};
use crate::{motion, settings::reduced_motion};

pub(super) fn disclosure(
	open: Memo<bool>,
	closing: Option<Memo<f32>>,
	body: impl Fn() -> View + 'static,
) -> View {
	let fraction = motion::extent(move || if open.get() { 1. } else { 0. }, 200.);
	let visible = move || fraction.get().max(closing.map_or(0., |phase| 1. - phase.get()));
	let mounted = computed(move || open.get() || visible() > 0.);
	let region = element_ref();
	let previous = stored(fraction.get_untracked());
	effect(move || {
		let current = fraction.get();
		if current > previous.replace(current) {
			// A scoped reveal tells the list to hold the clicked header, even
			// at the end. The measured clip already interpolates each frame.
			region.animate_layout(LayoutTransition::new(LayoutCurve::Linear, 0.));
		}
	});
	clip(visible, when(mounted, body)).element_ref(&region)
}

pub(super) fn clip(fraction: impl Fn() -> f32 + Copy + 'static, body: impl IntoElement) -> View {
	let natural = signal(0_f32);
	view()
		.w_full()
		.min_w_0()
		.flex_none()
		.overflow_hidden()
		.h(move || if fraction() >= 1. { auto() } else { px(natural.get() * fraction()).into() })
		.opacity(fraction)
		.child(
			view()
				.w_full()
				.min_w_0()
				.flex_none()
				.on_layout(move |bounds: &Bounds<Points>| natural.set(bounds.size.height.0))
				.child(body),
		)
}

#[derive(Clone, Copy)]
pub(super) enum Start {
	Caption,
	Reply,
	Resume,
}

/// A clock belongs to one mounted message. It only wakes on receipt of text or
/// while the visible prefix trails that text. Saved messages need no frame clock.
pub(super) fn prefix(value: impl Fn() -> (String, bool) + 'static, start: Start) -> Signal<usize> {
	let shown = signal(0);
	let clock = stored(None::<TextReveal>);
	effect(move || {
		let (text, complete) = value();
		let now = Instant::now();
		if reduced_motion() {
			clock.replace(Some(TextReveal::output(&text, true, now)));
			shown.set(text.len());
			return;
		}
		let sample = move |at| {
			clock.with(|clock| {
				let reveal = clock.get_or_insert_with(|| match start {
					Start::Caption => TextReveal::new(now),
					Start::Reply => TextReveal::output(&text, complete, now),
					Start::Resume => TextReveal::output(&text, true, now),
				});
				let (end, moving) = reveal.sample(&text, at);
				if complete {
					reveal.finish(at);
				}
				shown.set(end);
				moving
			})
		};
		if sample(now) {
			spawn(async move { while sample(next_frame().await) {} });
		}
	});
	shown
}

pub(super) fn reply(item: Memo<Rc<Item>>, client: crate::Client, track: Track) -> View {
	let initial = item.get_untracked();
	if !initial.streaming && (initial.kind != Kind::Answer || initial.metrics.is_some()) {
		return view().child(super::rich_text::live_response(
			move || item.with(|i| i.text.clone()),
			move || item.with(|i| i.streaming),
			client,
		));
	}
	let start = if !initial.streaming || track.resumed(&initial.key) {
		Start::Resume
	} else {
		Start::Reply
	};
	let end = prefix(move || item.with(|i| (i.text.clone(), !i.streaming)), start);
	let streaming = computed(move || item.with(|i| i.streaming || end.get() < i.text.len()));
	let output = super::rich_text::live_response(
		move || item.with(|i| i.text.get(..end.get()).unwrap_or(&i.text).to_owned()),
		move || streaming.get(),
		client,
	);
	let size = signal((0_f32, 0_f32, false));
	let height =
		motion::dimension(move || size.get().1, move || if size.get().2 { 200. } else { 0. });
	if initial.kind == Kind::Answer {
		let key = initial.key.clone();
		let clear = move || {
			if track.waiting.try_get().flatten().as_ref() == Some(&key) {
				track.waiting.set(None);
			}
		};
		cleanup(clear.clone());
		effect(move || {
			if streaming.get() || height.get() != size.get().1 {
				track.waiting.set(Some(initial.key.clone()));
			} else {
				clear();
			}
		});
	}
	view()
		.w_full()
		.min_w_0()
		.flex_none()
		.overflow_hidden()
		// At rest keep the measured height. Returning to auto here would expose
		// a newly wrapped line for one full frame before on_layout can retarget.
		.h(move || if size.get().0 <= 0. { auto() } else { px(height.get()).into() })
		.child(
			view()
				.w_full()
				.min_w_0()
				.flex_none()
				.on_layout(move |bounds: &Bounds<Points>| {
					let width = bounds.size.width.0;
					let (prior, _, _) = size.get_untracked();
					size.set((
						width,
						bounds.size.height.0,
						prior > 0. && (prior - width).abs() < 0.5,
					));
				})
				.child(output),
		)
}

#[cfg(test)]
mod tests {
	use nsh_core::{ApproxTextEngine, Core, MountItem, element::Root, prelude::*};
	use std::time::{Duration, Instant};

	#[test]
	fn an_opening_disclosure_keeps_the_natural_inner_height_until_it_reverses() {
		struct Probe;
		impl Component for Probe {
			type Event = NoEvent;
			type Props = ();

			fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
				let open = signal(false);
				list(1usize, move |_| {
					view()
						.child(
							view()
								.label("toggle")
								.h(px(24.))
								.on_press(move || open.update(|open| *open = !*open)),
						)
						.child(
							super::disclosure(computed(move || open.get()), None, || {
								view().h(px(88.)).label("tool")
							})
							.label("clip"),
						)
				})
				.flex_1()
				.estimated_item_size(px(24.))
				.initial_scroll_at_end()
				.follow_end(px(24.))
			}
		}
		let mut core = Core::new(ApproxTextEngine, size(px(360.), px(24.)));
		core.mount_root(&Root::new::<Probe>(|| ()));
		let first = core.commit().expect("render disclosure");
		let control = |name: &str| {
			first
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::ViewProps { id, props }
						if props.accessibility.label.as_deref() == Some(name) =>
						Some(*id),
					_ => None,
				})
				.expect("named control")
		};
		let toggle = control("toggle");
		let clip = control("clip");
		let height = |batch: &nsh_core::MountBatch| {
			batch.items.iter().find_map(|item| match item {
				MountItem::Frame { id, frame } if *id == clip => Some(frame.size.height.0),
				_ => None,
			})
		};
		assert_eq!(height(&first).unwrap_or_default(), 0.);
		assert!(core.component_event(toggle, EventKind::Press, &EventPayload::None));
		let opened = core.commit().expect("mount tool");
		let mut measured = false;
		for batch in [&first, &opened] {
			for item in &batch.items {
				if let MountItem::Frame { id, frame } = item
					&& (frame.size.height.0 - 88.).abs() < 0.5
				{
					measured |=
						core.component_event(*id, EventKind::Layout, &EventPayload::Layout(*frame));
				}
			}
		}
		assert!(measured, "a clipped row must report its intrinsic size");
		core.commit();
		core.run_component_tasks();
		let start = Instant::now();
		core.run_frame(start + Duration::from_millis(50));
		core.run_component_tasks();
		let opening = core.commit().expect("opening frame");
		let partially_open = height(&opening).expect("first extent");
		assert!(partially_open > 0. && partially_open < 88.);
		assert!(
			!opening.items.iter().any(|item| matches!(item, MountItem::ScrollBy{dy,..} if dy.0>0.)),
			"opening a tool must not scroll its header out of view"
		);
		assert!(core.component_event(toggle, EventKind::Press, &EventPayload::None));
		core.commit();
		core.run_component_tasks();
		core.run_frame(start + Duration::from_millis(90));
		core.run_component_tasks();
		let closing = height(&core.commit().expect("closing frame")).expect("closing extent");
		assert!(closing > 0. && closing < partially_open);
		core.run_frame(start + Duration::from_millis(320));
		core.run_component_tasks();
		assert_eq!(height(&core.commit().expect("closed")), Some(0.));
	}
}
