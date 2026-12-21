//! The graph operates on explicit execution dependencies. Ownership lines never block work.
use std::collections::{BTreeMap, BTreeSet};

use decodex_protocol::{AgentDependencyDto, AgentSnapshotDto, AgentWorkItemDto};
use nsh_core::prelude::{
	Accessible, AnyElement, Bounds, FluentBuilder, FontWeight, Interactive, IntoElement, KeyEvent,
	Memo, MouseButton, MouseEvent, Painter, ParentElement, PinchEvent, Point, Points, PressEvent,
	Signal, Styled, View, WheelEvent, canvas, computed, dynamic, point, px, rgb, rgba, signal,
	stored, text, view,
};

use super::{
	accent, action, actions, control,
	graph::{label, ready},
	ink, muted, note, tint, title,
};
use crate::Client;

#[derive(Clone, Copy, Debug)]
struct Card {
	x: f32,
	y: f32,
	width: f32,
	height: f32,
}

#[derive(Clone, Copy)]
struct Edge {
	from: Card,
	to: Card,
	reports: bool,
	blocked: bool,
}

struct Layout<'a> {
	nodes: Vec<(&'a AgentWorkItemDto, Card)>,
	edges: Vec<Edge>,
	cycle: bool,
	extent: (f32, f32),
}

// A resolved branch can disappear only if no visible task still requires it.
fn prerequisites<'a>(
	mut visible: BTreeSet<&'a str>,
	edges: &'a [AgentDependencyDto],
) -> BTreeSet<&'a str> {
	loop {
		let old = visible.len();
		for edge in edges {
			if visible.contains(edge.work_item_id.as_str()) {
				visible.insert(&edge.depends_on_id);
			}
		}
		if visible.len() == old {
			return visible;
		}
	}
}

fn columns<'a>(
	mut remaining: BTreeSet<&'a str>,
	edges: &[AgentDependencyDto],
) -> (BTreeMap<&'a str, usize>, bool) {
	let mut levels = BTreeMap::new();
	let mut level = 0;
	while !remaining.is_empty() {
		let next: Vec<_> = remaining
			.iter()
			.copied()
			.filter(|id| {
				!edges.iter().any(|edge| {
					edge.work_item_id == *id && remaining.contains(edge.depends_on_id.as_str())
				})
			})
			.collect();
		if next.is_empty() {
			levels.extend(remaining.into_iter().map(|id| (id, level)));
			return (levels, true);
		}
		for id in next {
			remaining.remove(id);
			levels.insert(id, level);
		}
		level += 1;
	}
	(levels, false)
}

