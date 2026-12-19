"""Exercise the local app installer without touching a real app or account."""

from __future__ import annotations

import os
import plistlib
import signal
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from contextlib import closing
from pathlib import Path
from unittest.mock import patch

from scripts.macos import install_decodex_app as installer


class ServiceTests(unittest.TestCase):
    def test_peer_can_exit_between_the_socket_and_process_checks(self) -> None:
        with patch.object(installer.socket, "socket") as socket, patch.object(
            installer.subprocess, "run"
        ) as ps:
            socket.return_value.__enter__.return_value.getsockopt.return_value = 123
            ps.return_value = subprocess.CompletedProcess([], 1, "", "")
            with patch.object(os, "kill", side_effect=ProcessLookupError):
                self.assertIsNone(installer.service_pid())
            with patch.object(os, "kill", return_value=None):
                with self.assertRaises(installer.InstallError):
                    installer.service_pid()
            ps.return_value = subprocess.CompletedProcess([], 0, f"{os.getuid()} /other\n", "")
            with self.assertRaises(installer.InstallError):
                installer.service_pid()
            ps.return_value.stdout = f"  {os.getuid()} {installer.APP_HELPER}\n"
            self.assertEqual(installer.service_pid(), 123)

    def test_service_exit_during_signal_is_success(self) -> None:
        with patch.object(installer, "service_pid", side_effect=[123, 123, 123, None]), \
                patch.object(installer, "desktop", return_value=False), \
                patch.object(installer, "require_idle"), \
                patch.object(os, "kill", side_effect=ProcessLookupError) as kill:
            installer.stop()
            self.assertEqual(kill.call_args_list[0].args, (123, signal.SIGTERM))

    def test_quit_refusal_never_stops_the_service(self) -> None:
        with patch.object(installer, "service_pid", return_value=123), \
                patch.object(installer, "require_idle"), \
                patch.object(subprocess, "check_output", return_value="refused"), \
                patch.object(os, "kill") as kill:
            with self.assertRaisesRegex(installer.InstallError, "could not quit"):
                installer.stop()
            kill.assert_not_called()

    def test_work_that_starts_while_saving_drafts_prevents_shutdown(self) -> None:
        with patch.object(installer, "service_pid", return_value=123), \
                patch.object(installer, "desktop", side_effect=[True, False]), \
                patch.object(installer, "require_idle", side_effect=[None, installer.InstallError("busy")]), \
                patch.object(os, "kill") as kill:
            with self.assertRaisesRegex(installer.InstallError, "busy"):
                installer.stop()
            kill.assert_not_called()

    def test_missing_state_and_active_or_uncertain_work_block_installation(self) -> None:
        with tempfile.TemporaryDirectory() as path, patch.object(installer, "SERVER", Path(path)):
            file = Path(path) / "decodex.sqlite3"
            with self.assertRaises(installer.InstallError):
                installer.require_idle()
            self.assertFalse(file.exists())
            with closing(sqlite3.connect(file, isolation_level=None)) as db:
                db.executescript("""
                    CREATE TABLE agent_work_items(dispatch_state TEXT, active_turn_id TEXT);
                    CREATE TABLE turns(status TEXT);
                    INSERT INTO turns VALUES ('completed');
                    INSERT INTO agent_work_items VALUES ('idle', NULL);
                """)
                installer.require_idle()
                for state in ("dispatching", "running", "unknown"):
                    db.execute("UPDATE agent_work_items SET dispatch_state = ?", (state,))
                    with self.assertRaises(installer.InstallError):
                        installer.require_idle()
                db.execute("UPDATE agent_work_items SET dispatch_state = 'idle'")
                db.execute("UPDATE turns SET status = 'active'")
                with self.assertRaises(installer.InstallError):
                    installer.require_idle()


