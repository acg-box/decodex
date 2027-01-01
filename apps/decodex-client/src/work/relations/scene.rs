//! Geometry changes on topology, display and camera changes. Portraits keep their
//! own clocks and move independently of the graph, labels and chat.
use std::{collections::BTreeMap, rc::Rc, time::Instant};

use nsh_core::prelude::{
	self, Accessible, Bounds, Interactive, KeyEvent, Memo, MouseEvent, ParentElement, PinchEvent,
	Point, Points, PressEvent, ResponderEvent, Signal, Stored, Styled, TouchClaim, View,
	WheelEvent,
};

use crate::{
	Section,
	cloudlet::{self, Actor},
	motion, settings,
	work::{
		Record, overview,
		relations::{
			Camera, Client, Edge, GRID, Graph, Layout, MIN_DISTRIBUTION_HEIGHT, Mode, Node,
			Presentation,
			camera::Target,
			card::{MAX_ZOOM, MIN_ZOOM},
			controls,
			data::{self, Source},
			geometry::{Cache, Plan, Positions},
			links, paint, usage,
			usage::Metric,
		},
	},
	workspace,
};
use decodex_protocol::NativeAgentDto;

#[derive(Clone)]
pub(super) struct Frame(pub Rc<Graph>);
impl PartialEq for Frame {
	fn eq(&self, other: &Self) -> bool {
		Rc::ptr_eq(&self.0, &other.0)
	}
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct Preferences {
	pub mode: Mode,
	pub presentation: Presentation,
	pub legend: bool,
	pub metric: Option<Metric>,
}

// A refit can change the zoom and rerun layout during the same switch.
// Preserve the screen positions and clock across those updates.
#[derive(PartialEq)]
pub(super) struct Travel {
	pub start: Instant,
	origins: BTreeMap<String, (f32, f32)>,
}
impl Travel {
	fn new(graph: &Graph, camera: Camera, start: Instant) -> Self {
		let origins = graph
			.nodes
			.iter()
			.map(|n| {
				let (x, y) = n.connection_center();

				(n.key.clone(), (x * camera.zoom + camera.pan.0, y * camera.zoom + camera.pan.1))
			})
			.collect();

		Self { start, origins }
	}
}

#[derive(Clone, Copy)]
pub(super) struct Stage {
	pub client: Client,
	pub source: Memo<Rc<Source>>,
	pub options: Signal<Preferences>,
	pub camera: Signal<Camera>,
	pub viewport: Signal<(f32, f32)>,
	pub picture: Signal<Frame>,
	pub picked: Signal<Inspection>,
	pub hover: Signal<Option<String>>,
	pub actors: Stored<BTreeMap<String, Actor>>,
	pub travel: Signal<Option<Rc<Travel>>>,
	pub positions: Signal<Positions>,
	parked: Stored<BTreeMap<(Mode, Presentation), Positions>>,
	pub menu: Signal<bool>,
	placement: Stored<Cache>,
	layout_viewport: Stored<(f32, f32)>,
	expanded: Stored<bool>,
	fixed: Stored<bool>,
	drag: Stored<Option<Drag>>,
	zoom_anchor: Stored<Option<ZoomAnchor>>,
	frame_id: Signal<u64>,
	last_modes: Stored<Option<(Mode, Presentation)>>,
}
impl Stage {
	fn new(client: Client, source: Memo<Rc<Source>>) -> Self {
		let Arrangement {
			camera,
			requested_thread,
			viewport,
			positions,
			parked,
			layout_viewport,
			fixed,
		} = prelude::global::<Arrangement>().get_untracked();
		let empty = Graph {
			layout: Layout::new(1.),
			nodes: vec![],
			edges: vec![],
			scopes: vec![],
			paths: BTreeMap::new(),
		};
		let stage = Self {
			client,
			source,
			options: prelude::global::<Preferences>(),
			camera,
			viewport,
			picture: prelude::signal(Frame(Rc::new(empty))),
			picked: prelude::global::<Inspection>(),
			hover: prelude::signal(None),
			actors: prelude::stored(BTreeMap::new()),
			travel: prelude::signal(None),
			positions,
			parked,
			menu: prelude::signal(false),
			placement: prelude::stored(Cache::default()),
			layout_viewport,
			expanded: prelude::stored(workspace::dock_expanded()),
			fixed,
			drag: prelude::stored(None),
			zoom_anchor: prelude::stored(None),
			frame_id: prelude::signal(0),
			last_modes: prelude::stored(None),
		};

		stage.bind_layout();

		// The task list and graph share the current roster. Resolve the thread
		// once the Dock has a size, then leave subsequent camera moves alone.
		prelude::effect(move || {
			let Some(thread) = requested_thread.get() else { return };
			let (width, height) = viewport.get();

			if width < 1. || height < 1. {
				return;
			}

			requested_thread.set(None);

			let source = source.get_untracked();

			if let Some(row) = source.rows.iter().find(|r| r.thread.as_ref() == Some(&thread)) {
				stage.pick(&row.key, false);
				stage.zoom(MAX_ZOOM, None);
			}
		});

		#[cfg(feature = "desktop-benchmark")]
		crate::workspace::benchmark::refresh::on_zoom(move || stage.zoom(1., None));

		stage
	}

