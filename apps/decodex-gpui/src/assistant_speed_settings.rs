//! Direct user controls for the Assistant's speed grant and conversation opt-outs.
use std::rc::Rc;

use gpui::{
	AnyElement, Context, Div, InteractiveElement as _, IntoElement as _, KeyDownEvent,
	ParentElement as _, Role, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
	Window, prelude::FluentBuilder as _,
};

use crate::{
	session_settings,
	settings_surface::{self},
	shell::agent_surface::{AgentActionDto, AgentSurface, CatalogEvent, EntityId},
	ui_feedback::{self, Feedback},
	ui_motion::{Choice, Segmented},
	ui_theme::{
		self, COMPACT_BODY_LINE_HEIGHT, COMPACT_BODY_SIZE, POPOVER_PADDING, TEXT_MUTED,
		TREE_ROW_HEIGHT, typography,
	},
};
use decodex_protocol::{
	AgentCommandResponse, AssistantCommand, AssistantSpeedGrant, AssistantSpeedPolicy,
	AssistantSpeedScope, AssistantSpeedTier, IdempotencyKey, ServiceTier,
};

const SPEEDS: [AssistantSpeedTier; 3] =
	[AssistantSpeedTier::Standard, AssistantSpeedTier::Fast, AssistantSpeedTier::Ultrafast];

