//! A direct reply is scoped to one inspected Codex descendant, not the main composer.
use std::collections::HashMap;

use crate::{
	Client,
	client::ActionResult,
	work::{action, actions, ink, note, tint},
};
use decodex_protocol::{
	AgentActionDto, AgentClient, EntityId, HistoryText, NativeAgentsResult, WireText,
};
use nsh_core::{
	element::input,
	prelude::{
		Accessible, Composition, Element, IntoElement, Memo, ParentElement, Signal, Stored, Styled,
		SubmitBehavior, View, computed, dynamic, px, resource, rgb, rgba, signal, stored, view,
	},
};

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct Target {
	profile: String,
	source: Option<EntityId>,
	root: String,
	work: EntityId,
	thread: WireText,
}

pub(super) fn target(client: Client, work: EntityId, thread: EntityId) -> Memo<Option<Target>> {
	computed(move || {
		if !client.connected.get() {
			return None;
		}
		let snapshot = client.snapshot.get()?;
		let parent = snapshot.work_items.iter().find(|w| w.id == work.as_str())?;
		Some(Target {
			profile: client.profile.get()?.draft_scope_key(),
			source: snapshot.runtime_source.clone(),
			root: parent.codex_thread_id.clone()?,
			work: work.clone(),
			thread: WireText::new(thread.as_str()).ok()?,
		})
	})
}

#[derive(Default)]
struct Draft {
	text: String,
	feedback: Option<&'static str>,
	uncertain: bool,
	revision: u64,
}
impl Draft {
	fn finish(&mut self, work: &str, sent: Option<&str>, result: ActionResult) {
		self.revision += 1;
		self.feedback = match result {
			ActionResult::Accepted(id) if id == work =>
				if let Some(text) = sent {
					if self.text == text {
						self.text.clear();
					}
					Some("Sent.")
				} else {
					None
				},
			ActionResult::Rejected => Some(
				"The request was rejected. Check the current conversation before trying again.",
			),
			_ if sent.is_some() => {
				self.uncertain = true;
				Some("Delivery is unconfirmed. Check the transcript before sending again.")
			},
			_ => Some("The connection could not be confirmed."),
		};
	}
}

#[derive(Clone, Copy)]
pub(crate) struct Inputs {
	drafts: Stored<HashMap<Target, Draft>>,
	changed: Signal<u64>,
}
impl Inputs {
	pub(crate) fn new() -> Self {
		Self { drafts: stored(HashMap::new()), changed: signal(0) }
	}

	pub(crate) fn forget(self, work: &str) {
		self.drafts.with(|drafts| drafts.retain(|key, _| key.work.as_str() != work));
	}

	pub(super) fn revision(self, target: Option<&Target>) -> u64 {
		self.changed.get();
		self.drafts.with(|drafts| target.and_then(|t| drafts.get(t)).map_or(0, |d| d.revision))
	}

	fn finish(self, target: Target, text: Option<String>, result: ActionResult) {
		let work = target.work.clone();
		self.drafts.with(|drafts| {
			drafts.entry(target).or_default().finish(work.as_str(), text.as_deref(), result)
		});
		self.changed.update(|v| *v += 1);
	}
}

enum Reply {
	Connect,
	Parent,
	Direct(Option<WireText>),
}
fn capability(target: &Target, observation: NativeAgentsResult) -> Option<(Reply, String)> {
	let NativeAgentsResult::Conversation {
		thread_id,
		can_input,
		active_turn,
		model,
		reasoning_effort,
		permission_mode,
		service_tier,
	} = observation
	else {
		return None;
	};
	if thread_id != target.thread.as_str() {
		return None;
	}
	let permissions = permission_mode.map_or("Permissions not reported", |mode| mode.label());
	let speed = service_tier.as_deref().map_or("Speed not reported", crate::composer::speed_label);
	let description = format!(
		"{} ({}, {permissions}, {speed})",
		model.as_deref().unwrap_or("Model unknown"),
		reasoning_effort.as_deref().unwrap_or("Effort unknown")
	);
	let reply = match can_input {
		None => Reply::Connect,
		Some(false) => Reply::Parent,
		Some(true) => Reply::Direct(active_turn.map(WireText::new).transpose().ok()?),
	};
	Some((reply, description))
}

