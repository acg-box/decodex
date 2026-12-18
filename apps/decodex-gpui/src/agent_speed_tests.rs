//! Speed fallback retains native model ownership and persistent user intent.
use gpui::{AppContext as _, TestAppContext};

#[cfg(test)] use crate::shell::agent_surface::model_settings::WireText;
use crate::shell::agent_surface::{
	execution_intent::Intents,
	model_settings::{AgentModelDto, AgentModelSettingsResult, AgentSurface, Context},
	speed::Selection,
};
use decodex_protocol::{
	AgentActionDto, AgentCapabilitiesResult, AgentExecutionOverrides, AgentServiceTierDto,
	ConversationModel, ConversationReasoningEffort, EntityId, HistoryText, ServiceTier,
};

fn model(tiers: &[&str]) -> AgentModelDto {
	AgentModelDto {
		model: ConversationModel::new("speed-model").unwrap(),
		name: "Speed model".into(),
		efforts: vec![ConversationReasoningEffort::High],
		default_effort: Some(ConversationReasoningEffort::High),
		supports_fast: tiers.contains(&"priority"),
		available_cyber_programs: None,
		specialty: None,
		supports_images: true,
		availability: None,
		upgrade: None,
		service_tiers: tiers
			.iter()
			.map(|id| AgentServiceTierDto {
				id: ServiceTier::new(*id).unwrap(),
				name: id.to_string(),
				description: String::new(),
			})
			.collect(),
		default_service_tier: None,
	}
}

fn setup(s: &mut AgentSurface, cx: &mut Context<AgentSurface>) {
	s.visual_workspace_fixture(cx);
	s.model.update(cx, |input, cx| input.set_content("speed-model", cx));
	s.mark_model_intent(cx);

	s.service_tier = Some(ServiceTier::new("ultrafast").unwrap());

	s.mark_tier_intent();
	s.model_settings.observe(
		"agent".into(),
		AgentModelSettingsResult::Available {
			work_id: EntityId::new("agent").unwrap(),
			thread_id: EntityId::new("native-agent").unwrap(),
			account_id: EntityId::new("account").unwrap(),
			model_provider: Some(WireText::new("openai").unwrap()),
			model: Some(WireText::new("speed-model").unwrap()),
			reasoning_effort: Some(WireText::new("high").unwrap()),
			service_tier: Some(WireText::new("priority").unwrap()),
		},
	);

	s.capabilities.value = Some(AgentCapabilitiesResult::Available {
		models: vec![model(&["priority"])],
		memory_enabled: None,
	});
}

fn followup(s: &AgentSurface) -> AgentActionDto {
	s.configured_send(
		EntityId::new("agent").unwrap(),
		HistoryText::new("continue").unwrap(),
		vec![],
	)
}

#[test]
fn speed_resolution_does_not_invent_availability_or_remove_explicit_standard_and_flex() {
	for (requested, tiers, expected) in [
		("ultrafast", vec!["priority", "ultrafast"], "ultrafast"),
		("ultrafast", vec!["priority"], "default"),
		("ultrafast", vec![], "default"),
		("priority", vec![], "default"),
		("default", vec!["ultrafast"], "default"),
		("flex", vec![], "flex"),
	] {
		let resolved =
			Selection::resolve(ServiceTier::new(requested).unwrap(), Some(&model(&tiers)));

		assert_eq!(resolved.effective.as_str(), expected);
	}

	let unresolved = Selection::resolve(ServiceTier::new("ultrafast").unwrap(), None);

	assert!(!unresolved.is_fallback(), "an unavailable catalog is not proof of unavailable speed");
}

