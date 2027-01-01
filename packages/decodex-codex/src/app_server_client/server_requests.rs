//! Transport-observed request liveness, independent of an owner's event queue.
use std::{
	collections::HashMap,
	sync::{
		Arc, Mutex,
		atomic::{AtomicU32, AtomicU64, Ordering},
	},
};

use serde_json::{self, Value};
use sha2::{Digest as _, Sha256};
use tokio::sync::watch::{self, Sender};

use crate::{
	ThreadTokenUsage,
	app_server_client::{
		ClientError, NativeProviderRefusal, RequestId, RpcError, ServerEvent,
		live_reviews::{LiveReviewGuard, LiveReviews},
		mcp_progress::McpProgress,
		observed_timing::{ObservedTimings, ObservedTurnTiming},
		output_rate::{ObservedOutputRate, OutputRates},
		permission_observations::SettingsObservations,
		provider_recovery::ProviderRefusals,
		provider_wait::ProviderWait,
		read_state::ReadStates,
		settings_guard::SettingsRevisions,
	},
};

const MAX_LIVE_REQUESTS: usize = 64;

#[derive(Clone, Default)]
pub(super) struct ServerRequests(
	Arc<Mutex<HashMap<RequestId, Entry>>>,
	Arc<AtomicU64>,
	Arc<AtomicU64>,
	SettingsRevisions,
	SettingsObservations<super::NativeTaskPermissions>,
	SettingsObservations<super::NativeTaskPlugins>,
	SettingsObservations<super::NativeTaskModelSettings>,
	LiveReviews,
	ProviderWait,
	Arc<Observations>,
);
impl ServerRequests {
	pub(super) fn rate_limit_updates(&self) -> &Sender<u64> {
		&self.9.rate_limit_updates
	}

	pub(super) fn read_states(&self) -> &Mutex<ReadStates> {
		&self.9.read_states
	}

	pub(super) fn mcp_progress(&self) -> &McpProgress {
		&self.9.mcp_progress
	}

	pub(super) fn provider_refusal(&self, thread: &str) -> Option<NativeProviderRefusal> {
		self.9.providers.get(thread)
	}

	pub(super) fn observe_provider_result(&self, thread: &str, result: &Result<Value, RpcError>) {
		self.9.providers.observe(thread, result);
	}

	pub(super) fn clear_provider_refusal(&self, thread: &str, expected: &NativeProviderRefusal) {
		self.9.providers.clear_if(thread, expected);
	}

	pub(super) fn take_timing(&self, thread: &str, turn: &str) -> Option<ObservedTurnTiming> {
		self.9.timing.take(thread, turn)
	}

	pub(super) fn timing_response_written(&self, id: &RequestId) {
		self.9.timing.response_written(id);
	}

	pub(super) fn generating_output(&self, thread: &str) -> bool {
		self.9.output.generating(thread)
	}

	pub(super) fn take_output_rate(
		&self,
		thread: &str,
		turn: &str,
		usage: &ThreadTokenUsage,
	) -> Option<ObservedOutputRate> {
		self.9.output.take(thread, turn, usage)
	}

	pub(super) fn safety_buffering_turn(&self, thread: &str) -> Option<String> {
		self.8.buffering_turn(thread)
	}

	pub(super) fn live_misalignment_review(
		&self,
		thread: &str,
		turn: &str,
	) -> Option<(Value, HistoryGuard)> {
		let (error, review) = self.7.capture(thread, turn)?;

		Some((
			error,
			HistoryGuard {
				requests: self.clone(),
				revision: 0,
				questions: false,
				review: Some(review),
				settings: None,
				name: None,
			},
		))
	}

	pub(super) fn history_guard(&self, revision: u64) -> Option<HistoryGuard> {
		(self.history_revision() == revision).then(|| HistoryGuard {
			requests: self.clone(),
			revision,
			questions: false,
			review: None,
			settings: None,
			name: None,
		})
	}