#[derive(Clone, Copy, Eq, PartialEq)]
enum Scope {
	All,
	Project,
	Agent,
}
impl Scope {
	const CHOICES: [(Self, &'static str); 3] =
		[(Self::All, "All"), (Self::Project, "Project"), (Self::Agent, "Agent")];
}

impl AgentSurface {
	pub(crate) fn render_assistant_speed_settings(
		&mut self,
		_: &mut Window,
		cx: &mut Context<Self>,
	) -> AnyElement {
		self.assistant_speed_settings(cx)
	}

	fn assistant_speed_policy_rows(
		&self,
		policy: Option<&AssistantSpeedPolicy>,
		editable: bool,
		cx: &mut Context<Self>,
	) -> Vec<AnyElement> {
		let mut rows = Vec::new();
		let edit = editable.then(|| {
			speed_button(
				if policy.is_some() {
					ui_theme::settings_button("assistant-speed-edit", "Edit access")
				} else {
					ui_theme::settings_primary_button("assistant-speed-edit", "Set up access")
				},
				|s, cx| {
					s.edit_speed_access(cx);
				},
				cx,
			)
		});

		if let Some(policy) = policy {
			let undo = (editable && (policy.tier.is_some() || policy.previous_tier.is_some()))
				.then(|| {
					let revision = policy.grant_revision.clone();

					speed_button(
						ui_theme::settings_button("assistant-speed-undo", "Undo speed change"),
						move |s, cx| {
							s.submit_speed_grant_command(
								AssistantCommand::UndoManagedSpeed {
									grant_revision: revision.clone(),
								},
								cx,
							);
						},
						cx,
					)
				});

			rows.extend([
				ui_theme::settings_row()
					.child(ui_theme::settings_label(
						"Scope",
						"Assistant can set the speed for future turns in this scope.",
					))
					.child(setting_value(self.assistant_speed_scope_label(&policy.grant.scope)))
					.into_any_element(),
				ui_theme::settings_row()
					.child(ui_theme::settings_label("Assistant speed limit", ""))
					.child(setting_value(speed_label(policy.grant.maximum)))
					.into_any_element(),
				ui_theme::settings_row()
					.child(ui_theme::settings_label(
						"Assistant’s speed choice",
						if policy.tier.is_none() {
							"Ask Assistant in chat to choose a speed."
						} else {
							"Applies to the next message in conversations you allow."
						},
					))
					.child(setting_value(policy.tier.map_or("None yet", speed_label)))
					.into_any_element(),
			]);

			if editable {
				let open = policy.tier.is_none().then(|| {
					speed_button(
						ui_theme::settings_primary_button(
							"assistant-speed-open",
							"Open Assistant chat",
						),
						|_, cx| cx.emit(CatalogEvent::OpenAssistantChat),
						cx,
					)
				});
				let revoke = speed_button(
					ui_theme::settings_button("assistant-speed-revoke", "Revoke access"),
					|s, cx| {
						s.submit_speed_grant_command(
							AssistantCommand::ConfigureSpeedDelegation { grant: None },
							cx,
						);
					},
					cx,
				);

				rows.push(
					ui_theme::settings_row()
						.justify_between()
						.child(revoke)
						.child(
							ui_theme::spaced_actions().children(open).children(undo).children(edit),
						)
						.into_any_element(),
				);
			}
		} else {
			rows.push(
				ui_theme::settings_row()
					.child(ui_theme::settings_label(
						"Let Assistant choose chat speed",
						"Choose which conversations Assistant can manage and set a speed limit.",
					))
					.children(edit)
					.into_any_element(),
			);
		}

		rows
	}

	fn assistant_speed_settings(&self, cx: &mut Context<Self>) -> AnyElement {
		let state = self.snapshot.as_ref().map(|snapshot| &snapshot.assistant);
		let panel = &self.assistant_settings.speed;
		let policy = state.and_then(|state| state.speed_policy.as_ref());
		let editable = self.speed_settings_ready() && panel.pending.is_none();
		let mut rows = if state.is_none() {
			vec![
				ui_theme::settings_row()
					.child(ui_theme::settings_label(
						"Speed delegation",
						"Connect to Codex to manage Assistant access.",
					))
					.into_any_element(),
			]
		} else if let Some(draft) = &panel.draft {
			self.assistant_speed_grant_editor(draft, policy.map(|p| &p.grant), cx)
		} else {
			self.assistant_speed_policy_rows(policy, editable, cx)
		};
		let busy = if panel.preparing.is_some() {
			Some(Feedback::loading("Starting Assistant…"))
		} else {
			panel.pending.as_ref().map(|_| Feedback::loading("Saving Assistant access…"))
		};

		if let Some(feedback) = busy.as_ref().or(panel.feedback.as_ref()).and_then(|feedback| {
			ui_feedback::inline_feedback("assistant-speed-feedback", "Assistant", feedback)
		}) {
			rows.push(ui_theme::settings_row().child(feedback).into_any_element());
		}

		ui_theme::settings_group("Assistant", rows).into_any_element()
	}

	fn edit_speed_access(&mut self, cx: &mut Context<Self>) {
		let grant = self
			.snapshot
			.as_ref()
			.and_then(|s| s.assistant.speed_policy.as_ref())
			.map(|policy| &policy.grant);

		self.assistant_settings.speed =
			Panel { draft: Some(Draft::new(grant)), ..Panel::default() };

		if self.assistant_id().is_none() {
			self.prepare_assistant_for_speed_access(cx);
		}

		cx.notify();
	}

	fn prepare_assistant_for_speed_access(&mut self, cx: &mut Context<Self>) {
		if self.assistant_id().is_some()
			|| self.assistant_settings.speed.preparing.is_some()
			|| !self.speed_settings_ready()
		{
			return;
		}

		self.request_assistant_setup(false, cx);

		if self.sending {
			let panel = &mut self.assistant_settings.speed;

			panel.preparing = self.submission.unconfirmed.last().cloned();
			panel.feedback = None;

			cx.notify();
		}
	}

	fn assistant_speed_grant_editor(
		&self,
		draft: &Draft,
		current: Option<&AssistantSpeedGrant>,
		cx: &mut Context<Self>,
	) -> Vec<AnyElement> {
		let scope = speed_scope_picker(draft, cx);
		let maximum = Segmented::new(
			"assistant-speed-maximum",
			"Maximum speed Assistant may select",
			SPEEDS.map(|tier| {
				let label = speed_label(tier);

				Choice::new(format!("assistant-speed-maximum-{label}"), label, label)
			}),
			SPEEDS.iter().position(|tier| *tier == draft.maximum),
			cx.listener(|s, index: &usize, _, cx| {
				if let Some(draft) = &mut s.assistant_settings.speed.draft {
					draft.maximum = SPEEDS[*index];

					cx.notify();
				}
			}),
		)
		.fixed_choice_width(64.);
		let targets = self.assistant_speed_targets(draft.scope);
		let selection = draft.target.as_ref().and_then(|id| {
			targets.iter().find(|(candidate, _)| candidate == id).map(|(_, label)| label.clone())
		});
		let grant = draft.grant().filter(|grant| {
			(draft.scope == Scope::All || selection.is_some()) && Some(grant) != current
		});
		let save_label = if current.is_some() { "Save access" } else { "Allow speed changes" };
		let save = match grant
			.filter(|_| self.speed_settings_ready() && self.assistant_id().is_some())
		{
			Some(grant) => speed_button(
				ui_theme::settings_primary_button("assistant-speed-allow", save_label),
				move |s, cx| {
					s.submit_speed_grant_command(
						AssistantCommand::ConfigureSpeedDelegation { grant: Some(grant.clone()) },
						cx,
					);
				},
				cx,
			),
			None => ui_theme::settings_button_base("assistant-speed-allow", save_label)
				.tab_index(-1)
				.opacity(0.5)
				.into_any_element(),
		};
		let mut rows = vec![
			ui_theme::settings_row()
				.child(ui_theme::settings_label(
					"Scope",
					"All covers eligible existing and new conversations.",
				))
				.child(scope)
				.into_any_element(),
		];

		if draft.scope != Scope::All {
			rows.extend(self.assistant_speed_target_picker(draft.scope, selection, targets, cx));
		}

		rows.extend([
			ui_theme::settings_row()
				.child(ui_theme::settings_label(
					"Assistant speed limit",
					"The fastest speed Assistant can select.",
				))
				.child(maximum)
				.into_any_element(),
			ui_theme::settings_row()
				.justify_end()
				.child(
					ui_theme::spaced_actions()
						.child(speed_button(
							ui_theme::settings_button("assistant-speed-cancel", "Cancel"),
							|s, cx| {
								if s.assistant_settings.speed.pending.is_none() {
									s.assistant_settings.speed = Panel::default();

									cx.notify();
								}
							},
							cx,
						))
						.children(
							(self.assistant_id().is_none()
								&& self.assistant_settings.speed.preparing.is_none()
								&& self.speed_settings_ready())
							.then(|| {
								speed_button(
									ui_theme::settings_button(
										"assistant-speed-start-retry",
										"Retry Assistant setup",
									),
									Self::prepare_assistant_for_speed_access,
									cx,
								)
							}),
						)
						.child(save),
				)
				.into_any_element(),
		]);

		rows
	}

	fn assistant_speed_target_picker(
		&self,
		scope: Scope,
		selection: Option<String>,
		targets: Vec<(String, String)>,
		cx: &mut Context<Self>,
	) -> Vec<AnyElement> {
		let mut rows = Vec::new();
		let label = match scope {
			Scope::Project => "Project",
			_ => "Agent",
		};
		let picker = speed_button(
			ui_theme::settings_button(
				"assistant-speed-target",
				selection.unwrap_or_else(|| format!("Select {label}")),
			)
			.max_w(gpui::px(240.)),
			|s, cx| {
				s.assistant_settings.speed.choosing_target ^= true;

				cx.notify();
			},
			cx,
		);

		rows.push(
			ui_theme::settings_row()
				.child(ui_theme::settings_label(label, ""))
				.child(picker)
				.into_any_element(),
		);

		if self.assistant_settings.speed.choosing_target {
			let empty = targets.is_empty();
			let options = ui_theme::settings_rows()
				.id("assistant-speed-targets")
				.max_h(gpui::px(150.))
				.overflow_y_scroll()
				.when(empty, |row| {
					row.child(ui_theme::settings_description(match scope {
						Scope::Project => "No available projects.",
						_ => "No available Agents.",
					}))
				})
				.children(targets.into_iter().map(|(target, label)| {
					self.workspace_action(
						format!("assistant-speed-choice-{target}"),
						label,
						move |s, cx| {
							let panel = &mut s.assistant_settings.speed;

							if let Some(draft) = &mut panel.draft {
								draft.target = Some(target.clone());
								panel.choosing_target = false;

								cx.notify();
							}
						},
						cx,
					)
				}));

			rows.push(ui_theme::settings_detail(options).into_any_element());
		}

		rows
	}

	fn assistant_speed_targets(&self, scope: Scope) -> Vec<(String, String)> {
		let Some(snapshot) = &self.snapshot else { return Vec::new() };
		let mut targets: Vec<_> = match scope {
			Scope::All => Vec::new(),
			Scope::Project =>
				snapshot.projects.iter().map(|p| (p.id.clone(), p.name.clone())).collect(),
			Scope::Agent => snapshot
				.agents
				.iter()
				.filter(|agent| {
					!snapshot.archived_work_ids.contains(&agent.id)
						&& !snapshot.assistant.temporary_side_chat_ids.contains(&agent.id)
				})
				.map(|agent| (agent.id.clone(), agent.name.clone()))
				.collect(),
		};

		targets.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));

		targets
	}