#[gpui::test]
fn missing_speed_records_select_standard_without_overriding_an_old_conversation(
	cx: &mut TestAppContext,
) {
	let surface = cx.new(AgentSurface::new);

	surface.update(cx, |s, cx| {
		setup(s, cx);

		s.draft_profiles.execution = Default::default();

		if let Some(AgentModelSettingsResult::Available { service_tier, .. }) =
			s.model_settings.observations.get_mut("agent")
		{
			*service_tier = None;
		}

		assert_eq!(s.composer_speed(cx).unwrap().effective, ServiceTier::standard());
		assert_eq!(s.composer_speed_label(cx), "Standard");

		let AgentActionDto::SendConfigured { execution, .. } = followup(s) else { unreachable!() };

		assert!(execution.is_empty(), "a display default does not alter the old conversation");

		s.model_settings.observations.clear();

		assert_eq!(s.composer_speed(cx).unwrap().effective, ServiceTier::standard());
	});
}

#[gpui::test]
fn unsupported_speed_uses_the_default_for_dispatch_and_cold_restore(cx: &mut TestAppContext) {
	let surface = cx.new(AgentSurface::new);

	surface.update(cx, |s, cx| {
		setup(s, cx);

		let mut action = followup(s);
		let (captured, retained) = s.prepare_submission_speed(&mut action, cx);

		assert!(captured.is_some());

		let AgentActionDto::SendConfigured { execution, .. } = action else { unreachable!() };
		let mut native = serde_json::json!({});

		execution.apply_to_native_turn(&mut native);

		assert!(native["serviceTier"].is_null(), "native null explicitly restores Standard");
		assert_eq!(native["serviceTierForTurn"], "default");
		assert_eq!(native["model"], "speed-model");

		s.draft_profiles.execution.accepted(captured.as_ref(), retained);

		let saved = s.draft_profiles.execution.saved_choices();
		let wire = serde_json::to_vec(&saved).unwrap();
		let (revision, choices) = serde_json::from_slice(&wire).unwrap();

		s.draft_profiles.execution = Intents::from_saved(revision, choices);

		let remaining = s.draft_profiles.execution.choice("agent");

		assert_eq!(remaining.selected_service_tier().unwrap().as_str(), "default");
		assert!(
			remaining.model.is_none() && remaining.reasoning_effort.is_none(),
			"do not replay unrelated overrides on later turns"
		);
		assert_eq!(s.composer_speed_label(cx), "Standard");

		let mut next = followup(s);

		s.prepare_submission_speed(&mut next, cx);

		let AgentActionDto::SendConfigured { execution, .. } = next else { unreachable!() };

		assert_eq!(execution.selected_service_tier().unwrap().as_str(), "default");
		assert!(execution.model.is_none() && execution.reasoning_effort.is_none());
	});
}

#[gpui::test]
fn fallback_receipt_cannot_overwrite_new_choices_and_missing_catalog_does_not_invent_a_fallback(
	cx: &mut TestAppContext,
) {
	let surface = cx.new(AgentSurface::new);

	surface.update(cx, |s, cx| {
		setup(s, cx);

		let mut action = followup(s);
		let (captured, retained) = s.prepare_submission_speed(&mut action, cx);

		s.service_tier = Some(ServiceTier::standard());

		s.mark_tier_intent();
		s.draft_profiles.execution.accepted(captured.as_ref(), retained);

		assert_eq!(s.composer_speed_label(cx), "Standard");

		s.service_tier = Some(ServiceTier::new("ultrafast").unwrap());

		s.mark_tier_intent();

		assert!(s.composer_speed(cx).unwrap().is_fallback());

		if let Some(AgentCapabilitiesResult::Available { models, .. }) = &mut s.capabilities.value {
			models[0] = model(&["priority", "ultrafast"]);
		}

		assert!(!s.composer_speed(cx).unwrap().is_fallback());
		assert_eq!(s.composer_speed_label(cx), "Ultrafast");

		s.reset_capabilities();

		assert!(!s.composer_speed(cx).unwrap().is_fallback());
		assert!(
			s.composer_capability_error(cx).is_some(),
			"no unverified tier is sent before the current account catalog arrives"
		);
	});
}