fn layout<'a>(
	snapshot: &'a AgentSnapshotDto,
	selected: Option<&str>,
	completed: bool,
) -> Layout<'a> {
	let all = &snapshot.work_items;
	let dependencies = &snapshot.dependencies;
	let focus = all.iter().find(|item| Some(item.id.as_str()) == selected);
	let reports_to = |item: &AgentWorkItemDto, id: &str| {
		item.parent_goal_id.as_deref() == Some(id)
			|| snapshot.side_chat_sources.get(&item.id).is_some_and(|parent| parent == id)
			|| snapshot
				.agents
				.iter()
				.any(|agent| agent.id == id && agent.managed_conversation_ids.contains(&item.id))
	};
	let owner = focus.map(|item| {
		if all.iter().any(|child| reports_to(child, &item.id)) {
			return item;
		}
		all.iter().find(|parent| reports_to(item, &parent.id)).unwrap_or(item)
	});
	let visible = all
		.iter()
		.filter(|item| {
			if Some(item.id.as_str()) == selected {
				return true;
			}
			if snapshot.archived_work_ids.contains(&item.id)
				|| !completed && ready(item.dispatch_state, item.status)
			{
				return false;
			}
			owner.is_none_or(|parent| {
				reports_to(item, &parent.id)
					|| dependencies.iter().any(|edge| {
						edge.work_item_id == item.id
							&& Some(edge.depends_on_id.as_str()) == selected
					})
			})
		})
		.map(|item| item.id.as_str())
		.collect();
	let mut visible = prerequisites(visible, dependencies);
	let links = dependencies.iter().any(|edge| visible.contains(edge.work_item_id.as_str()));
	// Show the owner above independent tasks. Dependency arrows take precedence over ownership.
	if let Some(parent) = owner {
		if !links {
			visible.insert(&parent.id);
		} else if visible.len() > 1
			&& !dependencies
				.iter()
				.any(|edge| edge.work_item_id == parent.id || edge.depends_on_id == parent.id)
		{
			visible.remove(parent.id.as_str());
		}
	}
	let (mut levels, cycle) = columns(visible, dependencies);
	if !links && let Some(parent) = owner {
		for (id, col) in &mut levels {
			if *id != parent.id {
				*col = 1;
			}
		}
	}
	let active = selected.and_then(|id| levels.get(id).copied());
	let mut nodes: Vec<(&AgentWorkItemDto, Card)> = Vec::new();
	let mut extent = (0f32, 0f32);
	for level in 0..=levels.values().max().copied().unwrap_or(0) {
		let x = 32.
			+ 224. * level as f32
			+ if active.is_some_and(|col| col < level) { 170. } else { 0. };
		let mut occupied = Vec::<f32>::new();
		for item in all.iter().filter(|item| levels.get(item.id.as_str()) == Some(&level)) {
			let expanded = Some(item.id.as_str()) == selected;
			let mut y = 20.;
			if active == Some(level) && !expanded {
				y = 230.;
			} else if !expanded {
				let parents: Vec<_> = nodes
					.iter()
					.filter(|(parent, _)| {
						dependencies
							.iter()
							.any(|e| e.work_item_id == item.id && e.depends_on_id == parent.id)
					})
					.collect();
				if !parents.is_empty() {
					y = parents.iter().map(|(_, card)| card.y).sum::<f32>() / parents.len() as f32;
				}
			}
			while occupied.iter().any(|row| (y - row).abs() < 96.) {
				y += 96.;
			}
			occupied.push(y);
			let (width, height) = if expanded { (360., 180.) } else { (190., 66.) };
			extent.0 = extent.0.max(x + width + 20.);
			extent.1 = extent.1.max(y + height + 20.);
			nodes.push((item, Card { x, y, width, height }));
		}
	}
	let find = |id: &str| nodes.iter().find(|(item, _)| item.id == id).copied();
	let mut edges: Vec<_> = dependencies
		.iter()
		.filter_map(|edge| {
			let (item, from) = find(&edge.depends_on_id)?;
			let (_, to) = find(&edge.work_item_id)?;
			Some(Edge {
				from,
				to,
				reports: false,
				blocked: !ready(item.dispatch_state, item.status),
			})
		})
		.collect();
	if !links
		&& let Some(parent) = owner
		&& let Some((_, from)) = find(&parent.id)
	{
		for (item, to) in &nodes {
			if item.id != parent.id {
				edges.push(Edge { from, to: *to, reports: true, blocked: false });
			}
		}
	}
	Layout { nodes, edges, cycle, extent }
}

#[derive(Default, Clone, Copy, Debug, PartialEq)]
struct Camera {
	zoom: Option<f32>,
	x: f32,
	y: f32,
}
#[derive(Clone, Copy, PartialEq)]
struct Transform {
	scale: f32,
	x: f32,
	y: f32,
}

impl Camera {
	fn project(self, (w, h): (f32, f32), (width, height): (f32, f32)) -> Transform {
		let fit = (w / width.max(1.)).min(h / height.max(1.)).clamp(0.35, 1.);
		let scale = self.zoom.unwrap_or(fit);
		Transform {
			scale,
			x: self.x + ((w - width * scale) / 2.).max(0.),
			y: self.y + ((h - height * scale) / 2.).max(0.),
		}
	}
}
impl Transform {
	fn card(self, c: Card) -> Card {
		Card {
			x: self.x + c.x * self.scale,
			y: self.y + c.y * self.scale,
			width: c.width * self.scale,
			height: c.height * self.scale,
		}
	}
}

fn draw(transform: Transform, edges: &[Edge]) -> Painter {
	let mut brush = Painter::new();
	for edge in edges {
		let a = transform.card(edge.from);
		let b = transform.card(edge.to);
		let (x, y) = (a.x + a.width, a.y + a.height / 2.);
		let (u, v) = (b.x, b.y + b.height / 2.);
		let mid = (x + u) / 2.;
		let color = if edge.reports {
			0x6b9fff
		} else if edge.blocked {
			accent()
		} else {
			muted()
		};
		brush = brush
			.stroke_color(rgb(color))
			.line_width(if edge.blocked { 2. } else { 1. })
			.begin_path()
			.move_to(x, y)
			.bezier_curve_to(point(px(mid), px(y)), point(px(mid), px(v)), point(px(u), px(v)));
		if !edge.reports {
			brush = brush.move_to(u - 5., v - 3.).line_to(u, v).line_to(u - 5., v + 3.);
		}
		brush = brush.stroke();
	}
	brush
}

