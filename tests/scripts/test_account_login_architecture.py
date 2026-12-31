"""Architecture gates for daemon-owned ephemeral account login."""

import json
from pathlib import Path
import subprocess
import tomllib
import unittest


ROOT = Path(__file__).resolve().parents[2]


def read(path: str) -> str:
	return (ROOT / path).read_text(encoding="utf-8")


def toml(path: str) -> dict[str, object]:
	with (ROOT / path).open("rb") as source:
		return tomllib.load(source)


class AccountLoginArchitectureTests(unittest.TestCase):
	"""Protect one runtime owner and one transient protocol surface."""

	def test_plain_owner_crate_is_used_only_by_the_runtime(self) -> None:
		metadata = json.loads(subprocess.check_output(
			["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"],
			cwd=ROOT,
		))
		members = {
			Path(package["manifest_path"]).relative_to(ROOT).as_posix()
			for package in metadata["packages"]
			if package["id"] in metadata["workspace_members"]
		}
		self.assertIn("apps/decodex-client/Cargo.toml", members)
		self.assertIn("packages/decodex-account-login/Cargo.toml", members)
		owner = toml("packages/decodex-account-login/Cargo.toml")
		self.assertEqual(owner["package"]["name"], "decodex-account-login")
		self.assertNotIn("crate-type", owner.get("lib", {}))
		self.assertIn(
			"decodex-account-login",
			toml("packages/decodex-runtime/Cargo.toml")["dependencies"],
		)
		for manifest in (
			"apps/decodex-client/Cargo.toml",
			"packages/decodex-protocol/Cargo.toml",
		):
			with self.subTest(manifest=manifest):
				self.assertNotIn(
					"decodex-account-login", toml(manifest)["dependencies"]
				)

	def test_client_uses_the_protocol_and_has_no_provider_engine(self) -> None:
		dependencies = toml("apps/decodex-client/Cargo.toml")["dependencies"]
		self.assertIn("decodex-protocol", dependencies)
		for owner in ("decodex-account-login", "decodex-database", "decodex-runtime"):
			self.assertNotIn(owner, dependencies)
		bridge = read("apps/decodex-client/src/accounts/login.rs")
		for forbidden in (
			"source_login_adapter",
			"LoginHome",
			"auth.json",
			"source_descriptor",
			"credential_path",
			"EnrollAccountFromCredentialFile",
			"ReauthenticateAccountFromCredentialFile",
			"callback_ports",
			"reqwest::",
			"base64::",
			"url::",
			"std::thread",
		):
			with self.subTest(marker=forbidden):
				self.assertNotIn(forbidden, bridge)
		# The client can validate MCP links and encode icons outside the login bridge.
		for provider_dependency in (
			"getrandom",
			"httparse",
			"zeroize",
		):
			with self.subTest(dependency=provider_dependency):
				self.assertNotIn(provider_dependency, dependencies)

	def test_owner_preserves_license_and_forbidden_surfaces(self) -> None:
		owner_root = ROOT / "packages/decodex-account-login"
		production = "\n".join(
			path.read_text(encoding="utf-8").split("\n#[cfg(test)]\nmod tests", 1)[0]
			for path in sorted((owner_root / "src").glob("*.rs"))
		)
		for forbidden in (
			"std::process",
			"Command::new",
			"codex_bin",
			"openpty",
			"PseudoTerminal",
			"--device-auth",
			"println!",
			"eprintln!",
			"dbg!",
			"tracing::",
		):
			with self.subTest(marker=forbidden):
				self.assertNotIn(forbidden, production)
		notice = read("packages/decodex-account-login/THIRD_PARTY_NOTICES.md")
		license_text = read(
			"packages/decodex-account-login/third_party/openai-codex-LICENSE-APACHE"
		)
		self.assertIn("src/system_proxy_macos.rs", notice)
		self.assertIn("595cc91e8cbb1c2ca822d0311dcf12709410c582", notice)
		self.assertIn("Apache License", license_text)

	def test_login_uses_only_the_attested_private_app_server(self) -> None:
		adapter = read("packages/decodex-runtime/src/account_login_native.rs")
		launch = read("packages/decodex-runtime/src/account_launch/process_login.rs")
		owner = read("packages/decodex-account-login/src/lib.rs")
		for method in ("account/login/start", "account/login/completed", "account/login/cancel"):
			self.assertIn(method, adapter)
			self.assertIn(method, launch)
		for marker in ("spawn_private_stdio_suspended", "attest_and_resume", "ProcessGroupOwner"):
			self.assertIn(marker, launch)
		for forbidden in (
			"Command::new", "--device-auth", "generate_pkce", "exchange_code_for_tokens",
			"deviceauth/usercode", "deviceauth/token", "reqwest::Client", "println!", "dbg!",
			"tracing::",
		):
			with self.subTest(marker=forbidden):
				self.assertNotIn(forbidden, owner + adapter + launch)

	def test_protocol_login_surface_is_dedicated_and_not_durable(self) -> None:
		wire = read("packages/decodex-protocol/src/wire.rs")
		production_wire = wire.split("\n#[cfg(test)]\nmod tests", 1)[0]
		client = read("packages/decodex-protocol/src/client.rs")
		for retired_ingress in (
			"EnrollAccountFromCredentialFile",
			"ReauthenticateAccountFromCredentialFile",
		):
			with self.subTest(retired_ingress=retired_ingress):
				self.assertNotIn(retired_ingress, production_wire)
				self.assertNotIn(retired_ingress, client)
		for durable_surface in ("SnapshotItem", "EventPayload", "CommandPayload"):
			block_start = wire.index(f"pub enum {durable_surface}")
			block_end = wire.find("\npub ", block_start + 1)
			block = wire[block_start:] if block_end == -1 else wire[block_start:block_end]
			with self.subTest(surface=durable_surface):
				self.assertNotIn("AccountLogin", block)
		for path in (ROOT / "packages/decodex-database").rglob("*"):
			if path.is_file():
				self.assertNotIn(
					"account_login_session",
					path.read_text(encoding="utf-8", errors="ignore"),
					str(path.relative_to(ROOT)),
				)


if __name__ == "__main__":
	unittest.main()