	fn travel(
		self,
		mut graph: Graph,
		source: Rc<Source>,
		motion: Rc<Travel>,
		presentation: Presentation,
	) {
		let stage = self;
		let target = stage.camera.get_untracked();
		let starts: Vec<_> = graph
			.nodes
			.iter()
			.map(|node| {
				let Some(&(x, y)) = motion.origins.get(&node.key) else {
					return node.navigation;
				};
				let (cx, cy) = node.connection_center();

				(
					node.x + (x - target.pan.0) / target.zoom - cx,
					node.y + (y - target.pan.1) / target.zoom - cy,
				)
			})
			.collect();
		let duration = if presentation == Presentation::Together { 0.56 } else { 0.20 };

		prelude::spawn(async move {
			let mut now = Instant::now();

			while stage.travel.with_untracked(Option::is_some) {
				let t =
					(now.saturating_duration_since(motion.start).as_secs_f32() / duration).min(1.);
				let p = 1. - (1. - t).powi(3);

				for (n, from) in graph.nodes.iter_mut().zip(&starts) {
					n.x = from.0 + (n.navigation.0 - from.0) * p;
					n.y = from.1 + (n.navigation.1 - from.1) * p;
				}

				graph.scopes.clear();
				graph.scope_bounds(&source.projects);
				stage.placement.with(|cache| cache.connect(&mut graph));
				stage.picture.set(Frame(Rc::new(graph.clone())));

				if t >= 1. {
					stage.travel.set(None);

					break;
				}

				now = prelude::next_frame().await;
			}
		});
	}

	fn bind_actors(self) {
		let stage = self;

		prelude::effect(move || {
			let source = stage.source.get();
			let now = Instant::now();

			stage.actors.with(|actors| {
				actors.retain(|key, _| source.rows.iter().any(|r| r.key == *key));

				for row in &source.rows {
					actors
						.entry(row.key.clone())
						.or_insert_with(|| Actor::new(&row.key, &row.status, now))
						.update(&row.status, now);
				}
			});
		});
	}

	fn observe_connection(self) {
		let stage = self;
		let source = stage.source;

		prelude::effect(move || {
			let current = source.get();
			let Inspection::Connection { from, to, .. } = stage.picked.get_untracked() else {
				return;
			};

			// Keep an open record list current when another reply arrives.
			// Layout, camera motion and the animation clock do not change these records.
			if let Some(edge) = current
				.edges
				.iter()
				.find(|e| (e.from == from && e.to == to) || (e.from == to && e.to == from))
			{
				let title = |key: &str| {
					current.rows.iter().find(|r| r.key == key).map_or("Agent", |r| r.title.as_str())
				};
				let updated = links::inspect(&current.edges, edge, title);

				if stage.picked.with_untracked(|last| last != &updated) {
					stage.picked.set(updated);
				}
			} else if !current.rows.is_empty() && !to.starts_with("resource:") {
				stage.picked.set(Inspection::Overview);
			}
		});
	}

