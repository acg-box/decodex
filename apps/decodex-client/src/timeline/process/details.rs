//! A tool disclosure links to its exact turn and the recorded recipients of a native call.
use std::{collections::HashSet, rc::Rc};

use nsh_core::prelude::{
	self, AccessibilityState, Accessible as _, FluentBuilder as _, Interactive as _,
	ParentElement as _, Signal, Styled as _, View,
};

use crate::{
	islands::Roster,
	timeline::{
		self,
		model::Turn,
		process::{self, Client, Key, reveal},
	},
	work,
};
use decodex_protocol::{AgentActivityDto, ConversationMatch, EntityId, WireText};

pub(super) fn references(
	client: Client,
	(thread, turn_id, item_id): (String, WireText, WireText),
	data: &AgentActivityDto,
	recipients: &[String],
	expanded: Signal<HashSet<Key>>,
) -> View {
	let hit = EntityId::new(&thread).ok().map(|thread_id| {
		Rc::new(ConversationMatch { thread_id, turn_id, item_id, snippet: data.label.clone() })
	});
	let key = Key::Technical(
		Turn { thread: thread.clone(), turn: data.turn_id.clone() },
		data.item_id.clone(),
	);
	let owner = key.clone();
	let open = prelude::computed(move || expanded.with(|keys| keys.contains(&owner)));
	let detail = metadata(data);

	prelude::view()
		.gap(prelude::px(4.))
		.when(!recipients.is_empty(), |v| v.child(participant_links(client, &thread, recipients)))
		.child(
			prelude::view()
				.flex_row()
				.flex_wrap()
				.items_center()
				.gap(prelude::px(4.))
				.when_some(hit.and_then(super::super::find::show_context), |v, button| {
					v.child(button)
				})
				.child(
					timeline::control("Technical details")
						.h(prelude::px(26.))
						.px(prelude::px(6.))
						.gap(prelude::px(5.))
						.accessibility_state(move || AccessibilityState {
							expanded: Some(open.get()),
							..Default::default()
						})
						.child(timeline::caption("Technical details"))
						.child(process::arrow(open))
						.on_press(move || process::toggle(expanded, &key)),
				),
		)
		.child(reveal::disclosure(open, None, move || process::output(detail.clone())))
}

pub(crate) fn participant_links(client: Client, thread: &str, recipients: &[String]) -> View {
	let Some(owner) = client.selected.get_untracked() else { return prelude::view() };
	let Some(roster) = prelude::use_context::<Roster>() else { return prelude::view() };

	if !client.snapshot.with_untracked(|snapshot| {
		snapshot.as_ref().is_some_and(|snapshot| {
			snapshot
				.work_items
				.iter()
				.any(|item| item.id == owner && item.codex_thread_id.as_deref() == Some(thread))
		})
	}) {
		return prelude::view();
	}

	roster.request(owner.clone());

	let targets = recipients.to_vec();

	prelude::view().flex_row().flex_wrap().gap(prelude::px(4.)).child(prelude::dynamic(move || {
		roster.0.with(|current| {
			let children = current.as_ref().filter(|c| c.owner == owner)?;

			Some(prelude::view().flex_row().flex_wrap().gap(prelude::px(4.)).children(
				targets.iter().filter_map(|id| {
					let child =
						children.agents.iter().find(|agent| &agent.thread_id == id)?.clone();
					let label = format!("Open {}", child.title);
					let work = owner.clone();

					Some(
						timeline::control(&label)
							.h(prelude::px(26.))
							.px(prelude::px(6.))
							.child(timeline::caption(label))
							.on_press(move || work::open_child(work.clone(), child.clone())),
					)
				}),
			))
		})
	}))
}

fn metadata(data: &AgentActivityDto) -> String {
	let mut fields = vec![
		format!("Type: {}", data.kind),
		format!("Status: {}", data.status),
		format!("Turn: {}", data.turn_id),
		format!("Call: {}", data.item_id),
	];

	if let Some(plugin) = &data.plugin_id {
		fields.push(format!("Plugin: {plugin}"));
	}
	if let Some(hint) = data.read_only_hint {
		fields.push(format!("Read-only hint: {hint}"));
	}

	fields.join("\n")
}
