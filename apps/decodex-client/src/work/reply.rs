//! A task answer stays separate from the chat draft. Only explicit continuation queues work.
use crate::{Client, Section};
use decodex_protocol::{
	ClientProfile, EntityId,
	work::{
		DecisionReply, Work, WorkCommand, WorkDecision, WorkNotice, WorkNoticeKind, WorkPortfolio,
		WorkState,
	},
};
use nsh_core::prelude::{
	ParentElement, Signal, Stored, Styled, View, batch, computed, dynamic, px, resource, stored,
	view,
};

use super::{
	drafts::{Draft, Form},
	note,
};

#[derive(Clone, PartialEq)]
pub(crate) struct Target {
	profile: ClientProfile,
	source: Option<EntityId>,
	notice: WorkNotice,
}

impl Target {
	pub(super) fn matches(&self, id: &str) -> bool {
		self.notice.target == id
	}

	fn current(&self, client: Client) -> bool {
		client.connected.get()
			&& client.profile.with(|p| p.as_ref() == Some(&self.profile))
			&& client.snapshot.with(|s| {
				s.as_ref().is_some_and(|s| {
					!s.connection_initializing
						&& s.runtime_source == self.source
						&& s.work_status.notices.contains(&self.notice)
				})
			})
	}
}

pub(crate) fn open(client: Client, id: &str) {
	// Keep native prompts, active voice and marked text in their own editors.
	if client.surface.get_untracked() != Section::Chat
		|| client.browser.is_browsing()
		|| client.browser.reading()
		|| client.composer.is_composing()
		|| crate::composer::voice::active(client)
		|| crate::requests::selected_request(client).is_some()
		|| crate::requests::question(client).is_some()
	{
		return super::overview::inspect(client, id);
	}
	let target = client.snapshot.with_untracked(|s| {
		let s = s.as_ref()?;
		let notice = s
			.work_status
			.notices
			.iter()
			.find(|n| n.kind == WorkNoticeKind::Decision && n.target == id)?;
		Some(Target {
			profile: client.profile.get_untracked()?,
			source: s.runtime_source.clone(),
			notice: notice.clone(),
		})
	});
	let Some(target) = target.filter(|t| t.current(client)) else {
		return super::overview::inspect(client, id);
	};
	batch(|| {
		crate::workspace::reveal_body(nsh_core::element::window().width.0);
		client.task_reply.set(Some(target));
		client.composer.focus();
	});
}

pub(crate) fn close(client: Client) {
	client.task_reply.set(None);
	client.composer.focus();
}

// Keep the regular editor mounted. A task may need a decision while its chat
// is doing unrelated work. Native requests keep the composer to themselves.
pub(crate) fn prompt(client: Client) -> impl nsh_core::prelude::IntoElement {
	let pending = computed(move || {
		let owner = client.selected.get()?;
		if crate::composer::voice::active(client) || !client.connected.get() {
			return None;
		}
		client.snapshot.with(|s| {
			let s = s.as_ref()?;
			if s.connection_initializing {
				return None;
			}
			s.work_status
				.notices
				.iter()
				.find(|n| {
					n.kind == WorkNoticeKind::Decision
						&& n.question_owner.as_deref() == Some(owner.as_str())
				})
				.map(|n| n.target.clone())
		})
	});
	let labels =
		super::overview::notification_labels(client, computed(move || pending.get().is_some()));
	dynamic(move || {
		let id = pending.get()?;
		let title = labels
			.with(|data| {
				data.get(&(false, id.clone()))
					.map(|label| label.question.clone().unwrap_or_else(|| label.title.clone()))
			})
			.unwrap_or_else(|| "Task question".to_owned());
		Some(
			super::control(format!("Answer task question: {title}"), move || open(client, &id))
				.flex_row()
				.items_center()
				.gap(px(6.))
				.px(px(crate::composer::TEXT_INSET))
				.child(super::body(title).min_w_0().flex_1().truncate())
				.child(note("Answer"))
				.child(crate::icon("chevron-right", 11., crate::settings::muted)),
		)
	})
}

struct Binding {
	owner: EntityId,
	work: String,
	revision: String,
	answer_to: Option<String>,
	can_continue: bool,
	request: String,
	target: Option<Target>,
}

/// The reader and composer share the exact decision, validation, draft and receipt.
#[derive(Clone, Copy)]
pub(crate) struct Field {
	client: Client,
	binding: Stored<Binding>,
	draft: Draft,
	pub text: Signal<String>,
}