@unittest.skipUnless(sys.platform == "darwin", "Use the native macOS directory swap")
class AppInstallTests(unittest.TestCase):
    def setUp(self) -> None:
        self.home = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.app = self.home / "Decodex.app"
        self.cli = self.home / "bin/decodex"
        self.helper = self.app / "Contents/Helpers/decodex"
        self.enterContext(patch.multiple(
            installer, APP=self.app, APP_HELPER=self.helper, CLI=self.cli,
            STANDALONE=self.home / "standalone.plist", SERVER=self.home / "server",
        ))
        self.enterContext(patch.object(os, "geteuid", return_value=501))
        self.service = self.enterContext(patch.object(installer, "service_pid", return_value=None))
        self.enterContext(patch.object(installer, "desktop", return_value=False))
        self.enterContext(patch.object(installer, "ready", return_value=True))
        self.stop = self.enterContext(patch.object(installer, "stop"))
        self.run = self.enterContext(patch.object(subprocess, "run", side_effect=self.command))
        self.enterContext(patch("builtins.print"))

    def bundle(self, app: Path, version: bytes) -> None:
        contents = app / "Contents"
        contents.mkdir(parents=True)
        (contents / "Info.plist").write_bytes(plistlib.dumps({"CFBundleIdentifier": "box.acg.decodex"}))
        helper = contents / "Helpers/decodex"
        helper.parent.mkdir()
        helper.write_bytes(version)
        helper.chmod(0o755)

    def command(self, args, **kwargs) -> None:
        if args[0] == "scripts/macos/stage_decodex_app.sh":
            folder = Path(kwargs["env"]["DECODEX_APP_STAGE_DIR"])
            self.assertEqual(folder.parent, self.home)
            self.bundle(folder / self.app.name, b"new")
        elif args[0] == "/usr/bin/open":
            self.assertEqual(args[1], str(self.app))
        else:
            self.assertEqual(args, ["cargo", "+stable", "make", "prepare-codex"])

    def test_first_install_and_update_keep_the_bundled_cli(self) -> None:
        installer.install()
        self.assertEqual(self.cli.readlink(), self.helper)
        self.helper.write_bytes(b"old")
        installer.install()
        self.assertEqual(self.cli.read_bytes(), b"new")
        self.assertEqual(self.stop.call_count, 2)
        self.assertFalse(list(self.home.glob(".decodex-*")))

    def test_standalone_or_foreign_destination_is_left_alone(self) -> None:
        self.cli.parent.mkdir()
        self.cli.write_bytes(b"standalone")
        with self.assertRaises(installer.InstallError):
            installer.install()
        self.assertEqual(self.cli.read_bytes(), b"standalone")
        self.cli.unlink()
        self.app.symlink_to(self.home / "other")
        with self.assertRaises(installer.InstallError):
            installer.install()
        self.run.assert_not_called()

    def test_build_failure_keeps_the_running_app(self) -> None:
        self.bundle(self.app, b"old")
        self.run.side_effect = subprocess.CalledProcessError(1, "prepare")
        with self.assertRaises(subprocess.CalledProcessError):
            installer.install()
        self.stop.assert_not_called()
        self.assertEqual(self.helper.read_bytes(), b"old")

    def test_unknown_activity_blocks_the_build_before_quit(self) -> None:
        self.service.return_value = 123
        with self.assertRaisesRegex(installer.InstallError, "Cannot verify"):
            installer.install()
        self.run.assert_not_called()
        self.stop.assert_not_called()

    def test_failed_start_restores_previous_app_and_cli(self) -> None:
        self.bundle(self.app, b"old")
        installer.install_symlink(self.cli, self.helper)
        with patch.object(installer, "ready", side_effect=installer.InstallError("failed start")):
            with self.assertRaisesRegex(installer.InstallError, "failed start"):
                installer.install()
        self.assertEqual(self.cli.read_bytes(), b"old")
        self.assertFalse(list(self.home.glob(".decodex-*")))

    def test_unsafe_rollback_preserves_both_bundles(self) -> None:
        self.bundle(self.app, b"old")
        self.stop.side_effect = [None, installer.InstallError("busy")]
        with patch.object(installer, "ready", side_effect=installer.InstallError("failed start")):
            with self.assertRaisesRegex(installer.InstallError, "busy"):
                installer.install()
        backup, = self.home.glob(".decodex-*/Decodex.app/Contents/Helpers/decodex")
        self.assertEqual(backup.read_bytes(), b"old")
        self.assertEqual(self.helper.read_bytes(), b"new")
