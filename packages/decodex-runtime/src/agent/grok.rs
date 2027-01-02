//! One user-approved Grok contribution. The Assistant can work on other things while
//! Grok runs. Its answer arrives once through the same scoped Inbox as other work.
mod acp;
mod cli;
mod evidence;
mod models;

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

use crate::agent::{AgentCoordinator, AgentError, AgentWorkItem};
use acp::{OFFLINE, PROMPT_TIMEOUT};
use cli::Cli;
use decodex_core::assistant::GrokSelection;
use decodex_database::{GrokBinding, GrokKind, GrokQuery, SqliteStore};
use decodex_protocol::{GrokCatalog, GrokQuota};

type Started = Sender<Result<Value, String>>;

const UNAVAILABLE: &str = "Grok Build is unavailable. Nothing was sent.";
const NO_SEND: &str = "The Grok request was not authorized. Do not retry or send it another way.";

pub(super) struct Approval {
	query: String,
	notice: String,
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
						field.title("Send to Grok Build?").description(self.notice)
					})
					.build()?,
			})
			.await
			.map_err(|_| "Codex could not confirm the Grok request. Nothing was sent.")?;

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

struct Request {
	kind: GrokKind,
	query: String,
	choice: Option<GrokSelection>,
	previous: Option<(i64, GrokBinding)>,
}
impl Request {
	fn selection(&self) -> Option<&GrokSelection> {
		self.previous.as_ref().map(|(_, prior)| &prior.selection).or(self.choice.as_ref())
	}

	fn notice(&self) -> String {
		let kind = match self.kind {
			GrokKind::Analysis => "Independent review",
			GrokKind::Research => "Web research",
			GrokKind::XSearch => "X search",
		};
		// Show only choices known before consent. The CLI resolves inherited
		// defaults later, without opening a provider session for a refusal.
		let mut model = "Grok Ultra".to_owned();

		if let Some(choice) = self.selection() {
			if let Some(version) = choice.model.strip_prefix("grok-") {
				model = format!("Grok {version} · Ultra");
			}
			if let Some(mut level) = choice.effort.clone() {
				if let Some(first) = level.get_mut(..1) {
					first.make_ascii_uppercase();
				}

				model.push_str(" · ");
				model.push_str(&level);
			}

			match choice.speed.as_deref() {
				Some("true") => model.push_str(" · Fast"),
				Some("false") => model.push_str(" · Standard"),
				_ => {},
			}
		}

		let follow = self
			.previous
			.as_ref()
			.map(|(_, prior)| {
				let topic = prior.query.lines().next().unwrap_or_default();
				let short = topic.chars().take(80).collect::<String>();
				let suffix = if short.len() < prior.query.len() { "…" } else { "" };

				format!("Continue “{short}{suffix}”. ")
			})
			.unwrap_or_default();

		format!("{follow}{kind} · {model}. Extra charges may apply.")
	}
}

impl AgentCoordinator {
	pub(super) async fn ask_grok(
		&mut self,
		item: &AgentWorkItem,
		args: &Value,
	) -> Result<Approval, AgentError> {
		let args = parse(args).ok_or_else(|| {
			AgentError::Rejected("Use a self-contained public request without credentials.".into())
		})?;
		let Some(thread) = item.codex_thread_id.clone() else {
			return Err(AgentError::Rejected(NO_SEND.into()));
		};
		let Some(turn) = item.active_turn_id.clone() else {
			return Err(AgentError::Rejected(NO_SEND.into()));
		};
		let owner = item.id.clone();

		if self.store.assistant_identity(owner.clone()).await?.is_none() {
			return Err(AgentError::Rejected(NO_SEND.into()));
		}

		let message = self
			.store
			.list_agent_events_for_turn(owner.clone(), turn.clone(), 1_000)
			.await?
			.into_iter()
			.rev()
			.find(|e| {
				e.event_kind == "user_message"
					&& e.work_item_id == owner
					&& serde_json::from_str::<Value>(&e.payload)
						.is_ok_and(|data| data["source"] == "user")
			})
			.ok_or_else(|| AgentError::Rejected(NO_SEND.into()))?
			.id;
		let previous = match args.continue_from {
			Some(id) => {
				let prior =
					self.store.grok_previous(owner.clone(), thread.clone(), id).await.map_err(
						|_| {
							AgentError::Rejected(
								"Continue the latest Grok result from this chat. Nothing was sent."
									.into(),
							)
						},
					)?;

				Some((id, prior))
			},
			None => None,
		};
		let settings = self
			.store
			.assistant_settings(owner.clone())
			.await?
			.ok_or_else(|| AgentError::Rejected(NO_SEND.into()))?;
		let query = args.query.clone();
		let request =
			Request { query: query.clone(), kind: args.kind, choice: settings.grok, previous };
		let notice = request.notice();
		let (approve, accepted) = oneshot::channel::<Started>();
		let store = self.store.clone();
		let stop = self.managed_tools.grok_cancel(&thread, &turn);

		self.managed_tools.background.spawn(async move {
			let Ok(ready) = accepted.await else {
				return Ok(false);
			};

			if stop.is_cancelled() || ready.is_closed() {
				return Ok(false);
			}

			// Approval belongs to this message. Return the Inbox receipt before
			// the signed CLI does any work, even if the user immediately steers.
			let Ok(id) = store.queue_grok_search(owner, thread, turn, message, args).await else {
				let _ = ready.send(Err(
					"The request changed or already has a result. Nothing was sent.".into(),
				));

				return Ok(false);
			};
			let _ = ready.send(Ok(serde_json::json!({
				"status": "queued",
				"requestId": id,
				"delivery": "Decodex queued the request. Grok has not confirmed the result. This chat will receive grok_result. Continue other work. Do not resend."
			})));
			let mut submitted = None;
			let result = bounded(async {
				let prior = request.previous.as_ref().map(|(_, binding)| binding);
				let cli = Cli::for_session(prior).await?;
				let admit = async |binding: GrokBinding| {
					if stop.is_cancelled() {
						return Err(NO_SEND);
					}

					store
						.bind_grok_session(id, binding.clone())
						.await
						.map_err(|_| "Could not bind this Grok session. Nothing was sent.")?;

					submitted = Some(binding);

					Ok(())
				};

				acp::run(&cli, &request, &stop, admit).await
			})
			.await;
			let result = match (result, submitted) {
				(Err(OFFLINE), Some(binding)) if !stop.is_cancelled() => recover(&binding).await,
				(result, _) => result,
			};

			if stop.is_cancelled() || result == Err(NO_SEND) {
				return Ok(store.finish_grok_search(id, None).await?);
			}

			deliver(&store, id, result).await
		});

		Ok(Approval { query, notice, approve })
	}

