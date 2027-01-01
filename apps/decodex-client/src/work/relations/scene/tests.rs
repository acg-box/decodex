use std::rc::Rc;

use nsh_core::{
	ApproxTextEngine, Core, MountBatch, MountItem,
	element::Root,
	prelude::{
		self, Bounds, Component, EventKind, EventPayload, IntoElement, Memo, NoEvent,
		ParentElement as _, Scope, view,
	},
};

use crate::{
	settings::colors::PRESETS,
	work::relations::{
		Kind, Layout, geometry,
		scene::{
			Client, Inspection, Mode, Presentation, Stage, Target, controls,
			data::{Row, Source},
		},
	},
	workspace,
};

struct FirstFit;
impl Component for FirstFit {
	type Event = NoEvent;
	type Props = ();

	fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
		let stage = Stage::new(Client::new(), actors(35));

		stage.viewport.set((1_016., 274.));

		prelude::text(move || {
			let frame = stage.picture.get();
			let expected = Layout::new(stage.camera.get().zoom);

			if frame.0.nodes.len() == 35 && expected.points() && frame.0.layout.points() {
				"Fitted overview"
			} else {
				"Unfitted"
			}
		})
	}
}

struct Dock;
impl Component for Dock {
	type Event = NoEvent;
	type Props = ();

	fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
		let client = Client::new();

		for content in [
			"Read three files.\nReview access.\nLast step.",
			"確認已經完成的項目".repeat(20).as_str(),
		] {
			let rows = geometry::lines(content, 130., 12.);

			assert_eq!(rows.len(), 2);
			assert!(rows[1].ends_with('…'));
		}

		let open = prelude::signal(true);
		let source = actors(6);

		view().child(controls::dock_button("Toggle", move || open.update(|b| *b = !*b))).child(
			prelude::when(open, move || {
				let stage = Stage::new(client, source);

				stage.viewport.set((388., 180.));
				stage.picked.set(Inspection::Actor {
					key: "A6".into(),
					work: "A6".into(),
					native: None,
				});

				view()
					.child(controls::toolbar(stage))
					.child(controls::dock_button("Enlarge", move || {
						workspace::expand_dock();

						stage.measure(&Bounds::new(
							prelude::point(prelude::px(0.), prelude::px(0.)),
							prelude::size(prelude::px(388.), prelude::px(520.)),
						));
					}))
					.child(controls::dock_button("Move A5", move || {
						stage.manual();
						stage.positions.update(|p| {
							p.insert("A5".into(), (280., 160.));
						});
					}))
					.child(controls::dock_button("Group", move || {
						stage.switch_layout(Mode::Grouped)
					}))
					.child(controls::dock_button("Tree view", move || {
						stage.switch_layout(Mode::Tree)
					}))
					.child(controls::dock_button("Gather", move || {
						stage.switch_presentation(Presentation::Together)
					}))
					.child(controls::dock_button("Separate", move || {
						stage.switch_presentation(Presentation::Links)
					}))
					.child(prelude::text(move || {
						let _ = stage.options.get();
						let moved = stage.positions.with(|p| p.get("A5") == Some(&(280., 160.)));

						match (stage.fixed.get(), moved) {
							(true, true) => "Manually positioned",
							(false, true) => "Position restored in frame",
							(false, false) => "Automatic frame",
							_ => "Pinned camera",
						}
					}))
					.child(controls::dock_button("Shorten", move || {
						stage.viewport.set((340., 44.));
					}))
					.child(prelude::text(move || {
						let (width, height) = stage.viewport.get();
						let camera = stage.camera.get();
						let frame = stage.picture.get();

						if camera.zoom == 1. {
							let Some(node) = frame.0.nodes.iter().find(|n| n.key == "A6") else {
								return "Loading";
							};
							let rect = node.screen_rect(camera.zoom, camera.pan);

							if (rect.x + rect.width / 2. - width / 2.).abs() < 1.
								&& (rect.y + rect.height / 2. - height / 2.).abs() < 1.
							{
								if height > 500. {
									"Focused in expanded Dock"
								} else {
									"Focused reviewer"
								}
							} else {
								"Wrong agent"
							}
						} else if frame.0.nodes.len() == 6
							&& frame.0.nodes.iter().all(|node| {
								let (x, y) = node.connection_center();

								(0. ..=width).contains(&(x * camera.zoom + camera.pan.0))
									&& (0. ..=height).contains(&(y * camera.zoom + camera.pan.1))
							}) {
							if height < 48. {
								"Visible above the legend"
							} else {
								"All six visible"
							}
						} else {
							"Missing agents"
						}
					}))
			}),
		)
	}
}

struct TaskListFixture;
impl Component for TaskListFixture {
	type Event = NoEvent;
	type Props = ();

	fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
		let client = Client::new();

		super::show_thread_in_graph(client, "thread-35".into());

		let stage = Stage::new(client, actors(35));

		stage.viewport.set((510., 400.));

		view().child(controls::dock_button("Frame", move || stage.fit(Target::All))).child(
			prelude::text(move || {
				let camera = stage.camera.get();
				let frame = stage.picture.get();

				if stage.picked.get().actor_key() != Some("A35") {
					return "No selection";
				}

				let Some(node) = frame.0.nodes.iter().find(|n| n.key == "A35") else {
					return "Loading";
				};
				let rect = node.screen_rect(camera.zoom, camera.pan);

				if camera.zoom < 1. {
					"Framed"
				} else if (rect.x + rect.width / 2. - 255.).abs() < 1.
					&& (rect.y + rect.height / 2. - 200.).abs() < 1.
				{
					"Centered"
				} else {
					"Outside"
				}
			}),
		)
	}
}

