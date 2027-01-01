//! Keep each visible graph portrait's artwork in NSH. The clock moves its
//! pieces, without submitting a new drawing the size of the graph.
use nsh_core::prelude::{
	self, Element as _, IntoElement, Memo, Painter, ParentElement as _, Styled as _, view,
};

use crate::cloudlet::{self, ColorScheme, Drawing, Grid, Pixel, State, motion::Pose};

pub(crate) fn graph_portrait(
	seed: String,
	size: Memo<(f32, f32)>,
	opacity: Memo<f32>,
	frame: Memo<(State, f32)>,
) -> impl IntoElement {
	let grid = prelude::computed(move || {
		let (edge, density) = size.get();

		Grid::new(edge, density)
	});

	prelude::dynamic(move || {
		let art = Drawing::new(&seed, ColorScheme::current());
		let pose = prelude::computed(move || {
			let (state, seconds) = frame.get();

			state.pose(seconds, art.held_right)
		});
		let blink = prelude::computed(move || pose.get().blink);
		// An idle actor can blink or wave while its particles stay still.
		let particles = prelude::computed(move || {
			let (state, seconds) = frame.get();

			(state, if state.moving_particles() { seconds } else { 0. })
		});
		let mut sprite = view().absolute().inset_0();

		for (i, pixel) in art.particles.into_iter().enumerate() {
			sprite = sprite.child(particle(grid, particles, opacity, pixel, i));
		}

		sprite
			.child(piece(grid, pose, opacity, art.cloud, |p| p.cloud, None))
			.child(piece(grid, pose, opacity, art.left, |p| p.left, None))
			.child(piece(grid, pose, opacity, art.right, |p| p.right, None))
			.child(piece(grid, pose, opacity, art.eyes, Pose::eye_offset, Some(blink)))
	})
}

fn piece(
	grid: Memo<Grid>,
	pose: Memo<Pose>,
	opacity: Memo<f32>,
	pixels: Vec<Pixel>,
	position: fn(Pose) -> [f32; 2],
	blink: Option<Memo<bool>>,
) -> impl IntoElement {
	let offset = prelude::computed(move || grid.get().offset(position(pose.get())));

	prelude::dynamic(move || {
		let grid = grid.get();
		let alpha = opacity.get();
		let closed = blink.is_some_and(|b| b.get());
		let mut ink = Painter::new();

		for pixel in &pixels {
			grid.paint(&mut ink, &pixel.eye(closed), [0., 0.], 1., alpha);
		}

		prelude::canvas(ink)
			.key(format!("{}/{}/{alpha}", grid.unit, grid.density))
			.absolute()
			.inset_0()
			.translate_x(move || prelude::px(offset.get()[0]))
			.translate_y(move || prelude::px(offset.get()[1]))
	})
}

fn particle(
	grid: Memo<Grid>,
	frame: Memo<(State, f32)>,
	opacity: Memo<f32>,
	pixel: Pixel,
	index: usize,
) -> impl IntoElement {
	let shape = prelude::computed(move || {
		let (state, seconds) = frame.get();
		let grid = grid.get();
		let particle = state.particle(seconds, index);
		let origin = grid.offset(particle.offset);

		(
			grid.rect(&pixel, origin, particle.size),
			cloudlet::alpha(particle.opacity * opacity.get()),
		)
	});

	view()
		.absolute()
		.top(prelude::px(0.))
		.left(prelude::px(0.))
		.w(move || prelude::px(shape.get().0[2]))
		.h(move || prelude::px(shape.get().0[3]))
		.translate_x(move || prelude::px(shape.get().0[0]))
		.translate_y(move || prelude::px(shape.get().0[1]))
		.bg(move || prelude::rgba((pixel.color << 8) | shape.get().1))
}

#[cfg(test)]
mod tests {
	use nsh_core::{
		ApproxTextEngine, Core, MountItem,
		element::Root,
		prelude::{
			self, Accessible as _, Component, EventKind, EventPayload, Interactive as _,
			IntoElement, NoEvent, ParentElement as _, Scope, Styled as _, view,
		},
	};

	use crate::cloudlet::portrait::{self, State};

	struct Portrait;
	impl Component for Portrait {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let frame = prelude::signal((State::Idle, 0.));

			view()
				.w(prelude::px(80.))
				.h(prelude::px(64.))
				.label("Move")
				.on_press(move || {
					frame.update(|(state, t)| {
						*state = State::Working;
						*t = if *t == 0. { 0.4 } else { 2.1 };
					})
				})
				.child(portrait::graph_portrait(
					"guide".into(),
					prelude::computed(|| (64., 2.)),
					prelude::computed(|| 1.),
					prelude::computed(move || frame.get()),
				))
		}
	}

	#[test]
	fn hand_motion_reuses_the_artwork_and_a_blink_only_repaints_the_eyes() {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(80.), prelude::px(64.)));

		core.mount_root(&Root::new::<Portrait>(|| ()));

		let first = core.commit().expect("mounted portrait");
		let button = first
			.items
			.iter()
			.find_map(|item| match item {
				MountItem::ViewProps { id, props, .. }
					if props.accessibility.label.as_deref() == Some("Move") =>
					Some(*id),
				_ => None,
			})
			.expect("move");
		let layers = first
			.items
			.iter()
			.filter_map(|item| match item {
				MountItem::Canvas { id, .. } => Some(*id),
				_ => None,
			})
			.collect::<Vec<_>>();

		assert_eq!(layers.len(), 4);
		assert!(core.component_event(button, EventKind::Press, &EventPayload::None));

		let moved = core.commit().expect("hand and particle motion");

		assert!(
			moved.items.iter().any(|item| {
				matches!(item, MountItem::ViewStyle { id, .. } if !layers.contains(id))
			}),
			"the particles must resume when an idle actor starts working"
		);
		assert!(
			moved
				.items
				.iter()
				.any(|item| matches!(item, MountItem::ViewStyle { id, .. } if layers.contains(id)))
		);
		assert!(!moved.items.iter().any(|item| matches!(item, MountItem::Canvas { .. })));
		assert!(core.component_event(button, EventKind::Press, &EventPayload::None));

		let blink = core.commit().expect("blink");

		assert_eq!(
			blink.items.iter().filter(|item| matches!(item, MountItem::Canvas { .. })).count(),
			1
		);
	}
}
