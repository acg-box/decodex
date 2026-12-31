"""Preflight a tag, verify an existing release or publish verified Decodex assets."""

import argparse
import json
import os
import subprocess
import tempfile
from pathlib import Path

from assets import FILES, digest, verify_assets
from source import REPO, REMOTE, STABLE, check_git, check_versions, git, require, version

API = f"repos/{REPO}/releases"
DIST = Path("dist")


def gh(*args):
    return subprocess.check_output(["gh", *args])


def release_state(tag, tags, releases):
    matches = [r for r in releases if r["tag_name"] == tag]
    require(len(matches) <= 1, "Multiple releases use this tag")
    current = matches[0] if matches else None
    if current:
        require(not current["prerelease"], "Tag belongs to a prerelease")
        if not current["draft"]:
            return current  # Historical reruns verify the original downloads.
    stable = {r["tag_name"] for r in releases if not r["draft"] and not r["prerelease"]}
    for name in stable | set(tags):
        if name != tag and STABLE.fullmatch(name):
            require(version(tag) > version(name), f"Release must advance {name}")
    return current


def inspect(tag, *, before_push=False):
    oid, tags = check_git(tag, before_push=before_push)
    check_versions(tag)
    pages = json.loads(gh("api", f"{API}?per_page=100", "--paginate", "--slurp"))
    current = release_state(tag, tags, [r for page in pages for r in page])
    if before_push:
        require(current is None, "A release already exists for this tag")
    return oid, current


def verify_downloads(release, tag, local=None):
    require(release["tag_name"] == tag and not release["prerelease"], "Wrong release")
    assets = release["assets"]
    require(sorted(a["name"] for a in assets) == sorted(FILES), "Wrong release asset set")
    with tempfile.TemporaryDirectory() as directory:
        folder = Path(directory)
        for asset in assets:
            name = asset["name"]
            require(asset["state"] == "uploaded", f"Incomplete upload for {name}")
            if not release["draft"]:
                url = f"{REMOTE}/releases/download/{tag}/{name}"
                require(asset["browser_download_url"] == url, f"Wrong download URL for {name}")
            path = folder / name
            with path.open("xb") as out:
                subprocess.run(["gh", "api", f"{API}/assets/{asset['id']}", "-H",
                                "Accept: application/octet-stream"], stdout=out, check=True)
            sha = digest(path)
            require(asset["size"] == path.stat().st_size and asset["digest"] == f"sha256:{sha}",
                    f"GitHub digest or size mismatch for {name}")
            if local:
                require(sha == digest(local / name), f"Downloaded bytes differ for {name}")
        verify_assets(folder, tag)
    print(f"Verified both assets for {tag}")


def asset_ids(release):
    # GitHub changes download counters when the draft is verified.
    return sorted((a["id"], a["name"], a["digest"], a["size"]) for a in release["assets"])


def require_own_draft(release, marker):
    require(release and release["draft"]
            and release["author"]["login"] == "github-actions[bot]"
            and (release.get("body") or "").startswith(marker),
            "Cannot reuse a draft created outside this workflow or for a different tag object")
    require(all(a["name"] in FILES for a in release["assets"]), "Unexpected draft assets")


def publish(tag):
    verify_assets(DIST, tag)
    oid, release = inspect(tag)
    if release and not release["draft"]:
        verify_downloads(release, tag)
        return
    marker = f"<!-- acg-box/decodex release tag {oid} -->"
    if release is None:
        gh("release", "create", tag, "--repo", REPO, "--draft", "--verify-tag",
           "--target", git("rev-parse", "HEAD"), "--title", f"Decodex {tag[1:]}",
           "--notes", marker, "--generate-notes")
        _, release = inspect(tag)
    require_own_draft(release, marker)
    draft_id = release["id"]
    gh("release", "upload", tag, *[str(DIST / name) for name in FILES],
       "--repo", REPO, "--clobber")
    draft = json.loads(gh("api", f"{API}/{draft_id}"))
    require_own_draft(draft, marker)
    verify_downloads(draft, tag, DIST)

    # Check ancestry and version order again immediately before the only publish request.
    latest_oid, current = inspect(tag)
    require_own_draft(current, marker)
    require(oid == latest_oid and current["id"] == draft_id and current["body"] == draft["body"]
            and asset_ids(current) == asset_ids(draft), "Draft or tag changed before publication")
    try:
        gh("api", f"{API}/{draft_id}", "-X", "PATCH", "-F", "draft=false", "-f", "make_latest=true")
    except subprocess.CalledProcessError:
        print("Publication response failed. Checking GitHub before any further action.")
    public = json.loads(gh("api", f"{API}/{draft_id}"))
    require(not public["draft"], "Release remains a draft. Inspect it before retrying.")
    verify_downloads(public, tag, DIST)
    require(json.loads(gh("api", API + "/latest"))["id"] == draft_id, "Check the latest release")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_mutually_exclusive_group(required=True)
    modes.add_argument("--preflight", metavar="TAG", help="Check a local annotated tag before push")
    modes.add_argument("--dry-run", metavar="TAG", help="Verify dist/ offline without GitHub writes")
    modes.add_argument("--source", action="store_true", help="Validate a tag push")
    modes.add_argument("--publish", action="store_true", help="Publish in the release job")
    args = parser.parse_args()
    if args.preflight:
        inspect(args.preflight, before_push=True)
    elif args.dry_run:
        version(args.dry_run)
        check_versions(args.dry_run)
        verify_assets(DIST, args.dry_run)
    elif args.source:
        tag = os.environ["GITHUB_REF_NAME"]
        oid, release = inspect(tag)
        published = bool(release and not release["draft"])
        if published:
            verify_downloads(release, tag)
        with open(os.environ["GITHUB_OUTPUT"], "a") as out:
            print(f"tag_oid={oid}", file=out)
            print(f"commit={git('rev-parse', 'HEAD')}", file=out)
            print(f"published={str(published).lower()}", file=out)
    else:
        require(os.environ.get("GITHUB_ACTIONS") == "true" and os.environ["GITHUB_JOB"] == "publish",
                "Publish only from the release job")
        publish(os.environ["GITHUB_REF_NAME"])
    print("Release checks passed.")


if __name__ == "__main__":
    try:
        main()
    except ValueError as error:
        raise SystemExit(str(error)) from None
