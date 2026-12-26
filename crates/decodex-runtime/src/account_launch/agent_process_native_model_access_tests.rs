use std::{env, fs, path::Path, sync::atomic::AtomicUsize};

use tempfile::TempDir;
#[cfg(test)] use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _};
use tokio::{io::BufReader, net::TcpListener, task::JoinHandle, time};

use crate::{
	account_launch::agent_process::native_tests::{
		Arc, Command, Duration, NativeSession, Ordering, Value,
	},
	agent_capabilities,
};
use decodex_protocol::AgentCapabilitiesResult;

fn assert_cached_access(home: &Path, expected_cyber: Option<&[&str]>) {
	let saved: Value = serde_json::from_slice(
		&fs::read(home.join("models_cache.json")).expect("read native model cache"),
	)
	.expect("decode native model cache");
	let programs = &saved["models"][0]["available_access_programs"];

	match expected_cyber {
		Some(cyber) => assert_eq!(programs["cyber"], serde_json::json!(cyber)),
		None => assert!(programs.is_null()),
	}
}

fn write_catalog(catalog: &Path, native_programs: Value) {
	fs::write(catalog,serde_json::to_vec(&serde_json::json!({"models":[{
            "slug":"access-fixture","display_name":"Access fixture","description":"Synthetic catalog",
            "available_access_programs":native_programs,
            "default_reasoning_level":"high","supported_reasoning_levels":[{"effort":"high","description":"High"}],
            "shell_type":"shell_command","visibility":"list","minimal_client_version":"0.1.0",
            "supported_in_api":true,"priority":0,"support_verbosity":false,"default_verbosity":null,
            "apply_patch_tool_type":null,"truncation_policy":{"mode":"bytes","limit":10_000},
            "supports_image_detail_original":false,"multi_agent_version":"v2","context_window":272_000,
            "max_context_window":272_000,"experimental_supported_tools":[],
            "model_messages":{"instructions_template":"Synthetic catalog fixture","instructions_variables":null}
        }]})).expect("encode fixture models")).expect("write fixture models");
}