pub(super) fn dependency_graph(
	client: Client,
	focus: Signal<Option<String>>,
	show: Option<Signal<bool>>,
) -> View {
	let completed = signal(false);
	let camera = signal(Camera::default());
	let viewport = signal((0f32, 0f32));
	let drag = stored(None::<Point<Points>>);
	let pan = move |x: f32, y: f32| {
		camera.update(|cam| {
			cam.x += x;
			cam.y += y;
		})
	};
	view().flex_1().min_h(px(0.)).gap(px(6.)).child(dynamic(move || {
		let Some(snapshot) = client.snapshot.get() else { return view() };
		let selected = focus.get();
		let Layout { nodes, edges, cycle, extent } =
			layout(&snapshot, selected.as_deref(), completed.get());
		let transform = computed(move || camera.get().project(viewport.get(), extent));
		let zoom = move |factor: f32| {
			let scale = transform.get_untracked().scale;
			camera.update(|c| c.zoom = Some((factor * scale).clamp(0.35, 1.8)));
		};
		let mut area = view()
			.relative()
			.overflow_hidden()
			.flex_1()
			.min_h(px(0.))
			.rounded(px(9.))
			.bg(rgba(tint()))
			.focusable(true)
			.label("Agent graph. Drag or scroll to pan. Control-scroll to zoom.")
			.on_layout(move |bounds: &Bounds<Points>| {
				viewport.set((bounds.size.width.0, bounds.size.height.0))
			})
			.on_press_down(move |event: &PressEvent| {
				drag.replace(Some(event.page_position));
			})
			.on_mouse_move(move |event: &MouseEvent| {
				if event.pressed_button == Some(MouseButton::Left) {
					let pos = event.page_position;
					if let Some(previous) = drag.replace(Some(pos)) {
						pan(pos.x.0 - previous.x.0, pos.y.0 - previous.y.0);
					}
				} else {
					drag.replace(None);
				}
			})
			.on_mouse_up(move |_: &MouseEvent| {
				drag.replace(None);
			})
			.on_mouse_leave(move |_: &MouseEvent| {
				drag.replace(None);
			})
			.on_wheel(move |event: &WheelEvent| {
				let delta = event.delta.points(px(20.));
				if event.modifiers.ctrl || event.modifiers.cmd {
					zoom(1. - 0.002 * delta.y.0);
				} else {
					pan(-delta.x.0, -delta.y.0);
				}
			})
			.on_pinch(move |event: &PinchEvent| zoom(1. + event.delta.0))
			.on_key_down(move |event: &KeyEvent| match event.key.as_str() {
				"ArrowLeft" => pan(32., 0.),
				"ArrowRight" => pan(-32., 0.),
				"ArrowUp" => pan(0., 32.),
				"ArrowDown" => pan(0., -32.),
				"+" | "=" => zoom(1.2),
				"-" => zoom(1. / 1.2),
				"0" => camera.set(Camera::default()),
				"Escape" => focus.set(None),
				_ => (),
			})
			.child(canvas(move || draw(transform.get(), &edges)).absolute().w_full().h_full());
		if nodes.is_empty() {
			area = area.child(
				note(if completed.get() || snapshot.work_items.is_empty() {
					"No recorded dependencies."
				} else {
					"Show completed tasks to see earlier work."
				})
				.p(px(12.)),
			);
		}
		for (item, card) in nodes {
			area = area.child(task(client, &snapshot, item, card, focus, transform));
		}
		let toolbar = actions()
			.child(control("Zoom out", move || zoom(1. / 1.2)).child(crate::icon(
				"minus",
				13.,
				ink(),
			)))
			.child(action("Fit", move || camera.set(Camera::default())))
			.child(control("Zoom in", move || zoom(1.2)).child(crate::icon("plus", 13., ink())))
			.child(dynamic(move || note(format!("{:.0}%", transform.get().scale * 100.))))
			.child(action(
				if completed.get() { "Hide completed" } else { "Show completed" },
				move || {
					completed.update(|value| *value = !*value);
				},
			))
			.when_some(show, |v, show| {
				v.when(selected.is_some(), |v| v.child(action("Subagents", move || show.set(true))))
					.child(action("Full graph", move || client.section.set(crate::Section::Graph)))
			})
			.when(cycle, |v| {
				v.child(note("Review the dependency cycle.").text_color(rgb(accent())))
			});
		view().flex_1().min_h(px(0.)).child(area).child(toolbar)
	}))
}

