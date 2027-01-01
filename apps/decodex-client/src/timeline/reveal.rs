//! The transcript measures its real content. The list follows the visible edge of a
//! reveal, so a line wrap or an expanded tool can never move it by a full row at once.
pub(super) use crate::motion::{clip, disclosure};

use std::{rc::Rc, time::Instant};

use nsh_core::prelude::{
	self, Bounds, Interactive as _, Memo, ParentElement as _, Points, Signal, Styled as _, View,
	view,
};

use crate::{
	Client, motion, settings,
	timeline::{
		find::Query,
		model::{Item, Kind},
		pacing::TextReveal,
		rich_text,
		transition::Track,
	},
};

#[derive(Clone, Copy)]
pub(super) enum Start {
	Caption,
	Reply,
	Resume,
}

/// A clock belongs to one mounted message. It only wakes on receipt of text or
/// while the visible prefix trails that text. Saved messages need no frame clock.
pub(super) fn prefix(value: impl Fn() -> (String, bool) + 'static, start: Start) -> Signal<usize> {
	let shown = prelude::signal(0);
	let clock = prelude::stored(None::<TextReveal>);

	prelude::effect(move || {
		let (text, complete) = value();
		let now = Instant::now();

		if settings::reduced_motion() {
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
			prelude::spawn(async move { while sample(prelude::next_frame().await) {} });
		}
	});

	shown
}

pub(super) fn reply(
	item: Memo<Rc<Item>>,
	client: Client,
	track: Track,
	query: Memo<Option<Query>>,
) -> View {
	let initial = item.get_untracked();

	if !initial.streaming && (initial.kind != Kind::Answer || initial.metrics.is_some()) {
		return view().child(rich_text::live_response(
			move || item.with(|i| i.text.clone()),
			move || item.with(|i| i.streaming),
			client,
			item,
			query,
		));
	}

	let start = if !initial.streaming || track.resumed(&initial.key) {
		Start::Resume
	} else {
		Start::Reply
	};
	let end = prefix(move || item.with(|i| (i.text.clone(), !i.streaming)), start);
	let streaming =
		prelude::computed(move || item.with(|i| i.streaming || end.get() < i.text.len()));
	let output = rich_text::live_response(
		move || item.with(|i| i.text.get(..end.get()).unwrap_or(&i.text).to_owned()),
		move || streaming.get(),
		client,
		item,
		query,
	);
	let size = prelude::signal((0_f32, 0_f32, false));
	let height =
		motion::dimension(move || size.get().1, move || if size.get().2 { 200. } else { 0. });

	if initial.kind == Kind::Answer {
		let key = initial.key.clone();
		let clear = move || {
			if track.waiting.try_get().flatten().as_ref() == Some(&key) {
				track.waiting.set(None);
			}
		};

		prelude::cleanup(clear.clone());
		prelude::effect(move || {
			if streaming.get() || height.get() != size.get().1 {
				track.waiting.set(Some(initial.key.clone()));
			} else {
				clear();
			}
		});
	}

	motion::reveal_mask(move || streaming.get() || height.get() != size.get().1)
		.w_full()
		.min_w_0()
		.flex_none()
		// At rest keep the measured height. Returning to auto here would expose
		// a newly wrapped line for one full frame before on_layout can retarget.
		.h(
			move || {
				if size.get().0 <= 0. { prelude::auto() } else { prelude::px(height.get()).into() }
			},
		)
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
	use std::time::{Duration, Instant};

	use nsh_core::{
		ApproxTextEngine, Core, MountItem,
		element::{ListLayout, Root},
		prelude::{
			self, Accessible as _, Component, EventKind, EventPayload, Interactive as _,
			IntoElement, NoEvent, ParentElement as _, Scope, Styled as _, view,
		},
	};

	struct ProbeFixture;
	impl Component for ProbeFixture {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let open = prelude::signal(false);

			prelude::list(1_usize, move |_| {
				view()
					.child(
						view()
							.label("toggle")
							.h(prelude::px(24.))
							.on_press(move || open.update(|open| *open = !*open)),
					)
					.child(
						super::disclosure(prelude::computed(move || open.get()), None, || {
							view().h(prelude::px(88.)).label("tool")
						})
						.label("clip"),
					)
			})
			.flex_1()
			.estimated_item_size(prelude::px(24.))
			.initial_scroll_at_end()
			.follow_end(prelude::px(24.))
		}
	}

	#[test]
	fn an_opening_disclosure_keeps_the_natural_inner_height_until_it_reverses() {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(360.), prelude::px(24.)));

		core.mount_root(&Root::new::<ProbeFixture>(|| ()));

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
