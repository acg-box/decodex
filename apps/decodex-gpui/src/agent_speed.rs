//! Keep the selected speed separate from the tier that the native catalog can use.
use crate::{
	session_settings,
	shell::agent_surface::{AgentSurface, Context},
};
use decodex_protocol::{AgentActionDto, AgentModelDto, ServiceTier};

pub(super) struct Selection {
	pub requested: ServiceTier,
	pub effective: ServiceTier,
}
impl Selection {
	pub(super) fn resolve(requested: ServiceTier, model: Option<&AgentModelDto>) -> Self {
		let effective = model
			.map_or_else(|| requested.clone(), |model| model.effective_service_tier(&requested));

		Self { requested, effective }
	}

	pub fn is_fallback(&self) -> bool {
		self.requested != self.effective
	}

	pub fn notice(&self) -> String {
		format!(
			"{} unavailable. Using {}.",
			session_settings::speed_label(self.requested.as_str()),
			session_settings::speed_label(self.effective.as_str()),
		)
	}
}

pub(super) struct TurnSpeed {
	pub selection: Selection,
	pub source: Source,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Source {
	Assistant,
	Message,
	Conversation,
	Default,
}
impl Source {
	pub(super) fn label(self) -> &'static str {
		match self {
			Self::Assistant => "Assistant",
			Self::Message => "This message",
			Self::Conversation => "Conversation setting",
			Self::Default => "Default",
		}
	}
}

impl AgentSurface {
	pub(super) fn composer_speed(&self, cx: &Context<Self>) -> Option<Selection> {
		let model = self.selected_model(cx);
		let requested = self.composer_service_tier().unwrap_or_else(ServiceTier::standard);

		Some(Selection::resolve(requested, model))
	}

	pub(super) fn composer_turn_speed(&self, cx: &Context<Self>) -> Option<TurnSpeed> {
		let owner = if self.is_new_conversation() {
			self.selected.clone()
		} else {
			self.composer_manager.clone().or_else(|| self.root_id())
		};
		let explicit = owner.is_some_and(|id| {
			self.draft_profiles.execution.choice(&id).selected_service_tier().is_some()
		});
		let (selection, source) = if explicit {
			(self.composer_speed(cx)?, Source::Message)
		} else if let Some(managed) = self.assistant_turn_speed(cx) {
			(Selection::resolve(managed, self.selected_model(cx)), Source::Assistant)
		} else {
			let source = if self.is_new_conversation() || self.composer_service_tier().is_none() {
				Source::Default
			} else {
				Source::Conversation
			};

			(self.composer_speed(cx)?, source)
		};

		Some(TurnSpeed { selection, source })
	}

	/// Replace an unsupported speed with its catalog default for the next message, then
	/// retain that choice so an older native observation cannot restore the removed speed.
	pub(super) fn prepare_submission_speed(
		&mut self,
		action: &mut AgentActionDto,
		cx: &Context<Self>,
	) -> (Option<(String, u64)>, Option<ServiceTier>) {
		let (owner, execution) = match action {
			AgentActionDto::SendConfigured { root_id, execution, .. } => (root_id, execution),
			AgentActionDto::NewConversation { work_id, execution, .. } => (work_id, execution),
			AgentActionDto::StartConfigured { start, execution, .. } =>
				(&mut start.root_id, execution),
			_ => return (self.draft_profiles.execution.capture(action), None),
		};
		let current = self
			.composer_manager
			.clone()
			.or_else(|| self.root_id())
			.or_else(|| self.is_new_conversation().then(|| self.selected.clone()).flatten());

		if current.as_deref() != Some(owner.as_str()) {
			return (self.draft_profiles.execution.capture(action), None);
		}

		self.remember_composer_execution(cx);

		let requested = execution.selected_service_tier().or_else(|| self.composer_service_tier());
		let Some(selection) = requested
			.map(|tier| Selection::resolve(tier, self.selected_model(cx)))
			.filter(Selection::is_fallback)
		else {
			return (self.draft_profiles.execution.capture(action), None);
		};
		let owner = owner.as_str().to_owned();

		if self.draft_profiles.execution.choice(&owner).selected_service_tier()
			!= Some(selection.effective.clone())
		{
			self.draft_profiles.execution.change(owner, |choice| {
				choice.service_tier = Some(selection.effective.clone());
			});
		}

		execution.service_tier = Some(selection.effective.clone());

		let captured = self.draft_profiles.execution.capture(action);

		(captured, Some(selection.effective))
	}
}