fn task(
	client: Client,
	snapshot: &AgentSnapshotDto,
	item: &AgentWorkItemDto,
	card: Card,
	focus: Signal<Option<String>>,
	transform: Memo<Transform>,
) -> AnyElement {
	let expanded = focus.get_untracked().as_ref() == Some(&item.id);
	let id = item.id.clone();
	let name = title(snapshot, item);
	let parents: Vec<_> = snapshot
		.dependencies
		.iter()
		.filter(|edge| edge.work_item_id == item.id)
		.filter_map(|edge| snapshot.work_items.iter().find(|w| w.id == edge.depends_on_id))
		.collect();
	let blockers = parents.iter().filter(|p| !ready(p.dispatch_state, p.status)).count();
	let status = label(item.dispatch_state, item.status, blockers > 0);
	let color = match status {
		"Needs attention" | "Needs you" | "Blocked" => accent(),
		"Running" | "Starting" | "Follow-up" =>
			if crate::dark() {
				0x84baff
			} else {
				0x2960ae
			},
		_ => muted(),
	};
	let background = if crate::dark() { 0x242427 } else { 0xffffff };
	let name_row = text(name.to_owned())
		.font_weight(FontWeight::MEDIUM)
		.text_size(move || px((12. * transform.get().scale).max(10.)))
		.text_color(rgb(ink()))
		.truncate();
	let status_row = text(status)
		.text_color(rgb(color))
		.truncate()
		.text_size(move || px((11. * transform.get().scale).max(10.)));
	let position = view()
		.absolute()
		.left(move || px(transform.get().card(card).x))
		.top(move || px(transform.get().card(card).y))
		.w(move || px(transform.get().card(card).width))
		.h(move || px(transform.get().card(card).height))
		.overflow_hidden()
		.bg(rgb(background))
		.rounded(px(9.))
		.border_1()
		.border_color(rgb(color));
	if !expanded {
		return position
			.child(
				control(format!("{name} ({status}). Show task details."), move || {
					focus.set(Some(id.clone()))
				})
				.flex_1()
				.gap(px(2.))
				.child(name_row)
				.child(status_row),
			)
			.into_element();
	}
	let assignment =
		item.codex_thread_id.as_ref().and_then(|thread| snapshot.assignment_previews.get(thread));
	position
		.gap(px(4.))
		.p(px(8.))
		.child(name_row)
		.child(status_row)
		.child(actions().child(action("Open chat", move || client.open(id.clone()))))
		.when(!parents.is_empty(), |v| {
			v.child(note(format!("Prerequisites: {}\nWaiting for: {}", parents.len(), blockers)))
		})
		.when_some(assignment, |v, value| v.child(note(value).truncate()))
		.into_element()
}

#[cfg(test)]
mod tests {
	use super::*;
	use decodex_protocol::{
		AgentDispatchStateDto as Dispatch, AgentWorkKindDto, AgentWorkStatusDto as Status,
	};
	use nsh_core::prelude::{EventKind, EventPayload, size};

	fn snapshot() -> AgentSnapshotDto {
		let work_items = ["owner", "source", "result", "finished", "other"]
			.into_iter()
			.map(|id| AgentWorkItemDto {
				id: id.to_owned(),
				parent_goal_id: (!matches!(id, "owner" | "other")).then(|| "owner".into()),
				kind: AgentWorkKindDto::Task,
				title: id.to_owned(),
				codex_thread_id: None,
				active_turn_id: None,
				dispatch_state: Dispatch::Idle,
				status: if matches!(id, "source" | "finished") {
					Status::Resolved
				} else {
					Status::Open
				},
				next_check_at_micros: None,
				created_at_micros: 0,
				updated_at_micros: 0,
			})
			.collect();
		AgentSnapshotDto {
			assistant: Default::default(),
			agents: Default::default(),
			guardian: Default::default(),
			portfolio: Default::default(),
			archived_work_ids: Default::default(),
			side_chat_sources: Default::default(),
			agent_slots: Default::default(),
			conversation_titles: Default::default(),
			assignment_previews: Default::default(),
			context_references: vec![],
			connection_initializing: false,
			runtime_source: None,
			projects: vec![],
			work_items,
			dependencies: vec![edge("source", "result")],
			pending_events: vec![],
		}
	}

