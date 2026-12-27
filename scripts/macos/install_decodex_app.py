"""Install the daily app with its pinned official Codex package for the current macOS user."""

from __future__ import annotations

import ctypes
import json
import os
import shutil
import signal
import socket
import sqlite3
import subprocess
import sys
import tempfile
import time
from contextlib import closing
from pathlib import Path

from .install_decodex_app_cli import APP_HELPER, InstallError, install_symlink
from .install_decodex_local_service import LAUNCH_AGENT_LABEL, service_foundation_is_ready
from .verify_decodex_bundle_contracts import ContractError, read_app_info

APP = APP_HELPER.parents[2]
CLI = Path.home() / ".local/bin/decodex"
STANDALONE = Path.home() / "Library/LaunchAgents" / f"{LAUNCH_AGENT_LABEL}.plist"
SERVER = Path.home() / ".decodex/server"
ROOT = Path(__file__).resolve().parents[2]


def service_pid() -> int | None:
    """Only the installed helper that owns this user's local endpoint may be stopped."""
    try:
        with socket.socket(socket.AF_UNIX) as client:
            client.settimeout(2)
            client.connect(str(SERVER / "decodex.sock"))
            pid = client.getsockopt(0, 2)  # macOS SOL_LOCAL, LOCAL_PEERPID
    except (FileNotFoundError, ConnectionRefusedError):
        return None

    if pid <= 1:
        raise InstallError("Cannot identify the local service.")
    process = subprocess.run(
        ["/bin/ps", "-ww", "-p", str(pid), "-o", "uid=,comm="],
        capture_output=True, text=True, timeout=5,
    )
    if process.returncode:
        if process.returncode == 1 and exited(pid):
            return None  # The service exited between the socket and process checks.
        raise InstallError("Cannot verify the local service process. Retry the installation.")
    if process.stdout.strip().split(maxsplit=1) != [str(os.getuid()), str(APP_HELPER)]:
        raise InstallError("Another service owns the local endpoint. Stop it before installing.")
    return pid


def require_idle() -> None:
    # Check both Agent dispatches and ordinary turns without reading any messages.
    uri = (SERVER / "decodex.sqlite3").as_uri() + "?mode=ro"
    try:
        with closing(sqlite3.connect(uri, uri=True, timeout=3)) as db:
            (busy,) = db.execute("""
                SELECT EXISTS(SELECT 1 FROM agent_work_items
                              WHERE dispatch_state != 'idle' OR active_turn_id IS NOT NULL)
                    OR EXISTS(SELECT 1 FROM turns WHERE status = 'active')
            """).fetchone()
    except sqlite3.Error as error:
        raise InstallError("Cannot verify that Decodex is idle. Check the service and retry.") from error
    if busy:
        raise InstallError("Work is still active or unconfirmed. Let it finish, then retry.")


def desktop(quit_app: bool = False) -> bool:
    # A normal AppKit quit lets Decodex save drafts and cancel termination if needed.
    script = """
        ObjC.import('AppKit')
        function run(argv) {
            const apps = $.NSRunningApplication.runningApplicationsWithBundleIdentifier('box.acg.decodex')
            const app = ObjC.unwrap(apps).find(a => ObjC.unwrap(a.bundleURL.path) === argv[0])
            if (!app) return false
            if (argv[1] === 'quit' && !app.terminate && !app.terminated) return 'refused'
            return true
        }
    """
    action = "quit" if quit_app else "check"
    result = subprocess.check_output(
        ["/usr/bin/osascript", "-l", "JavaScript", "-e", script, str(APP), action],
        text=True, timeout=10,
    ).strip()
    if result == "refused":
        raise InstallError("Decodex could not quit. Check for unsaved drafts and retry.")
    if result not in ("true", "false"):
        raise InstallError("Cannot check whether Decodex is running.")
    return result == "true"


def wait_until(condition, seconds: int, message: str) -> None:
    deadline = time.monotonic() + seconds
    while not condition():
        if time.monotonic() >= deadline:
            raise InstallError(message)
        time.sleep(0.5)


