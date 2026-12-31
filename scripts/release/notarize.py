"""Notarize a signed app, then archive and verify the stapled copy."""

import argparse
import json
import os
import tempfile
from pathlib import Path
from uuid import UUID

from assets import ZIP, digest, verify_zip
from sign import cancel_on_signal, run, secret, verify_app
from source import APP

UPLOAD = APP.parent / "notary-upload.zip"
RECEIPT = APP.parent / "notarization.json"
ASSET = Path("dist") / ZIP


def record(fields):
    RECEIPT.write_text(json.dumps(fields) + "\n")
    line = "Decodex notarization: " + json.dumps(fields)
    print(line, flush=True)
    if os.getenv("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as summary:
            print(line, file=summary)


def notarize(auth, resume):
    def apple(command, *args, timeout=180):
        output = () if command == "log" else ("--output-format", "json")
        return json.loads(run("/usr/bin/xcrun", "notarytool", command, *args, *auth, *output,
                              timeout=timeout))

    source = {
        "commit": os.getenv("DECODEX_COMMIT") or os.environ["GITHUB_SHA"],
        "tag": os.environ["GITHUB_REF_NAME"],
        "executable": digest(APP / "Contents/MacOS/decodex-client"),
    }
    if resume:
        receipt = json.loads(RECEIPT.read_text())
        if not receipt.get("id"):
            raise SystemExit("Missing submission ID. Check Apple's history before retrying.")
        job = str(UUID(receipt["id"]))
        if receipt != dict(source, sha256=digest(UPLOAD), id=job):
            raise SystemExit("The saved submission does not match the source, app and archive")
    else:
        if UPLOAD.exists() or RECEIPT.exists():
            raise SystemExit("Check the previous submission before uploading again")
        archive(APP, UPLOAD)
        receipt = dict(source, sha256=digest(UPLOAD))
        # Save the digest before submitting. A network failure may hide an assigned ID.
        record(receipt)
        submitted = apple("submit", UPLOAD, "--no-wait")
        job = str(UUID(submitted["id"]))
        record(dict(receipt, id=job))

    status = apple("wait", job, "--timeout", "30m", timeout=1900)
    info = apple("info", job)
    log = apple("log", job)
    issues = log.get("issues") or []
    for issue in issues:
        print(f"Apple {issue['severity']}: {issue.get('path', '')} {issue['message']}")
    if (any(result.get("id") != job or result.get("status") != "Accepted"
            for result in (status, info))
            or log.get("jobId") != job or log.get("status") != "Accepted"
            or log.get("sha256") != receipt["sha256"] or digest(UPLOAD) != receipt["sha256"]
            or any(issue["severity"].lower() == "error" for issue in issues)):
        raise SystemExit("Apple did not accept the exact signed upload")


def archive(app, path):
    run("/usr/bin/ditto", "-c", "-k", "--sequesterRsrc", "--keepParent", app, path)


def verify_distribution(app):
    run("/usr/bin/xcrun", "stapler", "validate", app)
    verify_app(app)
    run("/usr/sbin/spctl", "--assess", "--type", "execute", "--verbose=4", app)


def package(resume=False):
    key_id = secret("NOTARY_API_KEY_ID")
    issuer = secret("NOTARY_API_ISSUER_ID")
    key = secret("NOTARY_API_PRIVATE_KEY_P8")
    verify_app(APP)
    if ASSET.exists():
        raise SystemExit("A release archive already exists")
    with tempfile.TemporaryDirectory() as work:
        path = Path(work) / "notary.p8"
        path.write_text(key.strip() + "\n")
        notarize(("--key", path, "--key-id", key_id, "--issuer", issuer), resume)
    run("/usr/bin/xcrun", "stapler", "staple", APP)
    verify_distribution(APP)
    ASSET.parent.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=ASSET.parent) as work:
        candidate = Path(work) / ASSET.name
        archive(APP, candidate)
        verify_zip(candidate, os.environ["GITHUB_REF_NAME"])
        extracted = Path(work) / "extracted"
        run("/usr/bin/ditto", "-x", "-k", candidate, extracted)
        verify_distribution(extracted / APP.name)
        candidate.rename(ASSET)


if __name__ == "__main__":
    cancel_on_signal()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--resume", action="store_true", help="Use an existing verified submission ID")
    package(parser.parse_args().resume)