	fn assistant_speed_scope_label(&self, scope: &AssistantSpeedScope) -> String {
		let (scope, id) = match scope {
			AssistantSpeedScope::All => return "All eligible conversations".into(),
			AssistantSpeedScope::Project { project_id } => (Scope::Project, project_id),
			AssistantSpeedScope::Agent { agent_id } => (Scope::Agent, agent_id),
		};

		self.assistant_speed_targets(scope)
			.into_iter()
			.find(|(target, _)| target == id)
			.map_or_else(
				|| "Unavailable".into(),
				|(_, label)| match scope {
					Scope::Project => format!("{label} (Project)"),
					_ => format!("{label} (Agent)"),
				},
			)
	}

	fn speed_settings_ready(&self) -> bool {
		!self.sending && !self.uncertain && self.command_connection_ready()
	}

	fn submit_speed_grant_command(&mut self, command: AssistantCommand, cx: &mut Context<Self>) {
		let Some(owner) = self.assistant_id() else { return };

		if self.assistant_settings.speed.pending.is_some() {
			return;
		}
		if self.submit_assistant_speed_command(owner, command, cx) && self.sending {
			let panel = &mut self.assistant_settings.speed;

			panel.pending = self.submission.unconfirmed.last().cloned();
			panel.feedback = None;

			cx.notify();
		}
	}