	fn bind_layout(self) {
		let stage = self;
		let source = stage.source;
		let modes =
			prelude::computed(move || stage.options.with(|p| (p.mode, p.presentation, p.metric)));
		let zoom = prelude::computed(move || stage.camera.get().zoom);
		let presence = motion::extent(move || Layout::new(zoom.get()).card_presence(), 200.);

		stage.bind_actors();
		stage.observe_connection();
		stage.observe_picked_actor();

		prelude::effect(move || {
			let source = source.get();
			let viewport = stage.viewport.get();
			let (mode, presentation, metric) = modes.get();
			let positions = stage.positions.get();
			let reduced = settings::reduced_motion();
			let density = prelude::pixel_ratio();
			let text_scale = prelude::font_scale();
			// Full-size cards never use the overview fade. Do not re-run layout
			// and routing on every frame of a fade that is no longer visible.
			let weight = if Layout::new(zoom.get()).overview() { presence.get() } else { 1. };
			let _ = stage.frame_id.get();
			let _ = settings::font_family();

			if viewport.0 < 1. || viewport.1 < 1. {
				return;
			}

			prelude::untracked(move || {
				let previous = stage.picture.get_untracked();
				let prior = stage.last_modes.replace(Some((mode, presentation)));
				let changed = prior.is_some_and(|v| v != (mode, presentation));
				let gather = prior.is_some_and(|(_, p)| p != presentation);
				let camera = stage.camera.get_untracked();
				let fit = !stage.fixed.get() || stage.layout_viewport.get() == (0., 0.);

				if fit {
					stage.layout_viewport.replace(viewport);
				}

				let layout_viewport = stage.layout_viewport.get();
				let plan = Plan {
					metric,
					viewport: layout_viewport,
					mode,
					presentation,
					positions: &positions,
					density,
					text_scale,
					reduced,
				};

				if fit {
					stage.frame(&source, plan, Target::All, 1.);
				}

				let now = Instant::now();
				let graph = stage.placement.with(|cache| {
					let mut layout = Layout::new(stage.camera.get_untracked().zoom);

					if previous.0.nodes.is_empty() {
						// The default camera has never been on screen. Start the first
						// visible frame at fit, then animate changes from that frame.
						presence.set(layout.card_presence());
					} else if layout.overview() {
						layout = layout.with_presence(weight, weight != layout.card_presence());
					}

					cache.build(&source, plan, layout, now)
				});

				stage.apply_zoom_anchor(&graph);

				if changed
					&& !fit
					&& let Some(old) = stage.anchor(&previous.0, viewport, gather)
					&& let Some(new) = graph.nodes.iter().find(|n| n.key == old.key)
				{
					let mut target = camera;

					if gather {
						let from = old.connection_center();
						let to = new.connection_center();

						target.pan.0 += (from.0 - to.0) * target.zoom;
						target.pan.1 += (from.1 - to.1) * target.zoom;
					} else {
						target.center(
							(new.x + new.width() / 2., new.y + new.height() / 2.),
							viewport,
						);
					}

					stage.camera.set(target);
				}
				if reduced || previous.0.nodes.is_empty() {
					stage.travel.set(None);
				} else if changed {
					stage.travel.set(Some(Rc::new(Travel::new(&previous.0, camera, now))));
				}

				if let Some(motion) = stage.travel.get_untracked() {
					stage.travel(graph, source, motion, presentation);
				} else {
					stage.publish_graph(graph, reduced);
				}
			});
		});
	}

	fn publish_graph(self, mut graph: Graph, reduced: bool) {
		self.placement.with(|cache| cache.connect(&mut graph));

		let moving = graph.nodes.iter().any(|n| n.activity.moving);

		self.picture.set(Frame(Rc::new(graph)));

		if moving && !reduced {
			prelude::spawn(async move {
				prelude::next_frame().await;

				self.frame_id.update(|id| *id += 1);
			});
		}
	}

