//! One approved public X search. The Assistant can work on other things while
//! Grok runs. Its answer arrives once through the same scoped Inbox as other work.
mod acp;
mod cli;
mod evidence;

use std::time::Duration;

use rmcp::{
	RoleServer,
	model::{ElicitRequestParams, ElicitationAction, ElicitationSchema, RequestMetaObject},
	service::RequestContext,
};
use serde_json::Value;
use tokio::{
	sync::{oneshot, oneshot::Sender},
	time,
};
use tokio_util::sync::CancellationToken;

use crate::agent::{AgentCoordinator, AgentError, AgentWorkItem};
use acp::OFFLINE;
use cli::Cli;
use decodex_database::SqliteStore;

type Started = Sender<Result<Value, String>>;

const UNAVAILABLE: &str = "Grok Build is unavailable. Nothing was sent.";
const NO_SEND: &str = "The Grok search was not authorized. Do not retry or send it another way.";

pub(super) struct Approval {
	query: String,
	approve: Sender<Started>,
}
impl Approval {
	pub async fn confirm(self, ctx: &RequestContext<RoleServer>) -> Result<Value, String> {
		// A zero-field permission request can be accepted automatically by Codex.
		// Require a real answer even in full access mode.
		let mut meta = RequestMetaObject::new();

		meta.insert("codex_requires_user_input".into(), true.into());

		if let Some(call) = ctx.meta.get("callId") {
			meta.insert("callId".into(), call.clone());
		}

		let response = ctx
			.peer
			.create_elicitation(ElicitRequestParams::FormElicitationParams {
				meta: Some(meta),
				message: self.query,
				requested_schema: ElicitationSchema::builder()
					.required_bool_property("sendToGrok", |field| {
						field
							.title("Send this X search to Grok Build?")
							.description("X search uses Grok Ultra. Extra charges may apply.")
					})
					.build()?,
			})
			.await
			.map_err(|_| "Codex could not confirm the Grok search. Nothing was sent.")?;

		if response.action != ElicitationAction::Accept
			|| !response.content.is_some_and(|v| v["sendToGrok"] == true)
		{
			return Err(NO_SEND.into());
		}

		let (tx, rx) = oneshot::channel();

		self.approve.send(tx).map_err(|_| UNAVAILABLE)?;

		rx.await.map_err(|_| UNAVAILABLE)?
	}
}

