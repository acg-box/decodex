"""Keep all native test clients on the requested runtime and private home."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

from scripts.vnext import run_native_regression as runner


class NativeRegressionTests(unittest.TestCase):
    def test_runner_pairs_the_cli_and_executor_and_removes_the_temporary_home(self):
        parent = {
            key: "/unused/other"
            for key in (
                "CODEX_HOME", "CODEX_SQLITE_HOME", "CODEX_LOG_DIR", "DECODEX_NATIVE_BINARY", "CODEX_ACCESS_TOKEN",
                "DECODEX_TEST_CODEX_BINARY", "DECODEX_TEST_CODEX_EXEC_SERVER",
            )
        }
        with tempfile.TemporaryDirectory() as directory:
            runtime = Path(directory).resolve()
            lock = runtime / "candidate.json"
            lock.touch()
            binary = runtime / "CodexCLI.app/Contents/MacOS/codex"
            argv = ["run_native_regression", "--lock", str(lock), "--filter", "test(example)"]
            with (
                mock.patch.dict(os.environ, parent),
                mock.patch.object(sys, "argv", argv),
                mock.patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 0, stdout=f"{binary}\n")) as run,
            ):
                self.assertEqual(runner.main(), 0)
            prepare, test = run.call_args_list
            env = test.kwargs["env"]
            self.assertEqual(prepare.args[0][-2:], ["prepare", str(lock)])
            self.assertEqual(env["DECODEX_RUNTIME_LOCK_PATH"], str(lock))
            home = Path(env["HOME"])
            self.assertEqual(Path(prepare.kwargs["env"]["CODEX_HOME"]).parent, home)
            self.assertEqual(home, Path(env["DECODEX_TEST_ACCOUNT_HOME"]))
            self.assertFalse(home.exists())
            for key in ("CODEX_HOME", "CODEX_SQLITE_HOME", "CODEX_LOG_DIR", "CODEX_ACCESS_TOKEN"):
                self.assertNotIn(key, env)
            for key in ("DECODEX_TEST_CODEX_BINARY", "DECODEX_NATIVE_BINARY"):
                self.assertEqual(Path(env[key]), runtime / "CodexCLI.app/Contents/MacOS/codex")
            self.assertEqual(Path(env["DECODEX_TEST_CODEX_EXEC_SERVER"]), runtime / "bin/codex-exec-server")