	fn observe_picked_actor(self) {
		prelude::effect(move || {
			let picked = self.picked.get();

			if self.fixed.get()
				&& let Some(key) = picked.actor_key()
			{
				let frame = self.picture.get_untracked();
				let viewport = self.viewport.get_untracked();

				if let Some(node) = frame.0.nodes.iter().find(|n| n.key == key) {
					self.camera.update(|c| c.reveal(node.visible_bounds(), viewport));
				}
			}
		});
	}

	fn apply_zoom_anchor(self, graph: &Graph) {
		if let Some(anchor) = self.zoom_anchor.replace(None)
			&& let Some(node) = graph.nodes.iter().find(|n| n.key == anchor.key)
		{
			self.camera.update(|camera| {
				let (x, y) = anchor.relative;

				camera.pan = (
					anchor.at.0 - (node.x + x * node.width()) * camera.zoom,
					anchor.at.1 - (node.y + y * node.height()) * camera.zoom,
				);
			});
		}
	}

	pub fn switch_layout(self, next: Mode) {
		self.switch(next, self.options.get_untracked().presentation);
	}

	pub fn switch_presentation(self, next: Presentation) {
		self.switch(self.options.get_untracked().mode, next);
	}

	fn switch(self, mode: Mode, presentation: Presentation) {
		let previous = self.options.get_untracked();
		let from = (previous.mode, previous.presentation);
		let to = (mode, presentation);

		if from == to {
			return;
		}

		// Placements are in the coordinate system of one layout and presentation.
		// A moved node must not pin a different layout to the old viewport.
		let restored = self.parked.with(|parked| {
			parked.insert(from, self.positions.get_untracked());

			parked.remove(&to).unwrap_or_default()
		});

		self.hover.set(None);
		self.drag.replace(None);
		self.zoom_anchor.replace(None);

		if previous.mode != mode {
			self.fixed.replace(false);
		}

		self.positions.set(restored);

		self.options.update(|p| {
			p.mode = mode;
			p.presentation = presentation;
		});
	}

	fn anchor(self, graph: &Graph, viewport: (f32, f32), portrait: bool) -> Option<&Node> {
		let picked = self.picked.get_untracked();
		let camera = self.camera.get_untracked();
		let distance = |n: &Node| {
			let p = if portrait {
				n.connection_center()
			} else {
				(n.x + n.width() / 2., n.y + n.height() / 2.)
			};

			(p.0 * camera.zoom + camera.pan.0 - viewport.0 / 2.)
				.hypot(p.1 * camera.zoom + camera.pan.1 - viewport.1 / 2.)
		};

		graph.nodes.iter().find(|n| n.key == picked.key()).or_else(|| {
			graph
				.nodes
				.iter()
				.filter(|n| n.row.is_some())
				.min_by(|a, b| distance(a).total_cmp(&distance(b)))
		})
	}

	fn measure(self, bounds: &Bounds<Points>) {
		let next = (bounds.size.width.0, bounds.size.height.0);
		let previous = self.viewport.get_untracked();
		let expanded = workspace::dock_expanded();
		let toggled = self.expanded.replace(expanded) != expanded;

		if previous != next && self.fixed.get() {
			// Keep the same world point at the center as the inspector, window or
			// legend changes size. Expanding the Dock follows the chosen agent.
			let graph = self.picture.get_untracked();
			let mut camera = self.camera.get_untracked();

			if toggled && let Some(node) = self.anchor(&graph.0, previous, false) {
				camera.center((node.x + node.width() / 2., node.y + node.height() / 2.), next);
			} else {
				camera.pan.0 += (next.0 - previous.0) / 2.;
				camera.pan.1 += (next.1 - previous.1) / 2.;

				if (next.0 < previous.0 || next.1 < previous.1)
					&& let Some(key) = self.picked.get_untracked().actor_key()
					&& let Some(node) = graph.0.nodes.iter().find(|n| n.key == key)
				{
					camera.reveal(node.visible_bounds(), next);
				}
			}

			self.camera.set(camera);
		}

		self.viewport.set(next);
	}