impl AgentCoordinator {
	pub(super) async fn grok_search(
		&mut self,
		item: &AgentWorkItem,
		args: &Value,
	) -> Result<Approval, AgentError> {
		let query = query(args)
			.ok_or_else(|| {
				AgentError::Rejected("Use a short public X query without credentials.".into())
			})?
			.to_owned();
		let Some(thread) = item.codex_thread_id.clone() else {
			return Err(AgentError::Rejected(NO_SEND.into()));
		};
		let Some(turn) = item.active_turn_id.clone() else {
			return Err(AgentError::Rejected(NO_SEND.into()));
		};
		let owner = item.id.clone();

		if self.store.assistant_identity(owner.clone()).await?.is_none()
			|| !self
				.store
				.list_agent_events_for_turn(owner.clone(), turn.clone(), 1_000)
				.await?
				.iter()
				.any(|e| {
					e.event_kind == "user_message"
						&& e.work_item_id == owner
						&& serde_json::from_str::<Value>(&e.payload)
							.is_ok_and(|data| data["source"] == "user")
				}) {
			return Err(AgentError::Rejected(NO_SEND.into()));
		}

		let (approve, accepted) = oneshot::channel::<Started>();
		let store = self.store.clone();
		let request = query.clone();
		let stop = self.managed_tools.grok_cancel(&thread, &turn);

		self.managed_tools.background.spawn(async move {
			let Ok(ready) = accepted.await else {
				return Ok(false);
			};
			let mut ready = Some(ready);
			let mut submitted = None;
			let result = bounded(async {
				let cli = Cli::open().await?;

				cli.check_usage().await?;

				// Commit the binding first. The MCP caller can then finish its turn
				// while only this worker retains the native ACP connection.
				let admit = async |session: String| {
					let Some(tx) = ready.as_ref() else { return Err(NO_SEND) };

					if tx.is_closed() || stop.is_cancelled() {
						return Err(NO_SEND);
					}

					let id = store
						.start_grok_search(owner, thread, turn, request.clone(), session.clone())
						.await
						.map_err(|_| "This request has changed or already has a Grok search.")?;

					submitted = Some((id, session));

					let status = serde_json::json!({
						"status": "queued",
						"requestId": id,
						"delivery": "Decodex queued the search. Grok has not confirmed the result. This chat will receive grok_result. Continue other work. Do not resend."
					});

					ready.take().ok_or(NO_SEND)?.send(Ok(status)).map_err(|_| NO_SEND)
				};

				acp::run(&cli, &request, None, &stop, admit).await
			})
			.await;
			let Some((id, session)) = submitted else {
				if let Some(tx) = ready {
					let _ = tx.send(Err(result.err().unwrap_or(UNAVAILABLE).into()));
				}

				return Ok(false);
			};
			let result = if result == Err(OFFLINE) && !stop.is_cancelled() {
				recover(&request, &session).await
			} else {
				result
			};

			if stop.is_cancelled() || result == Err(NO_SEND) {
				return Ok(store.finish_grok_search(id, None).await?);
			}

			deliver(&store, id, result).await
		});

		Ok(Approval { query, approve })
	}

	pub(crate) async fn recover_grok_searches(&mut self) -> Result<(), AgentError> {
		for (request, query, session) in self.store.pending_grok_searches().await? {
			let store = self.store.clone();

			self.managed_tools.background.spawn(async move {
				deliver(&store, request, recover(&query, &session).await).await
			});
		}

		Ok(())
	}
}

pub(super) fn tool() -> Value {
	serde_json::json!({"name":"grok_x_search",
		"description":"Only when the user explicitly asks Grok to search public X posts. Send one public query for user confirmation. No personal context, files or credentials. Continue other work after submission. A grok_result arrives in this chat automatically. Do not poll, resend or use another provider.",
		"inputSchema":{"type":"object","properties":{"query":{"type":"string","minLength":1,"maxLength":320}},"required":["query"],"additionalProperties":false}})
}

#[cfg(test)]
pub(super) async fn remove_test_session(id: &str) {
	Cli::open().await.unwrap().remove_test_session(id).await;
}

fn query(args: &Value) -> Option<&str> {
	let text = args["query"].as_str()?.trim();

	(args.as_object()?.len() == 1
		&& (1..=320).contains(&text.chars().count())
		&& !text
			.chars()
			.any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
		&& !decodex_core::contains_credential_material(text))
	.then_some(text)
}

async fn recover(query: &str, session: &str) -> Result<Value, &'static str> {
	bounded(async {
		let cli = Cli::open().await.map_err(
			|_| "Grok Build could not reopen the original search. Do not resend the query.",
		)?;

		acp::run(&cli, query, Some(session), &CancellationToken::new(), async |_| Err(NO_SEND))
			.await
	})
	.await
}

async fn bounded(
	future: impl Future<Output = Result<Value, &'static str>>,
) -> Result<Value, &'static str> {
	time::timeout(Duration::from_secs(180), future)
		.await
		.unwrap_or(Err("Grok timed out. Do not resend the query."))
}

async fn deliver(
	store: &SqliteStore,
	id: i64,
	result: Result<Value, &'static str>,
) -> Result<bool, AgentError> {
	let evidence = result.unwrap_or_else(|error| serde_json::json!({"error":error}));

	Ok(store.finish_grok_search(id, Some(evidence)).await?)
}

#[cfg(test)] mod tests;
