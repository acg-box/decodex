//! Native changes carry the review token and exact identities returned by this inspection.
use decodex_protocol::{
	AgentGoalBudgetEdit, AgentGoalEdit, AgentHookChange, AgentHookDto, AgentHookSettingsState,
	AgentLiveReviewerState, AgentModelDto, AgentModelSelectionState, AgentNativeGoalResult,
	AgentNativeGoalStatus,
};
use nsh_core::{
	element::input,
	file_dialog::OpenDialog,
	prelude::{
		Accessible, Element, FluentBuilder, Hsla, Interactive, IntoElement, ParentElement, Signal,
		Styled, View, blocking, dynamic, pick_paths, px, rgb, rgba, signal, spawn, when,
	},
};

use super::{Action, Panel, Source, group, ink, muted, note, row, unavailable};

pub(super) fn goal(panel: Panel, source: &Source, state: &AgentNativeGoalResult) -> View {
	let AgentNativeGoalResult::Available { work_id, thread_id, review_token, goal, .. } = state
	else {
		return unavailable();
	};
	if work_id != &source.work || thread_id != &source.thread {
		return unavailable();
	}
	let mut card = group();
	if let Some(goal) = goal {
		let status = match goal.status {
			AgentNativeGoalStatus::Active => "Active",
			AgentNativeGoalStatus::Paused => "Paused",
			AgentNativeGoalStatus::Complete => "Complete",
			AgentNativeGoalStatus::Blocked => "Blocked",
			AgentNativeGoalStatus::BudgetLimited => "Token budget reached",
			AgentNativeGoalStatus::UsageLimited => "Usage limit reached",
		};
		card = card
			.child(note(format!("Goal ({status})\n{}", goal.objective)).selectable(true))
			.child(note(format!(
				"Tokens used ({})\nToken budget ({})",
				goal.tokens_used,
				goal.token_budget.map_or_else(|| "None".into(), |n| n.to_string())
			)))
			.when(goal.objective_truncated, |v| {
				v.child(note("Only part of the objective is shown."))
			});
	} else {
		card = card.child(note("No conversation goal is set."));
	}
	let Some(token) = review_token else { return card };
	let target = source.clone();
	let token = token.clone();
	let action = move |edit| Action::EditNativeGoal {
		work_id: target.work.clone(),
		thread_id: target.thread.clone(),
		review_token: token.clone(),
		edit,
	};
	if let Some(current) = goal {
		let (label, status) = if current.status == AgentNativeGoalStatus::Active {
			("Pause goal", AgentNativeGoalStatus::Paused)
		} else {
			("Resume goal", AgentNativeGoalStatus::Active)
		};
		card = card.child(panel.command(
			source,
			label,
			action(AgentGoalEdit {
				objective: None,
				status: Some(status),
				budget: AgentGoalBudgetEdit::Keep,
			}),
		));
		if current.status != AgentNativeGoalStatus::Complete {
			card = card.child(panel.command(
				source,
				"Mark goal complete",
				action(AgentGoalEdit {
					objective: None,
					status: Some(AgentNativeGoalStatus::Complete),
					budget: AgentGoalBudgetEdit::Keep,
				}),
			));
		}
	}
	let objective = signal(String::new());
	let tokens = signal(String::new());
	let reset = signal(false);
	let create = goal.is_none();
	let edit = move |start| goal_edit(objective.get(), &tokens.get(), reset.get(), create, start);
	let save = move |label, start| {
		let owner = source.clone();
		let action = action.clone();
		row(label, move || {
			if let Ok(Some(edit)) = edit(start) {
				panel.submit(&owner, action(edit))
			}
		})
		.disabled(move || panel.client.busy.get() || !matches!(edit(start), Ok(Some(_))))
	};
	card.child(field(if create { "Goal objective" } else { "Replace objective" }, objective))
		.child(row("Import objective…", move || import_objective(panel, objective)))
		.child(when(move || !reset.get(), move || field("Token budget (optional)", tokens)))
		.when(!create, |v| {
			v.child(
				row("Remove token budget", move || reset.update(|v| *v = !*v))
					.child(when(move || reset.get(), || crate::icon("confirm", 12., ink))),
			)
		})
		.child(dynamic(move || edit(false).err().map(note)))
		.child(save(if create { "Create paused goal" } else { "Save changes" }, false))
		.child(save("Save and start", true))
}