pub(super) fn editor(
	client: Client,
	target: Memo<Option<Target>>,
	revision: Memo<u64>,
) -> impl IntoElement {
	let observed = resource(
		move || Some((client.profile.get()?, target.get()?, revision.get())),
		|(profile, owner, revision), _| async move {
			crate::background(async move {
				let response = AgentClient::new(profile)
					.native_agents(owner.work.clone(), Some(owner.thread.clone()), None)
					.await
					.ok()?;
				Some((owner, revision, response))
			})
			.await
		},
	);
	let state = client.native;
	let focus = stored(None::<Target>);
	let status = computed(move || {
		let key = target.get()?;
		state.changed.get();
		state.drafts.with(|d| d.get(&key).map(|v| (v.feedback, v.uncertain)))
	});
	let uncertain = computed(move || status.get().is_some_and(|v| v.1));
	view().gap(px(5.)).child(dynamic(move || status.get().and_then(|v| v.0).map(note))).child(
		dynamic(move || {
			let panel = view().gap(px(5.));
			let Some(key) = target.get() else { return panel.child(note("Reconnect to reply.")) };
			if observed.loading() {
				return panel.child(note("Checking input access…"));
			}
			let reply = observed
				.get()
				.flatten()
				.filter(|(actual, r, _)| {
					*actual == key && *r == revision.get() && observed.error().is_none()
				})
				.and_then(|(_, _, r)| capability(&key, r));
			let Some((reply, description)) = reply else {
				return panel
					.child(note("Input access is unavailable."))
					.child(action("Check again", move || observed.refetch()));
			};
			let panel = panel.child(note(description).selectable(true));
			match reply {
				Reply::Connect => panel.child(
					action("Connect to reply", move || {
						if target.get_untracked().as_ref() != Some(&key)
							|| client.busy.get_untracked()
						{
							return;
						}
						focus.replace(Some(key.clone()));
						let request = AgentActionDto::PrepareNativeAgent {
							work_id: key.work.clone(),
							thread_id: key.thread.clone(),
						};
						let destination = key.clone();
						client
							.track(request, move |result| state.finish(destination, None, result));
					})
					.disabled(move || client.busy.get()),
				),
				Reply::Parent => panel.child(note("Send follow-ups through the parent agent.")),
				Reply::Direct(_) if uncertain.get() =>
					panel.child(action("I checked the transcript", move || {
						state.drafts.with(|d| {
							if let Some(s) = d.get_mut(&key) {
								s.uncertain = false;
								s.feedback = None
							}
						});
						state.changed.update(|v| *v += 1);
					})),
				Reply::Direct(turn) => {
					let focus = focus.replace(None).as_ref() == Some(&key);
					panel.child(composer(client, target, key, turn, focus))
				},
			}
		}),
	)
}

