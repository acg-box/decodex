"""Exercise release gates with a local Git repository and fake GitHub responses."""

import contextlib
import io
import json
import os
import plistlib
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
from zipfile import ZipFile, ZipInfo

import release
from assets import CHECKSUM, FILES, ZIP, digest, verify_assets
from release import API, DIST, publish, release_state
from source import BINARIES, PLIST, REMOTE, REPO, check_git, check_versions, git, version

TAG = "v1.2.3"


class ReleaseFixture(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(temp.name)
        env = patch.dict(os.environ, {
            "GITHUB_REPOSITORY": REPO, "GITHUB_REF": "refs/tags/" + TAG,
            "GITHUB_EVENT_NAME": "push", "GIT_CONFIG_GLOBAL": os.devnull,
            "GIT_CONFIG_NOSYSTEM": "1", "PATH": os.environ["PATH"],
        }, clear=True)
        env.start()
        self.addCleanup(env.stop)


class SourceTests(ReleaseFixture):
    def test_tag_must_name_main_commit_and_stay_unchanged(self):
        git("init", "-q", "-b", "main")
        git("config", "user.name", "Fixture")
        git("config", "user.email", "test@example.org")
        git("commit", "-q", "--allow-empty", "-m", "Test version")
        git("init", "-q", "--bare", "origin.git")
        git("remote", "add", "origin", str(Path("origin.git").resolve()))
        git("push", "-q", "origin", "main")
        git("tag", "-a", TAG, "-m", "Test tag")
        os.environ["GITHUB_SHA"] = git("rev-parse", "HEAD")
        with self.assertRaisesRegex(ValueError, "origin"):
            check_git(TAG)

        # Substitute only the name. Fetch, ancestry and all tag checks use real Git.
        def local_git(*args):
            return REMOTE if args[0] == "remote" else git(*args)

        with patch("source.git", local_git):
            oid, _ = check_git(TAG, before_push=True)
            git("push", "-q", "origin", "refs/tags/" + TAG)
            self.assertEqual(check_git(TAG)[0], oid)
            with self.assertRaisesRegex(ValueError, "already exists"):
                check_git(TAG, before_push=True)
            with patch.dict(os.environ, DECODEX_TAG_OID="e" * 40), self.assertRaises(ValueError):
                check_git(TAG)
            with patch.dict(os.environ, GITHUB_SHA="b" * 40), self.assertRaises(ValueError):
                check_git(TAG)
            git("tag", "v1.2.4")
            with self.assertRaisesRegex(ValueError, "git tag -a"):
                check_git("v1.2.4", before_push=True)
            git("commit", "-q", "--allow-empty", "-m", "Unmerged change")
            git("tag", "-a", "v1.2.5", "-m", "Unmerged tag")
            with self.assertRaises(subprocess.CalledProcessError):
                check_git("v1.2.5", before_push=True)

    def test_stable_versions_advance_for_new_releases_only(self):
        for tag in ("1.2.3", "v01.2.3", "v1.2.3-beta", "v1.2.3.4"):
            with self.assertRaises(ValueError):
                version(tag)
        public = {"tag_name": TAG, "prerelease": False, "draft": False}
        newer = dict(public, tag_name="v1.10.0")
        self.assertIsNone(release_state(TAG, ["v1.2.2"], []))
        self.assertEqual(release_state(TAG, ["v1.10.0"], [public, newer]), public)
        for tags, releases in ((["v1.10.0"], []), ([], [newer]), ([], [public, public])):
            with self.assertRaises(ValueError):
                release_state(TAG, tags, releases)


class PublicationTests(ReleaseFixture):
    # Only the publication checks need an app and a release directory.
    def setUp(self):
        super().setUp()
        PLIST.parent.mkdir(parents=True)
        PLIST.write_bytes(plistlib.dumps({
            "CFBundleExecutable": "decodex-client", "CFBundleIdentifier": "box.acg.decodex",
            "CFBundlePackageType": "APPL", "CFBundleShortVersionString": TAG[1:],
            "CFBundleVersion": "8", "LSMinimumSystemVersion": "27.0",
        }))
        DIST.mkdir()
        with ZipFile(DIST / ZIP, "w") as archive:
            archive.writestr("Decodex.app/Contents/Info.plist", PLIST.read_bytes())
            for name in BINARIES:
                exe = ZipInfo("Decodex.app/Contents/" + name)
                exe.external_attr = 0o100755 << 16
                archive.writestr(exe, bytes.fromhex("cffaedfe0c000001"))
            link = ZipInfo("Decodex.app/Contents/Frameworks/Sparkle.framework/Versions/Current")
            link.external_attr = 0o120755 << 16
            archive.writestr(link, "B")
            archive.writestr("Decodex.app/Contents/_CodeSignature/CodeResources", b"fixture")
        verify_assets(DIST, TAG, create_checksum=True)

    @unittest.skipIf(sys.version_info < (3, 11), "Source validation runs on Linux with Python 3.11+")
    def test_versions_must_match_the_tag_and_archive(self):
        Path("apps/decodex-client").mkdir(parents=True, exist_ok=True)
        Path("apps/decodex-client/Cargo.toml").write_text('[package]\nversion.workspace = true\n')
        Path("Cargo.toml").write_text('[workspace.package]\nversion = "1.2.3"\n')
        Path("Cargo.lock").write_text('[[package]]\nname = "decodex-client"\nversion = "1.2.3"\n')
        check_versions(TAG)
        with self.assertRaisesRegex(ValueError, "Cargo version"):
            check_versions("v1.2.4")
        Path("Cargo.lock").write_text('[[package]]\nname = "decodex-client"\nversion = "1.2.4"\n')
        with self.assertRaisesRegex(ValueError, "Cargo version"):
            check_versions(TAG)
        PLIST.write_bytes(plistlib.dumps({"CFBundleVersion": "9"}))
        with self.assertRaisesRegex(ValueError, "Build number"):
            verify_assets(DIST, TAG)

    def test_reject_escaping_framework_link(self):
        with ZipFile(DIST / ZIP, "a") as archive:
            link = ZipInfo("Decodex.app/Contents/Frameworks/Sparkle.framework/Resources")
            link.external_attr = 0o120755 << 16
            archive.writestr(link, "../../../../outside")
        with self.assertRaisesRegex(ValueError, "framework link"):
            verify_assets(DIST, TAG)

    def test_wrong_event_cannot_publish(self):
        with patch("sys.argv", ["release.py", "--publish"]), patch("release.gh") as api:
            with self.assertRaisesRegex(ValueError, "release job"):
                release.main()
            api.assert_not_called()

    def test_bad_archives_and_checksums_do_not_reach_github(self):
        with patch("release.gh") as api:
            (DIST / CHECKSUM).write_text("wrong")
            with self.assertRaisesRegex(ValueError, "checksum"):
                publish(TAG)
            with ZipFile(DIST / ZIP, "a") as archive:
                archive.writestr("Decodex.app/../escape", b"x")
            with self.assertRaisesRegex(ValueError, "Unsafe"):
                publish(TAG)
            api.assert_not_called()

    def test_draft_verification_recovery_and_read_only_replay(self):
        state = {"tag_name": TAG, "draft": True, "prerelease": False, "assets": [], "id": 10}
        calls = []
        releases = []

        def api(*args):
            if args[0] == "release":
                calls.append(args[1])
                if args[1] == "create":
                    self.assertIn("--draft", args)
                    state.update(author={"login": "github-actions[bot]"}, body=args[args.index("--notes") + 1])
                    releases.append(state)
                else:
                    self.assertEqual(args[1], "upload")
                    self.assertTrue(state["draft"])
                    state["assets"] = [{
                        "name": name, "id": i, "size": (DIST / name).stat().st_size,
                        "digest": "sha256:" + digest(DIST / name), "state": "uploaded",
                        "browser_download_url": f"{REMOTE}/releases/download/{TAG}/{name}",
                    } for i, name in enumerate(FILES)]
                return b""
            if "PATCH" in args:
                calls.append("publish")
                state["draft"] = False
                raise subprocess.CalledProcessError(1, "lost response")
            return json.dumps([releases] if "--paginate" in args else state).encode()

        def download(cmd, stdout, check):
            self.assertIn(API + "/assets/", cmd[2])
            stdout.write(b"broken" if broken else (DIST / FILES[int(cmd[2].split("/")[-1])]).read_bytes())

        with patch("release.gh", api), patch("release.check_git", return_value=("oid", [TAG])), \
                patch("release.git", return_value="sha"), patch("release.check_versions"), \
                patch("release.subprocess.run", download), contextlib.redirect_stdout(io.StringIO()):
            broken = True
            with self.assertRaisesRegex(ValueError, "mismatch"):
                publish(TAG)
            self.assertTrue(state["draft"])
            broken = False
            for key, value in (("author", {"login": "maintainer"}), ("body", "Different release")):
                with patch.dict(state, {key: value}), self.assertRaisesRegex(ValueError, "Cannot reuse"):
                    publish(TAG)
            publish(TAG)
            publish(TAG)
            self.assertEqual(calls, ["create", "upload", "upload", "publish"])
