use serde_json::Value;
use tokio::io::{self, AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

use crate::app_server_client::{AppServerClient, context_preferences};

#[test]
fn image_storage_resolves_the_exact_winning_layer_when_tools_omits_the_leaf() {
	let mut read = serde_json::json!({
		"config":{"tools":{"web_search":null}},
		"origins":{"tools.image_generation.storage":{"name":{"type":"project"},"version":"p"}},
		"layers":[
			{"name":{"type":"user"},"version":"u","config":{"tools":{"image_generation":{"storage":"workspace"}}}},
			{"name":{"type":"project"},"version":"p","config":{"tools":{"image_generation":{"storage":"codex_home"}}}}
		]
	});

	assert_eq!(context_preferences::effective_image_storage(&read), Some(Some(false)));

	read["layers"][1]["version"] = "other".into();

	assert_eq!(context_preferences::effective_image_storage(&read), None);
}

#[test]
fn image_storage_accepts_only_known_destinations_and_a_single_versioned_edit() {
	let mut edit = serde_json::json!({"filePath":"/home/config.toml","expectedVersion":"v1","reloadUserConfig":false,"edits":[{"keyPath":"tools.image_generation.storage","value":"workspace","mergeStrategy":"replace"}]});

	for (value, expected) in
		[("workspace", Some(true)), ("codex_home", Some(false)), ("other", None)]
	{
		let config = serde_json::json!({"tools":{"image_generation":{"storage":value}}});

		edit["edits"][0]["value"] = value.into();

		assert_eq!(context_preferences::image_storage(&config), expected.map(Some));
		assert_eq!(context_preferences::is_context_preference_write(&edit), expected.is_some());
	}

	assert_eq!(context_preferences::image_storage(&serde_json::json!({})), Some(None));
	assert_eq!(
		context_preferences::image_storage(
			&serde_json::json!({"tools":{"image_generation":false}})
		),
		None
	);

	edit["edits"][0]["value"] = true.into();

	assert!(!context_preferences::is_context_preference_write(&edit));

	edit["edits"][0]["value"] = "workspace".into();
	edit["edits"][0]["keyPath"] = "tools.image_generation".into();

	assert!(!context_preferences::is_context_preference_write(&edit));
}

#[test]
fn mcp_startup_projects_only_known_user_servers_and_never_credentials() {
	let user = serde_json::json!({
		"docs.v2":{"url":"http://localhost","bearer_token":"synthetic-secret"},
		"unknown":{"startup_readiness":"future-value"}
	});
	let effective =
		serde_json::json!({"docs.v2":{"startup_readiness":"catalog"},"project-only":{}});

	assert_eq!(
		context_preferences::mcp_startup(&user, &effective),
		vec![("docs.v2".into(), true, None)]
	);
}

#[test]
fn mcp_startup_write_changes_only_a_quoted_server_readiness_leaf() {
	let mut valid = serde_json::json!({"filePath":"/home/config.toml","expectedVersion":"v1","reloadUserConfig":false,"edits":[{"keyPath":"mcp_servers.\"docs.v2\".startup_readiness","value":"catalog","mergeStrategy":"replace"}]});

	assert!(context_preferences::is_context_preference_write(&valid));

	valid["edits"][0]["value"] = serde_json::json!("connection");

	assert!(context_preferences::is_context_preference_write(&valid));

	for path in [
		"mcp_servers.docs.v2.startup_readiness",
		"mcp_servers.\"docs.v2\".required",
		"mcp_servers.\"docs.v2\".startup_readiness.extra",
	] {
		let mut edit = valid.clone();

		edit["edits"][0]["keyPath"] = serde_json::json!(path);

		assert!(!context_preferences::is_context_preference_write(&edit));
	}

	valid["edits"][0]["value"] = serde_json::json!(true);

	assert!(!context_preferences::is_context_preference_write(&valid));
}

#[test]
fn threshold_only_configuration_does_not_enable_async_compaction() {
	assert_eq!(
		context_preferences::enabled(
			&serde_json::json!({"model_async_compact_threshold_percent":70}),
			0
		)
		.unwrap(),
		None
	);
	assert_eq!(
		context_preferences::enabled(
			&serde_json::json!({"enabled":false,"model_async_compact_threshold_percent":70}),
			0
		)
		.unwrap(),
		Some(false)
	);
	assert!(context_preferences::enabled(&serde_json::json!({"enabled":true}), 1).is_err());
}

#[test]
fn context_write_admits_only_a_versioned_boolean_preference() {
	let valid = serde_json::json!({"filePath":"/home/config.toml","expectedVersion":"v1","reloadUserConfig":false,"edits":[{"keyPath":"features.async_compaction","value":false,"mergeStrategy":"replace"}]});

	for key in [
		"features.async_compaction",
		"features.async_compaction.enabled",
		"features.retain_client_tool_outputs",
	] {
		let mut edit = valid.clone();

		edit["edits"][0]["keyPath"] = serde_json::json!(key);

		assert!(context_preferences::is_context_preference_write(&edit));
	}
	for (field, value) in [
		("keyPath", serde_json::json!("features.multi_agent_v2.disable_native_tools")),
		("value", serde_json::json!({"enabled":true})),
		("mergeStrategy", serde_json::json!("upsert")),
	] {
		let mut edit = valid.clone();

		edit["edits"][0][field] = value;

		assert!(!context_preferences::is_context_preference_write(&edit));
	}
	for field in ["expectedVersion", "reloadUserConfig"] {
		let mut edit = valid.clone();

		edit.as_object_mut().unwrap().remove(field);

		assert!(!context_preferences::is_context_preference_write(&edit));
	}

	let mut edit = valid;

	edit["reloadUserConfig"] = serde_json::json!(true);

	assert!(!context_preferences::is_context_preference_write(&edit));
}

#[tokio::test]
async fn omitted_context_preferences_use_native_defaults_and_preserve_overrides() {
	for (configured, preference, default, expected) in [
		(Value::Null, Value::Null, false, false),
		(Value::Null, Value::Null, true, true),
		(serde_json::json!(false), serde_json::json!(false), true, false),
		(serde_json::json!(true), serde_json::json!(false), false, true),
	] {
		let (local, remote) = io::duplex(8_192);
		let (read, write) = io::split(local);
		let (client, _events) = AppServerClient::from_io(read, write);
		let expected_preference = preference.as_bool();
		let server = tokio::spawn(async move {
			let (read, mut write) = io::split(remote);
			let mut lines = BufReader::new(read).lines();

			while let Some(line) = lines.next_line().await.unwrap() {
				let request: Value = serde_json::from_str(&line).unwrap();
				let result = match request["method"].as_str().unwrap() {
					"config/read" => serde_json::json!({
						"config":{"features":{"async_compaction":false,"retain_client_tool_outputs":configured}},
						"layers":[{"name":{"type":"user","file":"/home/config.toml"},"version":"v1",
							"config":{"features":{"retain_client_tool_outputs":preference}}}]
					}),
					"experimentalFeature/list" => serde_json::json!({"data":[
						{"name":"async_compaction","defaultEnabled":false,"enabled":false},
						{"name":"retain_client_tool_outputs","defaultEnabled":default,"enabled":!default}
					],"nextCursor":null}),
					method => panic!("unexpected native action {method}"),
				};
				let response = serde_json::json!({"id":request["id"],"result":result});

				if write.write_all(format!("{response}\n").as_bytes()).await.is_err() {
					break;
				}
			}
		});
		let observed = client.context_settings("/project").await.unwrap();

		assert_eq!(observed.effective, [false, expected]);
		assert_eq!(observed.preference, [None, expected_preference]);

		server.abort();
	}
}
