//! Incomplete display recovery without inventing native timeline positions.
use std::{collections::HashSet, time::Duration};

use serde_json::Value;
use tokio::time;

use crate::{
	agent::timeline::{self, AgentTimelineContent, MAX_TIMELINE_BYTES, ProjectionError},
	agent_usage_estimate::Source,
};
use decodex_protocol::{AgentTimelineResult, EntityId};

pub(super) async fn read(source: &Source) -> Option<AgentTimelineResult> {
	time::timeout(Duration::from_secs(15), async {
		for limit in [100, 50, 25, 10, 1] {
			let value =
				source.client.thread_history_summary(&source.key.thread, limit).await.ok()?;
			let items = match project(&value) {
				Ok(items) => items,
				Err(ProjectionError::Capacity) => continue,
				Err(ProjectionError::Malformed) => return None,
			};

			return Some(AgentTimelineResult::Summary {
				work_id: EntityId::new(source.key.work.clone()).ok()?,
				account_id: EntityId::new(source.key.account.as_str()).ok()?,
				thread_id: source.key.thread.clone(),
				items,
			});
		}

		None
	})
	.await
	.ok()
	.flatten()
}

fn project(value: &Value) -> Result<Vec<AgentTimelineContent>, ProjectionError> {
	let mut items = Vec::new();
	let mut ids = HashSet::new();

	for turn in value["turns"].as_array().ok_or(ProjectionError::Malformed)? {
		let rows = turn["items"].as_array().ok_or(ProjectionError::Malformed)?;

		for (index, item) in rows.iter().enumerate() {
			let assignment = index == 0
				&& timeline::is_work_instruction(item)
				&& item["kind"] == "delegation"
				// Codex omits the default false value.
				&& item.get("isSteer").is_none_or(|value| value == false)
				&& item["output"].as_str().is_some_and(|text| !text.trim().is_empty());

			if !assignment && !matches!(item["type"].as_str(), Some("userMessage" | "agentMessage"))
			{
				continue;
			}

			let mut content =
				timeline::ordinary(&serde_json::json!({"turnId":turn["id"],"item":item}))
					.ok_or(ProjectionError::Malformed)?;

			if let AgentTimelineContent::Item { turn_id, item_id, activity, .. } = &mut content {
				if !ids.insert((turn_id.clone(), item_id.clone())) {
					return Err(ProjectionError::Malformed);
				}

				// A summary carries messages only. It cannot establish execution steps.
				*activity = None;
			}

			items.push(content);
		}
	}

	if serde_json::to_vec(&items).map_err(|_| ProjectionError::Malformed)?.len()
		> MAX_TIMELINE_BYTES
	{
		return Err(ProjectionError::Capacity);
	}

	Ok(items)
}

#[cfg(test)]
mod tests {
	use std::sync::{
		Arc,
		atomic::{AtomicUsize, Ordering},
	};

	use tokio::io::{self, AsyncBufReadExt as _, AsyncWriteExt as _, BufReader, DuplexStream};

	use crate::{
		agent::timeline::summary::{AgentTimelineContent, AgentTimelineResult, Source, Value},
		agent_usage_estimate::SourceKey,
	};
	use decodex_codex::app_server_client::AppServerClient;

	#[test]
	fn summary_accepts_only_typed_opening_instructions_and_protects_sensitive_text() {
		let assignment = serde_json::json!({"id":"task","type":"functionCallOutput","name":"work_instruction",
			"namespace":"decodex","kind":"delegation","isSteer":false,"output":"Check inventory."});
		let project = |items: Value| {
			super::project(&serde_json::json!({"turns":[{"id":"turn","items":items}]})).unwrap()
		};

		for (key, value) in [
			("name", serde_json::json!("work_wake")),
			("name", serde_json::json!("capacity_retry")),
			("namespace", serde_json::json!("other")),
			("kind", Value::Null),
			("kind", serde_json::json!("automation")),
			("isSteer", serde_json::json!(true)),
			("isSteer", Value::Null),
			("output", serde_json::json!("   ")),
			("output", serde_json::json!([{"type":"input_text","text":"hidden"}])),
		] {
			let mut other = assignment.clone();

			other[key] = value;

			assert!(project(serde_json::json!([other, assignment])).is_empty());
		}

		let mut sensitive = assignment;

		sensitive["output"] = serde_json::json!("Authorization: Bearer this-is-a-test-token");

		assert!(matches!(&project(serde_json::json!([sensitive]))[..],
			[AgentTimelineContent::Item { text, truncated: true, activity: None, .. }]
				if text == "Sensitive details omitted"));
	}

	#[test]
	fn summary_requires_stable_ids_and_fits_the_same_page_budget() {
		let mut prompt = serde_json::json!({"id":"task","type":"functionCallOutput","name":"work_instruction",
			"namespace":"decodex","kind":"delegation","output":"Inspect the report."});
		let turn = serde_json::json!({"id":"turn","items":[prompt]});

		assert!(matches!(
			super::project(&serde_json::json!({"turns":[turn,turn]})),
			Err(super::ProjectionError::Malformed)
		));

		prompt["id"] = Value::Null;

		assert!(matches!(
			super::project(&serde_json::json!({"turns":[{"id":"turn","items":[prompt]}]})),
			Err(super::ProjectionError::Malformed)
		));

		prompt["id"] = serde_json::json!("task");
		prompt["output"] = serde_json::json!("x".repeat(10_000));

		let turns = (0..8)
			.map(|i| serde_json::json!({"id":i.to_string(),"items":[prompt]}))
			.collect::<Vec<_>>();

		assert!(matches!(
			super::project(&serde_json::json!({"turns":turns})),
			Err(super::ProjectionError::Capacity)
		));
	}