#[test]
fn link_strokes_and_legend_use_the_current_appearance() {
	for (theme, _, dark, light) in PRESETS {
		for p in [light, dark] {
			for (kind, ink) in [
				(Kind::Assigned, p.text_muted),
				(Kind::Spawned, p.text_muted),
				(Kind::Control, p.text_muted),
				(Kind::Wait, p.status_warning),
				(Kind::Returned, p.status_success),
				(Kind::Message, p.blue),
				(Kind::Context, p.accent),
				(Kind::Resource, p.blue),
			] {
				assert_eq!(kind.color(p), ink, "{theme} {kind:?} on canvas #{:06x}", p.canvas);
			}
		}
	}
}

fn actors(count: usize) -> Memo<Rc<Source>> {
	prelude::computed(move || {
		Rc::new(Source {
			rows: (1..=count)
				.map(|n| {
					let key = format!("A{n}");

					Row {
						key: key.clone(),
						number: key.clone(),
						work: key.clone(),
						title: key.clone(),
						task: key,
						scope: String::new(),
						workspace: None,
						thread: Some(format!("thread-{n}")),
						native: None,
						brief: Default::default(),
						status: "Idle".into(),
					}
				})
				.collect(),
			..Source::default()
		})
	})
}

#[test]
fn first_graph_uses_the_measured_zoom_before_any_animation_tick() {
	let mut core =
		Core::new(ApproxTextEngine, prelude::size(prelude::px(1_016.), prelude::px(274.)));

	core.mount_root(&Root::new::<FirstFit>(|| ()));

	let batch = core.commit().expect("first layout");

	assert!(batch.items.iter().any(
		|item| matches!(item, MountItem::Text { text, .. } if text.text == "Fitted overview")
	));
}

#[test]
fn showing_a_thread_from_the_task_list_centers_it_once_on_a_cold_dock() {
	let mut core = Core::new(ApproxTextEngine, prelude::size(prelude::px(510.), prelude::px(400.)));

	core.mount_root(&Root::new::<TaskListFixture>(|| ()));

	let first = core.commit().expect("open agent");
	let has = |batch: &MountBatch, expected: &str| {
		batch
			.items
			.iter()
			.any(|item| matches!(item, MountItem::Text { text,.. } if text.text == expected))
	};

	assert!(has(&first, "Centered"));

	let button = first
		.items
		.iter()
		.find_map(|item| match item {
			MountItem::ViewProps { id, props }
				if props.accessibility.label.as_deref() == Some("Frame") =>
				Some(*id),
			_ => None,
		})
		.expect("frame button");

	assert!(core.component_event(button, EventKind::Press, &EventPayload::None));
	assert!(has(&core.commit().expect("frame all"), "Framed"));
}

#[test]
fn a_narrow_dock_keeps_its_zoom_target_across_reopening_and_can_frame_everyone() {
	let mut core = Core::new(ApproxTextEngine, prelude::size(prelude::px(388.), prelude::px(250.)));

	core.mount_root(&Root::new::<Dock>(|| ()));

	let first = core.commit().expect("open Dock");
	let has = |batch: &MountBatch, expected: &str| {
		batch
			.items
			.iter()
			.any(|item| matches!(item,MountItem::Text{text,..} if text.text == expected))
	};
	let mut press = |batch: &MountBatch, label: &str| {
		let id = batch
			.items
			.iter()
			.find_map(|item| match item {
				MountItem::ViewProps { id, props, .. }
					if props.accessibility.label.as_deref() == Some(label) =>
					Some(*id),
				_ => None,
			})
			.unwrap_or_else(|| panic!("missing {label}"));

		assert!(core.component_event(id, EventKind::Press, &EventPayload::None));

		core.commit().expect("toolbar change")
	};
	let zoom_in_disabled = |batch: &MountBatch| {
		batch.items.iter().find_map(|item| match item {
			MountItem::ViewProps { props, .. }
				if props.accessibility.label.as_deref() == Some("Zoom in (maximum 100%)") =>
				Some(props.accessibility.state.disabled),
			_ => None,
		})
	};

	assert!(has(&first, "All six visible"));
	assert_eq!(zoom_in_disabled(&first), Some(false));

	let focused = press(&first, "Reset zoom to 100%");

	assert!(has(&focused, "Focused reviewer"));
	assert_eq!(zoom_in_disabled(&focused), Some(true));

	press(&first, "Toggle");

	let restored = press(&first, "Toggle");

	assert!(has(&restored, "Focused reviewer"));

	let enlarged = press(&restored, "Enlarge");

	assert!(has(&enlarged, "Focused in expanded Dock"));

	let framed = press(&restored, "Frame agents (minimum 5%)");

	assert!(has(&framed, "All six visible"));
	assert_eq!(zoom_in_disabled(&framed), Some(false));
	assert!(has(&press(&restored, "Move A5"), "Manually positioned"));
	assert!(has(&press(&restored, "Group"), "Automatic frame"));

	press(&restored, "Gather");
	press(&restored, "Tree view");

	assert!(has(&press(&restored, "Separate"), "Position restored in frame"));

	press(&restored, "Restore automatic layout");

	let short = press(&restored, "Shorten");

	assert!(has(&short, "Visible above the legend"));
}
