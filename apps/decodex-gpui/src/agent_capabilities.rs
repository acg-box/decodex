//! Runtime model catalog. Loading metadata never sends a conversation message.
use std::{env, time::Instant};

use gpui::{AnyElement, prelude::IntoElement};
use tokio::runtime::Builder;

use crate::{
	session_settings,
	shell::agent_surface::{AgentClient, AgentSurface, Context, speed::Source},
	ui_theme::COMPACT_BODY_SIZE,
};
use decodex_protocol::{
	AgentCapabilitiesResult, AgentModelDto, ConversationReasoningEffort,
	ConversationWorkingDirectory, InitialModelCatalogRequest, ModelCatalogPurpose, ServiceTier,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct CatalogContext {
	directory: String,
	account: String,
	has_native_thread: bool,
	creating: bool,
	runtime_source: Option<decodex_protocol::EntityId>,
}

impl AgentSurface {
	pub(super) fn service_tier_picker(&self, cx: &Context<Self>) -> AnyElement {
		let tiers = ["priority", "ultrafast"].map(|id| {
			(
				ServiceTier::new(id).expect("built-in speed"),
				session_settings::speed_label(id).to_owned(),
			)
		});
		let selected = self.composer_turn_speed(cx).map(|speed| speed.selection.effective);

		session_settings::speed_choices(selected.as_ref(), tiers, Self::choose_service_tier, cx)
			.fixed_choice_width(63.)
			.label_size(COMPACT_BODY_SIZE)
			.into_any_element()
	}

	fn choose_service_tier(&mut self, tier: ServiceTier, cx: &mut Context<Self>) {
		let managed =
			self.composer_turn_speed(cx).is_some_and(|speed| speed.source == Source::Assistant);

		if self.composer_service_tier().as_ref() == Some(&tier) && !managed {
			return;
		}

		self.service_tier = Some(tier);

		self.mark_tier_intent();
		self.remember_composer_execution(cx);
		self.save_draft_document(cx);
		cx.notify();
	}

	fn catalog_context(&self, cx: &Context<Self>) -> Option<CatalogContext> {
		Some(CatalogContext {
			directory: self.cwd.read(cx).content().to_owned(),
			account: self.account.read(cx).content().to_owned(),
			creating: self.is_new_conversation(),
			has_native_thread: self.snapshot.as_ref()?.work_items.iter().any(|work| {
				Some(&work.id) == self.selected.as_ref() && work.codex_thread_id.is_some()
			}),
			runtime_source: self.snapshot.as_ref()?.runtime_source.clone(),
		})
	}

	pub(super) fn current_model_catalog(
		&self,
		cx: &Context<Self>,
	) -> Option<&AgentCapabilitiesResult> {
		if self
			.capabilities
			.context
			.as_ref()
			.is_some_and(|source| Some(source) != self.catalog_context(cx).as_ref())
		{
			return None;
		}

		self.capabilities.value.as_ref()
	}

	pub(super) fn composer_models(&self, cx: &Context<Self>) -> Option<&[AgentModelDto]> {
		match self.current_model_catalog(cx) {
			Some(AgentCapabilitiesResult::Available { models, .. }) if !models.is_empty() =>
				Some(models),
			_ => None,
		}
	}

	pub(super) fn reset_capabilities(&mut self) {
		self.capabilities.generation += 1;
		self.capabilities.task = None;
		self.capabilities.value = None;
		self.capabilities.context = None;
		self.capabilities.checked = None;
		self.creation_defaults = None;
	}

	pub(super) fn load_capabilities(&mut self, cx: &mut Context<Self>) {
		if self.capabilities.task.is_some() {
			return;
		}

		let Some(profile) = self.profile.clone() else {
			return;
		};

		if self.cwd.read(cx).content().is_empty()
			&& let Ok(directory) = env::var("HOME")
		{
			self.cwd.update(cx, |input, cx| input.set_content(&directory, cx));
		}

		let Some(context) = self.catalog_context(cx) else {
			return;
		};
		// Snapshot polling preloads the catalog. Retry an unsuccessful startup read
		// promptly instead of making the user open the model menu to retry it.
		let needs_default = self.composer_needs_model_default(cx);
		let refresh_after = if self.composer_models(cx).is_some()
			&& !(needs_default && self.creation_defaults.is_none())
		{
			60
		} else {
			2
		};

		if self.capabilities.context.as_ref() == Some(&context)
			&& self.capabilities.checked.is_some_and(|at| at.elapsed().as_secs() < refresh_after)
		{
			return;
		}
		if self.composer_models(cx).is_none() && self.composer_menu == Some("model") {
			self.dismiss_composer_menu(cx);

			self.composer_menu_content = None;
		}

		let cold_request = if context.has_native_thread && !context.creating && !needs_default {
			None
		} else {
			let Ok(working_directory) =
				ConversationWorkingDirectory::new(context.directory.clone())
			else {
				return;
			};
			let account_id = if context.account.is_empty() {
				None
			} else {
				let Ok(account) = decodex_protocol::EntityId::new(context.account.clone()) else {
					return;
				};

				Some(account)
			};

			Some(InitialModelCatalogRequest {
				working_directory,
				account_id,
				purpose: ModelCatalogPurpose::Agent,
			})
		};

		self.capabilities.checked = Some(Instant::now());
		self.capabilities.generation += 1;

		let generation = self.capabilities.generation;
		let request = cx.background_executor().spawn(async move {
			let runtime = Builder::new_current_thread().enable_all().build().ok()?;
			let client = AgentClient::new(profile);

			if let Some(request) = cold_request {
				let directory = request.working_directory.clone();

				match runtime.block_on(client.initial_model_catalog(request)).ok()? {
					result @ decodex_protocol::InitialModelCatalogResult::Available { .. } => {
						let decodex_protocol::InitialModelCatalogResult::Available {
							models,
							account_revision,
							working_directory,
							..
						} = &result
						else {
							unreachable!()
						};

						if *account_revision <= 0 || working_directory != &directory {
							return Some((AgentCapabilitiesResult::Unavailable, None));
						}

						Some((
							AgentCapabilitiesResult::Available {
								models: models.clone(),
								memory_enabled: None,
							},
							Some(result),
						))
					},
					_ => Some((AgentCapabilitiesResult::Unavailable, None)),
				}
			} else {
				runtime.block_on(client.capabilities()).ok().map(|result| (result, None))
			}
		});

		self.capabilities.task = Some(cx.spawn(async move |surface, cx| {
			let result = request.await;
			let _ = surface.update(cx, |surface, cx| {
				surface.finish_capabilities(generation, context, result, cx);
			});
		}));
	}

	fn finish_capabilities(
		&mut self,
		generation: u64,
		context: CatalogContext,
		result: Option<(
			AgentCapabilitiesResult,
			Option<decodex_protocol::InitialModelCatalogResult>,
		)>,
		cx: &mut Context<Self>,
	) {
		if self.capabilities.generation != generation {
			return;
		}

		self.capabilities.task = None;

		if self.catalog_context(cx).as_ref() != Some(&context) {
			self.capabilities.checked = None;

			self.load_capabilities(cx);

			return;
		}

		self.capabilities.context = Some(context);
		self.creation_defaults = result.as_ref().and_then(|(_, defaults)| defaults.clone());
		self.capabilities.value = result.map(|(capabilities, _)| capabilities);

		if self.creation_defaults.is_some() {
			self.creation_defaults_applied = false;
		}

		self.apply_creation_defaults(cx);
		self.save_draft_document(cx);
		cx.notify();
	}

	pub(super) fn selected_model(&self, cx: &Context<Self>) -> Option<&AgentModelDto> {
		let Some(AgentCapabilitiesResult::Available { models, .. }) =
			self.current_model_catalog(cx)
		else {
			return None;
		};
		let selected = self.composer_model_value(cx)?;

		models.iter().find(|model| model.model.as_str() == selected)
	}

	pub(super) fn model_efforts(&self, cx: &Context<Self>) -> Vec<ConversationReasoningEffort> {
		self.selected_model(cx).map_or_else(Vec::new, |model| model.efforts.clone())
	}

	pub(super) fn reconcile_selected_model_effort(&mut self, cx: &mut Context<Self>) {
		if self.root_id().is_none() && self.creation_inherit_effort {
			return;
		}

		if let Some(model) = self.selected_model(cx)
			&& !model.efforts.contains(&self.effort)
			&& let Some(effort) =
				model.default_effort.clone().or_else(|| model.efforts.first().cloned())
		{
			self.effort = effort;

			self.mark_effort_intent(cx);
		}
	}

	pub(super) fn composer_capability_error(&self, cx: &Context<Self>) -> Option<&'static str> {
		if self.creation_defaults_need_refresh(cx) {
			return Some("Refresh account defaults before sending.");
		}

		let owner = self.composer_manager.clone().or_else(|| self.root_id());
		let choice = owner.as_deref().map(|owner| self.draft_profiles.execution.choice(owner));
		let effort = choice
			.as_ref()
			.map_or(self.creation_effort(), |choice| choice.reasoning_effort.clone());
		let tier = self.composer_service_tier();
		let Some(model) = self.selected_model(cx) else {
			return tier
				.as_ref()
				.is_some_and(|tier| !matches!(tier.as_str(), "default" | "flex"))
				.then_some("Refresh models before selecting a service tier.");
		};

		if !model.efforts.is_empty()
			&& effort.is_some_and(|effort| !model.efforts.contains(&effort))
		{
			return Some("This Decodex version does not support these reasoning levels.");
		}
		if !model.supports_images && self.attachments.iter().any(|file| file.image) {
			return Some("This model cannot use images. Change models or remove the image.");
		}

		None
	}
}