	fn frame(self, source: &Source, plan: Plan<'_>, target: Target<'_>, max_zoom: f32) {
		let mut camera = self.camera.get_untracked();
		let mut preview = Cache::default();

		camera.frame(self.viewport.get_untracked(), target, max_zoom, |layout| {
			preview.build(source, Plan { reduced: true, ..plan }, layout, Instant::now())
		});
		self.camera.set(camera);
	}

	pub fn fit(self, target: Target<'_>) {
		self.hover.set(None);
		self.travel.set(None);

		if matches!(target, Target::All) {
			// Keep fitting on the next resize or layout switch without undoing drags.
			self.fixed.replace(false);

			self.frame_id.update(|id| *id += 1);

			return;
		}

		let options = self.options.get_untracked();
		let positions = self.positions.get_untracked();

		self.manual();
		self.frame(
			&self.source.get_untracked(),
			Plan {
				mode: options.mode,
				metric: options.metric,
				presentation: options.presentation,
				positions: &positions,
				viewport: self.layout_viewport.get(),
				density: prelude::pixel_ratio(),
				text_scale: prelude::font_scale(),
				reduced: true,
			},
			target,
			if matches!(target, Target::Team(_)) { self.camera.get_untracked().zoom } else { 1. },
		);

		self.frame_id.update(|id| *id += 1);
	}

	fn manual(self) {
		self.hover.set(None);
		self.fixed.replace(true);

		if self.travel.with_untracked(Option::is_some) {
			self.travel.set(None);

			self.frame_id.update(|id| *id += 1);
		}
	}

	pub fn arrange(self) {
		self.positions.set(Positions::new());
		self.fit(Target::All);
	}

	pub fn zoom(self, next: f32, around: Option<(f32, f32)>) {
		self.manual();

		let (w, h) = self.viewport.get_untracked();
		let at = around.unwrap_or((w / 2., h / 2.));
		let old = self.camera.get_untracked();
		let picked = self.picked.get_untracked();

		if around.is_none() && !picked.key().is_empty() && next >= MAX_ZOOM {
			// The toolbar has no pointer anchor. At full size keep the selection
			// visible even when the old overview consisted of points.
			self.zoom_anchor.replace(Some(ZoomAnchor {
				key: picked.key().into(),
				at,
				relative: (0.5, 0.5),
			}));
			self.camera.update(|camera| camera.zoom_around(next, at));

			self.frame_id.update(|id| *id += 1);

			return;
		}

		let before = Layout::new(old.zoom);
		let after = Layout::new(next.clamp(MIN_ZOOM, MAX_ZOOM));

		// A tier change expands or collapses each actor's layout envelope.
		// Keep the same fractional location under the pointer as it changes.
		if before.overview() != after.overview() || before.full_detail() != after.full_detail() {
			self.zoom_anchor.replace(self.picture.with_untracked(|frame| {
				frame.0.nodes.iter().find_map(|node| {
					let rect = node.screen_rect(old.zoom, old.pan);

					rect.contains(at.0, at.1).then(|| ZoomAnchor {
						key: node.key.clone(),
						at,
						relative: ((at.0 - rect.x) / rect.width, (at.1 - rect.y) / rect.height),
					})
				})
			}));
		}

		self.camera.update(|camera| camera.zoom_around(next, at));
	}

	fn hit(self, point: Point<Points>) -> Option<(String, bool, (f32, f32))> {
		let camera = self.camera.get_untracked();
		let x = (point.x.0 - camera.pan.0) / camera.zoom;
		let y = (point.y.0 - camera.pan.1) / camera.zoom;

		self.picture.with_untracked(|frame| {
			let picked = self.picked.get_untracked();

			frame.0.nodes.iter().rev().find_map(|node| {
				if node.row.is_none() && !frame.0.reference_shown(&node.key, picked.key()) {
					return None;
				}

				let contains = |b: [f32; 4]| x >= b[0] && x <= b[2] && y >= b[1] && y <= b[3];
				let portrait = contains(node.connection_bounds());

				(portrait || contains(node.visible_bounds()))
					.then(|| (node.key.clone(), portrait, node.connection_center()))
			})
		})
	}