impl Field {
	pub(super) fn new(
		client: Client,
		work: &Work,
		answer_to: Option<String>,
		target: Option<Target>,
		continue_after: Option<&str>,
	) -> Option<Self> {
		let draft = Draft::new(&work.id, &work.requirements.id, Form::Decision(answer_to.clone()));
		let binding = stored(Binding {
			owner: EntityId::new(&work.owner_agent_id).ok()?,
			work: work.id.clone(),
			revision: work.requirements.id.clone(),
			can_continue: answer_to.is_some() && answer_to.as_deref() == continue_after,
			answer_to,
			request: crate::request_id(),
			target,
		});
		Some(Self { client, binding, draft, text: draft.field("text", String::new()) })
	}

	pub(crate) fn over_limit(self) -> bool {
		self.text.with(|s| s.trim().len() > 4096)
	}

	pub(crate) fn blocked(self) -> bool {
		self.client.busy.get()
			|| !self.client.connected.get()
			|| self.text.with(|s| s.trim().is_empty())
			|| self.over_limit()
	}

	pub(crate) fn submit(self) {
		self.send(false);
	}

	pub(crate) fn continuation(self) -> Option<View> {
		let recipient = self.binding.with(|b| {
			if !b.can_continue {
				return None;
			}
			self.client.snapshot.with_untracked(|s| {
				let s = s.as_ref()?;
				let id = b.owner.as_str();
				(s.agents.iter().any(|a| a.id == id)
					|| s.work_items.iter().any(|item| item.id == id))
				.then(|| super::owner_label(s, id))
			})
		})?;
		Some(
			super::actions()
				.justify_end()
				.child(note(format!("To {recipient} (uses quota)")).min_w_0().flex_1())
				.child(
					super::action("Save only", move || self.submit())
						.disabled(move || self.blocked()),
				)
				.child(
					super::primary("Send and continue", move || self.send(true))
						.disabled(move || self.blocked()),
				),
		)
	}

	fn send(self, resume: bool) {
		let client = self.client;
		if self.blocked() || client.composer.is_composing() {
			return;
		}
		self.binding.with(|binding| {
			if resume && !binding.can_continue {
				return;
			}
			let target = binding.target.clone();
			if let Some(active) = &target
				&& (!active.current(client)
					|| client.task_reply.get_untracked().as_ref() != Some(active)
					|| client.section.get_untracked() != Section::Chat
					|| crate::requests::selected_request(client).is_some()
					|| crate::requests::question(client).is_some())
			{
				return;
			}
			let text = self.text.get_untracked().trim().to_owned();
			let work_id = binding.work.clone();
			let expected_requirements = binding.revision.clone();
			let command = match &binding.answer_to {
				Some(id) if resume => WorkCommand::Start {
					work_id,
					expected_requirements,
					reply: Some(DecisionReply { id: id.clone(), answer: text }),
				},
				Some(id) => WorkCommand::AnswerDecision {
					id: id.clone(),
					work_id,
					expected_requirements,
					answer: text,
				},
				None => WorkCommand::AskDecision {
					id: binding.request.clone(),
					work_id,
					expected_requirements,
					question: text,
				},
			};
			let confirm = client.chat_confirmation();
			let answered = binding.answer_to.is_some();
			self.draft.submit_then(client, &binding.owner, command, move || {
				if answered {
					confirm(if resume {
						"Answer saved. Task queued."
					} else {
						"Answer saved. No new run requested."
					});
				}
				if target.is_some() && client.task_reply.get_untracked() == target {
					close(client);
				}
			});
		});
	}
}

// Never answer from a truncated card, or guess which decision a task with
// multiple open questions refers to. Its full record can show them all.
fn question<'a>(data: &'a WorkPortfolio, id: &str) -> Option<(&'a Work, &'a WorkDecision)> {
	let work = data.works.iter().find(|w| {
		w.id == id && !w.user_hold && matches!(w.state, WorkState::Open | WorkState::Blocked)
	})?;
	let mut pending = super::review::pending(work, data);
	let one = pending.next()?;
	pending.next().is_none().then_some((work, one))
}

