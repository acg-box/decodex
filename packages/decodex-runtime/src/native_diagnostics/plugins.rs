//! Report the account-wide Codex catalog. Never send names of optional plugins,
//! marketplace errors or paths to a diagnostics client.
use serde_json::Value;

use crate::{
	agent_integrations,
	native_diagnostics::{
		AppServerClient, CodexDiagnosticIssue, DoctorCheck, DoctorComponent, capabilities,
	},
};
use decodex_protocol::{
	AgentPluginInventory, DoctorEvidence, DoctorIssue, DoctorStatus, EgmStatus,
};

pub(super) fn unknown(issue: CodexDiagnosticIssue) -> DoctorCheck {
	DoctorCheck::new(DoctorComponent::PluginReadiness, DoctorStatus::Unknown(DoctorIssue::Plugin))
		.with_codex_issue(Some(issue))
}

pub(super) async fn read(client: &AppServerClient) -> DoctorCheck {
	// No project directories, installation suggestions or marketplace refresh.
	match capabilities::request(client, "plugin/installed", serde_json::json!({})).await {
		Ok(value) => project(value),
		Err(issue) => unknown(issue),
	}
}

fn project(value: Value) -> DoctorCheck {
	if value.get("marketplaceLoadErrors").is_some_and(|v| !v.is_array()) {
		return unknown(CodexDiagnosticIssue::ResponseInvalid);
	}

	let AgentPluginInventory::Available { plugins, errors } =
		agent_integrations::project_plugins(Ok(value))
	else {
		return unknown(CodexDiagnosticIssue::ResponseInvalid);
	};
	let partial = !errors.is_empty();
	let egm = match plugins.iter().find(|plugin| plugin.id == "egm@egm") {
		Some(plugin)
			if plugin.disabled_reason.is_some() || plugin.availability == "DISABLED_BY_ADMIN" =>
			EgmStatus::Restricted,
		Some(plugin) if plugin.installed && !plugin.enabled => EgmStatus::Disabled,
		Some(plugin) if plugin.installed => EgmStatus::Enabled,
		_ if partial => EgmStatus::Unconfirmed,
		_ => EgmStatus::Missing,
	};
	let status = match egm {
		EgmStatus::Enabled => DoctorStatus::Ready,
		EgmStatus::Unconfirmed => DoctorStatus::Unknown(DoctorIssue::Plugin),
		_ => DoctorStatus::Unavailable(DoctorIssue::Plugin),
	};
	// project_plugins bounds the catalog at 128 unique entries.
	let mut installed = 0;
	let mut enabled = 0;

	for plugin in plugins.iter().filter(|p| p.installed) {
		installed += 1;
		enabled += u16::from(plugin.enabled);
	}

	DoctorCheck::new(DoctorComponent::PluginReadiness, status)
		.with_evidence(DoctorEvidence::CodexPlugins { installed, enabled, partial, egm })
}

#[cfg(test)]
mod tests {

	use crate::native_diagnostics::plugins::{
		self, CodexDiagnosticIssue, DoctorEvidence, DoctorIssue, DoctorStatus, EgmStatus,
	};

	#[test]
	fn plugin_check_counts_installations_and_requires_the_exact_egm_entry() {
		let optional = serde_json::json!({"id":"egm@private","name":"private name","installed":true,"enabled":false});
		let suggestion = serde_json::json!({"id":"offered@private","name":"offer","installed":false,"enabled":true});
		let enabled = serde_json::json!({"id":"egm@egm","name":"egm","installed":true,"enabled":true,"availability":"AVAILABLE"});
		let mut disabled = enabled.clone();

		disabled["enabled"] = serde_json::json!(false);

		let mut blocked = disabled.clone();

		blocked["availability"] = serde_json::json!("DISABLED_BY_ADMIN");

		for (extra, expected) in [
			(vec![], EgmStatus::Missing),
			(vec![enabled], EgmStatus::Enabled),
			(vec![disabled], EgmStatus::Disabled),
			(vec![blocked], EgmStatus::Restricted),
		] {
			let mut rows = vec![optional.clone(), suggestion.clone()];

			rows.extend(extra);

			let check = plugins::project(serde_json::json!({"marketplaces":[{"plugins":rows}]}));

			assert_eq!(
				check.evidence,
				Some(DoctorEvidence::CodexPlugins {
					egm: expected,
					partial: false,
					installed: if expected == EgmStatus::Missing { 1 } else { 2 },
					enabled: u16::from(expected == EgmStatus::Enabled),
				})
			);
			assert_eq!(check.status == DoctorStatus::Ready, expected == EgmStatus::Enabled);
			assert!(!serde_json::json!(check).to_string().contains("private"));
		}
	}

	#[test]
	fn incomplete_inventory_does_not_imply_a_missing_plugin() {
		let partial = plugins::project(
			serde_json::json!({"marketplaces":[],"marketplaceLoadErrors":[{"message":"/private/home"}]}),
		);

		assert_eq!(partial.status, DoctorStatus::Unknown(DoctorIssue::Plugin));
		assert!(matches!(
			partial.evidence,
			Some(DoctorEvidence::CodexPlugins { egm: EgmStatus::Unconfirmed, partial: true, .. })
		));
		assert!(!serde_json::json!(partial).to_string().contains("private"));

		let readable = plugins::project(serde_json::json!({
			"marketplaces":[{"plugins":[{"id":"egm@egm","name":"egm","installed":true,"enabled":true}]}],
			"marketplaceLoadErrors":[{"message":"/private/home"}]
		}));

		assert_eq!(readable.status, DoctorStatus::Ready);
		assert!(matches!(
			readable.evidence,
			Some(DoctorEvidence::CodexPlugins { egm: EgmStatus::Enabled, partial: true, .. })
		));
		assert!(!serde_json::json!(readable).to_string().contains("private"));

		for invalid in [
			serde_json::json!({}),
			serde_json::json!({"marketplaces":[],"marketplaceLoadErrors":"bad"}),
			serde_json::json!({"marketplaces":[{"plugins":[{}]}]}),
		] {
			assert_eq!(
				plugins::project(invalid).codex_issue,
				Some(CodexDiagnosticIssue::ResponseInvalid)
			);
		}
	}
}
