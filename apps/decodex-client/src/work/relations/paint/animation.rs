//! Share a display clock across the visible portraits and calls.
use super::{LINE, Sheet, Stage, card, connections, layer};
use crate::{
	cloudlet::{Actor, ColorScheme, Drawing, State, graph_portrait},
	settings,
};
use nsh_core::prelude::{
	IntoElement, Memo, Painter, ParentElement, PointerEvents, Signal, Styled, View, computed,
	dynamic, each, effect, next_frame, pixel_ratio, px, signal, spawn, stored, timer, view, when,
};
use std::{
	cell::Cell,
	collections::BTreeMap,
	time::{Duration, Instant},
};

pub(super) fn layers(stage: Stage, sheet: Memo<Sheet>) -> (View, impl IntoElement) {
	let sprites = computed(move || portraits(stage, sheet.get()));
	let routes = computed(move || connections::draw(stage, sheet.get()));
	let clock = clock(stage, sprites, routes);
	(connections::layers(routes, sheet, clock), actors(stage, sprites, clock))
}

#[derive(Clone, PartialEq)]
struct Portrait {
	key: String,
	actor: Actor,
	origin: [f32; 2],
	edge: f32,
	density: f32,
	opacity: f32,
}

fn portraits(stage: Stage, sheet: Sheet) -> Vec<Portrait> {
	let graph = stage.picture.get().0;
	let density = pixel_ratio().max(1.);
	let layout = graph.layout.on_display(density);
	if layout.points() {
		return Vec::new();
	}
	let c = sheet.projection();
	let (w, h) = sheet.size();
	let width = layout.spacing(card::PORTRAIT_WIDTH);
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
	let pending = stored(false);
	let scaling = signal(false);
	effect(move || {
		let _ = zoom.get();
		if first.replace(false) {
			return;
		}
		scaling.set(pending.replace(true));
		spawn(async move {
			next_frame().await;
			next_frame().await;
			pending.replace(false);
			scaling.set(false);
		});
	});
	scaling
}

fn actors(stage: Stage, sprites: Memo<Vec<Portrait>>, time: Signal<Instant>) -> impl IntoElement {
	let reduced = computed(settings::reduced_motion);
	let travel = computed(move || stage.travel.with(|t| t.as_ref().map(|m| m.start)));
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
	let zooming = scaling(computed(move || stage.camera.get().zoom));
	let together = computed(move || {
		zooming.get() || travel.with(Option::is_some) || stage.picture.with(|f| f.0.layout.moving)
	});
	when(together, move || {
		dynamic(move || {
			let theme = ColorScheme::current();
			let drawings = stored(BTreeMap::new());
			layer(move || {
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
		each(
			move || sprites.get(),
			|p| p.key.clone(),
			move |item, index| {
				let key = item.with_untracked(|p| p.key.clone());
				let size = computed(move || item.with(|p| (p.edge, p.density)));
				let opacity = computed(move || item.with(|p| p.opacity));
				let frame = computed(move || item.with(|p| sample(p, index.get_untracked())));
				view()
					.absolute()
					.top(px(0.))
					.left(px(0.))
					.w(move || px(size.get().0 * 1.25))
					.h(move || px(size.get().0))
					.translate_x(move || px(item.with(|p| p.origin[0])))
					.translate_y(move || px(item.with(|p| p.origin[1])))
					.pointer_events(PointerEvents::None)
					.child(graph_portrait(key, size, opacity, frame))
			},
		)
	})
}

fn clock(
	stage: Stage,
	sprites: Memo<Vec<Portrait>>,
	routes: Memo<connections::Ink>,
) -> Signal<Instant> {
	let time = signal(Instant::now());
	let demand = computed(move || {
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
	effect(move || {
		let Some(active) = demand.get() else { return };
		spawn(async move {
			loop {
				if !active {
					timer(Duration::from_millis(42)).await;
				}
				let now = next_frame().await;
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
	use nsh_core::{ApproxTextEngine, Core, MountItem, element::Root, prelude::*};
	use std::time::Instant;

	struct Zoom;
	impl Component for Zoom {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let zoom = signal(1.);
			let scaling = super::scaling(computed(move || zoom.get()));
			view()
				.label("Zoom")
				.on_press(move || zoom.update(|z| *z -= 0.05))
				.child(text(move || if scaling.get() { "Together" } else { "Pieces" }))
		}
	}

	#[test]
	fn repeated_zoom_steps_share_one_drawing_until_two_quiet_frames() {
		let mut core = Core::new(ApproxTextEngine, size(px(80.), px(64.)));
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