	pub(super) fn finish_assistant_speed_command(
		&mut self,
		key: Option<&IdempotencyKey>,
		result: &Result<AgentCommandResponse, String>,
	) {
		let panel = &mut self.assistant_settings.speed;

		if key.is_some() && key == panel.preparing.as_ref() {
			if !matches!(result, Ok(AgentCommandResponse::Accepted { .. })) {
				panel.preparing = None;
				panel.feedback = Some(match result {
					Ok(AgentCommandResponse::PotentiallyDispatched { .. }) => Feedback::warning(
						"Assistant setup was sent. Check its status before retrying.",
					),
					_ => Feedback::error("Could not start Assistant. Retry Assistant setup."),
				});
			}

			return;
		}
		if key.is_none() || key != panel.pending.as_ref() {
			return;
		}

		panel.pending = None;
		panel.feedback = match result {
			Ok(AgentCommandResponse::Accepted { .. }) => {
				panel.draft = None;
				panel.choosing_target = false;

				None
			},
			Ok(AgentCommandResponse::PotentiallyDispatched { .. }) => Some(Feedback::warning(
				"Could not confirm the change. Check Assistant access before trying again.",
			)),
			_ => Some(Feedback::error("Could not save Assistant access. Try again.")),
		};
	}

	pub(super) fn assistant_speed_setup_observed(&mut self) {
		let panel = &mut self.assistant_settings.speed;

		if panel.preparing.take().is_some() {
			panel.feedback = None;
		}
	}