async fn catalog_fixture() -> (TempDir, Arc<AtomicUsize>, JoinHandle<()>) {
	let home = tempfile::tempdir().expect("create isolated model home");
	let catalog = home.path().join("models.json");
	let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind the local catalog");
	let address = listener.local_addr().expect("read the local address");
	let served_catalog = catalog;
	let fetches = Arc::new(AtomicUsize::new(0));
	let observed = fetches.clone();
	let server = tokio::spawn(async move {
		while let Ok((stream, _)) = listener.accept().await {
			let mut stream = BufReader::new(stream);
			let mut line = String::new();

			stream.read_line(&mut line).await.expect("read the request");

			let models = line
				.split_whitespace()
				.nth(1)
				.unwrap_or("")
				.split('?')
				.next()
				.expect("split the request path")
				.ends_with("/models");

			loop {
				line.clear();

				if stream.read_line(&mut line).await.expect("read request headers") == 0
					|| line == "\r\n"
				{
					break;
				}
			}

			let (status, body) = if models {
				observed.fetch_add(1, Ordering::AcqRel);

				("200 OK", fs::read(&served_catalog).expect("read the model fixture"))
			} else {
				("404 Not Found", Vec::new())
			};
			let header = format!(
				"HTTP/1.1 {status}\r\nContent-Type: application/json\r\nETag: stable-fixture-etag\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
				body.len()
			);

			if stream.get_mut().write_all(header.as_bytes()).await.is_ok() {
				let _ = stream.get_mut().write_all(&body).await;
			}
		}
	});

	fs::write(home.path().join("config.toml"),format!("model_provider=\"fixture\"\nchatgpt_base_url=\"http://{address}\"\ncli_auth_credentials_store=\"file\"\n[model_providers.fixture]\nname=\"fixture\"\nbase_url=\"http://{address}/v1\"\nwire_api=\"responses\"\nrequires_openai_auth=true\n")).expect("write the local provider configuration");
	fs::write(home.path().join("auth.json"),serde_json::to_vec(&serde_json::json!({"auth_mode":"chatgpt","tokens":{
        "id_token":"e30.eyJodHRwczovL2FwaS5vcGVuYWkuY29tL2F1dGgiOiB7ImNoYXRncHRfYWNjb3VudF9pZCI6ICJhY2Nlc3MtZml4dHVyZSIsICJjaGF0Z3B0X3VzZXJfaWQiOiAiYWNjZXNzLWZpeHR1cmUiLCAiY2hhdGdwdF9wbGFuX3R5cGUiOiAicHJvIn19.signature",
        "access_token":"synthetic-access-fixture","refresh_token":"synthetic-refresh-fixture","account_id":"access-fixture"
    },"last_refresh":String::from_utf8(Command::new("/bin/date").args(["-u", "+%Y-%m-%dT%H:%M:%SZ"]).output().expect("read fixture time").stdout).expect("decode fixture time").trim()})).expect("encode synthetic credentials")).expect("write synthetic credentials");

	(home, fetches, server)
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; isolated native model access metadata"]
async fn installed_native_model_access_metadata_refreshes_after_cold_restart() {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit native binary");
	let (home, fetches, server) = catalog_fixture().await;

	for (native_programs, cached_cyber, expected) in [
		(
			serde_json::json!({"cyber":["standard","daybreak_blue","future_program"]}),
			Some(["standard", "daybreak_blue"].as_slice()),
			Some(vec!["standard".to_owned(), "daybreakBlue".to_owned()]),
		),
		(serde_json::json!({"cyber":[]}), Some([].as_slice()), Some(vec![])),
		(Value::Null, None, None),
	] {
		write_catalog(&home.path().join("models.json"), native_programs);

		let before_fetches = fetches.load(Ordering::Acquire);
		let session = NativeSession::start(&binary, home.path());

		// Startup can serve the existing native cache before its online refresh completes.
		// Observe the refreshed value rather than treating first-read cache data as a grant.
		time::timeout(Duration::from_secs(8), async {
			loop {
				let result = agent_capabilities::read(&session.client).await;

				if let AgentCapabilitiesResult::Available { models, .. } = result
					&& let Some(model) =
						models.iter().find(|model| model.model.as_str() == "access-fixture")
					&& model.available_cyber_programs == expected
					&& fetches.load(Ordering::Acquire) > before_fetches
				{
					break;
				}

				time::sleep(Duration::from_millis(20)).await;
			}
		})
		.await
		.expect("native catalog must publish refreshed access metadata");

		assert_cached_access(home.path(), cached_cyber);
	}

	server.abort();
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY with model/list/changed and an isolated local server"]
async fn native_catalog_change_invalidates_the_picker_without_a_turn() {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit native binary");
	let (home, fetches, server) = catalog_fixture().await;

	write_catalog(&home.path().join("models.json"), Value::Null);

	let session = NativeSession::start(&binary, home.path());
	let read = async || {
		let AgentCapabilitiesResult::Available { models, .. } =
			agent_capabilities::read(&session.client).await
		else {
			panic!("native picker must be available");
		};

		models.into_iter().find(|model| model.model.as_str() == "access-fixture").unwrap()
	};

	assert_eq!(read().await.default_effort.unwrap().as_str(), "high");

	let before = session.client.model_catalog_revision();
	let requests = fetches.load(Ordering::Acquire);
	// Another client changes only the available reasoning level in the shared native cache.
	let path = home.path().join("models_cache.json");
	let mut cache: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
	let model = &mut cache["models"][0];

	model["default_reasoning_level"] = serde_json::json!("low");
	model["supported_reasoning_levels"] = serde_json::json!([{"effort":"low","description":"Low"}]);

	fs::write(&path, serde_json::to_vec(&cache).unwrap()).unwrap();

	let _ = read().await;

	time::timeout(Duration::from_secs(5), async {
		while session.client.model_catalog_revision() == before {
			time::sleep(Duration::from_millis(20)).await;
		}
	})
	.await
	.expect("a changed picker must advance the native revision");

	let refreshed = read().await;

	assert_eq!(refreshed.default_effort.unwrap().as_str(), "low");
	assert_eq!(refreshed.efforts.len(), 1);
	assert_eq!(fetches.load(Ordering::Acquire), requests);

	server.abort();
}
