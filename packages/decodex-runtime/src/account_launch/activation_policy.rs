//! Native policy for the direct, tool-free quota activation request.
//! Source: openai/codex 595cc91e8cbb1c2ca822d0311dcf12709410c582,
//! account_processor/workspace_routing.rs and model-provider/workspace_routing.rs.
//! Destination admission: openai/codex 22a3f6d5d89c026c6b4f606ae5604f9e00059b23,
//! app-server/application_network.rs and http-client/network_policy.rs.

use std::time::Duration;

use reqwest::{Client, RequestBuilder, Url};
use serde_json::Value;
use tokio::task;

use crate::{
	account_launch::{
		AttestedAppServerLaunch, AttestedAppServerProfile, AttestedProcessChild, RunnerCapacity,
		process::{
			AccountBinding, AccountIdentity, CredentialProjection, CredentialVault,
			CredentialVaultError,
		},
	},
	account_service::AccountApiCredential,
	conversation,
};
use decodex_core::{AccountId, ProcessGenerationAccountBinding};
use decodex_protocol::AgentModelDto;

const POLICY_TIMEOUT: Duration = Duration::from_secs(20);

/// An exact native workspace route, consumed only by the model activation request.
pub(crate) struct ActivationPolicy {
	responses_url: Url,
	routing: Option<&'static str>,
	residency: Option<&'static str>,
}
impl ActivationPolicy {
	pub(super) fn decode(
		account: &Value,
		config: &Value,
		expected_account: &str,
	) -> Result<Self, ()> {
		let route = account.get("workspaceRouting").and_then(Value::as_object).ok_or(())?;

		if route.get("chatgptAccountId").and_then(Value::as_str) != Some(expected_account) {
			return Err(());
		}

		let origin = route.get("backendOrigin").and_then(Value::as_str).ok_or(())?;
		let mut responses_url = https_url(origin)?;

		if responses_url.path() != "/"
			|| responses_url.query().is_some()
			|| responses_url.fragment().is_some()
		{
			return Err(());
		}

		let routing = match route.get("accountRoutingOverride").and_then(Value::as_str) {
			Some("NO_CONSTRAINT") => None,
			Some("us") => Some("us"),
			Some("us_cr") => Some("us_cr"),
			_ => return Err(()),
		};
		// Native discovery resolves required backend origins. Compare fresh requirements too:
		// a change between the two read-only calls must not send content to the old origin.
		let requirements = config.get("requirements").ok_or(())?;
		let residency = if requirements.is_null() {
			None
		} else {
			let requirements = requirements.as_object().ok_or(())?;

			check_application_destination(requirements.get("application"), &responses_url)?;

			match requirements.get("chatgptBaseUrl") {
				Some(Value::String(base))
					if https_url(base)?.origin() == responses_url.origin() => {},
				Some(Value::Null) => {},
				_ => return Err(()),
			}
			match requirements.get("enforceResidency") {
				Some(Value::Null) => None,
				Some(Value::String(value)) if value == "us" => Some("us"),
				_ => return Err(()),
			}
		};

		// Change only the origin of the existing activation endpoint. Account APIs keep
		// their separate account backend; no provider URL or thread is created here.
		responses_url.set_path("/backend-api/codex/responses");

		Ok(Self { responses_url, routing, residency })
	}

	pub(crate) fn request(&self, client: &Client) -> RequestBuilder {
		let mut request = client.post(self.responses_url.clone());

		if let Some(routing) = self.routing {
			request = request.header("x-openai-account-routing-override", routing);
		}
		if let Some(residency) = self.residency {
			request = request.header("x-openai-internal-codex-residency", residency);
		}

		request
	}
}