	fn submit_assistant_speed_command(
		&mut self,
		owner: String,
		command: AssistantCommand,
		cx: &mut Context<Self>,
	) -> bool {
		if !self.speed_settings_ready() {
			return false;
		}

		let Ok(agent_id) = EntityId::new(owner) else { return false };

		self.execute(AgentActionDto::ManageAssistant { agent_id, command }, None, cx);

		true
	}

	fn speed_lock_target(&self) -> Option<&str> {
		let snapshot = self.snapshot.as_ref()?;
		let id = self.selected.as_ref()?;

		(self.native_agents.selected.is_none()
			&& !snapshot.archived_work_ids.contains(id)
			&& !snapshot.assistant.temporary_side_chat_ids.contains(id)
			&& snapshot.agents.iter().any(|agent| &agent.id == id))
		.then_some(id.as_str())
	}

	pub(super) fn assistant_turn_speed(&self, cx: &Context<Self>) -> Option<ServiceTier> {
		let id = self.speed_lock_target()?;
		let snapshot = self.snapshot.as_ref()?;
		let policy = snapshot.assistant.speed_policy.as_ref()?;
		let in_scope = match &policy.grant.scope {
			AssistantSpeedScope::All => true,
			AssistantSpeedScope::Project { project_id } =>
				snapshot.projects.iter().any(|project| {
					project.id == *project_id && project.agent_ids.iter().any(|agent| agent == id)
				}),
			AssistantSpeedScope::Agent { agent_id } => agent_id == id,
		};

		if !in_scope || snapshot.assistant.manual_speed_agents.iter().any(|agent| agent == id) {
			return None;
		}

		let tier = policy.tier?;
		let requested = ServiceTier::new(tier.service_tier()).ok()?;

		(tier == AssistantSpeedTier::Standard
			|| self.selected_model(cx).is_some_and(|model| {
				model.service_tiers.iter().any(|available| available.id == requested)
			}))
		.then_some(requested)
	}

	pub(super) fn model_speed_lock(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
		let id = self.speed_lock_target()?.to_owned();
		let snapshot = self.snapshot.as_ref()?;
		let owner = snapshot.assistant.agent_id.clone()?;
		let locked = snapshot.assistant.manual_speed_agents.contains(&id);
		let label = "Choose speed myself";
		let preview = self.composer_service_tier().and_then(|_| self.composer_speed(cx));
		let next_speed =
			preview.as_ref().map(|speed| session_settings::speed_label(speed.effective.as_str()));
		let interactive = (locked || next_speed.is_some()) && self.speed_settings_ready();

		Some(
			gpui::div()
				.w_full()
				.flex()
				.flex_col()
				.px(gpui::px(POPOVER_PADDING))
				.text_size(typography::text_size(COMPACT_BODY_SIZE))
				.line_height(typography::text_size(COMPACT_BODY_LINE_HEIGHT))
				.child(
					gpui::div()
						.flex()
						.items_center()
						.justify_between()
						.gap(gpui::px(6.))
						.h(gpui::px(TREE_ROW_HEIGHT))
						.child(label)
						.child(
							settings_surface::settings_switch(
								"assistant-manual-speed",
								"assistant-manual-speed-knob",
								label,
								locked,
								interactive,
							)
							.on_change(cx.listener(
								move |s, enabled: &bool, _, cx| {
									if s.speed_lock_target() == Some(id.as_str())
										&& s.assistant_id().as_ref() == Some(&owner)
										&& (!*enabled || s.composer_service_tier().is_some())
									{
										s.submit_assistant_speed_command(
											owner.clone(),
											AssistantCommand::SetManualSpeed {
												agent_id: id.clone(),
												enabled: *enabled,
											},
											cx,
										);
									}
								},
							)),
						),
				)
				.when(!locked, |row| {
					let text = next_speed.map_or_else(
						|| "Checking this chat’s speed…".into(),
						|speed| format!("If on, next message: {speed}"),
					);

					row.child(
						gpui::div()
							.id("manual-speed-preview")
							.debug_selector(|| "manual-speed-preview".into())
							.role(Role::Status)
							.aria_label(text.clone())
							.text_color(ui_theme::rgb(TEXT_MUTED))
							.child(text),
					)
				})
				.into_any_element(),
		)
	}
}

