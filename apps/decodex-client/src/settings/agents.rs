//! Conversation defaults and grants for the personal Assistant.
use decodex_protocol::{
	AgentActionDto, AgentClient, AgentCommandResponse, AgentContextFeature,
	AgentContextSettingsResult, AgentSnapshotDto, AssistantCommand, AssistantSpeedGrant,
	AssistantSpeedScope, AssistantSpeedTier, ClientProfile, EntityId, IdempotencyKey,
	PermissionMode, ServiceTier, codex_default_service_tier, set_codex_default_service_tier,
};
use nsh_core::prelude::{
	AccessibilityRole, Accessible, AnyElement, Element, FluentBuilder, Interactive, IntoElement,
	ParentElement, Signal, Styled, View, computed, dynamic, effect, font_scale, px, rgb, rgba,
	signal, view,
};
use serde_json::{Value, json};

use super::{
	Client, Request, action, actions, body, choice_button, column, divided, group, isolated, note,
	permissions, preference, row, toggle, worker,
};

const DEFAULTS: &str = "DecodexSessionDefaults";
const SPEEDS: [(AssistantSpeedTier, &str); 3] = [
	(AssistantSpeedTier::Standard, "Standard"),
	(AssistantSpeedTier::Fast, "Fast"),
	(AssistantSpeedTier::Ultrafast, "Ultrafast"),
];

pub(super) fn defaults() -> Value {
	preference(DEFAULTS, None)
		.and_then(|s| serde_json::from_str::<Value>(&s).ok())
		.filter(Value::is_object)
		.unwrap_or_else(|| json!({}))
}

fn save_permission(value: PermissionMode) {
	let mut document = defaults();
	document["permissions"] = json!(value);
	preference(DEFAULTS, Some(&document.to_string()));
}

fn permission_picker(current: Signal<PermissionMode>) -> AnyElement {
	dynamic(move || {
		let open = signal(false);
		let mode = current.get();
		let trigger =
			super::appearance::trigger(format!("Default permissions ({})", mode.label()), open)
				.w(px(174. * font_scale().max(1.)))
				.child(body(mode.label()).flex_1().number_of_lines(1))
				.child(crate::icon("chevron-down", 10., super::muted));
		let target = nsh_core::prelude::element_ref();
		super::appearance::settings_popup(open, trigger, 350., Some(target), move || {
			view().gap(px(3.)).children(PermissionMode::ALL.map(|value| {
				let row = view()
					.role(AccessibilityRole::Button)
					.label(format!("Default permissions ({})", value.label()))
					.when(mode == value, |item| item.element_ref(&target))
					.focusable(true)
					.cursor_pointer()
					.rounded(px(7.))
					.px(px(8.))
					.py(px(6.))
					.gap(px(2.))
					.bg(rgba(if value == mode { super::accent_fill(0x21) } else { 0 }))
					.hover(|s| s.bg(rgba(super::accent_fill(0x30))))
					.focus_visible(|s| s.bg(rgba(super::accent_fill(0x50))))
					.on_press(move || {
						if mode != value {
							save_permission(value);
							current.set(permissions());
						}
						open.set(false);
					});
				row.child(
					view()
						.flex_row()
						.items_center()
						.child(body(value.label()).flex_1())
						.when(mode == value, |line| {
							line.child(crate::icon("confirm", 12., super::accent))
						}),
				)
				.child(note(value.description()))
			}))
		})
	})
	.into_element()
}