pub(crate) fn panel(client: Client, target: Target) -> View {
	use nsh_core::{
		keymap::When,
		prelude::{KeyOptions, effect, on_key_with},
	};
	// A native editor handles Escape before a parent view sees the key.
	effect(move || {
		if client.section.get() == Section::Chat
			&& !client.search.get()
			&& !client.composer.is_composing()
			&& !client.browser.is_browsing()
			&& !client.browser.reading()
		{
			let keys = KeyOptions { when: When::Always, for_focus: true, ..Default::default() };
			on_key_with("escape", keys, move |_| close(client));
		}
	});
	let key = target.clone();
	let detail = resource(
		move || Some(key.clone()),
		|key, _| async move { super::evidence::load(key.profile, key.notice.target).await },
	);
	let current = computed({
		let target = target.clone();
		move || target.current(client)
	});
	view().min_w_0().child(dynamic(move || {
		let dismiss = || crate::composer::close_task_reply(client);
		let status = |message: &'static str| {
			view().flex_row().items_center().child(note(message).flex_1()).child(dismiss())
		};
		if !current.get() {
			return status("This question is no longer available.");
		}
		if let Some(message) = detail.error() {
			return status(message).child(super::action("Retry", move || detail.refetch()));
		}
		let Some(data) = detail.get() else { return status("Opening question…") };
		let id = &target.notice.target;
		if let Some((work, question)) = question(&data, id)
			&& let Some(field) = Field::new(
				client,
				work,
				Some(question.id.clone()),
				Some(target.clone()),
				data.continue_after.as_deref(),
			) {
			return crate::composer::task_reply(client, &work.title, &question.question, field);
		}
		let id = id.clone();
		view()
			.flex_row()
			.items_center()
			.child(view().flex_1().child(super::action("View questions", move || {
				close(client);
				super::overview::inspect(client, &id)
			})))
			.child(dismiss())
	}))
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::client::tests::{run, snapshot};
	use decodex_core::{DecodexClientConfig, DecodexRoot};
	use decodex_protocol::work::WorkRequirements;

	#[test]
	fn answer_only_one_open_question_on_the_current_requirements() {
		let work = Work {
			id: "visit".into(),
			owner_agent_id: "guide".into(),
			project_id: None,
			title: "Friday visit".into(),
			state: WorkState::Blocked,
			requirements: WorkRequirements {
				id: "r2".into(),
				goal: "Plan a visit".into(),
				criteria: "Choose a time".into(),
				source: "chat".into(),
			},
			reason: None,
			resume_condition: None,
			user_hold: false,
			assessment: None,
		};
		let time = WorkDecision {
			id: "time".into(),
			work_id: work.id.clone(),
			requirements_id: "r2".into(),
			question: "At high tide?".into(),
			requested_at_micros: 1,
			answer: None,
			answered_at_micros: None,
		};
		let mut data = WorkPortfolio {
			works: vec![work],
			decisions: vec![
				WorkDecision { id: "past".into(), requirements_id: "r1".into(), ..time.clone() },
				time.clone(),
			],
			..Default::default()
		};
		assert_eq!(question(&data, "visit").unwrap().1.id, "time");
		assert!(question(&data, "other").is_none());
		data.works[0].user_hold = true;
		assert!(question(&data, "visit").is_none());
		data.works[0].user_hold = false;
		data.decisions.push(WorkDecision { id: "place".into(), ..time });
		assert!(question(&data, "visit").is_none());
		data.decisions[1].answer = Some("Yes".into());
		assert_eq!(question(&data, "visit").unwrap().1.id, "place");
		data.decisions[2].answer = Some("Pier".into());
		assert!(question(&data, "visit").is_none());
	}

	#[test]
	fn changing_the_service_or_replacing_a_question_invalidates_the_reply() {
		run(|client| {
			let home = tempfile::TempDir::new_in("/private/tmp").unwrap();
			let root = DecodexRoot::from_home(home.path()).unwrap();
			DecodexClientConfig::load_or_initialize_local(&root.paths()).unwrap();
			let profile = ClientProfile::load(root.as_path(), None).unwrap();
			let mut state = snapshot(&["guide"]);
			let target = Target {
				profile: profile.clone(),
				source: state.runtime_source.clone(),
				notice: WorkNotice {
					kind: WorkNoticeKind::Decision,
					target: "visit".into(),
					sequence: 1,
					question_owner: None,
					input_version: String::new(),
				},
			};
			state.work_status.notices.push(target.notice.clone());
			client.connected.set(true);
			client.profile.set(Some(profile));
			client.snapshot.set(Some(state.clone().into()));
			assert!(target.current(client));
			client.connected.set(false);
			assert!(!target.current(client));
			client.connected.set(true);
			state.work_status.notices[0].sequence += 1;
			client.snapshot.set(Some(state.clone().into()));
			assert!(!target.current(client));
			state.work_status.notices[0] = target.notice.clone();
			state.runtime_source = Some(EntityId::new("another").unwrap());
			client.snapshot.set(Some(state.into()));
			assert!(!target.current(client));
		});
	}
}
