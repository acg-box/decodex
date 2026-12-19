use std::{
	future,
	sync::{
		Arc,
		atomic::{AtomicUsize, Ordering},
	},
};

use serde_json::Value;
use tokio::{
	io::{self, AsyncBufReadExt as _, AsyncWriteExt as _, BufReader},
	task::JoinHandle,
};

use crate::{
	agent_context_settings::{self, AgentContextFeature, AgentContextSettingsResult, Source},
	agent_usage_estimate::SourceKey,
};
use decodex_codex::app_server_client::{self, AppServerClient};
use decodex_core::{AccountId, ProcessGenerationId};
use decodex_protocol::WireText;

fn source(client: AppServerClient, revision: usize) -> Source {
	Source {
		client,
		key: SourceKey {
			generation: ProcessGenerationId::new("10000000-0000-4000-8000-000000000001").unwrap(),
			account: AccountId::new("30000000-0000-4000-8000-000000000003").unwrap(),
			revision: revision as i64,
			history_revision: 0,
			thread: "thread".into(),
			work: "work".into(),
		},
	}
}

fn fixture(
	fail_readback: bool,
	table: bool,
	feature: &AgentContextFeature,
) -> (AppServerClient, Arc<AtomicUsize>, JoinHandle<()>) {
	let mcp = matches!(feature, AgentContextFeature::McpCatalogStartup { .. });
	let images = matches!(feature, AgentContextFeature::WorkspaceImages);
	let (path, value) = if mcp {
		(r#"mcp_servers."docs.v2".startup_readiness"#, serde_json::json!("catalog"))
	} else if images {
		("tools.image_generation.storage", serde_json::json!("workspace"))
	} else if table {
		("features.async_compaction.enabled", serde_json::json!(false))
	} else {
		("features.async_compaction", serde_json::json!(false))
	};
	let (local, remote) = io::duplex(8_192);
	let (read, write) = io::split(local);
	let (client, _events) = AppServerClient::from_io(read, write);
	let writes = Arc::new(AtomicUsize::new(0));
	let count = writes.clone();
	let task = tokio::spawn(async move {
		let (read, mut write) = io::split(remote);
		let mut lines = BufReader::new(read).lines();

		while let Some(line) = lines.next_line().await.unwrap() {
			let request: Value = serde_json::from_str(&line).unwrap();
			let saved = count.load(Ordering::SeqCst) > 0;
			let version = if saved { "v2" } else { "v1" };
			let enabled = mcp || images || !saved;
			let user = if table {
				serde_json::json!({"enabled":enabled,"model_async_compact_threshold_percent":70})
			} else {
				serde_json::json!(enabled)
			};
			let mut response = match request["method"].as_str().unwrap() {
				"thread/read" =>
					serde_json::json!({"result":{"thread":{"id":"thread","cwd":"/project"}}}),
				"config/read" if saved && fail_readback =>
					serde_json::json!({"error":{"code":-32_603,"message":"read unavailable"}}),
				"config/read" => serde_json::json!({"result":{
					"config":{
						"tools":{"web_search":null},
						"mcp_servers":{"docs.v2":{"startup_readiness":"connection"}},
						"features":{"async_compaction":true,"retain_client_tool_outputs":false}
					},
					"origins":{"tools.image_generation.storage":{"name":{"type":"project"},"version":"project"}},
					"layers":[{
						"name":{"type":"project"},"version":"project",
						"config":{"tools":{"image_generation":{"storage":"codex_home"}}}
					},{
						"name":{"type":"user","file":"/home/config.toml"},"version":version,
						"config":{
							"tools":{"image_generation":{"storage":if images && saved {"workspace"} else {"codex_home"}}},
							"mcp_servers":{"docs.v2":{"startup_readiness":if mcp && saved {"catalog"} else {"connection"}}},
							"features":{"async_compaction":user,"retain_client_tool_outputs":false}
						}
					}]
				}}),
				"config/batchWrite" => {
					assert_eq!(request["params"]["expectedVersion"], version);
					assert_eq!(request["params"]["reloadUserConfig"], false);
					assert_eq!(
						request["params"]["edits"],
						serde_json::json!([{"keyPath":path,"value":value,"mergeStrategy":"replace"}])
					);
					assert!(app_server_client::is_context_preference_write(&request["params"]));

					count.fetch_add(1, Ordering::SeqCst);

					serde_json::json!({"result":{"filePath":"/home/config.toml","version":"v2","status":"okOverridden"}})
				},
				other => panic!("unexpected native action {other}"),
			};

			response["id"] = request["id"].clone();

			if write.write_all(format!("{response}\n").as_bytes()).await.is_err() {
				break;
			}
		}
	});

	(client, writes, task)
}

#[tokio::test]
async fn context_settings_bind_source_version_and_report_uncertain_readback() {
	for (fail_readback, table) in [(false, false), (false, true), (true, true)] {
		let (client, writes, task) =
			fixture(fail_readback, table, &AgentContextFeature::AsyncCompaction);
		let read_source = || future::ready(Some(source(client.clone(), 1)));
		let AgentContextSettingsResult::Available { review_token, preferences, .. } =
			agent_context_settings::read(read_source).await
		else {
			panic!("settings")
		};

		assert!(preferences[0].effective);
		assert_eq!(preferences[1].preference, Some(false));
		assert!(
			agent_context_settings::write(
				|| future::ready(Some(source(client.clone(), 2))),
				review_token.as_str(),
				AgentContextFeature::AsyncCompaction,
				false
			)
			.await
			.is_err()
		);
		assert_eq!(writes.load(Ordering::SeqCst), 0);

		let result = agent_context_settings::write(
			read_source,
			review_token.as_str(),
			AgentContextFeature::AsyncCompaction,
			false,
		)
		.await;

		assert_eq!(result.is_ok(), !fail_readback);
		assert_eq!(writes.load(Ordering::SeqCst), 1);
		assert!(
			agent_context_settings::write(
				read_source,
				review_token.as_str(),
				AgentContextFeature::AsyncCompaction,
				false
			)
			.await
			.is_err()
		);
		assert_eq!(writes.load(Ordering::SeqCst), 1);

		if !fail_readback {
			let AgentContextSettingsResult::Available { preferences, .. } =
				agent_context_settings::read(read_source).await
			else {
				panic!("readback")
			};

			assert!(preferences[0].effective);
			assert_eq!(preferences[0].preference, Some(false));
		}

		task.abort();
	}
}

#[tokio::test]
async fn mcp_startup_preference_uses_the_reviewed_server_and_reports_an_override() {
	verify_override(AgentContextFeature::McpCatalogStartup {
		server: WireText::new("docs.v2").unwrap(),
	})
	.await;
}

#[tokio::test]
async fn workspace_images_write_one_reviewed_leaf_and_preserve_project_override() {
	verify_override(AgentContextFeature::WorkspaceImages).await;
}

async fn verify_override(feature: AgentContextFeature) {
	let (client, writes, task) = fixture(false, false, &feature);
	let read_source = || future::ready(Some(source(client.clone(), 1)));
	let AgentContextSettingsResult::Available { review_token, preferences, .. } =
		agent_context_settings::read(read_source).await
	else {
		panic!("settings")
	};
	let index = preferences.iter().position(|row| row.feature == feature).expect("preference");

	assert!(
		agent_context_settings::write(
			|| future::ready(Some(source(client.clone(), 2))),
			review_token.as_str(),
			feature.clone(),
			true
		)
		.await
		.is_err()
	);
	assert_eq!(writes.load(Ordering::SeqCst), 0);
	assert!(
		agent_context_settings::write(read_source, review_token.as_str(), feature, true)
			.await
			.is_ok()
	);

	let AgentContextSettingsResult::Available { preferences, .. } =
		agent_context_settings::read(read_source).await
	else {
		panic!("readback")
	};

	assert!(!preferences[index].effective);
	assert_eq!(preferences[index].preference, Some(true));
	assert_eq!(writes.load(Ordering::SeqCst), 1);

	task.abort();
}