	pub(super) fn configured_permissions(
		&self,
		thread: &str,
	) -> Option<(super::NativeTaskPermissions, HistoryGuard)> {
		let guard = self.thread_settings_guard(thread)?;
		let settings = self.4.configured(thread)?;

		guard.is_live().then_some((settings, guard))
	}

	pub(super) fn permission_observation(
		&self,
		thread: &str,
	) -> Option<(super::NativeTaskPermissions, HistoryGuard)> {
		let (settings, observed) = self.4.get(thread)?;
		let mut guard = self.history_guard(self.history_revision())?;

		guard.settings = Some(observed);

		Some((settings, guard))
	}

	pub(super) fn configured_plugins(
		&self,
		thread: &str,
	) -> Option<(super::NativeTaskPlugins, HistoryGuard)> {
		let guard = self.thread_settings_guard(thread)?;
		let settings = self.5.configured(thread)?;

		guard.is_live().then_some((settings, guard))
	}

	pub(super) fn plugin_observation(
		&self,
		thread: &str,
	) -> Option<(super::NativeTaskPlugins, HistoryGuard)> {
		let (settings, observed) = self.5.get(thread)?;
		let mut guard = self.history_guard(self.history_revision())?;

		guard.settings = Some(observed);

		Some((settings, guard))
	}

	pub(super) fn configured_models(
		&self,
		thread: &str,
	) -> Option<(super::NativeTaskModelSettings, HistoryGuard)> {
		let guard = self.thread_settings_guard(thread)?;
		let settings = self.6.configured(thread)?;

		guard.is_live().then_some((settings, guard))
	}

	pub(super) fn model_observation(
		&self,
		thread: &str,
	) -> Option<(super::NativeTaskModelSettings, HistoryGuard)> {
		let (settings, observed) = self.6.get(thread)?;
		let mut guard = self.history_guard(self.history_revision())?;

		guard.settings = Some(observed);

		Some((settings, guard))
	}

	pub(super) fn permission_revision(&self) -> u64 {
		self.4.revision()
	}

	pub(super) fn observe_permission_hydration(&self, thread: &str, response: &Value) {
		self.3.invalidate(thread);

		let guard = self.3.capture(thread);

		self.4.record(
			thread,
			super::NativeTaskPermissions::from_thread_response(response),
			guard.clone(),
		);
		self.5.record(thread, super::NativeTaskPlugins::from_settings(response), guard.clone());
		self.6.record(
			thread,
			super::NativeTaskModelSettings::from_thread_response(response),
			guard,
		);
	}

	pub(super) fn question_guard(&self, revision: u64) -> Option<HistoryGuard> {
		(self.question_revision() == revision).then(|| HistoryGuard {
			requests: self.clone(),
			revision,
			questions: true,
			review: None,
			settings: None,
			name: None,
		})
	}

	pub(super) fn thread_settings_guard(&self, thread: &str) -> Option<HistoryGuard> {
		let mut guard = self.history_guard(self.history_revision())?;

		guard.settings = Some(self.3.capture(thread)?);

		Some(guard)
	}

	pub(super) fn with_thread_settings_guard(
		&self,
		thread: &str,
		mut guard: HistoryGuard,
	) -> Option<HistoryGuard> {
		if !guard.belongs_to(self) || !guard.is_live() {
			return None;
		}

		guard.settings = Some(self.3.capture(thread)?);

		Some(guard)
	}

	pub(super) fn with_thread_name_guard(
		&self,
		thread: &str,
		mut guard: HistoryGuard,
	) -> Option<HistoryGuard> {
		if !guard.belongs_to(self) || !guard.is_live() {
			return None;
		}

		guard.name = Some(self.9.names.capture(thread)?);

		Some(guard)
	}

	pub(super) fn question_revision(&self) -> u64 {
		self.2.load(Ordering::Acquire)
	}

