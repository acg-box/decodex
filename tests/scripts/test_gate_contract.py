"""Regression tests for the repository validation task graph."""

from pathlib import Path
import importlib.util
import re
import subprocess
import tempfile
import tomllib
import unittest


REPO_ROOT = Path(__file__).resolve().parents[2]
FORMATTER_TOOLCHAIN = "nightly"


class GateContractTests(unittest.TestCase):
    """Keep the blocking validation graph small and explicit."""

    @classmethod
    def setUpClass(cls) -> None:
        with (REPO_ROOT / "Makefile.toml").open("rb") as source:
            document = tomllib.load(source)
        cls.tasks = document["tasks"]
        spec = importlib.util.spec_from_file_location(
            "decodex_local_database_gate",
            REPO_ROOT / "scripts/vnext/local_database_gate.py",
        )
        if spec is None or spec.loader is None:
            raise RuntimeError("local database gate module is unavailable")
        cls.database_gate = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(cls.database_gate)

    def test_rust_format_tasks_use_the_nightly_channel(self) -> None:
        self.assertEqual(self.tasks["fmt-rust"]["command"], "rustup")
        self.assertEqual(
            self.tasks["fmt-rust"]["args"],
            ["run", FORMATTER_TOOLCHAIN, "cargo", "fmt", "--all"],
        )
        self.assertEqual(self.tasks["fmt-rust-sandboxed"]["args"], ["--all"])

    def test_lint_applies_clippy_and_style_fixes(self) -> None:
        path = REPO_ROOT / "scripts/lint_rust_workspace.py"
        spec = importlib.util.spec_from_file_location("lint_rust_workspace", path)
        self.assertIsNotNone(spec)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        self.assertEqual(module.HEADLESS_EXCLUDED_PACKAGE, "decodex-client")
        command = module.clippy_command("decodex-runtime")
        for flag in ("--fix", "--allow-dirty", "--locked", "--all-targets", "--all-features"):
            self.assertIn(flag, command)
        self.assertEqual(command[-2:], ["-D", "warnings"])
        self.assertIn("lint-vstyle", self.tasks["lint"]["dependencies"])
        self.assertIn("tune", self.tasks["lint-vstyle"]["args"])

    def test_toml_formatter_preserves_private_runtime_files(self) -> None:
        private_paths = [
            ".agent/automations/radar/cache/evidence.toml",
            ".decodex/config.toml",
            ".decodex-run-activity/state.toml",
            ".decodex-run-control/state.toml",
            ".codex/automations/task/automation.toml",
            "target/metadata.toml",
        ]
        original = "z=1\na=2\n"
        with tempfile.TemporaryDirectory(prefix="decodex-format-scope-") as directory:
            root = Path(directory)
            subprocess.run(["git", "init", "-q", str(root)], check=True, capture_output=True)
            (root / ".gitignore").write_text((REPO_ROOT / ".gitignore").read_text())
            for name in ["public.toml", *private_paths]:
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(original)
            result = subprocess.run(
                ["taplo", "fmt", "--config", str(REPO_ROOT / ".taplo.toml")],
                cwd=root, capture_output=True, text=True, timeout=10,
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertNotEqual((root / "public.toml").read_text(), original)
            for name in private_paths:
                with self.subTest(path=name):
                    self.assertEqual((root / name).read_text(), original)

    def test_local_checks_keep_the_lock_check_and_separate_installation(self) -> None:
        self.assertNotIn("audit-node", self.tasks["check"]["dependencies"])
        for task in ("build-node", "typecheck", "prepare-node"):
            self.assertIn("audit-node-lock", self.tasks[task]["dependencies"])
        self.assertEqual(self.tasks["check-full"]["dependencies"], ["audit-node", "check"])
        self.assertIn("audit-node", self.tasks["check-automations"]["dependencies"])

    def test_active_rust_toolchain_remains_stable(self) -> None:
        with (REPO_ROOT / "rust-toolchain.toml").open("rb") as source:
            toolchain = tomllib.load(source)["toolchain"]
        self.assertEqual(toolchain["channel"], "stable")

    def test_direct_cargo_validation_tasks_use_the_lockfile(self) -> None:
        for task_name in (
            "check-rust",
            "check-rust-headless",
            "lint-vstyle",
            "test-rust",
            "test-rust-headless",
        ):
            with self.subTest(task=task_name):
                task = self.tasks[task_name]
                self.assertEqual(task["command"], "cargo")
                self.assertIn("--locked", task["args"])

    def test_only_headless_validation_excludes_the_macos_client(self) -> None:
        for name in ("check-rust", "test-rust"):
            with self.subTest(task=name):
                arguments = self.tasks[name]["args"]
                self.assertTrue({"--workspace", "--all-targets"}.issubset(arguments))
                self.assertNotIn("--exclude", arguments)
                self.assertEqual(
                    self.tasks[f"{name}-headless"]["args"],
                    [*arguments, "--exclude", "decodex-client"],
                )

    def test_blocking_test_aggregates_include_the_local_database_gate(self) -> None:
        for task_name in ("test", "test-sandboxed", "test-headless", "test-headless-sandboxed"):
            with self.subTest(task=task_name):
                dependencies = self.tasks[task_name]["dependencies"]
                self.assertIn("test-local-database", dependencies)
                self.assertIn("test-vnext-architecture", dependencies)

    def test_local_database_task_is_the_canonical_schema_gate(self) -> None:
        self.assertNotIn("test-vnext-latest-schema", self.tasks)
        self.assertEqual(
            self.tasks["test-local-database"],
            {
                "command": "python3",
                "args": ["scripts/vnext/local_database_gate.py"],
            },
        )
        self.assertFalse((REPO_ROOT / "scripts/vnext/latest_schema_gate.py").exists())

    def test_database_gate_contract_is_current(self) -> None:
        self.database_gate.validate_repository_contract()
        self.assertEqual(self.database_gate.APPLICATION_ID, 0x4443_5831)
        self.assertIn("provider_attempts", self.database_gate.REQUIRED_TABLES)
        self.assertIn("account_credentials", self.database_gate.REQUIRED_TABLES)

    def test_database_gate_uses_the_current_schema_owner(self) -> None:
        source = (REPO_ROOT / "packages/decodex-database/src/schema.rs").read_text()
        version = re.search(r"CURRENT_SCHEMA_VERSION: i64 = (\d+)", source)
        self.assertIsNotNone(version)
        self.assertEqual(self.database_gate.SCHEMA_VERSION, int(version[1]))
        self.assertIn('include_str!("../schema.sql")', source)
        self.assertEqual(self.database_gate.SCHEMA_PATH, REPO_ROOT / "packages/decodex-database/schema.sql")
        self.assertFalse((REPO_ROOT / "packages/decodex-database/migrations").exists())


if __name__ == "__main__":
    unittest.main()