pub(super) fn panel(client: Client) -> View {
	let current = signal(permissions());
	let identity = computed(move || {
		let snapshot = client.snapshot.get()?;
		Some((
			client.profile.get()?,
			snapshot.assistant.agent_id.clone(),
			snapshot.assistant.speed_policy.as_ref().map(|p| p.grant_revision.clone()),
		))
	});
	let editor = signal(None::<Draft>);
	let preparing = signal(None::<String>);
	effect(move || {
		let owner = identity.get().and_then(|(_, id, _)| id);
		let expected = preparing.get_untracked();
		preparing.set(None);
		if expected.is_none() || expected != owner {
			editor.set(None);
		}
	});
	let source = super::connections::source(client);
	column()
		.child(group(
			"New conversations",
			view()
				.child(row(
					"Permissions",
					"Choose what Codex can do without asking you.",
					permission_picker(current),
				))
				.child(speed()),
		))
		.child(group(
			"Assistant",
			dynamic(move || {
				let Some(snapshot) = client.snapshot.get() else {
					return view().child(note("Connect to read Assistant settings.").py(px(8.)));
				};
				if let Some(draft) = editor.get() {
					return speed_editor(client, &snapshot, editor, draft);
				}
				delegation(client, &snapshot, editor, preparing)
			}),
		))
		.child(group(
			"Context defaults",
			dynamic(move || {
				let Some(binding) = source.get() else {
					return view().child(
						note("Select a connected Agent to read native defaults.").py(px(8.)),
					);
				};
				context(binding.profile, binding.work)
			}),
		))
		.child(group(
			"Assistance",
			view().child(crate::composer::suggestions::preference_row()).child(dynamic(
				move || {
					let Some(snapshot) = client.snapshot.get() else {
						return view().child(note("Connect to read Guardian settings.").py(px(8.)));
					};
					let settings = &snapshot.guardian.settings;
					let revision = settings.revision;
					toggle(
						"Save Guardian review details",
						"Keep a local record of Codex’s automatic approval reviews.",
						settings.review_details,
						!client.busy.get() && client.connected.get(),
						move |review_details| {
							client.action(AgentActionDto::SetReviewDetails {
								settings_id: EntityId::new("guardian-global")
									.expect("global settings identity"),
								expected_revision: revision,
								review_details,
							});
						},
					)
				},
			)),
		))
}

fn speed() -> AnyElement {
	let request = Request::new();
	let local = isolated();
	if local {
		// Test profiles do not own the user's shared Codex configuration.
		request.data.set(ServiceTier::new("default").ok());
	} else {
		request.run(
			"Reading speed…",
			worker(|| {
				codex_default_service_tier()
					.map_err(|e| format!("Could not read the default speed. {e}."))
			}),
		);
	}
	dynamic(move || {
		let tier = request.data.get();
		let saved = tier.as_ref().map(ServiceTier::as_str);
		let help = match saved {
			Some("priority") => "Shared with Codex (included usage 2.5×, credits 2×).".to_owned(),
			Some("ultrafast") => "Shared with Codex (included usage 8×, credits 6×).".to_owned(),
			Some("default") => "Shared with Codex (included usage 1×, credits 1×).".to_owned(),
			None => "Shared with Codex.".to_owned(),
			Some(other) => format!("Codex currently uses {other}."),
		};
		let current = SPEEDS
			.iter()
			.find(|(value, _)| Some(value.service_tier()) == saved)
			.map_or(AssistantSpeedTier::Standard, |(value, _)| *value);
		let blocked = local || request.active();
		let choices =
			super::segmented("Default speed", &SPEEDS, current, Some(56.), move |value, _| {
				if blocked {
					return;
				}
				let id = value.service_tier();
				request.run(
					"Saving speed…",
					worker(move || {
						let tier = ServiceTier::new(id).expect("built-in speed");
						set_codex_default_service_tier(&tier)
							.map_err(|e| format!("Could not save the default speed. {e}."))?;
						codex_default_service_tier()
							.map_err(|e| format!("Could not verify the speed. {e}."))
					}),
				);
			})
			.when(blocked, |v| v.disabled(true).opacity(0.65));
		view()
			.border_t(px(0.5))
			.border_color(rgba(super::tint()))
			.child(row("Default speed", help, choices))
			.child(request.feedback())
	})
}

pub(super) fn create_assistant(client: Client) -> String {
	let id = format!("assistant-{}", crate::request_id());
	let agent_id = EntityId::new(id.clone()).expect("generated Agent ID");
	client.action(AgentActionDto::CreateAssistant { agent_id });
	id
}

pub(super) fn setup(client: Client) -> View {
	row(
		"Set up Assistant",
		"Create an idle personal Agent without sending a message.",
		action("Set up Assistant", move || {
			create_assistant(client);
		})
		.disabled(client.busy.get() || !client.connected.get()),
	)
}

pub(super) fn manage(client: Client, agent: &str, command: AssistantCommand) {
	if !client.snapshot.with_untracked(|snapshot| {
		snapshot.as_ref().is_some_and(|s| s.assistant.agent_id.as_deref() == Some(agent))
	}) {
		client.error("Assistant changed. Review the current settings and try again.".to_owned());
		return;
	}
	if let Ok(agent_id) = EntityId::new(agent) {
		client.action(AgentActionDto::ManageAssistant { agent_id, command });
	}
}

fn speed_name(tier: AssistantSpeedTier) -> &'static str {
	SPEEDS.iter().find(|(choice, _)| *choice == tier).map_or("Unavailable", |(_, label)| label)
}

