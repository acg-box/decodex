"""Static architecture checks for the local SQLite product slice."""

from pathlib import Path
import plistlib
import tomllib
import unittest


ROOT = Path(__file__).resolve().parents[2]


def read(path: str) -> str:
    return (ROOT / path).read_text(encoding="utf-8")


def toml(path: str) -> dict[str, object]:
    with (ROOT / path).open("rb") as source:
        return tomllib.load(source)


class LocalSqliteArchitectureTests(unittest.TestCase):
    """Protect the SQLite authority and protocol-only desktop client."""

    def test_database_is_one_discoverable_workspace_owner(self) -> None:
        workspace = toml("Cargo.toml")["workspace"]
        members = set(workspace["members"])
        dependencies = workspace["dependencies"]
        self.assertEqual(members, {"apps/*", "packages/*"})
        owner = dependencies["decodex-database"]["path"]
        self.assertEqual(owner, "packages/decodex-database")
        self.assertEqual(toml(f"{owner}/Cargo.toml")["package"]["name"], "decodex-database")
        self.assertFalse((ROOT / owner / "transfer/Cargo.toml").exists())
        self.assertIn("bundled", dependencies["rusqlite"]["features"])

    def test_current_store_has_no_retired_storage_dependency(self) -> None:
        runtime = toml("packages/decodex-runtime/Cargo.toml")
        dependencies = runtime["dependencies"]
        self.assertIn("decodex-database", dependencies)
        self.assertNotIn("redb", dependencies)
        self.assertNotIn("redb", toml("Cargo.toml")["workspace"]["dependencies"])

    def test_clients_use_the_protocol_for_the_product_store(self) -> None:
        desktop = toml("apps/decodex-client/Cargo.toml")["dependencies"]
        self.assertIn("decodex-protocol", desktop)
        self.assertNotIn("decodex-database", desktop)
        self.assertNotIn("rusqlite", desktop)
        self.assertNotIn("redb", desktop)
        cli_dependencies = toml("apps/decodex-cli/Cargo.toml")["dependencies"]
        self.assertIn("decodex-protocol", cli_dependencies)
        self.assertIn("decodex-runtime", cli_dependencies)
        self.assertNotIn("decodex-database", cli_dependencies)
        self.assertNotIn("rusqlite", cli_dependencies)
        self.assertNotIn("redb", cli_dependencies)

    def test_desktop_has_one_foreground_app_bundle(self) -> None:
        client = "apps/decodex-client"
        manifest = toml(f"{client}/Cargo.toml")
        self.assertIn("nsh-platform-macos", manifest["dependencies"])
        bundles = list(ROOT.glob("apps/*/packaging/Info.plist"))
        self.assertEqual(bundles, [ROOT / client / "packaging/Info.plist"])
        with bundles[0].open("rb") as source:
            info = plistlib.load(source)
        self.assertEqual(info["CFBundleIdentifier"], "box.acg.decodex")
        self.assertEqual(info["CFBundleExecutable"], manifest["package"]["name"])
        self.assertFalse(info.get("LSBackgroundOnly", False))
        self.assertFalse(info.get("LSUIElement", False))

    def test_shared_auth_observation_must_not_terminate_other_apps(self) -> None:
        coordinator = read("packages/decodex-runtime/src/shared_auth_coordinator.rs")
        for forbidden in ("std::process::Command", "libc::kill", "SIGTERM", "SIGKILL"):
            with self.subTest(forbidden=forbidden):
                self.assertNotIn(forbidden, coordinator)


if __name__ == "__main__":
    unittest.main()