	pub(crate) async fn recover_grok_searches(&mut self) -> Result<(), AgentError> {
		for (request, binding) in self.store.pending_grok_searches().await? {
			let store = self.store.clone();

			self.managed_tools.background.spawn(async move {
				let result = match binding {
					Some(binding) => recover(&binding).await,
					None => Err("The Grok request stopped before it was sent. Ask again to retry."),
				};

				deliver(&store, request, result).await
			});
		}

		Ok(())
	}
}

pub(super) fn tool() -> Value {
	serde_json::json!({"name":"ask_grok",
		"description":"When the user asks for Grok's contribution, propose a self-contained public task for their confirmation. Use analysis for an independent assessment, research for public web sources, x_search for public X posts. Do not include private context, files or credentials. For an explicit follow-up in this chat only, set continueFrom to the last related grok_result.requestId. Otherwise omit it for a fresh session. Continue other work after submission. A grok_result arrives automatically. Do not poll, resubmit or substitute providers.",
		"inputSchema":{"type":"object","properties":{
			"kind":{"type":"string","enum":["analysis","research","x_search"]},
			"query":{"type":"string","minLength":1,"maxLength":4_096},
			"continueFrom":{"type":"integer","minimum":1}
		},"required":["kind","query"],"additionalProperties":false}})
}

#[cfg(test)]
pub(super) async fn remove_test_session(id: &str) {
	Cli::open().await.unwrap().remove_test_session(id).await;
}

pub(crate) async fn catalog() -> Result<Option<GrokCatalog>, &'static str> {
	let cli = Cli::open().await?;

	if cli.identity().await?.is_none() {
		return Ok(None);
	}

	acp::catalog(&cli).await.map(Some)
}

pub(crate) async fn account(sign_in: bool) -> Result<Option<GrokQuota>, &'static str> {
	let cli = Cli::open().await?;

	if cli.identity().await?.is_none() {
		if !sign_in {
			return Ok(None);
		}

		cli.sign_in().await?;
	}

	cli.quota().await.map(Some).ok_or("Could not verify Ultra usage. Check Grok Build.")
}

fn parse(args: &Value) -> Option<GrokQuery> {
	let mut args = serde_json::from_value::<GrokQuery>(args.clone()).ok()?;
	let text = args.query.trim();

	if !(1..=4_096).contains(&text.chars().count())
		|| args.continue_from.is_some_and(|id| id <= 0)
		|| text.chars().any(|c| {
			(c.is_control() && c != '\n' && c != '\t')
				|| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
		})
		|| decodex_core::contains_credential_material(text)
	{
		return None;
	}

	args.query = text.to_owned();

	Some(args)
}

async fn recover(binding: &GrokBinding) -> Result<Value, &'static str> {
	bounded(async {
		let cli = Cli::for_session(Some(binding)).await.map_err(
			|_| "Grok Build could not reopen the original session. Do not resend the request.",
		)?;

		acp::recover(&cli, binding).await
	})
	.await
}

async fn bounded(
	future: impl Future<Output = Result<Value, &'static str>>,
) -> Result<Value, &'static str> {
	time::timeout(PROMPT_TIMEOUT + Duration::from_secs(60), future)
		.await
		.unwrap_or(Err("Grok timed out. Do not resend the request."))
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