fn delegation(
	client: Client,
	snapshot: &AgentSnapshotDto,
	editor: Signal<Option<Draft>>,
	preparing: Signal<Option<String>>,
) -> View {
	let busy = client.busy.get() || !client.connected.get();
	let Some(policy) = &snapshot.assistant.speed_policy else {
		let needs_setup = snapshot.assistant.agent_id.is_none();
		return row(
			"Let Assistant choose chat speed",
			"Choose which conversations Assistant can manage and set a speed limit.",
			action("Set up access", move || {
				editor.set(Some(Draft::new(None)));
				if needs_setup {
					preparing.set(Some(create_assistant(client)));
				}
			})
			.bg(rgb(super::accent()))
			.disabled(busy),
		);
	};
	let saved = policy.grant.clone();
	let draft = Draft::new(Some(&saved));
	let scope = match &saved.scope {
		AssistantSpeedScope::All => "All eligible conversations".to_owned(),
		AssistantSpeedScope::Project { project_id } => snapshot
			.projects
			.iter()
			.find(|p| &p.id == project_id)
			.map_or_else(|| "Unavailable project".into(), |p| format!("{} (Project)", p.name)),
		AssistantSpeedScope::Agent { agent_id } => snapshot
			.agents
			.iter()
			.find(|a| &a.id == agent_id)
			.map_or_else(|| "Unavailable Agent".into(), |a| format!("{} (Agent)", a.name)),
	};
	let owner = snapshot.assistant.agent_id.clone().unwrap_or_default();
	let undo_owner = owner.clone();
	let revision = policy.grant_revision.clone();
	divided(vec![
		row("Scope", "Assistant can set the speed for future turns in this scope.", body(scope))
			.into_element(),
		row("Assistant speed limit", "", body(speed_name(saved.maximum))).into_element(),
		row(
			"Assistant’s speed choice",
			"Applies to the next message in conversations you allow.",
			body(policy.tier.map_or("None yet", speed_name)),
		)
		.into_element(),
		actions()
			.py(px(8.))
			.child(
				action("Revoke access", move || {
					manage(
						client,
						&owner,
						AssistantCommand::ConfigureSpeedDelegation { grant: None },
					)
				})
				.disabled(busy),
			)
			.when(policy.tier.is_some() || policy.previous_tier.is_some(), |v| {
				v.child(
					action("Undo speed change", move || {
						manage(
							client,
							&undo_owner,
							AssistantCommand::UndoManagedSpeed { grant_revision: revision.clone() },
						)
					})
					.disabled(busy),
				)
			})
			.child(action("Edit access", move || editor.set(Some(draft.clone()))).disabled(busy))
			.into_element(),
	])
}

#[derive(Clone, Copy, PartialEq)]
enum ScopeChoice {
	All,
	Project,
	Agent,
}

#[derive(Clone, PartialEq)]
struct Draft {
	kind: ScopeChoice,
	id: Option<String>,
	maximum: AssistantSpeedTier,
}

impl Draft {
	fn new(saved: Option<&AssistantSpeedGrant>) -> Self {
		let (kind, id) = match saved.map(|g| &g.scope) {
			Some(AssistantSpeedScope::Agent { agent_id }) =>
				(ScopeChoice::Agent, Some(agent_id.clone())),
			Some(AssistantSpeedScope::Project { project_id }) =>
				(ScopeChoice::Project, Some(project_id.clone())),
			_ => (ScopeChoice::All, None),
		};
		Self { kind, id, maximum: saved.map_or(AssistantSpeedTier::Fast, |g| g.maximum) }
	}

	fn grant(&self, targets: &[(String, String)]) -> Option<AssistantSpeedGrant> {
		let id =
			|| self.id.clone().filter(|id| targets.iter().any(|(candidate, _)| candidate == id));
		let scope = match self.kind {
			ScopeChoice::All => AssistantSpeedScope::All,
			ScopeChoice::Project => AssistantSpeedScope::Project { project_id: id()? },
			ScopeChoice::Agent => AssistantSpeedScope::Agent { agent_id: id()? },
		};
		Some(AssistantSpeedGrant { scope, maximum: self.maximum })
	}
}