struct ActivationVault<'a> {
	account_id: AccountId,
	credential: &'a AccountApiCredential,
}
impl CredentialVault for ActivationVault<'_> {
	fn project(
		&self,
		account_id: &AccountId,
		projection: &mut CredentialProjection<'_>,
	) -> Result<AccountIdentity, CredentialVaultError> {
		if account_id != &self.account_id {
			return Err(CredentialVaultError::Unavailable);
		}

		let bundle = self.credential.stored.bundle();

		if bundle.is_personal_access_token() {
			projection.authenticate_personal_access_token(bundle.access_token())?;
		} else {
			projection.authenticate_chatgpt(
				bundle.access_token(),
				self.credential.binding.provider.account_id(),
				bundle.plan_type(),
			)?;
		}

		Ok(AccountIdentity::from_observation("chatgpt", bundle.provider_email(), true))
	}
}

pub(super) fn activation_model(child: &mut AttestedProcessChild) -> Option<AgentModelDto> {
	let (models, default) =
		conversation::read_catalog_with_default(child, Some("openai"), || false)?;
	let mut models = models.into_iter();

	match default {
		Some(default) => models.find(|entry| entry.model == default),
		None => models.next(),
	}
}

/// Keep the same account lock from credential selection through discovery and HTTP dispatch.
/// The short native child cannot refresh that credential or issue a model request.
pub(crate) async fn read_activation_policy(
	profile: AttestedAppServerProfile,
	account_id: AccountId,
	credential: AccountApiCredential,
) -> Result<(ActivationPolicy, AgentModelDto, AccountApiCredential), ()> {
	task::spawn_blocking(move || {
		let binding = ProcessGenerationAccountBinding::new(
			credential.account_revision,
			credential.binding.clone(),
			profile.account_callback_attestation().callback_profile_sha256,
		)
		.map_err(|_| ())?;
		let binding = AccountBinding::shared_home_fixed(account_id.clone(), binding)
			.and_then(|binding| binding.with_credential(&credential.stored))
			.map_err(|_| ())?;
		let capacity = RunnerCapacity::daemon().map_err(|_| ())?;
		let permit =
			capacity.reserve(account_id.clone(), credential.account_revision).map_err(|_| ())?;
		let launch = AttestedAppServerLaunch::bind(profile, binding, POLICY_TIMEOUT, permit)
			.map_err(|_| ())?;
		let mut child = launch.spawn().map_err(|_| ())?;
		let policy = child
			.initialize_ordinary_turns(&ActivationVault { account_id, credential: &credential })
			.and_then(|()| child.read_activation_policy());
		// Ask the same authenticated child for OpenAI's catalog. A custom
		// provider configured for ordinary chats cannot select this probe.
		let model = policy.as_ref().ok().and_then(|_| activation_model(&mut child));

		child.shutdown().map_err(|_| ())?;

		Ok((policy.map_err(|_| ())?, model.ok_or(())?, credential))
	})
	.await
	.map_err(|_| ())?
}

// The native process supplies normalized, effective requirements. This is a send-time
// snapshot; it does not supply the native transport's live revocation permit.
fn check_application_destination(application: Option<&Value>, destination: &Url) -> Result<(), ()> {
	let application = match application {
		None | Some(Value::Null) => return Ok(()),
		Some(value) => value.as_object().ok_or(())?,
	};
	let network = match application.get("network") {
		None | Some(Value::Null) => return Ok(()),
		Some(value) => value.as_object().ok_or(())?,
	};

	if !network.get("enabled").and_then(Value::as_bool).ok_or(())? {
		return Ok(());
	}

	let host = destination.host_str().ok_or(())?;
	let host = host.strip_suffix('.').unwrap_or(host);
	let domains = network.get("domains").and_then(Value::as_object).ok_or(())?;

	(domains.get(host).and_then(Value::as_str) == Some("allow")).then_some(()).ok_or(())
}

fn https_url(value: &str) -> Result<Url, ()> {
	if value.trim() != value || value.chars().any(char::is_control) {
		return Err(());
	}

	let url = Url::parse(value).map_err(|_| ())?;

	if url.scheme() != "https"
		|| url.host_str().is_none()
		|| !url.username().is_empty()
		|| url.password().is_some()
	{
		return Err(());
	}

	Ok(url)
}

#[cfg(test)]
mod tests {

