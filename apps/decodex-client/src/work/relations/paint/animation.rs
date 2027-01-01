//! Share a display clock across the visible portraits and calls.
use std::{
	cell::Cell,
	collections::BTreeMap,
	time::{Duration, Instant},
};

use nsh_core::prelude::{
	self, IntoElement, Memo, Painter, ParentElement as _, PointerEvents, Signal, Styled as _, View,
	view,
};

use crate::{
	cloudlet::{self, Actor, ColorScheme, Drawing, State},
	settings,
	work::relations::paint::{self, LINE, Sheet, Stage, card::PORTRAIT_WIDTH, connections},
};

#[derive(Clone, PartialEq)]
struct Portrait {
	key: String,
	actor: Actor,
	origin: [f32; 2],
	edge: f32,
	density: f32,
	opacity: f32,
}

pub(super) fn layers(stage: Stage, sheet: Memo<Sheet>) -> (View, impl IntoElement) {
	let sprites = prelude::computed(move || portraits(stage, sheet.get()));
	let routes = prelude::computed(move || connections::draw(stage, sheet.get()));
	let clock = clock(stage, sprites, routes);

	(connections::layers(routes, sheet, clock), actors(stage, sprites, clock))
}

fn portraits(stage: Stage, sheet: Sheet) -> Vec<Portrait> {
	let graph = stage.picture.get().0;
	let density = prelude::pixel_ratio().max(1.);
	let layout = graph.layout.on_display(density);

	if layout.points() {
		return Vec::new();
	}

	let c = sheet.projection();
	let (w, h) = sheet.size();
	let width = layout.spacing(PORTRAIT_WIDTH);

	stage.actors.with(|actors| {
		graph
			.nodes
			.iter()
			.filter_map(|node| {
				let actor = *actors.get(&node.key)?;
				let (a, b) = layout.header_origin(node.activity.height / LINE);
				let x = (node.x + a) * c.zoom + c.pan.0;
				let y = (node.y + b) * c.zoom + c.pan.1;

				if x + width < 0. || x > w || y > h || y + width < 0. {
					return None;
				}

				Some(Portrait {
					key: node.key.clone(),
					actor,
					origin: [layout.pixel(x), layout.pixel(y)],
					edge: width * 0.8,
					density,
					opacity: layout.content_opacity(),
				})
			})
			.collect()
	})
}

// A wheel does not tell us when a gesture ends. Follow the display clock,
// and keep single zoom steps out of the continuous case. NSH cancels the
// pending waits each time this effect runs again.
fn scaling(zoom: Memo<f32>) -> Signal<bool> {
	let first = Cell::new(true);
	let pending = prelude::stored(false);
	let scaling = prelude::signal(false);

	prelude::effect(move || {
		let _ = zoom.get();

		if first.replace(false) {
			return;
		}

		scaling.set(pending.replace(true));

		prelude::spawn(async move {
			prelude::next_frame().await;
			prelude::next_frame().await;

			pending.replace(false);
			scaling.set(false);
		});
	});

	scaling
}

fn actors(stage: Stage, sprites: Memo<Vec<Portrait>>, time: Signal<Instant>) -> impl IntoElement {
	let reduced = prelude::computed(settings::reduced_motion);
	let travel = prelude::computed(move || stage.travel.with(|t| t.as_ref().map(|m| m.start)));
	let sample = move |p: &Portrait, _index: usize| {
		let now = time.get();

		// Sample one visible portrait per update, independent of the number on screen.
		#[cfg(feature = "desktop-benchmark")]
		if _index == 0 {
			crate::workspace::benchmark::refresh::Probe::Actors.updated();
		}

		if let Some(at) = travel.get() {
			(State::Hopping, now.saturating_duration_since(at).as_secs_f32())
		} else {
			p.actor.sample(now, reduced.get())
		}
	};
	// A layout transition moves all the actors. A continuous zoom or the
	// overview fade also changes their pixels. Share one drawing while that
	// lasts, then let NSH move the pieces of each portrait independently.
	let zooming = scaling(prelude::computed(move || stage.camera.get().zoom));
	let together = prelude::computed(move || {
		zooming.get() || travel.with(Option::is_some) || stage.picture.with(|f| f.0.layout.moving)
	});

	prelude::when(together, move || {
		prelude::dynamic(move || {
			let theme = ColorScheme::current();
			let drawings = prelude::stored(BTreeMap::new());

			paint::layer(move || {
				let mut canvas = Painter::new();

				drawings.with(|drawings| {
					sprites.with(|visible| {
						for (index, p) in visible.iter().enumerate() {
							let art = drawings
								.entry(p.key.clone())
								.or_insert_with(|| Drawing::new(&p.key, theme));

							art.draw(
								&mut canvas,
								p.origin,
								p.edge,
								sample(p, index),
								p.opacity,
								p.density,
							);
						}
					})
				});

				canvas
			})
		})
	})
	.otherwise(move || {
		prelude::each(
			move || sprites.get(),
			|p| p.key.clone(),
			move |item, index| {
				let key = item.with_untracked(|p| p.key.clone());
				let size = prelude::computed(move || item.with(|p| (p.edge, p.density)));
				let opacity = prelude::computed(move || item.with(|p| p.opacity));
				let frame =
					prelude::computed(move || item.with(|p| sample(p, index.get_untracked())));

				view()
					.absolute()
					.top(prelude::px(0.))
					.left(prelude::px(0.))
					.w(move || prelude::px(size.get().0 * 1.25))
					.h(move || prelude::px(size.get().0))
					.translate_x(move || prelude::px(item.with(|p| p.origin[0])))
					.translate_y(move || prelude::px(item.with(|p| p.origin[1])))
					.pointer_events(PointerEvents::None)
					.child(cloudlet::graph_portrait(key, size, opacity, frame))
			},
		)
	})
}