	#[tokio::test]
	async fn summary_recovery_is_read_only_bounded_and_source_checked() {
		for case in
			["summary", "both_fail", "older", "account", "revision", "history", "process", "thread"]
		{
			let (local, remote) = io::duplex(65_536);
			let (reader, writer) = io::split(local);
			let (client, _events) = AppServerClient::from_io(reader, writer);
			let stage = Arc::new(AtomicUsize::new(0));
			let observed = stage.clone();
			let server = tokio::spawn(serve_summary(remote, observed, case));
			let result = super::super::read(
				None,
				|| {
					let changed = stage.load(Ordering::Acquire) != 0;
					let client = client.clone();

					async move {
						let mut key = SourceKey {
							work: "work".into(),
							thread: "thread".into(),
							revision: 1,
							history_revision: 0,
							account: decodex_core::AccountId::new(
								"30000000-0000-4000-8000-000000000003",
							)
							.expect("account"),
							generation: decodex_core::ProcessGenerationId::new(
								"10000000-0000-4000-8000-000000000001",
							)
							.expect("generation"),
						};

						if changed {
							match case {
								"account" =>
									key.account = decodex_core::AccountId::new(
										"40000000-0000-4000-8000-000000000004",
									)
									.expect("account"),
								"revision" => key.revision += 1,
								"history" => key.history_revision += 1,
								"process" =>
									key.generation = decodex_core::ProcessGenerationId::new(
										"20000000-0000-4000-8000-000000000002",
									)
									.expect("generation"),
								"thread" => key.thread = "other".into(),
								_ => {},
							}
						}

						Some(Source { key, client })
					}
				},
				(case == "older").then_some("older-cursor"),
			)
			.await;
			let methods = server.await.expect("server");

			if case == "summary" {
				let AgentTimelineResult::Summary { thread_id, items, .. } = result else {
					panic!("summary expected: {result:?}")
				};

				assert_eq!(thread_id, "thread");
				assert_eq!(items.len(), 3);
				assert!(
					matches!(&items[0],AgentTimelineContent::Item{turn_id,text,..} if turn_id=="old" && text=="Question")
				);
				assert!(
					matches!(&items[2],AgentTimelineContent::Item{turn_id,text,..} if turn_id=="new" && text=="Final reply")
				);
				assert!(
					matches!(&items[1],AgentTimelineContent::Item{kind,turn_id,item_id,text,activity:None,..} if kind=="agentInput" && turn_id=="new" && item_id=="assignment" && text=="Check the invoice.")
				);
			} else {
				assert_eq!(result, AgentTimelineResult::Unavailable);
			}

			assert_eq!(methods.len(), if case == "older" { 2 } else { 6 });
		}
	}

	async fn serve_summary(
		remote: DuplexStream,
		observed: Arc<AtomicUsize>,
		case: &str,
	) -> Vec<String> {
		let (reader, mut writer) = io::split(remote);
		let mut lines = BufReader::new(reader).lines();
		let mut methods = Vec::new();

		while let Some(line) = lines.next_line().await.expect("fixture request") {
			let request: Value = serde_json::from_str(&line).expect("request JSON");
			let method = request["method"].as_str().expect("method");

			methods.push(method.to_owned());

			let mut response = match method {
				"thread/read" =>
					serde_json::json!({"result":{"thread":{"id":"thread","historyMode":"paginated"}}}),
				"thread/timeline/list" =>
					serde_json::json!({"error":{"code":-32_603,"message":"history unavailable"}}),
				"thread/items/list" =>
					serde_json::json!({"error":{"code":-32_601,"message":"stored item pages unavailable"}}),
				"thread/turns/list" => {
					assert_eq!(
						request["params"],
						serde_json::json!({"threadId":"thread","cursor":null,"limit":100,"sortDirection":"desc","itemsView":"summary","deferImages":true})
					);

					observed.store(1, Ordering::Release);

					if case == "both_fail" {
						serde_json::json!({"error":{"code":-32_603,"message":"summary unavailable"}})
					} else {
						serde_json::json!({"result":{"data":[
                                {"id":"new","itemsView":"summary","items":[
                                    {"id":"assignment","type":"functionCallOutput","namespace":"decodex","name":"work_instruction","kind":"delegation","output":"Check the invoice."},
                                    {"id":"answer","type":"agentMessage","text":"Final reply"}
                                ]},
                                {"id":"old","itemsView":"summary","items":[{"id":"prompt","type":"userMessage","content":[{"type":"text","text":"Question"}]}]}
                            ],"nextCursor":"must-not-use"}})
					}
				},
				other => panic!("unexpected write or request: {other}"),
			};

			response["id"] = request["id"].clone();

			writer.write_all(format!("{response}\n").as_bytes()).await.expect("fixture reply");

			if method == "thread/turns/list"
				|| (case == "older" && method == "thread/timeline/list")
			{
				break;
			}
		}

		methods
	}
}