#[derive(Default)]
pub(super) struct Panel {
	draft: Option<Draft>,
	choosing_target: bool,
	preparing: Option<IdempotencyKey>,
	pending: Option<IdempotencyKey>,
	feedback: Option<Feedback>,
}

struct Draft {
	scope: Scope,
	target: Option<String>,
	maximum: AssistantSpeedTier,
}
impl Draft {
	fn new(grant: Option<&AssistantSpeedGrant>) -> Self {
		let (scope, target) = match grant.map(|grant| &grant.scope) {
			Some(AssistantSpeedScope::Project { project_id }) =>
				(Scope::Project, Some(project_id.clone())),
			Some(AssistantSpeedScope::Agent { agent_id }) => (Scope::Agent, Some(agent_id.clone())),
			_ => (Scope::All, None),
		};

		Self {
			scope,
			target,
			maximum: grant.map_or(AssistantSpeedTier::Fast, |grant| grant.maximum),
		}
	}

	fn grant(&self) -> Option<AssistantSpeedGrant> {
		let scope = match self.scope {
			Scope::All => AssistantSpeedScope::All,
			Scope::Project => AssistantSpeedScope::Project { project_id: self.target.clone()? },
			Scope::Agent => AssistantSpeedScope::Agent { agent_id: self.target.clone()? },
		};

		Some(AssistantSpeedGrant { scope, maximum: self.maximum })
	}
}

fn speed_scope_picker(draft: &Draft, cx: &mut Context<'_, AgentSurface>) -> Segmented {
	Segmented::new(
		"assistant-speed-scope",
		"Assistant speed scope",
		Scope::CHOICES
			.map(|(_, label)| Choice::new(format!("assistant-speed-scope-{label}"), label, label)),
		Scope::CHOICES.iter().position(|(scope, _)| *scope == draft.scope),
		cx.listener(|s, index: &usize, _, cx| {
			let panel = &mut s.assistant_settings.speed;

			if let Some(draft) = &mut panel.draft {
				let (scope, _) = Scope::CHOICES[*index];

				if scope != draft.scope {
					draft.scope = scope;
					draft.target = None;
					panel.choosing_target = scope != Scope::All;

					cx.notify();
				}
			}
		}),
	)
	.fixed_choice_width(64.)
}

fn speed_label(tier: AssistantSpeedTier) -> &'static str {
	session_settings::speed_label(tier.service_tier())
}

fn setting_value(value: impl Into<SharedString>) -> Div {
	gpui::div().flex_none().max_w(gpui::px(240.)).truncate().child(value.into())
}

fn speed_button(
	button: Stateful<Div>,
	action: impl Fn(&mut AgentSurface, &mut Context<AgentSurface>) + 'static,
	cx: &mut Context<AgentSurface>,
) -> AnyElement {
	let action = Rc::new(action);
	let click = action.clone();

	button
		.on_click(cx.listener(move |surface, _, _, cx| click(surface, cx)))
		.on_key_down(cx.listener(move |surface, event: &KeyDownEvent, _, cx| {
			if !event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") {
				action(surface, cx);

				cx.stop_propagation();
			}
		}))
		.into_any_element()
}

#[cfg(test)]
mod tests {
	use std::{
		sync::mpsc,
		thread,
		time::{Duration, Instant},
	};

	use futures_util::StreamExt as _;
	use gpui::{AppContext as _, Entity, Render, TestAppContext, Window};
	use tokio_tungstenite::tungstenite::Message;

	use crate::shell::agent_surface::{
		assistant_speed_settings::{
			AgentActionDto, AgentSurface, AssistantCommand, AssistantSpeedGrant,
			AssistantSpeedScope, AssistantSpeedTier, Context, EntityId,
		},
		wire_test_support,
	};
	use decodex_protocol::{ClientMessage, CommandPayload, ProjectDto};