	pub(super) fn model_catalog_revision(&self) -> u32 {
		self.9.model_catalog_revision.load(Ordering::Acquire)
	}

	pub(super) fn history_revision(&self) -> u64 {
		self.1.load(Ordering::Acquire)
	}

	pub(super) fn guard(
		&self,
		id: &RequestId,
		method: &str,
		params: &Value,
	) -> Option<ServerRequestGuard> {
		let guard = ServerRequestGuard {
			requests: self.clone(),
			id: id.clone(),
			digest: digest(method, params),
		};

		guard.is_live().then_some(guard)
	}

	pub(super) fn admit_reply(&self, id: &RequestId) -> Result<(), ClientError> {
		let mut rows = self.0.lock().map_err(|_| ClientError::Closed)?;
		let request = rows.get_mut(id).ok_or(ClientError::StaleRequest)?;

		match request.reply {
			ReplyState::Pending => {
				rows.remove(id);
			},
			ReplyState::AwaitResolution => {
				request.reply = ReplyState::Sent;
				request.resolved = None;
			},
			ReplyState::Sent => return Err(ClientError::StaleRequest),
		}

		Ok(())
	}

	pub(super) fn clear(&self) {
		if let Ok(mut states) = self.read_states().lock() {
			states.clear();
		}

		self.9.providers.clear();
		self.9.names.clear();
		self.9.timing.clear();
		self.9.mcp_progress.clear();
		self.9.output.clear();
		self.8.clear();
		self.7.clear();
		self.3.clear();
		self.4.clear();
		self.5.clear();
		self.6.clear();

		if let Ok(mut rows) = self.0.lock() {
			rows.clear();
		}
	}

	pub(super) fn observe_thread_state(&self, event: &ServerEvent) {
		let ServerEvent::Notification { method, params } = event else { return };

		if method == "thread/reverted" {
			self.4.clear();
			self.5.clear();
			self.6.clear();
		}

		let Some(thread) = params["threadId"].as_str() else { return };

		if method == "thread/readState/changed"
			&& let Ok(mut states) = self.read_states().lock()
		{
			states.changed(thread, &params["readState"]);
		}
		if method == "thread/name/updated" {
			self.9.names.invalidate(thread);
		}
		if matches!(
			method.as_str(),
			"thread/settings/updated"
				| "thread/closed"
				| "thread/archived"
				| "thread/deleted"
				| "turn/started"
		) || event.has_voice_transcript()
		{
			self.3.invalidate(thread);
		}

		match method.as_str() {
			"thread/settings/updated" => self.5.record(
				thread,
				super::NativeTaskPlugins::from_settings(&params["threadSettings"]),
				self.3.capture(thread),
			),
			"turn/started" => self.5.start_turn(thread, params["turn"]["id"].as_str()),
			"turn/completed" =>
				self.5.finish_turn(thread, params["turn"]["id"].as_str(), self.3.capture(thread)),
			"thread/closed" | "thread/archived" | "thread/deleted" => self.5.remove(thread),
			_ => {},
		}
		match method.as_str() {
			"thread/settings/updated" => self.6.record(
				thread,
				super::NativeTaskModelSettings::from_notification(&params["threadSettings"]),
				self.3.capture(thread),
			),
			"turn/started" => self.6.start_turn(thread, params["turn"]["id"].as_str()),
			"turn/completed" =>
				self.6.finish_turn(thread, params["turn"]["id"].as_str(), self.3.capture(thread)),
			"thread/closed" | "thread/archived" | "thread/deleted" => self.6.remove(thread),
			_ => {},
		}
		match method.as_str() {
			"thread/settings/updated" => self.4.record(
				thread,
				super::NativeTaskPermissions::from_notification(&params["threadSettings"]),
				self.3.capture(thread),
			),
			"turn/started" => self.4.start_turn(thread, params["turn"]["id"].as_str()),
			"turn/completed" =>
				self.4.finish_turn(thread, params["turn"]["id"].as_str(), self.3.capture(thread)),
			"thread/closed" | "thread/archived" | "thread/deleted" => self.4.remove(thread),
			_ => {},
		}
	}

