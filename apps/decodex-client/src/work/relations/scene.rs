//! Geometry changes on topology, display and camera changes. Avatar ticks repaint
//! one overlay, without rebuilding the scene, redrawing labels or moving the chat.
use super::{
	Camera, Client, GRID, Graph, Layout, Mode, Presentation,
	camera::Target,
	controls,
	data::{self, Source},
	geometry::{Cache, Plan, Positions},
	paint,
};
use crate::{
	cloudlet::{Actor, ColorScheme, Drawing},
	settings::reduced_motion,
};
use nsh_core::prelude::{
	Accessible, Bounds, Interactive, KeyEvent, Memo, MouseButton, MouseEvent, ParentElement,
	PinchEvent, Point, Points, PressEvent, Signal, Stored, Styled, View, WheelEvent, computed,
	effect, global, next_frame, pixel_ratio, px, signal, spawn, stored, untracked, view, when,
};
use std::{
	collections::BTreeMap,
	rc::Rc,
	time::{Duration, Instant},
};

#[derive(Clone)]
pub(super) struct Frame(pub Rc<Graph>);
impl PartialEq for Frame {
	fn eq(&self, other: &Self) -> bool {
		Rc::ptr_eq(&self.0, &other.0)
	}
}
#[derive(Clone, PartialEq, Default)]
pub(crate) enum Inspection {
	#[default]
	Overview,
	SubagentSpeed(String),
	Actor {
		work: String,
		key: String,
		native: Option<Box<decodex_protocol::NativeAgentDto>>,
	},
	Connection {
		from: String,
		to: String,
		records: Rc<[super::super::Record]>,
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
#[derive(Default, Clone, PartialEq)]
pub(super) struct Preferences {
	pub mode: Mode,
	pub presentation: Presentation,
	pub legend: bool,
	pub metric: usize,
	pub usage: bool,
}
pub(super) struct Sprite {
	pub actor: Actor,
	pub drawing: Drawing,
	pub theme: ColorScheme,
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
	pub actors: Stored<BTreeMap<String, Sprite>>,
	pub travel: Signal<Option<Instant>>,
	pub positions: Signal<Positions>,
	parked: Stored<Positions>,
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
	fn new(client: Client) -> Self {
		let source = data::observe(client);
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
			options: global::<Preferences>(),
			camera: signal(Camera::default()),
			viewport: signal((0., 0.)),
			picture: signal(Frame(Rc::new(empty))),
			picked: global::<Inspection>(),
			hover: signal(None),
			actors: stored(BTreeMap::new()),
			travel: signal(None),
			positions: signal(Positions::new()),
			parked: stored(Positions::new()),
			menu: signal(false),
			placement: stored(Cache::default()),
			layout_viewport: stored((0., 0.)),
			expanded: stored(crate::workspace::dock_expanded()),
			fixed: stored(false),
			drag: stored(None),
			zoom_anchor: stored(None),
			frame_id: signal(0),
			last_modes: stored(None),
		};
		stage.bind_layout();
		stage
	}

	fn travel(
		self,
		mut graph: Graph,
		previous: Frame,
		source: Rc<Source>,
		camera: Camera,
		presentation: Presentation,
		now: Instant,
	) {
		let stage = self;
		stage.travel.set(Some(now));
		let pan = stage.camera.get_untracked().pan;
		let starts: Vec<_> = graph
			.nodes
			.iter()
			.map(|node| {
				let Some(old) = previous.0.nodes.iter().find(|n| n.key == node.key) else {
					return node.navigation;
				};
				let a = old.connection_center();
				let b = node.connection_center();
				(
					node.x + a.0 - b.0 + (camera.pan.0 - pan.0) / camera.zoom,
					node.y + a.1 - b.1 + (camera.pan.1 - pan.1) / camera.zoom,
				)
			})
			.collect();
		let duration = if presentation == Presentation::Together { 0.56 } else { 0.20 };
		spawn(async move {
			loop {
				let t = ((next_frame().await.saturating_duration_since(now).as_secs_f32())
					/ duration)
					.min(1.);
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
			}
		});
	}

	fn bind_actors(self) {
		let stage = self;
		effect(move || {
			let source = stage.source.get();
			let theme = ColorScheme::current();
			let now = Instant::now();
			stage.actors.with(|actors| {
				actors.retain(|key, _| source.rows.iter().any(|r| r.key == *key));
				for row in &source.rows {
					let sprite = actors.entry(row.key.clone()).or_insert_with(|| Sprite {
						actor: Actor::new(&row.key, &row.status, now),
						drawing: Drawing::new(&row.key, theme),
						theme,
					});
					if sprite.theme != theme {
						sprite.theme = theme;
						sprite.drawing = Drawing::new(&row.key, theme);
					}
					sprite.actor.update(&row.status, now);
				}
			});
		});
	}

	fn observe_connection(self) {
		let stage = self;
		let source = stage.source;
		effect(move || {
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
				let updated = super::links::inspect(&current.edges, edge, title);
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
		let modes = computed(move || stage.options.with(|p| (p.mode, p.presentation)));
		let zoom = computed(move || stage.camera.get().zoom);
		let presence = crate::motion::extent(move || Layout::new(zoom.get()).card_presence(), 200.);
		stage.bind_actors();
		stage.observe_connection();
		effect(move || {
			let source = source.get();
			let viewport = stage.viewport.get();
			let (mode, presentation) = modes.get();
			let positions = stage.positions.get();
			let reduced = reduced_motion();
			let density = pixel_ratio();
			let text_scale = nsh_core::prelude::font_scale();
			let _ = zoom.get();
			let weight = presence.get();
			let _ = stage.frame_id.get();
			let _ = crate::settings::font_family();
			if viewport.0 < 1. || viewport.1 < 1. {
				return;
			}
			untracked(move || {
				let previous = stage.picture.get_untracked();
				let prior = stage.last_modes.replace(Some((mode, presentation)));
				let changed = prior.is_some_and(|v| v != (mode, presentation));
				let gather = prior.is_some_and(|(_, p)| p != presentation);
				let camera = stage.camera.get_untracked();
				if changed && !previous.0.nodes.is_empty() {
					stage.fixed.replace(true);
				}
				let fit = !stage.fixed.get() || stage.layout_viewport.get() == (0., 0.);
				if fit {
					stage.layout_viewport.replace(viewport);
				}
				let layout_viewport = stage.layout_viewport.get();
				let plan = Plan {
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
				let mut graph = stage.placement.with(|cache| {
					let mut layout = Layout::new(stage.camera.get_untracked().zoom);
					if layout.overview() {
						layout = layout.with_presence(weight, weight != layout.card_presence());
					}
					cache.build(&source, plan, layout, now)
				});
				if let Some(anchor) = stage.zoom_anchor.replace(None)
					&& let Some(node) = graph.nodes.iter().find(|n| n.key == anchor.key)
				{
					stage.camera.update(|camera| {
						let (x, y) = anchor.relative;
						camera.pan = (
							anchor.at.0 - (node.x + x * node.width()) * camera.zoom,
							anchor.at.1 - (node.y + y * node.height()) * camera.zoom,
						);
					});
				}
				if changed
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
				if changed && !reduced && !previous.0.nodes.is_empty() {
					stage.travel(graph, previous, source, camera, presentation, now);
				} else {
					stage.travel.set(None);
					stage.placement.with(|cache| cache.connect(&mut graph));
					let moving = graph.nodes.iter().any(|n| n.activity.moving);
					stage.picture.set(Frame(Rc::new(graph)));
					if moving && !reduced {
						spawn(async move {
							next_frame().await;
							stage.frame_id.update(|id| *id += 1);
						});
					}
				}
			});
		});
	}

	pub fn switch_layout(self, next: Mode) {
		if self.options.get_untracked().mode == next {
			return;
		}
		self.positions.set(Positions::new());
		self.hover.set(None);
		self.drag.replace(None);
		self.options.update(|p| p.mode = next);
	}

	pub fn switch_presentation(self, next: Presentation) {
		if self.options.get_untracked().presentation == next {
			return;
		}
		let parked = self.parked.replace(self.positions.get_untracked());
		self.positions.set(parked);
		self.hover.set(None);
		self.drag.replace(None);
		self.options.update(|p| p.presentation = next);
	}

	fn anchor(self, graph: &Graph, viewport: (f32, f32), portrait: bool) -> Option<&super::Node> {
		let picked = self.picked.get_untracked();
		let camera = self.camera.get_untracked();
		let distance = |n: &super::Node| {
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
		let expanded = crate::workspace::dock_expanded();
		// Expanding an untouched Dock still uses automatic framing. Only a
		// camera the user moved needs its anchor held across the resize.
		if previous != next && self.expanded.replace(expanded) != expanded && self.fixed.get() {
			let graph = self.picture.get_untracked();
			if let Some(node) = self.anchor(&graph.0, previous, false) {
				self.camera.update(|camera| {
					camera.center((node.x + node.width() / 2., node.y + node.height() / 2.), next)
				});
			}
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
		let options = self.options.get_untracked();
		if matches!(target, Target::All) {
			self.layout_viewport.replace(self.viewport.get_untracked());
		}
		let positions = self.positions.get_untracked();
		self.fixed.replace(true);
		self.frame(
			&self.source.get_untracked(),
			Plan {
				mode: options.mode,
				presentation: options.presentation,
				positions: &positions,
				viewport: self.layout_viewport.get(),
				density: pixel_ratio(),
				text_scale: nsh_core::prelude::font_scale(),
				reduced: true,
			},
			target,
			if matches!(target, Target::Team(_)) { self.camera.get_untracked().zoom } else { 1. },
		);
		self.frame_id.update(|id| *id += 1);
	}

	pub fn pan_to(self, center: (f32, f32)) {
		self.fixed.replace(true);
		let viewport = self.viewport.get_untracked();
		self.camera.update(|c| c.center(center, viewport));
	}

	pub fn arrange(self) {
		self.positions.set(Positions::new());
		self.fixed.replace(false);
		self.frame_id.update(|id| *id += 1);
	}

	pub fn zoom(self, next: f32, around: Option<(f32, f32)>) {
		self.fixed.replace(true);
		let (w, h) = self.viewport.get_untracked();
		let at = around.unwrap_or((w / 2., h / 2.));
		let old = self.camera.get_untracked();
		let before = Layout::new(old.zoom);
		let after = Layout::new(next.clamp(super::card::MIN_ZOOM, super::card::MAX_ZOOM));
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

	fn movement(self, e: &MouseEvent) {
		if e.pressed_button != Some(MouseButton::Left) {
			self.hover.set(self.hit(e.position).map(|h| h.0));
			return;
		}
		self.drag.with(|state| {
			let Some(drag) = state.as_mut() else { return };
			let dx = e.position.x.0 - drag.start.x.0;
			let dy = e.position.y.0 - drag.start.y.0;
			if !drag.moved && dx.hypot(dy) < 3. {
				return;
			}
			drag.moved = true;
			self.fixed.replace(true);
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
				if scope
					.caption_rect(camera.zoom, camera.pan, scope.caption_width())
					.is_some_and(|b| b.contains(x, y))
				{
					self.fit(Target::Project(&scope.id));
					return;
				}
			}
			let picked = self.picked.get_untracked();
			let context = self.hover.get_untracked().unwrap_or_else(|| picked.key().to_owned());
			for link in graph.links(
				camera,
				&context,
				&picked,
				self.options.get_untracked().presentation,
				self.client.connected.get_untracked(),
			) {
				if link.contains(camera, x, y) {
					self.inspect(link.base);
					return;
				}
			}
			self.picked.set(Inspection::default());
		}
	}

	pub(super) fn inspect(self, edge: &super::Edge) {
		let graph = self.picture.get_untracked().0;
		if let Some(current) = graph.edges.iter().find(|e| e.id == edge.id) {
			self.fixed.replace(true);
			self.picked.set(graph.inspect(current));
			crate::workspace::examine_graph();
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
				crate::workspace::examine_graph();
			}
			return;
		};
		if open && row.native.is_none() {
			self.picked.set(Inspection::default());
			self.client.open(row.work.clone());
			if crate::workspace::dock_expanded() {
				crate::workspace::expand_dock();
			}
		} else {
			self.fixed.replace(true);
			self.picked.set(Inspection::Actor {
				key: row.key.clone(),
				work: row.work.clone(),
				native: row.native.clone().map(Box::new),
			});
			crate::workspace::examine_graph();
		}
	}
}

pub(super) fn panel(client: Client) -> View {
	crate::settings::retain_controls();
	let stage = Stage::new(client);
	let time = signal(Instant::now());
	effect(move || {
		if !client.visible.get() || reduced_motion() {
			return;
		}
		let active = stage.source.with(|s| s.rows.iter().any(|r| r.status == "Running"));
		spawn(async move {
			loop {
				if !active {
					nsh_core::prelude::timer(Duration::from_millis(42)).await;
				}
				time.set(next_frame().await);
			}
		});
	});
	let canvas = view()
		.relative()
		.w_full()
		.flex_1()
		.min_h_0()
		.overflow_hidden()
		.test_id("relation-canvas")
		.label("Agent relationships")
		.focusable(true)
		.on_layout(move |b: &Bounds<Points>| stage.measure(b))
		.on_press_down(move |e: &PressEvent| stage.press(e))
		.on_mouse_up(move |_: &MouseEvent| stage.release(false))
		.on_mouse_move(move |e: &MouseEvent| stage.movement(e))
		.on_mouse_leave(move |_: &MouseEvent| {
			stage.hover.set(None);
			stage.release(true);
		})
		.on_pinch(move |e: &PinchEvent| {
			stage.zoom(
				stage.camera.get_untracked().zoom * (1. + e.delta.0),
				Some((e.position.x.0, e.position.y.0)),
			)
		})
		.on_wheel(move |e: &WheelEvent| {
			let d = e.delta.points(px(20.));
			if e.modifiers.ctrl || e.modifiers.cmd {
				stage.zoom(
					stage.camera.get_untracked().zoom * (1. - d.y.0 * 0.002),
					Some((e.position.x.0, e.position.y.0)),
				);
			} else {
				stage.fixed.replace(true);
				stage.camera.update(|c| {
					c.pan.0 -= d.x.0;
					c.pan.1 -= d.y.0;
				});
			}
		})
		.on_key_down(move |e: &KeyEvent| {
			let zoom = stage.camera.get_untracked().zoom;
			match e.key.as_str() {
				"=" | "+" => stage.zoom(zoom + 0.05, None),
				"-" => stage.zoom(zoom - 0.05, None),
				"0" => stage.fit(Target::All),
				"Escape" => stage.picked.set(Inspection::default()),
				"ArrowLeft" | "ArrowUp" | "ArrowDown" | "ArrowRight" => {
					let rows = stage.source.get_untracked();
					if rows.rows.is_empty() {
						return;
					}
					let picked = stage.picked.get_untracked();
					let i = rows.rows.iter().position(|r| r.key == picked.key());
					let n = rows.rows.len();
					let index = i.map_or(0, |i| {
						if matches!(e.key.as_str(), "ArrowLeft" | "ArrowUp") {
							(i + n - 1) % n
						} else {
							(i + 1) % n
						}
					});
					stage.pick(&rows.rows[index].key, false);
				},
				"Enter" => stage.pick(stage.picked.get_untracked().key(), true),
				_ => {},
			}
		})
		.child(paint::layers(stage, time))
		.child(controls::legend(stage));
	view()
		.flex_1()
		.min_h_0()
		.min_w_0()
		.relative()
		.overflow_hidden()
		.child(controls::toolbar(stage))
		.child(canvas)
		.child(paint::selection(stage))
		.child(super::minimap::panel(stage))
		.child(when(move || !stage.options.get().usage, move || super::usage::distribution(stage)))
}