fn composer(
	client: Client,
	current: Memo<Option<Target>>,
	key: Target,
	turn: Option<WireText>,
	focus: bool,
) -> View {
	let drafts = client.native.drafts;
	let composing = signal(false);

	let write = key.clone();
	let label = if turn.is_some() { "Steer subagent" } else { "Send to subagent" };
	let text = signal(drafts.with(|d| d.get(&key).map_or_else(String::new, |v| v.text.clone())));
	let submit = move |s: &str| {
		if composing.get_untracked()
			|| client.busy.get_untracked()
			|| s.trim().is_empty()
			|| current.get_untracked().as_ref() != Some(&key)
			|| drafts.with(|d| d.get(&key).is_some_and(|v| v.uncertain))
		{
			return;
		}
		let Ok(message) = HistoryText::new(s) else {
			return client.error("Shorten the message and try again.".into());
		};
		let destination = key.clone();
		let sent = s.to_owned();
		client.track(
			AgentActionDto::NativeAgentInput {
				work_id: key.work.clone(),
				thread_id: key.thread.clone(),
				text: message,
				expected_turn: turn.clone(),
			},
			move |result| client.native.finish(destination, Some(sent), result),
		);
	};
	view()
		.gap(px(6.))
		.child(
			input()
				.label("Message to subagent")
				.auto_focus(focus)
				.placeholder("Message to subagent")
				.w_full()
				.font_family(crate::settings::font_family)
				.min_h(px(42.))
				.max_h(px(130.))
				.p(px(8.))
				.rounded(px(7.))
				.bg(|| rgba(tint()))
				.text_size(px(12.5))
				.line_height(px(19.))
				.text_color(|| rgb(ink()))
				.multiline(true)
				.auto_correct(false)
				.value(text)
				.on_change(move |s: &str| {
					crate::islands::status::writing();
					text.set(s.to_owned());
					let clear = drafts.with(|map| {
						let d = map.entry(write.clone()).or_default();
						d.text = s.into();
						d.feedback.take().is_some()
					});
					if clear {
						client.native.changed.update(|v| *v += 1)
					}
				})
				.on_composition_change(move |e: &Composition| composing.set(e.composing))
				.submit_behavior(SubmitBehavior::Submit)
				.on_submit(submit.clone()),
		)
		.child(actions().child(action(label, move || submit(&text.get_untracked())).disabled(
			move || client.busy.get() || composing.get() || text.get().trim().is_empty(),
		)))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_late_receipt_only_removes_the_unchanged_message() {
		let mut draft = Draft { text: "More recent edit".into(), ..Default::default() };
		draft.finish("parent", Some("Previous reply"), ActionResult::Accepted("parent".into()));
		assert_eq!(draft.text, "More recent edit");
		draft.finish("parent", Some("More recent edit"), ActionResult::Rejected);
		assert_eq!(draft.text, "More recent edit");
		draft.finish("parent", Some("More recent edit"), ActionResult::Accepted("parent".into()));
		assert!(draft.text.is_empty());
		assert_eq!(draft.revision, 3);
	}

	#[test]
	fn an_ambiguous_receipt_keeps_the_message_and_prevents_blind_resending() {
		for response in [ActionResult::Unknown, ActionResult::Accepted("other".into())] {
			let mut draft = Draft { text: "Keep".into(), ..Default::default() };
			draft.finish("parent", Some("Keep"), response);
			assert!(draft.uncertain);
			assert_eq!(draft.text, "Keep");
		}
	}

	#[test]
	fn native_capabilities_are_bound_to_one_child_and_the_observed_turn() {
		let target = Target {
			profile: "fixture".into(),
			source: None,
			root: "parent".into(),
			work: EntityId::new("work").unwrap(),
			thread: WireText::new("child").unwrap(),
		};
		let observation =
			|thread: &str, can_input, active_turn: Option<&str>| NativeAgentsResult::Conversation {
				thread_id: thread.into(),
				model: None,
				reasoning_effort: None,
				can_input,
				active_turn: active_turn.map(str::to_owned),
				permission_mode: None,
				service_tier: None,
			};
		assert!(capability(&target, observation("sibling", Some(true), None)).is_none());
		assert_eq!(
			capability(&target, observation("child", Some(true), None)).unwrap().1,
			"Model unknown (Effort unknown, Permissions not reported, Speed not reported)"
		);
		let mut observed = observation("child", Some(true), None);
		if let NativeAgentsResult::Conversation { model, reasoning_effort, service_tier, .. } =
			&mut observed
		{
			*model = Some("child model".into());
			*reasoning_effort = Some("medium".into());
			*service_tier = Some("priority".into());
		}
		assert_eq!(
			capability(&target, observed).unwrap().1,
			"child model (medium, Permissions not reported, Fast)"
		);
		assert!(matches!(
			capability(&target, observation("child", Some(false), None)),
			Some((Reply::Parent, _))
		));
		assert!(matches!(
			capability(&target, observation("child", None, None)),
			Some((Reply::Connect, _))
		));
		assert!(matches!(
			capability(&target, observation("child", Some(true), None)),
			Some((Reply::Direct(None), _))
		));
		assert!(
			matches!(capability(&target,observation("child",Some(true),Some("now"))),Some((Reply::Direct(Some(id)),_)) if id.as_str()=="now")
		);
	}
}
