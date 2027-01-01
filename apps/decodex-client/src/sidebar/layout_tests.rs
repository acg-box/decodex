use std::collections::HashMap;

use nsh_core::{
	ApproxTextEngine, Core, MountItem,
	element::Root,
	prelude::{
		self, Bounds, Component, Environment, EventKind, EventPayload, FontWeight, IntoElement,
		NoEvent, Scope,
	},
};

use crate::{Client, client::tests};
use decodex_protocol::ProjectDto;

struct Navigation;
impl Component for Navigation {
	type Event = NoEvent;
	type Props = ();

	fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
		let client = Client::new();
		let mut snapshot = tests::snapshot(&["visit-1"]);

		snapshot.work_items[0].title = "Visit".into();

		client.selected.set(Some("visit-1".to_owned()));
		snapshot.projects.push(ProjectDto {
			id: "orchard".into(),
			name: "Orchard".into(),
			agent_ids: vec!["visit-1".into()],
			directory: "/orchard".into(),
			native_project_id: None,
			lead_agent_id: None,
		});
		client.snapshot.set(Some(snapshot.into()));

		super::panel(client, prelude::computed(|| 1.))
	}
}

#[tokio::test]
async fn navigation_keeps_one_grid_at_both_ends_and_across_the_directory() {
	for (width, height) in [(240., 650.), (188., 310.)] {
		let window = prelude::size(prelude::px(width), prelude::px(height));
		let mut core = Core::new(ApproxTextEngine, window);

		core.set_environment(Environment {
			window,
			reduce_motion: true,
			pixel_ratio: 2.,
			..Default::default()
		});
		core.mount_root(&Root::new::<Navigation>(|| ()));

		let mut nodes = HashMap::new();

		for _ in 0..5 {
			core.run_component_tasks();

			let Some(batch) = core.commit() else { break };

			for item in batch.items {
				match item {
					MountItem::Frame { id, frame } => {
						core.component_event(id, EventKind::Layout, &EventPayload::Layout(frame));
					},
					MountItem::ViewProps { id, props } =>
						if let Some(key) = props.test_id {
							nodes.insert(key.to_string(), id);
						},
					MountItem::Text { id, text, .. } => {
						assert_ne!(text.text, "…", "missing navigation symbol");

						if [
							"Search",
							"Assistant",
							"Automations",
							"Codex conversations",
							"Archived",
							"O",
							"rchard",
							"V",
							"isit",
						]
						.contains(&text.text.as_str())
						{
							assert!(
								text.spans
									.iter()
									.all(|s| s.style.font_weight == FontWeight::NORMAL.0)
							);

							nodes.insert(text.text.clone(), id);
						}
					},
					_ => {},
				}
			}
		}

		let frame = |key: &str| {
			let m = core
				.measure(*nodes.get(key).unwrap_or_else(|| panic!("missing {key} at {width}")))
				.unwrap();

			Bounds::new(m.page, m.frame.size)
		};
		let rows = [
			("navigation-command-entry", "Search"),
			("navigation-section-assistant", "Assistant"),
			("navigation-automations", "Automations"),
			("codex-conversations", "Codex conversations"),
			("archive-browser", "Archived"),
		]
		.map(|(key, name)| {
			let row = frame(key);
			let text = frame(name);

			assert_eq!(row.left(), prelude::px(6.));
			assert_eq!(row.right(), prelude::px(width - 6.));
			assert_eq!(row.size.height, prelude::px(28.));
			assert_eq!(text.left(), prelude::px(34.));
			assert!((text.center().y - row.center().y).0.abs() <= 0.5);

			row
		});

		assert_eq!(rows[0].top(), prelude::px(6.));
		assert_eq!(rows[4].bottom(), prelude::px(height - 6.));

		for i in [0, 1, 3] {
			assert_eq!(rows[i + 1].top() - rows[i].bottom(), prelude::px(2.));
		}

		let directory = frame("navigation-directory");

		assert_eq!(directory.top() - rows[2].bottom(), rows[3].top() - directory.bottom());

		let pins = frame("navigation-section-pin");
		let projects = frame("navigation-section-projects");

		assert_eq!(pins.top() - rows[2].bottom(), prelude::px(8.));
		assert_eq!(projects.top() - pins.bottom(), prelude::px(2.));
		assert_eq!(frame("project-header-orchard").top() - projects.bottom(), prelude::px(2.));
		assert_eq!(frame("O").left(), prelude::px(14.));
		assert_eq!(frame("V").left(), frame("Archived").left());
		assert_eq!(frame("V").center().y - frame("O").center().y, prelude::px(30.));
	}
}