const OBJECTIVE_LIMIT: usize = 64 * 1024;

fn goal_edit(
	objective: String,
	tokens: &str,
	reset: bool,
	create: bool,
	start: bool,
) -> Result<Option<AgentGoalEdit>, &'static str> {
	if objective.len() > OBJECTIVE_LIMIT || (!objective.is_empty() && objective.trim().is_empty()) {
		return Err("Enter an objective up to 64 KiB.");
	}
	let budget = if reset {
		AgentGoalBudgetEdit::Reset
	} else if tokens.trim().is_empty() {
		AgentGoalBudgetEdit::Keep
	} else {
		let amount = tokens
			.trim()
			.parse::<i64>()
			.ok()
			.filter(|n| *n > 0)
			.ok_or("Enter a positive whole-number token budget.")?;
		AgentGoalBudgetEdit::Set(amount)
	};
	if objective.is_empty() && (create || budget == AgentGoalBudgetEdit::Keep) {
		return Ok(None);
	}
	Ok(Some(AgentGoalEdit {
		objective: (!objective.is_empty()).then_some(objective),
		status: if start {
			Some(AgentNativeGoalStatus::Active)
		} else {
			create.then_some(AgentNativeGoalStatus::Paused)
		},
		budget,
	}))
}

fn import_objective(panel: Panel, objective: Signal<String>) {
	let original = objective.get_untracked();
	spawn(async move {
		let dialog = OpenDialog::files().title("Import goal objective");
		let paths = match pick_paths(dialog).await {
			Ok(Some(paths)) => paths,
			Ok(None) => return,
			Err(_) => return panel.client.error("Could not open the file picker.".into()),
		};
		let Some(path) = paths.into_iter().next() else { return };
		let result = blocking(move || {
			use std::io::Read as _;
			let mut text = String::new();
			std::fs::File::open(path)
				.ok()?
				.take(OBJECTIVE_LIMIT as u64 + 1)
				.read_to_string(&mut text)
				.ok()?;
			(text.len() <= OBJECTIVE_LIMIT).then_some(text)
		})
		.await;
		if objective.get_untracked() != original {
			return;
		}
		match result {
			Ok(Some(text)) => objective.set(text),
			_ => panel.client.error("Choose a UTF-8 text file up to 64 KiB.".into()),
		}
	});
}

fn field(label: &'static str, value: Signal<String>) -> impl IntoElement {
	input()
		.label(label)
		.placeholder(label)
		.value(value)
		.h(px(30.))
		.px(px(6.))
		.text_color(|| rgb(ink()))
		.placeholder_color(Hsla::from(rgb(muted())))
		.text_size(px(12.))
		.bg(rgba(0x80879714))
		.rounded(px(6.))
		.on_change(move |text: &str| value.set(text.to_owned()))
}

fn choices(
	models: &[AgentModelDto],
	make: impl Fn(&AgentModelDto, Option<decodex_protocol::ConversationReasoningEffort>) -> View,
	live: bool,
) -> View {
	let mut menu = group();
	for m in models {
		if !live {
			menu = menu.child(make(m, None));
		}
		for effort in &m.efforts {
			menu = menu.child(make(m, Some(effort.clone())));
		}
	}
	menu
}

