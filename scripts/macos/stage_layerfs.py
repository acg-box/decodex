"""Stage the official LayerFS pair and its license before signing Decodex.app."""

from __future__ import annotations

import hashlib
import io
import shutil
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path


TAG = "v2.0.1"
RELEASE = f"https://github.com/Ephemeral-AI-Lab/layerfs/releases/download/{TAG}"
# lipo architecture -> (release architecture, GitHub release asset SHA-256)
TARGETS = {
    "arm64": ("aarch64", "1ab45c77f185d5652d764a7250cd2297871664be2092df10e52fab2ec971de3f"),
    "x86_64": ("x86_64", "b9768de47529913ce7c6b0863a676036c9bf9765abe0358ed4084c512894c042"),
}


def verified_archive(architecture: str, cache: Path) -> bytes:
    if architecture not in TARGETS:
        raise ValueError(f"Unsupported Decodex architecture for LayerFS: {architecture}")
    target, digest = TARGETS[architecture]
    archive = cache / f"layerfs-{TAG}-darwin-{target}.tar.gz"
    if archive.is_file():
        data = archive.read_bytes()
        if hashlib.sha256(data).hexdigest() == digest:
            return data

    data = subprocess.check_output([
        "curl", "-q", "--fail", "--silent", "--show-error", "--location", "--proto", "=https",
        "--retry", "2", "--max-time", "180", f"{RELEASE}/{archive.name}",
    ])
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError(f"SHA-256 mismatch for {archive.name}")
    cache.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=cache) as temporary:
        path = Path(temporary) / archive.name
        path.write_bytes(data)
        path.replace(archive)
    return data


def stage(architecture: str, cache: Path, contents: Path) -> None:
    data = verified_archive(architecture, cache)
    helpers = contents / "Helpers/layerfs"
    notice = contents / "Resources/ThirdPartyNotices/layerfs-LICENSE.txt"
    files = {
        "./LICENSE": (notice, 0o644),
        "./bin/layerfs": (helpers / "layerfs", 0o755),
        "./bin/layerfs-daemon": (helpers / "layerfs-daemon", 0o755),
    }
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as package:
        for name, (destination, mode) in files.items():
            member = package.getmember(name)
            if not member.isfile() or not member.size:
                raise ValueError(f"Invalid LayerFS release file: {name}")
            destination.parent.mkdir(parents=True, exist_ok=True)
            with package.extractfile(member) as source, destination.open("xb") as output:
                shutil.copyfileobj(source, output)
            destination.chmod(mode)


if __name__ == "__main__":
    try:
        stage(sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3]))
    except (KeyError, OSError, ValueError, subprocess.SubprocessError, tarfile.TarError) as error:
        sys.exit(f"Cannot package LayerFS {TAG}. {error}")