#[gpui::test]
fn supported_native_speed_stays_selected_and_a_removed_speed_keeps_the_default(
	cx: &mut TestAppContext,
) {
	let surface = cx.new(AgentSurface::new);

	surface.update(cx, |s, cx| {
		setup(s, cx);

		if let Some(AgentModelSettingsResult::Available { service_tier, .. }) =
			s.model_settings.observations.get_mut("agent")
		{
			*service_tier = Some(WireText::new("ultrafast").unwrap());
		}

		s.capabilities.value = Some(AgentCapabilitiesResult::Available {
			models: vec![model(&["priority", "ultrafast"])],
			memory_enabled: None,
		});

		let mut action = followup(s);
		let (captured, retained) = s.prepare_submission_speed(&mut action, cx);

		assert!(retained.is_none());

		s.draft_profiles.execution.accepted(captured.as_ref(), retained);

		assert_eq!(s.composer_speed_label(cx), "Ultrafast");

		s.capabilities.value = Some(AgentCapabilitiesResult::Available {
			models: vec![model(&["priority"])],
			memory_enabled: None,
		});

		let speed = s.composer_speed(cx).unwrap();

		assert_eq!(speed.requested.as_str(), "ultrafast");
		assert_eq!(speed.effective.as_str(), "default");
		assert_eq!(speed.notice(), "Ultrafast unavailable. Using Standard.");
		assert_eq!(s.composer_speed_label(cx), "Standard");

		let mut next = followup(s);
		let (captured, retained) = s.prepare_submission_speed(&mut next, cx);

		s.draft_profiles.execution.accepted(captured.as_ref(), retained);

		assert!(!s.composer_speed(cx).unwrap().is_fallback());
		assert_eq!(s.composer_service_tier().unwrap().as_str(), "default");

		s.capabilities.value = Some(AgentCapabilitiesResult::Available {
			models: vec![model(&["priority", "ultrafast"])],
			memory_enabled: None,
		});

		assert!(!s.composer_speed(cx).unwrap().is_fallback());
		assert_eq!(s.composer_speed_label(cx), "Standard");
	});
}

#[gpui::test]
fn new_and_inherited_messages_use_fallback_without_changing_another_agent(cx: &mut TestAppContext) {
	let surface = cx.new(AgentSurface::new);

	surface.update(cx, |s, cx| {
		setup(s, cx);

		let mut action = AgentActionDto::NewConversation {
			cwd: None,
			project_id: None,
			work_id: EntityId::new("agent").unwrap(),
			text: HistoryText::new("hello").unwrap(),
			execution: s.draft_profiles.execution.choice("agent"),
			permission_mode: None,
			attachments: vec![],
			task_references: vec![],
		};
		let (captured, retained) = s.prepare_submission_speed(&mut action, cx);
		let AgentActionDto::NewConversation { execution, .. } = action else { unreachable!() };

		assert_eq!(execution.selected_service_tier().unwrap().as_str(), "default");

		s.draft_profiles.execution.accepted(captured.as_ref(), retained);

		s.draft_profiles.execution = Default::default();

		if let Some(AgentModelSettingsResult::Available { service_tier, .. }) =
			s.model_settings.observations.get_mut("agent")
		{
			*service_tier = Some(WireText::new("ultrafast").unwrap());
		}

		let mut inherited = followup(s);
		let (captured, retained) = s.prepare_submission_speed(&mut inherited, cx);

		assert!(captured.is_some());
		assert_eq!(retained.unwrap().as_str(), "default");

		let AgentActionDto::SendConfigured { execution, .. } = inherited else { unreachable!() };

		assert_eq!(execution.selected_service_tier().unwrap().as_str(), "default");
		assert!(execution.model.is_none(), "an inherited speed must not pin an observed model");

		let mut other = AgentActionDto::SendConfigured {
			root_id: EntityId::new("another-agent").unwrap(),
			text: HistoryText::new("hello").unwrap(),
			execution: AgentExecutionOverrides {
				service_tier: Some(ServiceTier::new("ultrafast").unwrap()),
				..Default::default()
			},
			attachments: vec![],
			task_references: vec![],
		};

		assert!(
			s.prepare_submission_speed(&mut other, cx).1.is_none(),
			"the current model catalog cannot resolve another Agent's speed"
		);
	});
}
