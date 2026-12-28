"""Exercise LayerFS packaging without downloading or running helpers."""

import hashlib
import io
import tarfile
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from scripts.macos import stage_layerfs


class LayerFSStageTests(unittest.TestCase):
    def setUp(self) -> None:
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.cache = self.root / "build cache"
        self.download = self.enterContext(patch.object(stage_layerfs.subprocess, "check_output"))

    def test_stages_only_the_release_pair_and_notice_and_reuses_verified_bytes(self) -> None:
        archive = io.BytesIO()
        with tarfile.open(fileobj=archive, mode="w:gz") as package:
            for name in ("LICENSE", "bin/layerfs", "bin/layerfs-daemon", "skills/unused"):
                member = tarfile.TarInfo(f"./{name}")
                member.size = len(name)
                package.addfile(member, io.BytesIO(name.encode()))
        self.download.return_value = archive.getvalue()
        digest = hashlib.sha256(archive.getvalue()).hexdigest()
        with patch.dict(stage_layerfs.TARGETS, arm64=("aarch64", digest)):
            for build in ("daily", "release"):
                contents = self.root / build / "Decodex.app/Contents"
                stage_layerfs.stage("arm64", self.cache, contents)
                files = {str(path.relative_to(contents)) for path in contents.rglob("*") if path.is_file()}
                self.assertEqual(files, {
                    "Helpers/layerfs/layerfs", "Helpers/layerfs/layerfs-daemon",
                    "Resources/ThirdPartyNotices/layerfs-LICENSE.txt",
                })
                for name in ("layerfs", "layerfs-daemon"):
                    helper = contents / "Helpers/layerfs" / name
                    self.assertEqual(helper.read_bytes(), f"bin/{name}".encode())
                    self.assertEqual(helper.stat().st_mode & 0o777, 0o755)
                self.assertEqual((contents / "Resources/ThirdPartyNotices/layerfs-LICENSE.txt").read_bytes(), b"LICENSE")
        self.download.assert_called_once()

    def test_rejects_bad_cache_and_download_before_opening_either_archive(self) -> None:
        self.cache.mkdir()
        self.download.return_value = b"invalid download"
        for architecture, target in (("arm64", "aarch64"), ("x86_64", "x86_64")):
            with self.subTest(architecture=architecture), patch.object(tarfile, "open") as extract:
                name = f"layerfs-v2.0.1-darwin-{target}.tar.gz"
                (self.cache / name).write_bytes(b"invalid cache")
                with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
                    stage_layerfs.stage(architecture, self.cache, self.root / "Contents")
                self.assertEqual(self.download.call_args.args[0][-1],
                                 f"https://github.com/Ephemeral-AI-Lab/layerfs/releases/download/v2.0.1/{name}")
                extract.assert_not_called()
                self.assertFalse((self.root / "Contents").exists())

    def test_cannot_silently_fall_back_to_a_host_build(self) -> None:
        with self.assertRaisesRegex(ValueError, "Unsupported Decodex architecture"):
            stage_layerfs.stage("arm64 x86_64", self.cache, self.root / "Contents")
        self.download.assert_not_called()