#[cfg(test)]
#[path = "agent_effort_catalog_tests.rs"]
mod effort_tests;
#[cfg(test)]
mod tests {
	use std::future;

	use futures_util::{SinkExt as _, StreamExt as _};
	use gpui::AppContext as _;

	use crate::shell::agent_surface::{
		capabilities::{
			AgentCapabilitiesResult, AgentModelDto, AgentSurface, ConversationReasoningEffort,
		},
		wire_test_support::{self, SERVER},
	};
	use decodex_protocol::{ClientMessage, QueryPayload, QueryResultPayload, ServerMessage};

	#[gpui::test]
	fn startup_preloads_models_and_applies_defaults_after_a_busy_command(
		cx: &mut gpui::TestAppContext,
	) {
		cx.background_executor.allow_parking();

		let (_root, profile, server) = wire_test_support::fixture(|listener| async move {
			let (mut socket, query, request) = loop {
				let mut socket = wire_test_support::accept(&listener).await;
				let tokio_tungstenite::tungstenite::Message::Text(text) =
					socket.next().await.unwrap().unwrap()
				else {
					panic!("query")
				};
				let ClientMessage::Query(query) = serde_json::from_str(&text).unwrap() else {
					panic!("metadata only")
				};

				if let QueryPayload::GetInitialModelCatalog { request } = &query.payload {
					let request = request.clone();

					break (socket, query, request);
				}

				assert!(
					!matches!(query.payload, QueryPayload::GetAgentCapabilities),
					"an idle Assistant must not use the active-thread catalog"
				);
			};

			assert_eq!(request.working_directory.as_str(), "/tmp");

			let AgentCapabilitiesResult::Available { models, .. } = fast_only_catalog() else {
				unreachable!()
			};
			let result = decodex_protocol::InitialModelCatalogResult::Available {
				account_id: decodex_protocol::EntityId::new("account").unwrap(),
				account_revision: 1,
				working_directory: request.working_directory,
				models,
				defaults: Some(Box::new(decodex_protocol::InitialModelDefaults {
					configured: decodex_protocol::InitialExecutionDefaults {
						model: Some(decodex_protocol::ConversationModel::new("custom").unwrap()),
						..Default::default()
					},
					managed: Default::default(),
					catalog_model: None,
				})),
			};
			let message = ServerMessage::QueryResult(decodex_protocol::QueryResultEnvelope {
				version: decodex_protocol::CURRENT_VERSION,
				server_id: decodex_protocol::ServerId::new(SERVER).unwrap(),
				query_id: query.query_id,
				payload: QueryResultPayload::InitialModelCatalog(result),
			});

			socket
				.send(tokio_tungstenite::tungstenite::Message::Text(
					serde_json::to_string(&message).unwrap().into(),
				))
				.await
				.unwrap();
		});
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_ragflow_settings(cx);

			s.profile = Some(profile);

			s.cwd.update(cx, |input, cx| input.set_content("/tmp", cx));

			assert!(!s.catalog_context(cx).unwrap().has_native_thread);
			assert_eq!(s.composer_model_label(cx), "-");

			let snapshot = s.snapshot.clone().unwrap();

			s.finish_snapshot_refresh(
				Ok(decodex_protocol::AgentSnapshotResult::Available(snapshot)),
				cx,
			);

			assert!(s.capabilities.task.is_some(), "startup preloads without opening a menu");
			assert!(s.composer_models(cx).is_none());

			s.sending = true;
		});

		visual.run_until_parked();
		server.join().unwrap();

		surface.update(visual, |s, cx| {
			assert!(s.capabilities.task.is_none());
			assert!(s.composer_models(cx).is_some());
			assert_eq!(s.composer_model_value(cx), None, "do not change defaults while sending");

			s.sending = false;

			let snapshot = s.snapshot.clone().unwrap();

			s.finish_snapshot_refresh(
				Ok(decodex_protocol::AgentSnapshotResult::Available(snapshot)),
				cx,
			);

			assert_eq!(s.composer_model_value(cx).as_deref(), Some("custom"));
			assert_eq!(s.composer_model_label(cx), "Custom");
			assert!(s.composer_models(cx).is_some());
			assert!(
				s.snapshot.as_ref().unwrap().work_items.iter().all(|w| w.codex_thread_id.is_none())
			);
		});
	}

	#[gpui::test]
	fn warm_catalog_is_reused_until_expiry_or_source_change(cx: &mut gpui::TestAppContext) {
		let (_root, profile, server) = wire_test_support::fixture(|_| async {});

		server.join().unwrap();

		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.cwd.update(cx, |input, cx| input.set_content("/tmp", cx));

			s.profile = Some(profile);
			s.capabilities.value = Some(fast_only_catalog());
			s.capabilities.context = s.catalog_context(cx);
			s.capabilities.checked = Some(std::time::Instant::now());

			let before = s.capabilities.generation;

			for _ in 0..4 {
				s.load_capabilities(cx);
			}

			assert_eq!(s.capabilities.generation, before);
			assert!(s.capabilities.task.is_none(), "warm menus must not start background requests");

			s.capabilities.checked =
				Some(std::time::Instant::now() - std::time::Duration::from_secs(61));

			s.load_capabilities(cx);

			assert_eq!(s.capabilities.generation, before + 1);

			s.capabilities.task = None;

			s.account.update(cx, |input, cx| input.set_content("different-account", cx));
			s.load_capabilities(cx);

			assert_eq!(s.capabilities.generation, before + 2);

			s.capabilities.task = None;
			s.capabilities.context = s.catalog_context(cx);
			s.capabilities.value = Some(AgentCapabilitiesResult::Unavailable);
			s.capabilities.checked =
				Some(std::time::Instant::now() - std::time::Duration::from_secs(2));

			s.load_capabilities(cx);

			assert_eq!(s.capabilities.generation, before + 3, "failed catalogs remain retryable");

			s.capabilities.task = None;
		});
	}

	#[gpui::test]
	fn startup_retries_missing_models_without_opening_the_picker(cx: &mut gpui::TestAppContext) {
		let surface = cx.new(AgentSurface::new);
		let (_root, profile, server) = wire_test_support::fixture(|_| async {});

		server.join().unwrap();

		surface.update(cx, |s, cx| {
			s.visual_ragflow_settings(cx);
			s.cwd.update(cx, |input, cx| input.set_content("/tmp", cx));

			s.profile = Some(profile);
			s.capabilities.context = s.catalog_context(cx);

			for result in [
				Some(AgentCapabilitiesResult::Unavailable),
				Some(AgentCapabilitiesResult::Available { models: vec![], memory_enabled: None }),
				None,
			] {
				s.capabilities.value = result;
				s.capabilities.checked = Some(std::time::Instant::now());

				let generation = s.capabilities.generation;
				let snapshot = s.snapshot.clone().unwrap();

				s.finish_snapshot_refresh(
					Ok(decodex_protocol::AgentSnapshotResult::Available(snapshot.clone())),
					cx,
				);

				assert_eq!(s.capabilities.generation, generation, "do not retry on every poll");

				s.capabilities.checked =
					Some(std::time::Instant::now() - std::time::Duration::from_secs(2));

				s.finish_snapshot_refresh(
					Ok(decodex_protocol::AgentSnapshotResult::Available(snapshot)),
					cx,
				);

				assert_eq!(s.capabilities.generation, generation + 1);
				assert!(s.capabilities.task.is_some());
				assert!(s.composer_menu.is_none());

				s.capabilities.task = None;
			}
		});
	}

	#[gpui::test]
	fn catalog_reply_survives_unrelated_snapshot_refresh(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |surface, cx| {
			surface.visual_workspace_fixture(cx);

			let context = surface.catalog_context(cx).unwrap();

			surface.capabilities.generation = 7;
			surface.capabilities.task = Some(cx.spawn(async |_, _| future::pending().await));
			surface.generation += 1;

			surface.finish_capabilities(
				7,
				context,
				Some((AgentCapabilitiesResult::Unavailable, None)),
				cx,
			);

			assert!(surface.capabilities.task.is_none(), "completed request releases its slot");
			assert!(matches!(
				surface.current_model_catalog(cx),
				Some(AgentCapabilitiesResult::Unavailable)
			));
		});
	}

	#[gpui::test]
	fn catalog_replies_cannot_cross_runtime_or_profile_boundaries(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |surface, cx| {
			surface.visual_workspace_fixture(cx);

			let old = surface.catalog_context(cx).unwrap();

			surface.capabilities.context = Some(old.clone());
			surface.capabilities.value = Some(AgentCapabilitiesResult::Unavailable);
			surface.snapshot.as_mut().unwrap().runtime_source =
				Some(decodex_protocol::EntityId::new("replacement-runtime").unwrap());

			assert!(surface.current_model_catalog(cx).is_none());

			surface.capabilities.generation = 4;
			surface.capabilities.checked = Some(std::time::Instant::now());

			surface.finish_capabilities(4, old, None, cx);

			assert!(
				surface.capabilities.checked.is_none(),
				"source mismatch permits a fresh request"
			);
			assert!(surface.current_model_catalog(cx).is_none());

			let current = surface.catalog_context(cx).unwrap();

			surface.bind_profile(None, cx);

			let new_generation = surface.capabilities.generation;

			surface.capabilities.task = Some(cx.spawn(async |_, _| future::pending().await));

			surface.finish_capabilities(
				4,
				current,
				Some((AgentCapabilitiesResult::Unavailable, None)),
				cx,
			);

			assert!(surface.capabilities.value.is_none());
			assert_eq!(surface.capabilities.generation, new_generation);
			assert!(surface.capabilities.task.is_some(), "old reply cannot retire a newer request");
		});
	}

	#[gpui::test]
	fn disconnected_catalog_reply_cannot_publish_or_retire_a_new_request(
		cx: &mut gpui::TestAppContext,
	) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);

			let context = s.catalog_context(cx).unwrap();

			s.capabilities.generation = 7;
			s.capabilities.task = Some(cx.spawn(async |_, _| future::pending().await));

			s.mark_stale(cx);

			assert!(s.capabilities.task.is_none());

			s.capabilities.task = Some(cx.spawn(async |_, _| future::pending().await));

			s.finish_capabilities(
				7,
				context,
				Some((AgentCapabilitiesResult::Unavailable, None)),
				cx,
			);

			assert!(s.capabilities.value.is_none() && s.creation_defaults.is_none());
			assert!(s.capabilities.task.is_some());
		});
	}

	fn fast_only_catalog() -> AgentCapabilitiesResult {
		AgentCapabilitiesResult::Available {
			memory_enabled: None,
			models: vec![AgentModelDto {
				model: decodex_protocol::ConversationModel::new("custom").expect("fixture model"),
				name: "Custom".into(),
				efforts: vec![ConversationReasoningEffort::High],
				default_effort: Some(ConversationReasoningEffort::High),
				supports_fast: true,
				available_cyber_programs: None,
				specialty: None,
				supports_images: true,
				availability: None,
				upgrade: None,
				service_tiers: vec![decodex_protocol::AgentServiceTierDto {
					id: decodex_protocol::ServiceTier::priority(),
					name: "Priority".into(),
					description: "Increased usage".into(),
				}],
				default_service_tier: Some(
					decodex_protocol::ServiceTier::new("ultrafast").expect("fixture tier"),
				),
			}],
		}
	}

	#[gpui::test]
	fn speed_picker_keeps_three_choices_and_explains_unavailable_speed(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.model.update(cx, |input, cx| input.set_content("custom", cx));
			s.mark_model_intent(cx);

			let configured_tier = s.service_tier.clone();

			s.capabilities.value = Some(fast_only_catalog());

			assert_eq!(
				s.service_tier, configured_tier,
				"catalog default must not silently opt into a paid tier"
			);

			s.composer_menu = Some("model");
			s.composer_menu_content = Some("model");
		});

		visual.update(|window, cx| {
			window.resize(gpui::size(gpui::px(1_280.), gpui::px(1_400.)));
			window.draw(cx).clear(cx);
		});

		assert!(visual.debug_bounds("tier-inherited").is_none());
		assert!(visual.debug_bounds("tier-default").is_some());
		assert!(visual.debug_bounds("tier-ultrafast").is_some());

		let standard = visual.debug_bounds("tier-default").unwrap();
		let selection = visual.debug_bounds("service-tier-picker-thumb").unwrap();

		assert!(standard.contains(&selection.center()), "an absent record selects Standard");

		let bounds = visual.debug_bounds("tier-priority").expect("Fast tier visible");

		visual.simulate_click(bounds.center(), gpui::Modifiers::default());
		visual.update(crate::ui_frame::draw_current_frame);

		let ultrafast = visual.debug_bounds("tier-ultrafast").unwrap();

		visual.simulate_click(ultrafast.center(), Default::default());
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("model-speed-fallback").is_some());
		assert!(visual.debug_bounds("model-speed-fallback-note").is_some());

		surface.update(visual, |s, cx| {
			assert_eq!(s.composer_service_tier().unwrap().as_str(), "ultrafast");
			assert_eq!(s.composer_speed_label(cx), "Standard");
			assert!(s.composer_capability_error(cx).is_none());

			s.composer_menu = None;
			s.composer_menu_content = None;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(
			visual.debug_bounds("model-speed-fallback").is_some(),
			"warning survives menu dismissal"
		);
		assert!(visual.debug_bounds("model-speed-fallback-note").is_none());

		surface.update(visual, |s, cx| {
			s.composer_menu = Some("model");
			s.composer_menu_content = Some("model");

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		verify_unavailable_speed_choices(surface, visual);
	}

	fn verify_unavailable_speed_choices(
		surface: gpui::Entity<AgentSurface>,
		visual: &mut gpui::VisualTestContext,
	) {
		let fast = visual.debug_bounds("tier-priority").unwrap();

		visual.simulate_click(fast.center(), Default::default());
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(
			visual.debug_bounds("model-speed-fallback").is_none(),
			"explicit Fast acknowledges the fallback even though its segment was already selected"
		);

		surface.update(visual, |s, cx| {
			assert_eq!(s.service_tier.as_ref().unwrap().as_str(), "priority");
			assert!(s.composer_capability_error(cx).is_none());

			if let Some(AgentCapabilitiesResult::Available { models, .. }) =
				&mut s.capabilities.value
			{
				models[0].service_tiers.insert(
					0,
					decodex_protocol::AgentServiceTierDto {
						id: decodex_protocol::ServiceTier::new("ultrafast").unwrap(),
						name: "Ultrafast".into(),
						description: "Higher usage".into(),
					},
				);
			}

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		let standard = visual.debug_bounds("tier-default").unwrap();
		let fast = visual.debug_bounds("tier-priority").unwrap();
		let ultrafast = visual.debug_bounds("tier-ultrafast").unwrap();

		for choice in [standard, fast, ultrafast] {
			assert_eq!(choice.size.height, gpui::px(crate::ui_theme::CONTROL_GROUP_HEIGHT - 6.));
			assert!(choice.size.width < gpui::px(80.), "speed bounds: {choice:?}");
			assert_eq!(choice.top(), standard.top(), "all three speeds fit on one line");
		}

		assert!(standard.left() < fast.left() && fast.left() < ultrafast.left());

		let options = visual.debug_bounds("model-options").unwrap();

		assert!(
			ultrafast.right() <= options.right(),
			"speed bounds: {ultrafast:?}; menu: {options:?}"
		);
		assert!(visual.debug_bounds("model-speed-priority").is_some());

		visual.simulate_mouse_down(fast.center(), gpui::MouseButton::Left, Default::default());
		visual.simulate_mouse_move(
			ultrafast.center(),
			Some(gpui::MouseButton::Left),
			Default::default(),
		);
		visual.simulate_mouse_up(ultrafast.center(), gpui::MouseButton::Left, Default::default());
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("model-speed-ultrafast").is_some());
		assert!(visual.debug_bounds("model-speed-priority").is_none());

		surface.update(visual, |s, cx| {
			assert_eq!(s.composer_service_tier().unwrap().as_str(), "ultrafast");
			assert_eq!(s.composer_speed_label(cx), "Ultrafast");
			assert_eq!(s.service_tier.as_ref().unwrap().as_str(), "ultrafast");
			assert!(s.composer_capability_error(cx).is_none());

			if let Some(AgentCapabilitiesResult::Available { models, .. }) =
				&mut s.capabilities.value
			{
				models[0].service_tiers.clear();

				models[0].supports_fast = false;
			}

			assert_eq!(s.service_tier.as_ref().unwrap().as_str(), "ultrafast");
			assert_eq!(s.composer_speed_label(cx), "Standard");
			assert!(s.composer_capability_error(cx).is_none());

			let owner = s.composer_manager.clone().or_else(|| s.root_id()).unwrap();

			assert_eq!(
				s.draft_profiles.execution.choice(&owner).selected_service_tier().unwrap().as_str(),
				"ultrafast"
			);
		});
	}

	#[gpui::test]
	fn catalog_context_changes_disable_previous_account_options(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.capabilities.value =
				Some(AgentCapabilitiesResult::Available { models: vec![], memory_enabled: None });
			s.capabilities.context = s.catalog_context(cx);

			assert!(s.current_model_catalog(cx).is_some());

			s.account.update(cx, |input, cx| {
				input.set_content("00000000-0000-4000-8000-000000000099", cx)
			});

			assert!(s.current_model_catalog(cx).is_none());

			s.capabilities.context = s.catalog_context(cx);

			assert!(s.current_model_catalog(cx).is_some());

			s.cwd.update(cx, |input, cx| input.set_content("/different-project", cx));

			assert!(s.current_model_catalog(cx).is_none());
		});
	}

	#[gpui::test]
	fn configured_flex_survives_missing_catalog_and_fast_support(cx: &mut gpui::TestAppContext) {
		let surface = cx.new(AgentSurface::new);

		for catalog in [false, true] {
			surface.update(cx, |s, cx| {
				s.visual_workspace_fixture(cx);
				s.model.update(cx, |input, cx| input.set_content("configured-model", cx));
				s.mark_model_intent(cx);

				s.effort = ConversationReasoningEffort::High;

				s.mark_effort_intent(cx);

				s.service_tier = Some(decodex_protocol::ServiceTier::new("flex").unwrap());

				s.mark_tier_intent();

				s.capabilities.value = if catalog {
					Some(AgentCapabilitiesResult::Available {
						memory_enabled: None,
						models: vec![AgentModelDto {
							model: decodex_protocol::ConversationModel::new("configured-model")
								.unwrap(),
							name: "Configured".into(),
							efforts: vec![ConversationReasoningEffort::High],
							default_effort: Some(ConversationReasoningEffort::High),
							supports_fast: false,
							available_cyber_programs: None,
							specialty: None,
							supports_images: true,
							availability: None,
							upgrade: None,
							service_tiers: vec![],
							default_service_tier: None,
						}],
					})
				} else {
					None
				};

				assert_eq!(s.service_tier.as_ref().unwrap().as_str(), "flex");

				let owner = s.composer_manager.clone().or_else(|| s.root_id()).unwrap();

				assert_eq!(
					s.draft_profiles
						.execution
						.choice(&owner)
						.selected_service_tier()
						.unwrap()
						.as_str(),
					"flex"
				);
				assert!(s.composer_capability_error(cx).is_none());
			});
		}
	}
}
