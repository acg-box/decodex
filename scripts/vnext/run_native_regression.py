#!/usr/bin/env python3
"""Run one native fixture with a temporary HOME and the exact prepared runtime.

Use one HOME-owning fixture per invocation. Existing DECODEX_TEST_* mode flags
are passed to the fixture. --desktop explicitly launches an existing build in
the temporary profile. No application is installed or published.
"""

from __future__ import annotations

import argparse
import os
from pathlib import Path
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[2]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runtime", required=True, type=Path)
    parser.add_argument("--filter", help="One exact Nextest fixture selector")
    parser.add_argument("--lock", type=Path, help="Explicit candidate lock for isolated component verification")
    parser.add_argument("--desktop", type=Path, help="Existing desktop executable for an isolated rehearsal")
    parser.add_argument("--provider-recovery", action="store_true", help="Rehearse the provider mismatch and fork flow")
    parser.add_argument(
        "--owned-home", action="store_true",
        help="Place the disposable profile under the OS home for tests that start without a working folder",
    )
    args = parser.parse_args()
    runtime = args.runtime.resolve(strict=True)
    selector = args.filter
    if args.provider_recovery:
        if not args.desktop or selector:
            parser.error("--provider-recovery requires --desktop and selects its own fixture")
        selector = "test(=account_launch::agent_process::native_tests::cold_settings::recap_socket::installed_recap_public_socket_preserves_parent_and_exact_request_identity)"
    if not selector:
        parser.error("Specify --filter or --provider-recovery")
    environment = os.environ.copy()
    environment["CARGO_HOME"] = environment.get("CARGO_HOME", str(Path.home() / ".cargo"))
    environment["RUSTUP_HOME"] = environment.get("RUSTUP_HOME", str(Path.home() / ".rustup"))
    for key in ("CODEX_HOME", "CODEX_SQLITE_HOME", "CODEX_LOG_DIR"):
        environment.pop(key, None)

    # The native process verifies the working directory against the OS account,
    # independent of HOME. A new Assistant starts in the disposable profile itself.
    # Other fixtures use the shorter path for Darwin local sockets.
    parent = Path.home() if args.owned_home else Path("/tmp")
    with tempfile.TemporaryDirectory(prefix=".dx-native-" if args.owned_home else "dx-native-", dir=parent) as directory:
        fixture = Path(directory).resolve()
        (fixture / ".decodex-recap-fixture").write_text("isolated-recap\n")
        (fixture / ".decodex-cold-settings-fixture").write_text("isolated-native-settings\n")
        (fixture / ".decodex-startup-config-fixture").write_text("isolated-native\n")
        binary = str(runtime / "CodexCLI.app/Contents/MacOS/codex")
        environment.update(
            HOME=str(fixture),
            DECODEX_TEST_ACCOUNT_HOME=str(fixture),
            DECODEX_TEST_CODEX_BINARY=binary,
            DECODEX_NATIVE_BINARY=binary,
            DECODEX_TEST_CODEX_EXEC_SERVER=str(runtime / "bin/codex-exec-server"),
            DECODEX_CODEX_DEVELOPMENT_RUNTIME=str(runtime),
        )
        preparation = environment | {"CODEX_HOME": str(fixture / "preparation-native-home")}
        if args.lock:
            # All fixture modes resolve the runtime through the default store in
            # their isolated HOME. Let the component owner select its path.
            command = ["cargo", "+stable", "run", "--locked", "--quiet", "-p", "decodex-components", "--", "import-dev", str(args.lock.resolve(strict=True)), str(runtime)]
        else:
            command = ["cargo", "+stable", "make", "prepare-codex"]
        result = subprocess.run(command, cwd=ROOT, env=preparation, check=False)
        if result.returncode:
            return result.returncode
        # The native CLI can refresh its plugin catalog on startup. Keep remote
        # Git helpers out of account teardown and allow local fixture repositories.
        (fixture / ".gitconfig").write_text('[protocol]\n\tallow = never\n[protocol "file"]\n\tallow = always\n')
        if args.desktop:
            environment["DECODEX_TEST_DESKTOP_APP"] = str(args.desktop.resolve(strict=True))
        if args.provider_recovery:
            environment["DECODEX_TEST_PROVIDER_RECOVERY"] = "1"
            print("Isolated provider rehearsal: quit the rehearsal app to finish and remove its temporary profile.", flush=True)
        return subprocess.run(
            [
                "cargo", "+stable", "nextest", "run", "--locked", "-p", "decodex-runtime",
                "--lib", "--all-features", "--run-ignored", "only", "-E", selector,
                "--test-threads", "1", "--no-fail-fast",
            ],
            cwd=ROOT,
            env=environment,
            check=False,
        ).returncode


if __name__ == "__main__":
    raise SystemExit(main())