pub(super) fn models(panel: Panel, source: &Source, state: &AgentModelSelectionState) -> View {
	let AgentModelSelectionState::Available {
		work_id,
		thread_id,
		review_token,
		model,
		effort,
		models,
		can_update,
		..
	} = state
	else {
		if matches!(state, AgentModelSelectionState::Pending { .. }) {
			return group()
				.child(note("The previous change is unconfirmed. Refresh to check its status."));
		}
		return unavailable();
	};
	if work_id != &source.work || thread_id != &source.thread {
		return unavailable();
	}
	let card = group().child(note(format!(
		"Configured model ({})\nReasoning effort ({})",
		model.as_str(),
		effort.as_ref().map_or("Default", |v| v.as_str())
	)));
	if !can_update {
		return card;
	}
	card.child(choices(
		models,
		|m, effort| {
			let level = effort.as_ref().map_or("Keep effort", |v| v.as_str());
			panel.command(
				source,
				format!("{} ({level})", m.name),
				Action::SetTaskModel {
					work_id: work_id.clone(),
					thread_id: thread_id.clone(),
					review_token: review_token.clone(),
					model: m.model.clone(),
					effort,
				},
			)
		},
		false,
	))
}

pub(super) fn live(panel: Panel, source: &Source, state: &AgentLiveReviewerState) -> View {
	let AgentLiveReviewerState::Available {
		thread_id,
		turn_id,
		review_token,
		can_update,
		last_model,
		model_choices,
		..
	} = state
	else {
		return unavailable();
	};
	if thread_id != &source.thread || panel.turn().as_deref() != Some(turn_id.as_str()) {
		return unavailable();
	}
	let mut card=group().child(note("Model changes apply to subsequent steps in this turn. Use Permissions in the input bar to change review routing."));
	if let Some(last) = last_model {
		card = card.child(note(format!(
			"Last model requested ({} / {})",
			last.model.as_str(),
			last.effort.as_str()
		)));
	}
	if let Some(models) = model_choices
		&& *can_update
	{
		card = card.child(choices(
			models,
			|m, effort| {
				let effort = effort.expect("live choices always specify effort");
				panel.command(
					source,
					format!("{} ({})", m.name, effort.as_str()),
					Action::SetLiveModel {
						work_id: source.work.clone(),
						turn_id: turn_id.clone(),
						review_token: review_token.clone(),
						model: m.model.clone(),
						effort,
					},
				)
			},
			true,
		));
	}
	card
}

pub(super) fn hooks(panel: Panel, source: &Source, state: &AgentHookSettingsState) -> View {
	let AgentHookSettingsState::Available {
		work_id,
		thread_id,
		review_token,
		config_file,
		hooks,
		can_update,
		notices,
		last_edit,
	} = state
	else {
		return unavailable();
	};
	if work_id != &source.work || thread_id != &source.thread {
		return unavailable();
	}
	let mut card = group()
		.child(
			note(format!("Changes affect all conversations using {}.", config_file.as_str()))
				.selectable(true),
		)
		.child(note("Trust applies to this version only. Enable the hook separately."))
		.children(notices.iter().map(|n| note(n.as_str())));
	if let Some(edit) = last_edit {
		card = card.child(note(format!(
			"Last shared edit ({})\nHook ({})\nTask ({})\nAccount ({})",
			edit.outcome,
			edit.hook.as_str(),
			edit.work_id.as_str(),
			edit.account_id.as_str()
		)));
		if matches!(edit.outcome.as_str(), "reserved" | "unknown") {
			card = card.child(note("The change is unconfirmed. Refresh to check its status."));
		}
	}
	if hooks.is_empty() {
		return card.child(note("No hooks are configured."));
	}
	for hook in hooks {
		let command = |label, change| {
			panel.command(
				source,
				label,
				Action::SetHookSetting {
					work_id: work_id.clone(),
					thread_id: thread_id.clone(),
					review_token: review_token.clone(),
					hook_key: hook.key.clone(),
					change,
				},
			)
		};
		let state = |enabled| if enabled { "Enabled" } else { "Disabled" };
		card = card
			.child(note(format!(
				"Hook ({})\nTrust status ({})\nEffective state ({})\nSaved setting ({})",
				hook.key.as_str(),
				hook.trust_status,
				state(hook.enabled),
				hook.saved_enabled.map_or("Inherited", state)
			)))
			.child(note(format!("Content hash ({})", hook.current_hash.as_str())).selectable(true))
			.child(note(hook.details.clone()).selectable(true));
		if *can_update {
			for change in hook_changes(hook) {
				let label = match change {
					AgentHookChange::Trust => "Trust this exact hook",
					AgentHookChange::Enabled(true) => "Enable shared hook",
					AgentHookChange::Enabled(false) => "Disable shared hook",
				};
				card = card.child(command(label, change));
			}
		}
	}
	card
}