def stop() -> None:
    if service_pid():
        require_idle()
    if desktop(quit_app=True):
        wait_until(lambda: not desktop(), 60, "Decodex did not quit. Check for unsaved drafts.")

    # The service can outlive the window. Recheck work after the draft save.
    pid = service_pid()
    if pid:
        require_idle()
        if service_pid() == pid:
            try:
                os.kill(pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            wait_until(lambda: exited(pid), 180, "The service is still stopping. Retry later.")
    if service_pid() or desktop():
        raise InstallError("Decodex restarted during installation. Retry when it is idle.")


def exited(pid: int) -> bool:
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return True
    return False


def ready() -> bool:
    if not desktop() or not service_pid():
        return False
    try:
        result = subprocess.run(
            [str(APP_HELPER), "--output", "json", "doctor"],
            capture_output=True, timeout=30,
        )
        return result.returncode in (0, 1) and service_foundation_is_ready(json.loads(result.stdout))
    except (subprocess.TimeoutExpired, json.JSONDecodeError):
        return False


def replace(staged: Path, existing: bool) -> None:
    # Stage beside the destination. macOS can then retain the previous app in one swap.
    rename = ctypes.CDLL(None, use_errno=True).renamex_np
    rename.argtypes = [ctypes.c_char_p, ctypes.c_char_p, ctypes.c_uint]
    flags = 0x02 if existing else 0x04  # RENAME_SWAP or RENAME_EXCL
    if rename(os.fsencode(staged), os.fsencode(APP), flags) != 0:
        raise OSError(ctypes.get_errno(), "Cannot replace Decodex.app")


def destination() -> int | None:
    if STANDALONE.exists() or (
        os.path.lexists(CLI) and (not CLI.is_symlink() or os.readlink(CLI) != str(APP_HELPER))
    ):
        raise InstallError("The CLI path or LaunchAgent is in use. Check the standalone installation.")
    if APP.is_symlink():
        raise InstallError("The app destination is a symbolic link.")
    if not APP.exists():
        return None
    info = read_app_info(APP / "Contents/Info.plist")
    if info.get("CFBundleIdentifier") != "box.acg.decodex":
        raise InstallError("Another app occupies the Decodex destination.")
    return APP.stat().st_ino


def install() -> None:
    if sys.platform != "darwin" or os.geteuid() == 0:
        raise InstallError("Run cargo make install as your normal macOS user.")
    original = destination()
    if service_pid():
        require_idle()

    print("Verifying the official Codex package…", flush=True)
    subprocess.run(["cargo", "+stable", "make", "prepare-codex"], cwd=ROOT, check=True)
    folder = Path(tempfile.mkdtemp(prefix=".decodex-", dir=APP.parent))
    staged = folder / APP.name
    installed = False

    def holds_original() -> bool:
        return original is not None and staged.exists() and staged.stat().st_ino == original

    try:
        print("Building and signing Decodex…", flush=True)
        env = dict(
            os.environ, DECODEX_APP_STAGE_DIR=str(folder), DECODEX_BUILD_CHANNEL="daily",
            DECODEX_RUNTIME_LOCK_PATH=str(ROOT / "codex-runtime.lock.json"),
        )
        subprocess.run(["scripts/macos/stage_decodex_app.sh"], env=env, cwd=ROOT, check=True)

        if destination() != original:
            raise InstallError("The installed app changed during the build. Retry the installation.")
        print("Checking for active work before restarting Decodex…", flush=True)
        was_running = desktop()
        try:
            stop()
            replace(staged, original is not None)
            print("Starting Decodex and checking the local service…", flush=True)
            subprocess.run(["/usr/bin/open", str(APP)], check=True)
            wait_until(ready, 120, "Decodex did not start correctly. Check Settings > Diagnostics.")
            install_symlink(CLI, APP_HELPER)
            installed = True
        except (Exception, KeyboardInterrupt):
            if holds_original():
                stop()
                replace(staged, True)
                print("Restored the previous Decodex app.", file=sys.stderr)
            if was_running and not desktop():
                subprocess.run(["/usr/bin/open", str(APP)], check=True)
            raise
    finally:
        if not installed and holds_original():
            print(f"The previous app is available at {staged}.", file=sys.stderr)
        else:
            shutil.rmtree(folder)
    print("Decodex is installed and running. The local service is ready.")


if __name__ == "__main__":
    try:
        install()
    except (InstallError, ContractError, OSError, subprocess.SubprocessError) as error:
        sys.exit(f"Installation failed. {error}")
