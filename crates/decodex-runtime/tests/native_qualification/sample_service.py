"""Qualify sampling through the public service with the pinned official Codex CLI."""

import os
from pathlib import Path
import subprocess
import sys


if __name__ == "__main__":
    root = Path(__file__).resolve().parents[4]
    env = {k: v for k, v in os.environ.items() if not k.startswith("DECODEX_TEST_")}
    env["DECODEX_TEST_NATIVE_SAMPLE"] = "1"
    sys.exit(subprocess.call(
        [sys.executable, "-B", str(root / "scripts/vnext/run_native_regression.py"),
         "--filter", "test(installed_recap_public_socket_preserves_parent_and_exact_request_identity)",
         *sys.argv[1:]],
        cwd=root, env=env,
    ))