fn hook_changes(hook: &AgentHookDto) -> Vec<AgentHookChange> {
	if hook.managed || !matches!(hook.trust_status.as_str(), "trusted" | "modified" | "untrusted") {
		return Vec::new();
	}
	let mut changes = Vec::new();
	if hook.trust_status != "trusted"
		&& hook.saved_hash.as_deref() != Some(hook.current_hash.as_str())
	{
		changes.push(AgentHookChange::Trust);
	}
	for enabled in [true, false] {
		if hook.saved_enabled != Some(enabled) {
			changes.push(AgentHookChange::Enabled(enabled));
		}
	}
	changes
}

#[cfg(test)]
mod tests {
	use decodex_protocol::{
		AgentHookChange::{Enabled, Trust},
		WireText,
	};

	use super::{
		AgentGoalBudgetEdit, AgentHookDto, AgentNativeGoalStatus, OBJECTIVE_LIMIT, goal_edit,
		hook_changes,
	};

	#[test]
	fn hook_changes_observe_policy_trust_and_saved_override() {
		let mut hook = AgentHookDto {
			key: WireText::new("hook").expect("key"),
			trust_status: "untrusted".into(),
			enabled: false,
			managed: false,
			current_hash: WireText::new("current").expect("hash"),
			saved_enabled: None,
			saved_hash: None,
			details: "{}".into(),
		};
		assert_eq!(hook_changes(&hook), [Trust, Enabled(true), Enabled(false)]);
		hook.saved_enabled = Some(true);
		hook.saved_hash = Some("current".into());
		assert_eq!(hook_changes(&hook), [Enabled(false)]);
		hook.saved_hash = None;
		hook.trust_status = "trusted".into();
		assert_eq!(hook_changes(&hook), [Enabled(false)]);
		hook.managed = true;
		assert!(hook_changes(&hook).is_empty());
		hook.managed = false;
		hook.trust_status = "future".into();
		assert!(hook_changes(&hook).is_empty());
	}

	#[test]
	fn goal_creation_requires_text_and_start_is_explicit() {
		let edit = |objective: &str, tokens, start| {
			goal_edit(objective.into(), tokens, false, true, start)
		};
		assert_eq!(edit("", "12", true), Ok(None));
		assert!(edit(" ", "12", false).is_err());
		assert!(edit(&"a".repeat(OBJECTIVE_LIMIT + 1), "", false).is_err());
		assert!(edit("target", "-1", true).is_err());
		let paused = edit("target", "12", false).expect("valid").expect("change");
		assert_eq!(paused.status, Some(AgentNativeGoalStatus::Paused));
		assert_eq!(paused.budget, AgentGoalBudgetEdit::Set(12));
		let active = edit("target", "", true).expect("valid").expect("change");
		assert_eq!(active.status, Some(AgentNativeGoalStatus::Active));
		let reset =
			goal_edit(String::new(), "", true, false, false).expect("valid").expect("reset");
		assert_eq!(reset.objective, None);
		assert_eq!(reset.status, None);
		assert_eq!(reset.budget, AgentGoalBudgetEdit::Reset);
	}
}