	#[test]
	fn inspecting_a_prerequisite_does_not_redirect_the_chat() {
		use nsh_core::{ApproxTextEngine, Core, MountItem, element::Root};
		#[nsh_core::prelude::component]
		fn DockHost() -> impl IntoElement {
			let client = Client::new();
			client.snapshot.set(Some(std::rc::Rc::new(snapshot())));
			client.selected.set(Some("result".into()));
			view().size_full().child(crate::work::dock(client)).child(text(move || {
				format!("Recipient: {}", client.selected.get().unwrap_or_default())
			}))
		}
		let mut core = Core::new(ApproxTextEngine, size(px(800.), px(240.)));
		core.mount_root(&Root::of::<DockHost>());
		let first = core.commit().expect("Dock");
		let source = first
			.items
			.iter()
			.find_map(|item| match item {
				MountItem::ViewProps { id, props }
					if props.accessibility.label.as_deref()
						== Some("source (Resolved). Show task details.") =>
					Some(*id),
				_ => None,
			})
			.expect("source node");
		assert!(core.component_event(source, EventKind::Press, &EventPayload::None));
		let focus = core.commit().expect("prerequisite details");
		assert!(focus.items.iter().any(|item|matches!(item,MountItem::ViewProps{props,..} if props.accessibility.label.as_deref()==Some("result (Open). Show task details."))));
		assert!(
			!focus.items.iter().any(
				|item| matches!(item,MountItem::Text{text,..} if text.text=="Recipient: source")
			)
		);
	}

	#[test]
	fn scoped_graph_keeps_a_completed_prerequisite_and_marks_uncertain_execution() {
		let mut snapshot = snapshot();
		let visible = layout(&snapshot, Some("result"), false);
		assert_eq!(
			visible.nodes.iter().map(|(item, _)| item.id.as_str()).collect::<Vec<_>>(),
			["source", "result"]
		);
		assert_eq!(visible.nodes[1].1.width, 360.);
		assert_eq!(visible.edges.len(), 1);
		assert!(!visible.edges[0].blocked);
		assert!(!visible.edges[0].reports);
		snapshot.work_items[1].dispatch_state = Dispatch::Unknown;
		let expanded = layout(&snapshot, Some("result"), true);
		assert!(expanded.edges[0].blocked);
		assert!(expanded.nodes.iter().any(|(item, _)| item.id == "finished"));
		assert!(!expanded.nodes.iter().any(|(item, _)| item.id == "other"));
	}

	#[test]
	fn reporting_lines_never_claim_dependencies() {
		let mut snapshot = snapshot();
		snapshot.dependencies.clear();
		let visible = layout(&snapshot, Some("owner"), false);
		assert_eq!(visible.nodes.len(), 2);
		assert_eq!(visible.edges.len(), 1);
		let edge = &visible.edges[0];
		assert!(edge.reports && !edge.blocked);
		assert!(edge.from.x + edge.from.width < edge.to.x);
	}

	fn edge(from: &str, to: &str) -> AgentDependencyDto {
		AgentDependencyDto { depends_on_id: from.into(), work_item_id: to.into() }
	}

	#[test]
	fn completed_filter_keeps_only_needed_predecessors() {
		let edges = [edge("first", "middle"), edge("middle", "last"), edge("closed", "other")];
		let visible = prerequisites(BTreeSet::from(["last"]), &edges);
		assert_eq!(visible, BTreeSet::from(["first", "middle", "last"]));
		let (cols, cycle) = columns(visible, &edges);
		assert!(!cycle);
		assert_eq!((cols["first"], cols["middle"], cols["last"]), (0, 1, 2));
	}

	#[test]
	fn cycles_stay_inspectable_in_the_last_column() {
		let edges = [edge("x", "y"), edge("y", "x"), edge("begin", "x")];
		let visible = prerequisites(BTreeSet::from(["x"]), &edges);
		let (cols, cycle) = columns(visible, &edges);
		assert!(cycle);
		assert_eq!((cols["begin"], cols["x"], cols["y"]), (0, 1, 1));
	}

	#[test]
	fn fit_and_pan_keep_nodes_and_endpoints_aligned() {
		let extents = (1000., 200.);
		let size = (500., 300.);
		let card = Card { x: 32., y: 20., width: 190., height: 66. };
		let transform = Camera::default().project(size, extents);
		assert_eq!(transform.scale, 0.5);
		let original = transform.card(card);
		let moved =
			Camera { x: 20., y: -30., ..Camera::default() }.project(size, extents).card(card);
		assert_eq!(moved.x + moved.width, original.x + original.width + 20.);
		assert_eq!(moved.y + moved.height / 2., original.y + original.height / 2. - 30.);
	}
}
