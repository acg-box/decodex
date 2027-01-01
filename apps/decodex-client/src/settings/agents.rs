//! Conversation defaults and grants for the personal Assistant.
use nsh_base::{SelectEntry, SelectItem, SelectValue};
use nsh_core::prelude::{
	self, AnyElement, Element as _, FluentBuilder as _, Interactive as _, IntoElement as _,
	ParentElement as _, SharedString, Signal, Styled as _, View,
};

use crate::{
	composer::{
		self,
		creation_defaults::{self},
		suggestions,
	},
	motion,
	settings::{self, Client, Request, appearance, connections, reasoning},
};
use decodex_protocol::{
	AgentActionDto, AgentClient, AgentCommandResponse, AgentContextFeature,
	AgentContextSettingsResult, AgentSnapshotDto, AssistantCommand, AssistantSpeedGrant,
	AssistantSpeedScope, AssistantSpeedTier, ClientProfile, EntityId, IdempotencyKey,
	PermissionMode, ServiceTier, WireText,
};

type ContextChange = (WireText, AgentContextFeature, bool);

const SPEEDS: [(AssistantSpeedTier, &str); 3] = [
	(AssistantSpeedTier::Standard, "Standard"),
	(AssistantSpeedTier::Fast, "Fast"),
	(AssistantSpeedTier::Ultrafast, "Ultrafast"),
];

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

