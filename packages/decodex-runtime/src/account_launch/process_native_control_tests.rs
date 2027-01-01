//! Isolated installed-native control launch with production executable attestation.

use std::{env, fs, process::Stdio};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use tokio::process::Command;

#[cfg(target_os = "macos")] use crate::account_launch::process::AttestedCodeIdentity;
#[cfg(test)] use crate::account_launch::process::RunnerCapacity;
use crate::account_launch::process::{
	self, AccountBinding, AccountId, AccountIdentity, AppServerCommand, AttestedAppServerLaunch,
	AttestedAppServerProfile, AttestedProcessChild, CredentialProjection, CredentialVault,
	CredentialVaultError, Duration, ExactBuildLaunchCapability, OsStr, Path,
	ProcessGenerationAccountBinding, ReadOnlyMethod,
	serde_json::{self, Value},
};
use decodex_codex::app_server_client::AppServerClient;
use decodex_core::{
	AccountOperationId, AccountProvider, CredentialBinding, CredentialFingerprint,
	CredentialStoreSchemaVersion, CredentialVersion, ProviderIdentity,
};

pub(super) struct SyntheticVault(pub(super) AccountId);
impl CredentialVault for SyntheticVault {
	fn project(
		&self,
		account_id: &AccountId,
		projection: &mut CredentialProjection<'_>,
	) -> Result<AccountIdentity, CredentialVaultError> {
		assert_eq!(account_id, &self.0);

		let claims = serde_json::json!({"email":"fixture@example.test","exp":4_102_444_800_u64,
			"https://api.openai.com/auth":{"chatgpt_account_id":"workspace-fixture",
			"chatgpt_user_id":"user-fixture","chatgpt_plan_type":"team"}});
		let token = format!(
			"{}.{}.fixture-signature",
			URL_SAFE_NO_PAD.encode(r#"{"alg":"none"}"#),
			URL_SAFE_NO_PAD.encode(claims.to_string())
		);

		projection.authenticate_chatgpt(&token, "workspace-fixture", Some("team"))?;

		Ok(AccountIdentity::from_observation("chatgpt", Some("fixture@example.test"), true))
	}
}

pub(crate) fn attested_profile(binary: &OsStr, home: &Path) -> AttestedAppServerProfile {
	let (program, executable, digest) =
		process::resolve_executable(binary).expect("explicit native executable");
	let mut command =
		AppServerCommand::production_from_resolved(program, executable, digest, home.into());

	command.attested_code_identity = Some(
		AttestedCodeIdentity::capture(&command.executable.execution_path(), &command.program)
			.expect("native code identity"),
	);

	process::validated_working_directory(&command).expect("isolated control directory");

	let capability =
		ExactBuildLaunchCapability::attest_profile(&command).expect("production launch capability");
	let codex_home = home.join(".codex");
	let (build, generated, guard) =
		process::attest_executable_for_home(&command, &codex_home, Duration::from_secs(20), None)
			.expect("native schema and executable attestation");

	assert!(guard.is_none());

	AttestedAppServerProfile { command, build, generated, capability }
}

pub(crate) fn initialized_control_child(binary: &OsStr, home: &Path) -> AttestedProcessChild {
	let profile = attested_profile(binary, home);
	let callback_profile = profile.generated.account_callback_profile_sha256().to_owned();
	let codex_home = home.join(".codex");
	let account = AccountId::new("10000000-0000-4000-8000-000000000001").expect("fixture account");
	let credential = CredentialBinding {
		schema_version: CredentialStoreSchemaVersion::V1,
		version: CredentialVersion::new(1).expect("fixture version"),
		fingerprint: CredentialFingerprint::new("1".repeat(64)).expect("fixture fingerprint"),
		provider: ProviderIdentity::new(AccountProvider::Chatgpt, "workspace-fixture")
			.expect("fixture provider"),
		writer_operation_id: AccountOperationId::new("20000000-0000-4000-8000-000000000001")
			.expect("fixture operation"),
	};
	let binding = AccountBinding {
		personal_access_token: None,
		account_id: account.clone(),
		expected_codex_home: codex_home,
		process_binding: Some(
			ProcessGenerationAccountBinding::new(1, credential, callback_profile)
				.expect("account binding"),
		),
		refresh_callback: None,
	};
	let capacity = RunnerCapacity::try_with_limit(1).expect("fixture capacity");
	let launch = AttestedAppServerLaunch::bind(
		profile,
		binding,
		Duration::from_secs(15),
		capacity.reserve(account.clone(), 1).expect("account permit"),
	)
	.expect("bound native launch");
	let mut child = launch.spawn().expect("attested native child");

	child
		.initialize_ordinary_turns(&SyntheticVault(account))
		.expect("native credential projection and identity check");

	child
}

pub(crate) fn read_native_account(child: &mut AttestedProcessChild) -> Value {
	child
		.process
		.request(ReadOnlyMethod::AccountRead, &serde_json::json!({}), Duration::from_secs(15))
		.expect("account routing through the attested process")
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; isolated production argument qualification"]
async fn installed_native_qualified_defaults_preserve_multi_agent_selection() {
	for (selection, enabled, opt_in) in [
		("true", true, None),
		("false", false, None),
		("{enabled=true,preserve_fork_prefix=false}", true, Some(false)),
		("{enabled=false,preserve_fork_prefix=true}", false, Some(true)),
	] {
		qualify_defaults(selection, enabled, opt_in).await;
	}
}
async fn qualify_defaults(selection: &str, enabled: bool, opt_in: Option<bool>) {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("native binary");
	let home = tempfile::tempdir().expect("isolated home");
	let mut settings = format!("[features]\nmulti_agent_v2={selection}\n");

	if let Some(enabled) = opt_in {
		settings.push_str(&format!(
			"config_tools={enabled}\nsubagent_default_context_limits={enabled}\n"
		));
	}

	fs::write(home.path().join("config.toml"), settings).expect("native selection fixture");

	let profile = attested_profile(&binary, home.path());
	let mut child = Command::new(&profile.command.program)
		.args(&profile.command.app_server_args)
		.env_clear()
		.env("HOME", home.path())
		.env("CODEX_HOME", home.path())
		.env("PATH", "/usr/bin:/bin")
		.stdin(Stdio::piped())
		.stdout(Stdio::piped())
		.stderr(Stdio::null())
		.kill_on_drop(true)
		.spawn()
		.expect("native launch");
	let (client, mut events) = AppServerClient::from_io(
		child.stdout.take().expect("stdout"),
		child.stdin.take().expect("stdin"),
	);
	let drain = tokio::spawn(async move { while events.recv().await.is_some() {} });

	client.initialize(serde_json::json!({"clientInfo":{"name":"decodex_defaults_fixture","version":"0.1"},"capabilities":{"experimentalApi":true}})).await.expect("initialize");

	let config = client
		.request("config/read", serde_json::json!({"includeLayers":false}))
		.await
		.expect("native config");
	let features = &config["config"]["features"];

	for name in ["subagent_default_context_limits", "config_tools"] {
		assert_eq!(
			features[name].as_bool(),
			opt_in,
			"{name} should follow the native configuration"
		);
	}

	assert_eq!(features["agent_message_board"], true);
	assert_eq!(features["step_model_switching"], true);
	assert_eq!(features["mcp_direct_call_mixed_output"], true);
	assert_eq!(features["wake_on_agent_messages"], true);
	assert_eq!(features["multi_agent_v2"]["preserve_fork_prefix"].as_bool(), opt_in);
	assert!(features["multi_agent_v2"]["expose_spawn_agent_service_tier"].is_null());
	assert_eq!(features["multi_agent_v2"]["enabled"], enabled);

	child.kill().await.expect("stop fixture");
	child.wait().await.expect("reap fixture");
	drain.abort();
}