	/// Admit native callbacks once, before routing them to any owner.
	pub(super) fn admit(&self, event: &ServerEvent) -> Result<bool, ClientError> {
		let mut rows = self.0.lock().map_err(|_| ClientError::Closed)?;

		match event {
			ServerEvent::Request { id, method, params } => {
				let digest = digest(method, params);

				if let Some(live) = rows.get(id) {
					return if live.digest == digest {
						Ok(false)
					} else {
						Err(ClientError::InvalidFrame)
					};
				}

				if rows.len() >= MAX_LIVE_REQUESTS {
					return Err(ClientError::CapacityExceeded);
				}

				let reply = match method.as_str() {
					"item/tool/requestUserInput" | "item/permissions/requestApproval" =>
						ReplyState::AwaitResolution,
					_ => ReplyState::Pending,
				};

				rows.insert(
					id.clone(),
					Entry {
						thread: params["threadId"].as_str().map(str::to_owned),
						turn: params["turnId"].as_str().map(str::to_owned),
						digest,
						reply,
						resolved: None,
					},
				);
			},
			ServerEvent::Notification { method, params } if method == "serverRequest/resolved" =>
				if let (Some(thread), Ok(id)) = (
					params["threadId"].as_str(),
					serde_json::from_value::<RequestId>(params["requestId"].clone()),
				) && rows.get(&id).is_some_and(|e| e.thread.as_deref() == Some(thread))
				{
					rows.remove(&id);
				},
			ServerEvent::Notification { method, params }
				if ["thread/closed", "thread/archived", "thread/deleted", "thread/reverted"]
					.contains(&method.as_str()) =>
				if let Some(thread) = params["threadId"].as_str() {
					rows.retain(|_, e| e.thread.as_deref() != Some(thread));
				},
			ServerEvent::Notification { method, params } if method == "turn/completed" => {
				if let (Some(thread), Some(turn)) =
					(params["threadId"].as_str(), params["turn"]["id"].as_str())
				{
					rows.retain(|_, e| {
						e.thread.as_deref() != Some(thread) || e.turn.as_deref() != Some(turn)
					});
				}
			},
			_ => {},
		}

		Ok(true)
	}

	pub(super) fn observe(&self, event: &ServerEvent) -> Result<(), ClientError> {
		self.9.timing.observe(event);
		self.9.mcp_progress.observe(event);
		self.9.output.observe(event);
		self.7.observe(event)?;
		self.8.observe(event);
		self.observe_thread_state(event);

		if let ServerEvent::Notification { method, params } = event
			&& invalidates_question_state(method, params)
		{
			self.2.fetch_add(1, Ordering::AcqRel);
		}
		if let ServerEvent::Notification { method, params } = event
			&& method == "model/list/changed"
			&& params["modelProvider"].as_str().is_some_and(|provider| !provider.is_empty())
		{
			self.9.model_catalog_revision.fetch_add(1, Ordering::AcqRel);
		}
		if let ServerEvent::Notification { method, params } = event
			&& method == "thread/reverted"
			&& params["threadId"].as_str().is_some_and(|id| !id.is_empty())
		{
			self.1.fetch_add(1, Ordering::AcqRel);
		}

		Ok(())
	}
}

/// Exact history, question state, or live continuation evidence on one native connection.
#[derive(Clone)]
pub struct HistoryGuard {
	requests: ServerRequests,
	revision: u64,
	questions: bool,
	review: Option<LiveReviewGuard>,
	settings: Option<super::settings_guard::SettingsGuard>,
	name: Option<super::settings_guard::SettingsGuard>,
}
impl HistoryGuard {
	/// Identity of the exact live review, absent for history guards or invalidated evidence.
	pub fn live_review_identity(&self) -> Option<String> {
		self.review.as_ref()?.identity()
	}