fn speed_editor(
	client: Client,
	snapshot: &AgentSnapshotDto,
	editor: Signal<Option<Draft>>,
	draft: Draft,
) -> View {
	let mut targets = match draft.kind {
		ScopeChoice::All => Vec::new(),
		ScopeChoice::Project =>
			snapshot.projects.iter().map(|p| (p.id.clone(), p.name.clone())).collect(),
		ScopeChoice::Agent => snapshot
			.agents
			.iter()
			.filter(|a| {
				!snapshot.archived_work_ids.contains(&a.id)
					&& !snapshot.assistant.temporary_side_chat_ids.contains(&a.id)
			})
			.map(|a| (a.id.clone(), a.name.clone()))
			.collect(),
	};
	targets.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
	let owner = snapshot.assistant.agent_id.clone().unwrap_or_default();
	let current = snapshot.assistant.speed_policy.as_ref().map(|p| &p.grant);
	let grant = draft.grant(&targets).filter(|g| Some(g) != current);
	let disabled =
		owner.is_empty() || grant.is_none() || client.busy.get() || !client.connected.get();
	let mut rows = Vec::new();
	if owner.is_empty() {
		rows.push(if client.busy.get() {
			note("Starting Assistant…").py(px(8.)).into_element()
		} else {
			setup(client).into_element()
		});
	}
	rows.extend([row(
		"Scope",
		"Choose which conversations Assistant can manage.",
		actions().children(
			[
				(ScopeChoice::All, "All"),
				(ScopeChoice::Project, "Project"),
				(ScopeChoice::Agent, "Agent"),
			]
			.map(|(kind, label)| {
				choice_button(label, format!("Scope ({label})"), draft.kind == kind, move || {
					editor.update(|state| {
						if let Some(item) = state
							&& item.kind != kind
						{
							item.kind = kind;
							item.id = None;
						}
					});
				})
			}),
		),
	)
	.into_element()]);
	if draft.kind != ScopeChoice::All {
		let list = if targets.is_empty() {
			view().child(note("No eligible choices are available."))
		} else {
			actions().children(targets.into_iter().map(|(id, name)| {
				choice_button(name.clone(), name, draft.id.as_ref() == Some(&id), move || {
					editor.update(|state| {
						if let Some(item) = state {
							item.id = Some(id.clone());
						}
					});
				})
			}))
		};
		rows.push(list.py(px(8.)).into_element());
	}
	rows.push(
		row(
			"Assistant speed limit",
			"Faster speeds use more quota.",
			actions().children(SPEEDS.map(|(tier, name)| {
				choice_button(
					name,
					format!("Maximum speed ({name})"),
					tier == draft.maximum,
					move || {
						editor.update(|state| {
							if let Some(item) = state {
								item.maximum = tier;
							}
						});
					},
				)
			})),
		)
		.into_element(),
	);
	rows.push(
		actions()
			.py(px(8.))
			.justify_end()
			.child(action("Cancel", move || editor.set(None)))
			.child(
				action(
					if current.is_some() { "Save access" } else { "Allow speed changes" },
					move || {
						if let Some(grant) = &grant {
							manage(
								client,
								&owner,
								AssistantCommand::ConfigureSpeedDelegation {
									grant: Some(grant.clone()),
								},
							);
							editor.set(None);
						}
					},
				)
				.disabled(disabled),
			)
			.into_element(),
	);
	divided(rows)
}

type ContextChange = (decodex_protocol::WireText, AgentContextFeature, bool);

async fn read_context(
	profile: ClientProfile,
	work: EntityId,
	change: Option<ContextChange>,
) -> Result<AgentContextSettingsResult, String> {
	crate::background(async move {
		let api = AgentClient::new(profile);
		if let Some((review_token, feature, enabled)) = &change {
			let key = IdempotencyKey::new(crate::request_id())
				.map_err(|_| "Invalid settings request.")?;
			let mutation = AgentActionDto::SetContextPreference {
				work_id: work.clone(),
				review_token: review_token.clone(),
				feature: feature.clone(),
				enabled: *enabled,
			};
			match api.execute(mutation, key).await {
				Ok(AgentCommandResponse::Accepted { work_id }) if work_id == work => {},
				Ok(AgentCommandResponse::Rejected { .. }) =>
					return Err(
						"Codex rejected the change. Refresh the defaults and try again.".to_owned()
					),
				_ =>
					return Err(
						"Could not confirm the change. Refresh the defaults before trying again."
							.to_owned(),
					),
			}
		}
		let result = api
			.context_settings(work.clone())
			.await
			.map_err(|_| "Could not read Codex defaults.")?;
		let AgentContextSettingsResult::Available { work_id, preferences, .. } = &result else {
			return Err("Could not load Codex defaults. Check the conversation connection.".into());
		};
		if *work_id != work {
			return Err("The selected conversation changed. Refresh the defaults.".into());
		}
		if let Some((_, feature, enabled)) = change
			&& !preferences.iter().any(|p| p.feature == feature && p.preference == Some(enabled))
		{
			return Err("Could not confirm the saved value. Refresh the defaults.".into());
		}
		Ok(result)
	})
	.await?
}

