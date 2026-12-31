"""Exercise isolated release steps without Keychain, signing or network access."""

import json
import os
import plistlib
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import notarize
import sign
from assets import digest
from source import APP


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(temp.name)
        env = patch.dict(os.environ, {"GITHUB_REF_NAME": "v1.0.0", "DECODEX_COMMIT": "b" * 40},
                         clear=True)
        env.start()
        self.addCleanup(env.stop)
        binary = APP / "Contents/MacOS/decodex-client"
        binary.parent.mkdir(parents=True)
        binary.write_bytes(b"app")

    def test_signing_key_is_isolated_and_removed_even_on_failure(self):
        original = {"list-keychains": ["/a b", "/c"], "default-keychain": ["/c"]}
        state = original.copy()

        def security(action, *args):
            if action in state:
                if "-s" in args:
                    state[action] = list(args[3:])
                return "".join(f'    "{path}"\n' for path in state[action])
            if action == "create-keychain":
                Path(args[-1]).touch()
                state["list-keychains"] = [args[-1]]
            if action == "set-key-partition-list":
                self.assertEqual(state, {key: [args[-1]] for key in original})
            if action == "find-identity":
                return f'  1) {"A" * 40} "Developer ID Application: Example ({team})"\n'
            if action == "delete-keychain":
                self.assertEqual(state, original)
                Path(args[-1]).unlink()
            return ""

        for team, error in ((sign.TEAM, None), (sign.TEAM, "cancelled"), ("OTHER", "Expected one")):
            os.environ["ACG_MACOS_DEVELOPER_ID_APPLICATION_P12_BASE64"] = "dGVzdA=="
            os.environ["ACG_MACOS_DEVELOPER_ID_APPLICATION_P12_PASSWORD"] = "test"
            with self.subTest(team=team, error=error), patch("sign.security", side_effect=security) as keychain, \
                    patch("sign.run") as runner, patch("sign.verify_app"):
                if error:
                    runner.side_effect = SystemExit("cancelled")
                    with self.assertRaisesRegex(SystemExit, error):
                        sign.sign()
                else:
                    sign.sign()
                self.assertEqual(state, original)
                removed = [c.args[1] for c in keychain.call_args_list if c.args[0] == "delete-keychain"]
                self.assertEqual(len(removed), 1)
                self.assertFalse(Path(removed[0]).parent.exists())
                if team == sign.TEAM:
                    for call in runner.call_args_list:
                        args = call.args
                        self.assertEqual(args[args.index("--sign") + 1], "A" * 40)
                        self.assertIn("--timestamp", args)
                    self.assertFalse(any(k.startswith("ACG_MACOS_") for k in os.environ))
                    if not error:
                        self.assertEqual(runner.call_args.args[-1], APP)
                else:
                    runner.assert_not_called()

    @patch("sign.subprocess.run")
    def test_reject_unapproved_entitlements_or_platform(self, codesign):
        codesign.return_value.stderr = (
            f"Authority=Developer ID Application: Example\nTeamIdentifier={sign.TEAM}\nTimestamp=now\nruntime"
        )
        expected = {"com.apple.security.device.audio-input": True}
        extra = dict(expected, **{"com.apple.security.get-task-allow": True})
        for permissions, arch in ((extra, b"arm64"), (expected, b"x86_64")):
            returns = [b"", plistlib.dumps(permissions), b"platform MACOS minos 27.0", arch]
            with patch("sign.run", side_effect=returns), self.assertRaises(SystemExit):
                sign.verify_app(APP)

    def test_notarization_and_recovery(self):
        job = "4be7ee6e-c074-42cb-a659-a0be46f3c00c"
        actions = []
        checked = []
        credentials = {"ACG_MACOS_NOTARY_API_" + name: "test"
                       for name in ("KEY_ID", "ISSUER_ID", "PRIVATE_KEY_P8")}

        def runner(tool, *args, timeout=None):
            self.assertFalse(set(credentials) & set(os.environ))
            if tool == "/usr/bin/ditto" and args[0] == "-c":
                args[-1].write_bytes(b"signed" if args[-1] == notarize.UPLOAD else b"stapled")
            if args[0] == "notarytool":
                action = args[1]
                actions.append(action)
                self.assertIn("--key", args)
                if action == "wait":
                    self.assertEqual(json.loads(notarize.RECEIPT.read_text())["id"], job)
                    if failure == "timeout":
                        raise SystemExit("timeout")
                if action == "log":
                    sha = "bad" if failure == "digest" else digest(notarize.UPLOAD)
                    return json.dumps({"jobId": job, "status": "Accepted", "sha256": sha})
                status = "Invalid" if failure == action else "Accepted"
                return json.dumps({"id": job, "status": status})
            if tool == "/usr/sbin/spctl":
                checked.append(args[-1])
                if failure == "gatekeeper":
                    raise SystemExit("Gatekeeper error")

        with patch("notarize.run", side_effect=runner), patch("notarize.verify_app"), \
                patch("notarize.verify_zip") as check, patch("notarize.print"):
            for failure in ("timeout", "info", "wait", "digest", "gatekeeper"):
                os.environ.update(credentials)
                with self.assertRaises(SystemExit):
                    notarize.package(resume=failure != "timeout")
                self.assertFalse(notarize.ASSET.exists())
            os.environ.update(credentials)
            with self.assertRaisesRegex(SystemExit, "previous submission"):
                notarize.package()
            with patch.dict(os.environ, {**credentials, "DECODEX_COMMIT": "c" * 40}):
                with self.assertRaisesRegex(SystemExit, "does not match"):
                    notarize.package(resume=True)
            failure = None
            checked.clear()
            os.environ.update(credentials)
            notarize.package(resume=True)
            self.assertEqual(actions.count("submit"), 1)
            self.assertEqual(len(checked), 2)
            self.assertEqual(check.call_count, 1)
            self.assertEqual(notarize.ASSET.read_bytes(), b"stapled")