pub(super) fn panel(client: Client) -> View {
	let identity = prelude::computed(move || {
		let snapshot = client.snapshot.get()?;

		Some((
			client.profile.get()?,
			snapshot.assistant.agent_id.clone(),
			snapshot.assistant.speed_policy.as_ref().map(|p| p.grant_revision.clone()),
		))
	});
	let editor = prelude::signal(None::<Draft>);
	let preparing = prelude::signal(None::<String>);

	prelude::effect(move || {
		let owner = identity.get().and_then(|(_, id, _)| id);
		let expected = preparing.get_untracked();

		preparing.set(None);

		if expected.is_none() || expected != owner {
			editor.set(None);
		}
	});

	let source = connections::source(client);

	settings::column()
		.child(settings::group(
			"Conversations",
			prelude::view()
				.child(settings::row(
					"Default permissions",
					"Choose what Codex can do without asking in new chats.",
					permission_picker(),
				))
				.child(speed(client))
				.child(reasoning::preferences(client)),
		))
		.child(settings::group(
			"Assistant",
			prelude::dynamic(move || {
				let Some(snapshot) = client.snapshot.get() else {
					return prelude::view().child(
						settings::note("Connect to read Assistant settings.").py(prelude::px(8.)),
					);
				};

				if let Some(draft) = editor.get() {
					return speed_editor(client, &snapshot, editor, draft);
				}

				delegation(client, &snapshot, editor, preparing)
			}),
		))
		.child(settings::group(
			"Context defaults",
			prelude::dynamic(move || {
				let Some(binding) = source.get() else {
					return prelude::view().child(
						settings::note("Select a connected Agent to read native defaults.")
							.py(prelude::px(8.)),
					);
				};

				context(binding.profile, binding.work)
			}),
		))
		.child(settings::group(
			"Assistance",
			prelude::view().child(suggestions::preference_row()).child(prelude::dynamic(
				move || {
					let Some(snapshot) = client.snapshot.get() else {
						return prelude::view().child(
							settings::note("Connect to read Guardian settings.")
								.py(prelude::px(8.)),
						);
					};
					let settings = &snapshot.guardian.settings;
					let revision = settings.revision;

					settings::toggle(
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

pub(super) fn create_assistant(client: Client) -> String {
	let id = format!("assistant-{}", crate::request_id());
	let agent_id = EntityId::new(id.clone()).expect("generated Agent ID");

	client.action(AgentActionDto::CreateAssistant { agent_id });

	id
}

pub(super) fn setup(client: Client) -> View {
	settings::row(
		"Set up Assistant",
		"Create an idle personal Agent without sending a message.",
		settings::action("Set up Assistant", move || {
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

fn permission_picker() -> AnyElement {
	let open = prelude::signal(false);
	let label = || format!("Default permissions ({})", creation_defaults::permissions().label());
	let trigger = appearance::trigger(label, open)
		.w(|| prelude::px(174. * prelude::font_scale().max(1.)))
		.child(prelude::view().flex_1().child(prelude::dynamic(|| {
			settings::body(creation_defaults::permissions().label()).number_of_lines(1)
		})))
		.child(crate::icon("chevron-down", 10., super::muted));

	super::choices(open, trigger, 350.)
		.accessibility_label(move || Some(SharedString::from(label())))
		.items(PermissionMode::ALL.map(|p| SelectItem::new(p.label(), p.label())).to_vec())
		.value(|| SelectValue::from(creation_defaults::permissions().label()))
		.render_item(move |entry: &SelectEntry| {
			let value = PermissionMode::ALL[entry.index as usize];

			prelude::view()
				.gap(prelude::px(2.))
				.py(prelude::px(6.))
				.px(prelude::px(8.))
				.child(
					prelude::view()
						.flex_row()
						.items_center()
						.child(settings::body(value.label()).flex_1())
						.child(prelude::when(
							move || creation_defaults::permissions() == value,
							|| crate::icon("confirm", 12., super::accent),
						)),
				)
				.child(settings::note(value.description()))
		})
		.on_change(move |choice: &Option<SharedString>| {
			// A closed select also receives typeahead. Never change permissions from a stray key.
			if open.get_untracked()
				&& let Some(value) =
					PermissionMode::ALL.into_iter().find(|p| Some(p.label()) == choice.as_deref())
				&& value != creation_defaults::permissions()
			{
				creation_defaults::save_permission(value);
			}
		})
		.into_element()
}

fn speed(client: Client) -> AnyElement {
	let request = Request::new();
	let local = settings::isolated();

	if local {
		// Test profiles do not own the user's shared Codex configuration.
		request.data.set(ServiceTier::new("default").ok());
	} else {
		request.run(
			"Reading speed…",
			settings::worker(|| {
				decodex_protocol::codex_default_service_tier()
					.map_err(|e| format!("Could not read the default speed. {e}."))
			}),
		);
	}

	prelude::dynamic(move || {
		let tier = request.data.get();
		let saved = tier.as_ref().map(ServiceTier::as_str);
		let help = match saved {
			Some("priority" | "ultrafast") => tier
				.as_ref()
				.and_then(|tier| composer::default_speed_hint(client, tier))
				.unwrap_or_else(|| "Shared with Codex. Usage depends on the model.".to_owned()),
			Some("default") => "Shared with Codex. Standard usage is 1×.".to_owned(),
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
					settings::worker(move || {
						let tier = ServiceTier::new(id).expect("built-in speed");

						decodex_protocol::set_codex_default_service_tier(&tier)
							.map_err(|e| format!("Could not save the default speed. {e}."))?;

						decodex_protocol::codex_default_service_tier()
							.map_err(|e| format!("Could not verify the speed. {e}."))
					}),
				);
			})
			.when(blocked, |v| v.disabled(true).opacity(0.65));

		prelude::view()
			.border_t(prelude::px(0.5))
			.border_color(prelude::rgba(super::tint()))
			.child(settings::row("Default speed", help, choices))
			.child(request.feedback())
	})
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

		return settings::row(
			"Let Assistant choose chat speed",
			"Choose which conversations Assistant can manage and set a speed limit.",
			settings::action("Set up access", move || {
				editor.set(Some(Draft::new(None)));

				if needs_setup {
					preparing.set(Some(create_assistant(client)));
				}
			})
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

	settings::divided(vec![
		settings::row(
			"Scope",
			"Assistant can set the speed for future turns in this scope.",
			settings::body(scope),
		)
		.into_element(),
		settings::row("Assistant speed limit", "", settings::body(speed_name(saved.maximum)))
			.into_element(),
		settings::row(
			"Assistant’s speed choice",
			"Applies to the next message in conversations you allow.",
			settings::body(policy.tier.map_or("None yet", speed_name)),
		)
		.into_element(),
		settings::actions()
			.py(prelude::px(8.))
			.child(
				settings::action("Revoke access", move || {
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
					settings::action("Undo speed change", move || {
						manage(
							client,
							&undo_owner,
							AssistantCommand::UndoManagedSpeed { grant_revision: revision.clone() },
						)
					})
					.disabled(busy),
				)
			})
			.child(
				settings::action("Edit access", move || editor.set(Some(draft.clone())))
					.disabled(busy),
			)
			.into_element(),
	])
}

fn speed_editor(
	client: Client,
	snapshot: &AgentSnapshotDto,
	editor: Signal<Option<Draft>>,
	draft: Draft,
) -> View {
	let targets = speed_targets(snapshot, draft.kind);
	let owner = snapshot.assistant.agent_id.clone().unwrap_or_default();
	let current = snapshot.assistant.speed_policy.as_ref().map(|p| &p.grant);
	let grant = draft.grant(&targets).filter(|g| Some(g) != current);
	let disabled =
		owner.is_empty() || grant.is_none() || client.busy.get() || !client.connected.get();
	let mut rows = Vec::new();

	if owner.is_empty() {
		rows.push(if client.busy.get() {
			settings::note("Starting Assistant…").py(prelude::px(8.)).into_element()
		} else {
			setup(client).into_element()
		});
	}

	rows.push(speed_scope(editor, draft.kind));

	if draft.kind != ScopeChoice::All {
		let list = if targets.is_empty() {
			prelude::view().child(settings::note("No eligible choices are available."))
		} else {
			settings::actions().children(targets.into_iter().map(|(id, name)| {
				settings::choice_button(
					name.clone(),
					name,
					draft.id.as_ref() == Some(&id),
					move || {
						editor.update(|state| {
							if let Some(item) = state {
								item.id = Some(id.clone());
							}
						});
					},
				)
			}))
		};

		rows.push(list.py(prelude::px(8.)).into_element());
	}

	rows.push(
		settings::row(
			"Assistant speed limit",
			"Faster speeds use more quota.",
			settings::actions().children(SPEEDS.map(|(tier, name)| {
				settings::choice_button(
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
		settings::actions()
			.py(prelude::px(8.))
			.justify_end()
			.child(settings::action("Cancel", move || editor.set(None)))
			.child(
				settings::action(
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

	settings::divided(rows)
}

fn speed_scope(editor: Signal<Option<Draft>>, selected: ScopeChoice) -> AnyElement {
	settings::row(
		"Scope",
		"Choose which conversations Assistant can manage.",
		settings::actions().children(
			[
				(ScopeChoice::All, "All"),
				(ScopeChoice::Project, "Project"),
				(ScopeChoice::Agent, "Agent"),
			]
			.map(|(kind, label)| {
				settings::choice_button(
					label,
					format!("Scope ({label})"),
					selected == kind,
					move || {
						editor.update(|state| {
							if let Some(item) = state
								&& item.kind != kind
							{
								item.kind = kind;
								item.id = None;
							}
						});
					},
				)
			}),
		),
	)
	.into_element()
}

fn speed_targets(snapshot: &AgentSnapshotDto, kind: ScopeChoice) -> Vec<(String, String)> {
	let mut targets = match kind {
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

	targets
}

fn context(profile: ClientProfile, work: EntityId) -> View {
	let request = Request::new();
	let load = move |change: Option<ContextChange>| {
		let status = if change.is_some() { "Saving defaults…" } else { "Reading defaults…" };

		request.run(status, read_context(profile.clone(), work.clone(), change));
	};

	load(None);

	let expanded = prelude::signal(false);

	prelude::view().child(prelude::dynamic(move || {
		let refresh = load.clone();
		let panel = prelude::view()
			.pt(prelude::px(6.))
			.child(settings::note("These defaults apply only to new Codex conversations."));
		let Some(AgentContextSettingsResult::Available { preferences, review_token, .. }) =
			request.data.get()
		else {
			return unavailable_context(panel, request, move || refresh(None));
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
			let name = name.to_owned();
			let item = move || {
				let save = save.clone();
				let token = token.clone();
				let feature = p.feature.clone();

				settings::toggle(
					name.clone(),
					detail.clone(),
					p.preference.unwrap_or(p.effective),
					enabled,
					move |value| save(Some((token.clone(), feature.clone(), value))),
				)
				.into_element()
			};

			if catalog {
				catalogs.push(item);
			} else {
				rows.push(item());
			}
		}

		if !catalogs.is_empty() {
			let header = settings::row(
				format!("Tool catalog cache ({})", catalogs.len()),
				"Use a valid cached list while servers connect. Calls require a live connection.",
				prelude::dynamic(move || {
					let open = expanded.get();

					settings::action(if open { "Hide" } else { "Show" }, move || {
						expanded.set(!open)
					})
					.accessibility_label(if open {
						"Hide tool catalog cache"
					} else {
						"Show tool catalog cache"
					})
				}),
			);
			let contents =
				motion::disclosure(prelude::computed(move || expanded.get()), None, move || {
					settings::divided(catalogs.iter().map(|item| item()).collect())
						.border_t(prelude::px(1.))
						.border_color(|| prelude::rgba(super::tint()))
				});

			rows.push(prelude::view().child(header).child(contents).into_element());
		}

		panel.child(settings::divided(rows))
	}))
}

fn unavailable_context(
	panel: View,
	request: Request<AgentContextSettingsResult>,
	retry: impl Fn() + 'static,
) -> View {
	if request.active() {
		return panel.child(request.feedback());
	}

	let message = request.error.get().unwrap_or_else(|| "Could not load Codex defaults.".into());

	panel.child(
		settings::actions()
			.w_full()
			.gap(prelude::px(8.))
			.py(prelude::px(6.))
			.child(
				prelude::view()
					.min_w_0()
					.flex_1()
					.child(settings::body("Preferences unavailable"))
					.child(settings::note(message).selectable(true)),
			)
			.child(settings::action("Retry", retry)),
	)
}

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

#[cfg(test)]
mod tests {
	use crate::settings::agents::{
		AssistantSpeedGrant, AssistantSpeedScope, AssistantSpeedTier, Draft, ScopeChoice,
	};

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