fn context(profile: ClientProfile, work: EntityId) -> View {
	let request = Request::new();
	let load = move |change: Option<ContextChange>| {
		let status = if change.is_some() { "Saving defaults…" } else { "Reading defaults…" };
		request.run(status, read_context(profile.clone(), work.clone(), change));
	};
	load(None);
	let expanded = signal(false);
	view().child(dynamic(move || {
		let refresh = load.clone();
		let panel =
			view().pt(px(6.)).child(note("These defaults apply only to new Codex conversations."));
		let Some(AgentContextSettingsResult::Available { preferences, review_token, .. }) =
			request.data.get()
		else {
			if request.active() {
				return panel.child(request.feedback());
			}
			let message =
				request.error.get().unwrap_or_else(|| "Could not load Codex defaults.".into());
			return panel.child(
				actions()
					.w_full()
					.gap(px(8.))
					.py(px(6.))
					.child(
						view()
							.min_w_0()
							.flex_1()
							.child(body("Preferences unavailable"))
							.child(note(message).selectable(true)),
					)
					.child(action("Retry", move || refresh(None))),
			);
		};
		let panel = panel.child(request.feedback());
		let mut rows = Vec::new();
		let mut catalogs = Vec::new();
		let enabled = !request.active() && request.error.get().is_none();
		for p in preferences {
			let (name, description, catalog) = match &p.feature {
				AgentContextFeature::AsyncCompaction => (
					"Background compaction",
					"Experimental. Prepare a summary before context fills. This can use extra quota.",
					false,
				),
				AgentContextFeature::RetainClientToolOutputs => (
					"Retain marked tool outputs",
					"Experimental. Keep client-marked outputs after compaction, within Codex limits.",
					false,
				),
				AgentContextFeature::McpCatalogStartup { server } => (server.as_str(), "", true),
			};
			let mut detail = description.to_owned();
			if p.preference.is_some_and(|saved| saved != p.effective) {
				detail.push_str(if p.effective {
					" Project or managed settings turn it on here."
				} else {
					" Project or managed settings turn it off here."
				});
			}
			let save = load.clone();
			let token = review_token.clone();
			let item = toggle(
				name.to_owned(),
				detail,
				p.preference.unwrap_or(p.effective),
				enabled,
				move |value| save(Some((token.clone(), p.feature.clone(), value))),
			);
			if catalog {
				catalogs.push(item.into_element());
			} else {
				rows.push(item.into_element());
			}
		}
		if !catalogs.is_empty() {
			let open = expanded.get();
			let toggle_catalogs =
				action(if open { "Hide" } else { "Show" }, move || expanded.set(!open));
			rows.push(
				row(
					format!("Tool catalog cache ({})", catalogs.len()),
					"Use a valid cached list while servers connect. Calls require a live connection.",
					toggle_catalogs,
				)
				.into_element(),
			);
			if open {
				rows.extend(catalogs);
			}
		}
		panel.child(divided(rows))
	}))
}

#[cfg(test)]
mod tests {
	use super::{AssistantSpeedGrant, AssistantSpeedScope, AssistantSpeedTier, Draft, ScopeChoice};

	#[test]
	fn permissions_keep_other_saved_defaults() {
		use super::{DEFAULTS, PermissionMode, defaults, permissions, preference, save_permission};
		preference(DEFAULTS, Some(r#"{"permissions":"obsolete","model":"current"}"#));
		assert_eq!(permissions(), PermissionMode::AskForApproval);
		save_permission(PermissionMode::ReadOnly);
		assert_eq!(permissions(), PermissionMode::ReadOnly);
		assert_eq!(defaults()["model"], "current");
		preference(DEFAULTS, Some("{}"));
	}

	#[test]
	fn speed_grant_needs_the_reviewed_target_and_ceiling() {
		let mut draft =
			Draft { kind: ScopeChoice::Project, id: None, maximum: AssistantSpeedTier::Fast };
		let choices = vec![("p".to_owned(), "Project".to_owned())];
		assert!(draft.grant(&choices).is_none());
		draft.id = Some("p".into());
		assert!(draft.grant(&[]).is_none());
		let grant = AssistantSpeedGrant {
			scope: AssistantSpeedScope::Project { project_id: "p".into() },
			maximum: AssistantSpeedTier::Fast,
		};
		assert_eq!(draft.grant(&choices), Some(grant));
	}
}
