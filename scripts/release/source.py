"""Bind an annotated release tag to Decodex's main branch, versions and Mac bundle."""

import os
import plistlib
import re
import subprocess
from pathlib import Path

REPO = "acg-box/decodex"
REMOTE = f"https://github.com/{REPO}"
PLIST = Path("apps/decodex-client/packaging/Info.plist")
APP = Path("target/decodex-app/Decodex.app")
STABLE = re.compile(r"v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def version(tag):
    match = STABLE.fullmatch(tag)
    require(match, f"Expected a stable vX.Y.Z tag, got {tag!r}")
    return tuple(map(int, match.groups()))


def git(*args):
    return subprocess.check_output(["git", *args], text=True).strip()


def check_versions(tag):
    # Only the Linux source check and local preflight need Python 3.11.
    import tomllib

    def read(name):
        return tomllib.loads(Path(name).read_text())

    workspace = read("Cargo.toml")["workspace"]["package"]
    core = read("apps/decodex-client/Cargo.toml")["package"]
    locked = [p["version"] for p in read("Cargo.lock")["package"] if p["name"] == "decodex-client"]
    require(workspace["version"] == tag[1:] and locked == [tag[1:]], "Cargo version mismatch")
    require(core["version"] == {"workspace": True}, "decodex-client must inherit the workspace version")
    check_info(PLIST.read_bytes(), tag)


def check_info(data, tag):
    info = plistlib.loads(data)
    expected = {
        "CFBundleIdentifier": "box.acg.decodex",
        "CFBundleExecutable": "decodex-client",
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": tag[1:],
        "LSMinimumSystemVersion": "27.0",
    }
    for key, value in expected.items():
        require(info.get(key) == value, f"Unexpected {key}")
    build = info["CFBundleVersion"]
    require(re.fullmatch("[1-9][0-9]*", build), "Expected a positive build number")
    require(build == plistlib.loads(PLIST.read_bytes())["CFBundleVersion"], "Build number mismatch")


def check_git(tag, *, before_push=False):
    version(tag)
    ref = "refs/tags/" + tag
    remote = git("remote", "get-url", "origin").removesuffix(".git")
    require(remote in (REMOTE, f"git@github.com:{REPO}"), "Unexpected origin")
    oid = git("rev-parse", "--verify", ref)
    require(git("cat-file", "-t", oid) == "tag", "Use git tag -a for releases")
    headers = git("cat-file", "tag", oid).split("\n\n", 1)[0].splitlines()
    sha = git("rev-parse", "HEAD")
    require(headers[:3] == ["object " + sha, "type commit", "tag " + tag],
            "The annotated tag must name HEAD directly")
    if not before_push:
        env = os.environ
        require(env["GITHUB_REPOSITORY"] == REPO and env["GITHUB_REF"] == ref
                and env["GITHUB_EVENT_NAME"] == "push", "Unexpected release event")
        require(env["GITHUB_SHA"] in (sha, oid) and env.get("DECODEX_TAG_OID", oid) == oid
                and env.get("DECODEX_COMMIT", sha) == sha,
                "Checkout or tag changed since the push")
    require(not git("status", "--porcelain", "--untracked-files=no"), "Tracked source changed")
    git("fetch", "--quiet", "--no-tags", "origin", "+refs/heads/main:refs/remotes/origin/main")
    git("merge-base", "--is-ancestor", sha, "refs/remotes/origin/main")
    tags = {}
    for line in git("ls-remote", "--refs", "--tags", "origin").splitlines():
        value, name = line.split()
        tags[name.removeprefix("refs/tags/")] = value
    if before_push:
        require(tag not in tags, "This tag already exists on GitHub")
    else:
        require(tags.get(tag) == oid, "The remote tag changed or disappeared")
    return oid, tags


def check_stage(tag):
    check_git(tag)
    check_info((APP / "Contents/Info.plist").read_bytes(), tag)
    info = plistlib.loads((APP / "Contents/Info.plist").read_bytes())
    require(info["DecodexBuildCommit"] == git("rev-parse", "HEAD")
            and info["DecodexBuildDirty"] is False, "Incorrect service revision")
    runtime = APP / "Contents/Resources/codex-runtime.lock.json"
    require(runtime.read_bytes() == Path("codex-runtime.lock.json").read_bytes(),
            "Runtime requirement differs from the tagged lock")
    for path in APP.rglob("*"):
        if path.is_symlink():
            check_link(path.relative_to(APP).as_posix(), os.readlink(path))
            path.resolve(strict=True)
    for binary in BINARIES:
        subprocess.run(["lipo", APP / "Contents" / binary, "-verify_arch", "arm64"], check=True)


BINARIES = ("MacOS/decodex-client", "Helpers/decodex", "Helpers/decodex-pro-bridge",
            "Helpers/layerfs/layerfs", "Helpers/layerfs/layerfs-daemon",
            "Frameworks/libDecodexMenuBar.dylib")


def check_link(path, target):
    # Sparkle 2.11 uses a versioned framework. No other bundle links are needed.
    prefix = "Contents/Frameworks/Sparkle.framework/"
    require(path.startswith(prefix), "Unexpected link outside Sparkle")
    name = path.removeprefix(prefix)
    if name == "Versions/Current":
        require(target == "B", "Unexpected Sparkle version")
    else:
        require(name in ("PrivateHeaders", "Resources", "Autoupdate", "Updater.app", "Headers",
                         "XPCServices", "Modules", "Sparkle")
                and target == "Versions/Current/" + name, "Unexpected framework link")


if __name__ == "__main__":
    check_stage(os.environ["GITHUB_REF_NAME"])
