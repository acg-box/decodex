//! A tool disclosure links to its exact turn and the recorded recipients of a native call.
use std::{collections::HashSet, rc::Rc};

use decodex_protocol::{AgentActivityDto, ConversationMatch, EntityId, WireText};
use nsh_core::prelude::{
	AccessibilityState, Accessible, FluentBuilder, Interactive, ParentElement, Signal, Styled,
	View, computed, dynamic, px, use_context, view,
};

use super::{super::model::Turn, Client, Key, arrow, caption, control, output, reveal, toggle};
use crate::islands::Roster;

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
	let open = computed(move || expanded.with(|keys| keys.contains(&owner)));
	let detail = metadata(data);
	view()
		.gap(px(4.))
		.when(!recipients.is_empty(), |v| v.child(agents(client, &thread, recipients)))
		.child(
			view()
				.flex_row()
				.flex_wrap()
				.items_center()
				.gap(px(4.))
				.when_some(hit.and_then(super::super::find::show_context), |v, button| {
					v.child(button)
				})
				.child(
					control("Technical details")
						.h(px(26.))
						.px(px(6.))
						.gap(px(5.))
						.accessibility_state(move || AccessibilityState {
							expanded: Some(open.get()),
							..Default::default()
						})
						.child(caption("Technical details"))
						.child(arrow(open))
						.on_press(move || toggle(expanded, &key)),
				),
		)
		.child(reveal::disclosure(open, None, move || output(detail.clone())))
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

pub(crate) fn agents(client: Client, thread: &str, recipients: &[String]) -> View {
	let Some(owner) = client.selected.get_untracked() else { return view() };
	let Some(roster) = use_context::<Roster>() else { return view() };
	if !client.snapshot.with_untracked(|snapshot| {
		snapshot.as_ref().is_some_and(|snapshot| {
			snapshot
				.work_items
				.iter()
				.any(|item| item.id == owner && item.codex_thread_id.as_deref() == Some(thread))
		})
	}) {
		return view();
	}
	roster.request(owner.clone());
	let targets = recipients.to_vec();
	view().flex_row().flex_wrap().gap(px(4.)).child(dynamic(move || {
		roster.0.with(|current| {
			let children = current.as_ref().filter(|c| c.owner == owner)?;
			Some(view().flex_row().flex_wrap().gap(px(4.)).children(targets.iter().filter_map(
				|id| {
					let child =
						children.agents.iter().find(|agent| &agent.thread_id == id)?.clone();
					let label = format!("Open {}", child.title);
					let work = owner.clone();
					Some(
						control(&label)
							.h(px(26.))
							.px(px(6.))
							.child(caption(label))
							.on_press(move || crate::work::open_child(work.clone(), child.clone())),
					)
				},
			)))
		})
	}))
}