	fn key(self, e: &KeyEvent) {
		let zoom = self.camera.get_untracked().zoom;

		match e.key.as_str() {
			"=" | "+" => self.zoom(zoom + 0.05, None),
			"-" => self.zoom(zoom - 0.05, None),
			"0" => self.fit(Target::All),
			"Escape" => self.picked.set(Inspection::default()),
			"ArrowLeft" | "ArrowUp" | "ArrowDown" | "ArrowRight" => {
				let rows = self.source.get_untracked();

				if rows.rows.is_empty() {
					return;
				}

				let picked = self.picked.get_untracked();
				let i = rows.rows.iter().position(|r| r.key == picked.key());
				let n = rows.rows.len();
				let index = i.map_or(0, |i| {
					if matches!(e.key.as_str(), "ArrowLeft" | "ArrowUp") {
						(i + n - 1) % n
					} else {
						(i + 1) % n
					}
				});

				self.pick(&rows.rows[index].key, false);
			},
			"Enter" => self.pick(self.picked.get_untracked().key(), true),
			_ => {},
		}
	}

	fn press(self, e: &PressEvent) {
		self.menu.set(false);

		let hit = self.hit(e.position);

		self.drag.replace(Some(Drag {
			start: e.position,
			camera: self.camera.get_untracked(),
			moved: false,
			clicks: e.clicks,
			node: hit.as_ref().map(|h| h.0.clone()),
			target: hit.and_then(|(key, drag, center)| drag.then_some((key, center))),
		}));
	}

	fn movement(self, e: &ResponderEvent) {
		self.drag.with(|state| {
			let Some(drag) = state.as_mut() else { return };
			// The graph can move under the pointer. Measure motion in window
			// coordinates and keep the original actor until release.
			let dx = e.page.x.0 - e.gesture.origin.x.0;
			let dy = e.page.y.0 - e.gesture.origin.y.0;

			if !drag.moved && dx.hypot(dy) < 3. {
				return;
			}

			drag.moved = true;

			self.manual();

			let Camera { zoom, pan } = drag.camera;

			if let Some((key, (x, y))) = &drag.target {
				self.positions.update(|map| {
					map.insert(key.clone(), (*x + dx / zoom, *y + dy / zoom));
				});
			} else if drag.node.is_none() {
				self.camera.set(Camera { zoom, pan: (pan.0 + dx, pan.1 + dy) });
			}
		});
	}

	fn release(self, cancel: bool) {
		let Some(drag) = self.drag.replace(None) else { return };

		if drag.moved {
			if let Some((key, _)) = drag.target {
				self.positions.update(|map| {
					if let Some((x, y)) = map.get_mut(&key) {
						*x = (*x / GRID).round() * GRID;
						*y = (*y / GRID).round() * GRID;
					}
				});
			}

			return;
		}
		if cancel {
			return;
		}

		if let Some(key) = drag.node {
			self.pick(&key, drag.clicks >= 2);
		} else {
			let camera = self.camera.get_untracked();
			let x = drag.start.x.0;
			let y = drag.start.y.0;
			let graph = self.picture.get_untracked().0;

			for scope in &graph.scopes {
				if scope.caption_rect(graph.layout, camera.pan).is_some_and(|b| b.contains(x, y)) {
					self.fit(Target::Project(&scope.id));

					return;
				}
			}

			let picked = self.picked.get_untracked();
			let context = self.hover.get_untracked().unwrap_or_else(|| picked.key().to_owned());
			let links = graph.links(
				Some((camera, self.viewport.get_untracked())),
				&context,
				&picked,
				self.options.get_untracked().presentation,
				self.client.connected.get_untracked(),
			);

			if let Some(edge) = links::nearest(&links, camera, x, y) {
				self.inspect(edge);
			} else {
				self.picked.set(Inspection::default());
			}
		}
	}

	pub(super) fn inspect(self, edge: &Edge) {
		let graph = self.picture.get_untracked().0;

		if let Some(current) = graph.edges.iter().find(|e| e.id == edge.id) {
			self.picked.set(graph.inspect(current));

			workspace::examine_graph();
		}
	}