	use crate::account_launch::activation_policy::{ActivationPolicy, Value};

	fn account(origin: &str, routing: &str) -> Value {
		serde_json::json!({"workspaceRouting":{"chatgptAccountId":"selected", "backendOrigin":origin,"accountRoutingOverride":routing}})
	}

	#[test]
	fn native_route_keeps_path_and_both_independent_policy_headers() {
		let requirements = serde_json::json!({"requirements":{"chatgptBaseUrl":"https://gov.example/custom", "enforceResidency":"us"}});
		let policy = ActivationPolicy::decode(
			&account("https://gov.example", "us_cr"),
			&requirements,
			"selected",
		)
		.unwrap();
		let request = policy.request(&reqwest::Client::new()).build().unwrap();

		assert_eq!(request.url().as_str(), "https://gov.example/backend-api/codex/responses");
		assert_eq!(request.headers()["x-openai-account-routing-override"], "us_cr");
		assert_eq!(request.headers()["x-openai-internal-codex-residency"], "us");

		let policy = ActivationPolicy::decode(
			&account("https://chatgpt.com", "NO_CONSTRAINT"),
			&serde_json::json!({"requirements":null}),
			"selected",
		)
		.unwrap();

		assert!(policy.request(&reqwest::Client::new()).build().unwrap().headers().is_empty());
	}

	#[test]
	fn activation_respects_native_application_destination_rules() {
		let route = account("https://gov.example", "us");

		for (network, allowed) in [
			(serde_json::json!(null), true),
			(serde_json::json!({"enabled":false,"domains":{}}), true),
			(serde_json::json!({"enabled":true,"domains":{"gov.example":"allow"}}), true),
			(serde_json::json!({"enabled":true,"domains":{}}), false),
			(serde_json::json!({"enabled":true,"domains":{"gov.example":"deny"}}), false),
			(serde_json::json!({"enabled":true,"domains":{"other.example":"allow"}}), false),
			(serde_json::json!({"enabled":true,"domains":{"*.example":"allow"}}), false),
			(serde_json::json!({"enabled":true,"domains":{"gov.example":"future"}}), false),
			(serde_json::json!({"domains":{"gov.example":"allow"}}), false),
		] {
			let requirements = serde_json::json!({"requirements":{
				"chatgptBaseUrl":null,"enforceResidency":null,"application":{"network":network}
			}});

			assert_eq!(
				ActivationPolicy::decode(&route, &requirements, "selected").is_ok(),
				allowed,
				"{network}"
			);
		}
	}

	#[test]
	fn incomplete_mismatched_or_changed_native_policy_cannot_authorize_a_request() {
		let route = account("https://gov.example", "us");
		let unrestricted = serde_json::json!({"requirements":null});

		assert!(ActivationPolicy::decode(&route, &unrestricted, "other").is_err());
		assert!(
			ActivationPolicy::decode(
				&serde_json::json!({"workspaceRouting":null}),
				&unrestricted,
				"selected"
			)
			.is_err()
		);

		for requirements in [
			serde_json::json!({}),
			serde_json::json!({"requirements":{}}),
			serde_json::json!({"requirements":{"chatgptBaseUrl":"https://other.example", "enforceResidency":null}}),
			serde_json::json!({"requirements":{"chatgptBaseUrl":null,"enforceResidency":"future"}}),
		] {
			assert!(ActivationPolicy::decode(&route, &requirements, "selected").is_err());
		}
		for origin in [
			"http://gov.example",
			"https://user@gov.example",
			"https://gov.example/path",
			"https://gov.example/?x=1",
			"https://gov.example/#x",
			" https://gov.example",
			"NO_CONSTRAINT",
		] {
			assert!(
				ActivationPolicy::decode(&account(origin, "us"), &unrestricted, "selected")
					.is_err(),
				"{origin}"
			);
		}

		assert!(
			ActivationPolicy::decode(
				&account("https://gov.example", "future"),
				&unrestricted,
				"selected"
			)
			.is_err()
		);
	}
}