fn clock(
	stage: Stage,
	sprites: Memo<Vec<Portrait>>,
	routes: Memo<connections::Ink>,
) -> Signal<Instant> {
	let time = prelude::signal(Instant::now());
	let demand = prelude::computed(move || {
		if !stage.client.visible.get() || settings::reduced_motion() {
			return None;
		}
		if routes.with(connections::Ink::moving) {
			return Some(true);
		}
		if sprites.with(Vec::is_empty) {
			return None;
		}

		Some(
			stage.travel.with(Option::is_some)
				|| stage.source.with(|s| s.rows.iter().any(|r| r.status == "Running")),
		)
	});

	prelude::effect(move || {
		let Some(active) = demand.get() else { return };

		prelude::spawn(async move {
			loop {
				if !active {
					prelude::timer(Duration::from_millis(42)).await;
				}

				let now = prelude::next_frame().await;

				#[cfg(feature = "desktop-benchmark")]
				crate::workspace::benchmark::refresh::Probe::Actors.frame(now);
				time.set(now);
			}
		});
	});

	time
}

#[cfg(test)]
mod tests {
	use std::time::Instant;

	use nsh_core::{
		ApproxTextEngine, Core, MountItem,
		element::Root,
		prelude::{
			self, Accessible as _, Component, EventKind, EventPayload, Interactive as _,
			IntoElement, NoEvent, ParentElement as _, Scope, view,
		},
	};

	struct Zoom;
	impl Component for Zoom {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let zoom = prelude::signal(1.);
			let scaling = super::scaling(prelude::computed(move || zoom.get()));

			view()
				.label("Zoom")
				.on_press(move || zoom.update(|z| *z -= 0.05))
				.child(prelude::text(move || if scaling.get() { "Together" } else { "Pieces" }))
		}
	}

	#[test]
	fn repeated_zoom_steps_share_one_drawing_until_two_quiet_frames() {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(80.), prelude::px(64.)));

		core.mount_root(&Root::new::<Zoom>(|| ()));

		let first = core.commit().unwrap();
		let zoom = first
			.items
			.iter()
			.find_map(|item| match item {
				MountItem::ViewProps { id, props, .. }
					if props.accessibility.label.as_deref() == Some("Zoom") =>
					Some(*id),
				_ => None,
			})
			.unwrap();
		let changed = |core: &mut Core<ApproxTextEngine>| {
			core.run_component_tasks();

			core.commit().and_then(|batch| {
				batch.items.into_iter().find_map(|item| match item {
					MountItem::Text { text, .. } => Some(text.text.to_string()),
					_ => None,
				})
			})
		};
		let tick = |core: &mut Core<ApproxTextEngine>| {
			core.run_component_tasks();
			core.run_frame(Instant::now());

			changed(core)
		};
		let step = |core: &mut Core<ApproxTextEngine>| {
			assert!(core.component_event(zoom, EventKind::Press, &EventPayload::None));

			changed(core)
		};

		assert!(!core.wants_frame());
		assert_eq!(step(&mut core), None);
		assert_eq!(tick(&mut core), None);
		assert_eq!(step(&mut core).as_deref(), Some("Together"));

		for _ in 0..4 {
			assert_eq!(tick(&mut core), None);
			assert_eq!(step(&mut core), None);
		}

		assert_eq!(tick(&mut core), None);
		assert_eq!(tick(&mut core).as_deref(), Some("Pieces"));
		assert!(!core.wants_frame());
	}
}