	pub fn pick(self, key: &str, open: bool) {
		let source = self.source.get_untracked();
		let Some(row) = source.rows.iter().find(|r| r.key == key) else {
			let picture = self.picture.get_untracked().0;

			if let Some(reference) = picture.nodes.iter().find(|n| n.row.is_none() && n.key == key)
			{
				let detail = picture
					.edges
					.iter()
					.filter(|e| e.to == key)
					.map(|e| e.detail.as_str())
					.collect::<Vec<_>>()
					.join("\n\n");

				self.picked.set(Inspection::Edge {
					target: key.into(),
					title: reference.title.clone(),
					detail,
				});

				workspace::examine_graph();
			}

			return;
		};

		if open && row.native.is_none() {
			self.picked.set(Inspection::default());
			self.client.open(row.work.clone());

			if workspace::dock_expanded() {
				workspace::expand_dock();
			}
		} else {
			self.picked.set(Inspection::Actor {
				key: row.key.clone(),
				work: row.work.clone(),
				native: row.native.clone().map(Box::new),
			});

			workspace::examine_graph();
		}
	}
}

struct ZoomAnchor {
	key: String,
	at: (f32, f32),
	relative: (f32, f32),
}

struct Drag {
	start: Point<Points>,
	camera: Camera,
	target: Option<(String, (f32, f32))>,
	moved: bool,
	clicks: u32,
	node: Option<String>,
}

// Share only the camera and manual placements across Dock mounts. Discovery,
// actors, the layout cache and frame callbacks stop when the Dock closes.
#[derive(Clone, Copy)]
struct Arrangement {
	camera: Signal<Camera>,
	requested_thread: Signal<Option<String>>,
	viewport: Signal<(f32, f32)>,
	positions: Signal<Positions>,
	parked: Stored<BTreeMap<(Mode, Presentation), Positions>>,
	layout_viewport: Stored<(f32, f32)>,
	fixed: Stored<bool>,
}
impl Default for Arrangement {
	fn default() -> Self {
		Self {
			camera: prelude::signal(Camera::default()),
			requested_thread: prelude::signal(None),
			viewport: prelude::signal((0., 0.)),
			positions: prelude::signal(Positions::new()),
			parked: prelude::stored(BTreeMap::new()),
			layout_viewport: prelude::stored((0., 0.)),
			fixed: prelude::stored(false),
		}
	}
}

#[derive(Clone, Default, PartialEq)]
pub(crate) enum Inspection {
	#[default]
	Overview,
	Collaboration,
	Outcome {
		id: String,
		trail: Vec<String>,
	},
	SubagentSpeed(String),
	Actor {
		work: String,
		key: String,
		native: Option<Box<NativeAgentDto>>,
	},
	Connection {
		from: String,
		to: String,
		records: Rc<[Record]>,
	},
	Edge {
		target: String,
		title: String,
		detail: String,
	},
}
impl Inspection {
	/// A link can focus one endpoint, but only an inspected actor has a
	/// separate row of interactive controls in place of the painted name.
	pub(super) fn actor_key(&self) -> Option<&str> {
		match self {
			Self::Actor { key, .. } => Some(key),
			_ => None,
		}
	}