	struct View(Entity<AgentSurface>);
	impl Render for View {
		fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
			self.0.update(cx, |s, cx| s.assistant_speed_settings(cx))
		}
	}

	fn click(visual: &mut gpui::VisualTestContext, id: &'static str) {
		visual.update(crate::ui_frame::draw_frame);

		let center = visual.debug_bounds(id).expect(id).center();

		visual.simulate_click(center, Default::default());
	}

	#[gpui::test]
	fn project_delegation_requires_an_explicit_target_and_sends_the_selected_maximum(
		cx: &mut TestAppContext,
	) {
		cx.background_executor.allow_parking();

		let (sent, read) = mpsc::channel();
		let (_root, profile, server) = wire_test_support::fixture(|listener| async move {
			let mut socket = wire_test_support::accept(&listener).await;
			let Message::Text(text) = socket.next().await.unwrap().unwrap() else {
				panic!("expected project delegation command")
			};
			let ClientMessage::Command(command) = serde_json::from_str(&text).unwrap() else {
				panic!("expected command envelope")
			};

			assert!(
				matches!(command.payload, CommandPayload::Agent { action } if matches!(&*action,
					AgentActionDto::ManageAssistant {
						agent_id,
						command: AssistantCommand::ConfigureSpeedDelegation {
							grant: Some(AssistantSpeedGrant {
								scope: AssistantSpeedScope::Project { project_id },
								maximum: AssistantSpeedTier::Ultrafast,
							}),
						},
					} if agent_id.as_str() == "agent" && project_id == "release-project"
				))
			);

			sent.send(()).unwrap();
			socket.close(None).await.unwrap();
		});
		let (view, visual) = cx.add_window_view(|_, cx| {
			let surface = cx.new(AgentSurface::new);

			cx.observe(&surface, |_, _, cx| cx.notify()).detach();

			surface.update(cx, |s, cx| {
				s.visual_workspace_fixture(cx);

				let snapshot = s.snapshot.as_mut().unwrap();

				s.selected = Some("flow".into());
				snapshot.assistant.agent_id = Some("agent".into());
				snapshot.assistant.temporary_side_chat_ids = vec!["flow".into()];
				snapshot.runtime_source = Some(EntityId::new("runtime").unwrap());

				snapshot
					.side_chat_sources
					.extend([("flow".into(), "agent".into()), ("release".into(), "agent".into())]);

				snapshot.agents = serde_json::from_value(serde_json::json!([
					{"id":"flow","name":"Temporary Side chat","assistant":false},
					{"id":"release","name":"Saved Side chat","assistant":false}
				]))
				.unwrap();

				snapshot.projects.push(ProjectDto {
					native_project_id: None,
					lead_agent_id: None,
					id: "release-project".into(),
					name: "Release".into(),
					directory: "/tmp".into(),
					agent_ids: vec!["agent".into()],
				});

				s.profile = Some(profile);
			});

			View(surface)
		});

		visual.simulate_resize(gpui::size(gpui::px(520.), gpui::px(420.)));

		let surface = view.read_with(visual, |v, _| v.0.clone());

		click(visual, "assistant-speed-edit");
		click(visual, "assistant-speed-scope-Agent");

		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("assistant-speed-choice-flow").is_none());
		assert!(visual.debug_bounds("assistant-speed-choice-release").is_some());

		click(visual, "assistant-speed-scope-Project");
		click(visual, "assistant-speed-allow");

		surface.read_with(visual, |s, _| {
			assert!(s.assistant_settings.speed.draft.as_ref().unwrap().grant().is_none());
			assert!(!s.sending);
		});

		click(visual, "assistant-speed-choice-release-project");
		click(visual, "assistant-speed-maximum-Ultrafast");
		click(visual, "assistant-speed-allow");

		let deadline = Instant::now() + Duration::from_secs(5);

		loop {
			visual.run_until_parked();

			if read.try_recv().is_ok() {
				break;
			}

			assert!(Instant::now() < deadline, "delegation did not reach the public socket");

			thread::sleep(Duration::from_millis(5));
		}

		server.join().unwrap();
	}
}