	/// Connection-local settings revision for review identities. Check `is_live` before use.
	pub fn settings_revision(&self) -> Option<u64> {
		self.settings.as_ref().map(super::settings_guard::SettingsGuard::revision)
	}

	pub(super) fn belongs_to(&self, requests: &ServerRequests) -> bool {
		Arc::ptr_eq(&self.requests.0, &requests.0)
	}

	/// Whether the selected native state is unchanged since this version.
	pub fn is_live(&self) -> bool {
		if self.name.as_ref().is_some_and(|name| !name.is_live()) {
			return false;
		}

		if let Some(review) = &self.review {
			return review.is_live()
				&& self
					.settings
					.as_ref()
					.is_none_or(super::settings_guard::SettingsGuard::is_live);
		}

		(if self.questions {
			self.requests.question_revision()
		} else {
			self.requests.history_revision()
		}) == self.revision
			&& self.settings.as_ref().is_none_or(super::settings_guard::SettingsGuard::is_live)
	}
}

/// Exact live request observed on this transport, not transferable between connections.
#[derive(Clone)]
pub struct ServerRequestGuard {
	requests: ServerRequests,
	id: RequestId,
	digest: [u8; 32],
}
impl ServerRequestGuard {
	pub(super) fn matches_id(&self, id: &RequestId) -> bool {
		self.id == *id
	}

	pub(super) fn belongs_to(&self, requests: &ServerRequests) -> bool {
		Arc::ptr_eq(&self.requests.0, &requests.0)
	}

	/// Wait for the transport to retire this specific request, even when its
	/// coordinator is busy. The entry owns the only sender and drops it on removal.
	pub async fn resolved(&self) {
		let mut closed = {
			let Ok(mut entries) = self.requests.0.lock() else { return };
			let Some(entry) = entries.get_mut(&self.id) else { return };

			if entry.digest != self.digest || matches!(entry.reply, ReplyState::Sent) {
				return;
			}

			entry.resolved.get_or_insert_with(|| watch::channel(()).0).subscribe()
		};
		let _ = closed.changed().await;
	}

	/// Whether the transport still observes this exact request as unresolved.
	pub fn is_live(&self) -> bool {
		self.requests.0.lock().is_ok_and(|rows| {
			rows.get(&self.id)
				.is_some_and(|e| e.digest == self.digest && !matches!(e.reply, ReplyState::Sent))
		})
	}
}

#[derive(Default)]
struct Observations {
	rate_limit_updates: Sender<u64>,
	read_states: Mutex<ReadStates>,
	model_catalog_revision: AtomicU32,
	mcp_progress: McpProgress,
	output: OutputRates,
	timing: ObservedTimings,
	providers: ProviderRefusals,
	names: SettingsRevisions,
}

struct Entry {
	thread: Option<String>,
	turn: Option<String>,
	digest: [u8; 32],
	reply: ReplyState,
	resolved: Option<Sender<()>>,
}

enum ReplyState {
	Pending,
	AwaitResolution,
	// Resume can replay a prompt already answered locally before native resolution.
	Sent,
}

/// Whether a committed native input or revert can invalidate a pending question.
pub fn invalidates_question_state(method: &str, params: &Value) -> bool {
	params["threadId"].as_str().is_some_and(|id| !id.is_empty())
		&& (method == "thread/reverted"
			|| (method == "item/completed"
				&& (params["item"]["type"] == "userMessage"
					|| (params["item"]["type"] == "functionCallOutput"
						&& params["item"]["namespace"] == "decodex"
						&& params["item"]["name"] == "work_instruction"))
				&& params["turnId"].as_str().is_some_and(|id| !id.is_empty())
				&& params["item"]["id"].as_str().is_some_and(|id| !id.is_empty())))
}

fn digest(method: &str, params: &Value) -> [u8; 32] {
	Sha256::digest(serde_json::json!([method, params]).to_string().as_bytes()).into()
}