	pub fn key(&self) -> &str {
		match self {
			Self::Actor { key, .. } => key,
			Self::Connection { to, .. } => to,
			Self::Edge { target, .. } => target,
			_ => "",
		}
	}
}

pub(crate) fn show_thread_in_graph(client: Client, thread: String) {
	prelude::global::<Arrangement>().get_untracked().requested_thread.set(Some(thread));
	workspace::show_graph(client);
}

pub(super) fn panel(client: Client) -> View {
	settings::retain_controls();

	let stage = Stage::new(client, data::observe(client));
	let panel_height = prelude::signal(0_f32);
	let canvas = prelude::view()
		.relative()
		.w_full()
		.flex_1()
		.min_h_0()
		.overflow_hidden()
		.test_id("relation-canvas")
		.label("Agent relationships")
		.focusable(true)
		.on_layout(move |b: &Bounds<Points>| stage.measure(b))
		.claim_touches(TouchClaim::on_start())
		.keep_touches(true)
		.on_press_down(move |e: &PressEvent| stage.press(e))
		.on_responder_move(move |e: &ResponderEvent| stage.movement(e))
		.on_responder_release(move |e: &ResponderEvent| {
			stage.movement(e);
			stage.release(false);
		})
		.on_responder_terminate(move |_: &ResponderEvent| stage.release(true))
		.on_mouse_move(move |e: &MouseEvent| {
			if e.pressed_button.is_none() {
				stage.hover.set(stage.hit(e.position).map(|h| h.0));
			}
		})
		.on_mouse_leave(move |_: &MouseEvent| stage.hover.set(None))
		.on_pinch(move |e: &PinchEvent| {
			stage.zoom(
				stage.camera.get_untracked().zoom * (1. + e.delta.0),
				Some((e.position.x.0, e.position.y.0)),
			)
		})
		.on_wheel(move |e: &WheelEvent| {
			let d = e.delta.points(prelude::px(20.));

			if e.modifiers.ctrl || e.modifiers.cmd {
				stage.zoom(
					stage.camera.get_untracked().zoom * (1. - d.y.0 * 0.002),
					Some((e.position.x.0, e.position.y.0)),
				);
			} else {
				stage.manual();

				stage.camera.update(|c| {
					c.pan.0 -= d.x.0;
					c.pan.1 -= d.y.0;
				});
			}
		})
		.on_key_down(move |e: &KeyEvent| stage.key(e))
		.child(paint::layers(stage));
	let empty = prelude::computed(move || {
		stage.source.with(|s| s.rows.is_empty())
			&& client.connected.get()
			&& client.snapshot.with(|s| s.is_some())
	});
	let setup = move || {
		let avatar = client.snapshot.with(|s| s.as_ref()?.assistant.agent_id.clone());

		prelude::view()
			.absolute()
			.inset_0()
			.px(prelude::px(12.))
			.items_center()
			.justify_center()
			.gap(prelude::px(7.))
			.child(cloudlet::portrait(avatar.unwrap_or_else(|| "assistant".into()), 48.))
			.child(super::super::body("Send a message to see your chat and its Agents here."))
			.child(super::super::action("New chat", move || new_chat(client)))
	};

	prelude::view()
		.flex_1()
		.min_h_0()
		.min_w_0()
		.relative()
		.overflow_hidden()
		.on_layout(move |bounds: &Bounds<Points>| panel_height.set(bounds.size.height.0))
		.child(prelude::when(move || !empty.get(), move || controls::toolbar(stage)))
		.child(canvas)
		.child(prelude::when(empty, setup))
		.child(paint::selection(stage))
		.child(controls::legend(stage, panel_height))
		.child(prelude::when(
			move || {
				!empty.get()
					&& stage.options.get().metric.is_some()
					&& panel_height.get() >= MIN_DISTRIBUTION_HEIGHT
			},
			move || usage::distribution(stage),
		))
}

// A retained Assistant ID may refer to an archived chat. Use the normal, editable
// draft in the current project instead of opening an invisible conversation.
fn new_chat(client: Client) {
	let project = if client.surface.get_untracked() == Section::Work {
		overview::current_scope().project_id().map(str::to_owned)
	} else {
		client.project.get_untracked()
	};

	client.new_chat(project);

	if workspace::dock_expanded() {
		workspace::expand_dock();
	}

	client.composer.focus();
}

#[test]
fn the_empty_dock_keeps_the_current_draft_when_the_assistant_is_archived() {
	crate::client::tests::run(|client| {
		let mut data = crate::client::tests::snapshot(&[]);

		data.assistant.agent_id = Some("archived".into());

		client.snapshot.set(Some(data.into()));
		client.project.set(Some("Travel".into()));
		client.draft.set("Plan a rail trip through Japan.".into());

		workspace::expand_dock();

		new_chat(client);

		assert!(!workspace::dock_expanded());
		assert!(client.selected.get().is_none());
		assert_eq!(client.project.get().as_deref(), Some("Travel"));
		assert_eq!(client.draft.get(), "Plan a rail trip through Japan.");
		assert!(!client.busy.get());
	});
}

#[cfg(test)] mod tests;
