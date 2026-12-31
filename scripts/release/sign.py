"""Sign the staged Decodex app on a disposable macOS release runner."""

import base64
import os
import plistlib
import re
import secrets
import shlex
import shutil
import signal
import subprocess
import tempfile
from pathlib import Path

from source import APP

TEAM = "4N949UKQ55"


def secret(name):
    key = "ACG_MACOS_" + name
    value = os.environ.pop(key, "")
    if not value:
        raise SystemExit(f"Missing release secret {key}")
    return value


def run(tool, *args, timeout=180, env=None):
    # Never echo command arguments, credentials, or private service responses.
    operation = Path(tool).name
    if operation in ("security", "xcrun"):
        operation = " ".join([operation, *args[:2 if operation == "xcrun" else 1]])
    try:
        result = subprocess.run([tool, *args], capture_output=True, timeout=timeout,
                                stdin=subprocess.DEVNULL, env=env)
    except subprocess.TimeoutExpired:
        raise SystemExit(f"{operation} timed out") from None
    if result.returncode:
        raise SystemExit(f"{operation} failed with status {result.returncode}")
    return result.stdout


def components(app):
    contents = app / "Contents"
    framework = contents / "Frameworks/Sparkle.framework"
    for item in ("XPCServices/Downloader.xpc", "XPCServices/Installer.xpc",
                 "Autoupdate", "Updater.app"):
        yield framework / "Versions/B" / item, ("--preserve-metadata=identifier,entitlements",)
    yield framework, ("--preserve-metadata=identifier,entitlements",)
    for name, suffix in (("Helpers/decodex", "cli"), ("Helpers/decodex-pro-bridge", "research"),
                         ("Helpers/layerfs/layerfs", "layerfs"), ("Helpers/layerfs/layerfs-daemon", "layerfs-daemon"),
                         ("Frameworks/libDecodexMenuBar.dylib", "native")):
        yield contents / name, ("--identifier", "box.acg.decodex." + suffix)
    yield app, ("--entitlements", "apps/decodex-client/packaging/Decodex.entitlements")


def verify_app(app):
    for path, _ in components(app):
        details = subprocess.run(["/usr/bin/codesign", "-dvvv", path], check=True,
                                 capture_output=True, text=True).stderr
        if not ("Authority=Developer ID Application:" in details and f"TeamIdentifier={TEAM}" in details
                and "Timestamp=" in details and "runtime" in details):
            raise SystemExit(f"Unexpected signature on {path.name}")
    run("/usr/bin/codesign", "--verify", "--deep", "--strict", "--verbose=2",
        f'-R=certificate leaf[subject.OU] = "{TEAM}"', app)
    permissions = run("/usr/bin/codesign", "--display", "--entitlements", "-", "--xml", app)
    if plistlib.loads(permissions) != {"com.apple.security.device.audio-input": True}:
        raise SystemExit("Unexpected Decodex entitlements")
    binary = app / "Contents/MacOS/decodex-client"
    build = run("/usr/bin/xcrun", "vtool", "-show-build", binary).split()
    if (run("/usr/bin/lipo", "-archs", binary).strip() != b"arm64"
            or build[build.index(b"platform") + 1] != b"MACOS"
            or build[build.index(b"minos") + 1] != b"27.0"):
        raise SystemExit("Expected an arm64 macOS 27.0 build")


def security(*args):
    return run("/usr/bin/security", *args).decode()


def settings():
    paths = shlex.split(security("list-keychains", "-d", "user"))
    default = shlex.split(security("default-keychain", "-d", "user"))
    if not paths or len(default) != 1:
        raise SystemExit("Cannot determine user keychain settings")
    return paths, default[0]


def sign():
    encoded = secret("DEVELOPER_ID_APPLICATION_P12_BASE64")
    password = secret("DEVELOPER_ID_APPLICATION_P12_PASSWORD")
    payload = base64.b64decode("".join(encoded.split()), validate=True)
    original = settings()
    key = secrets.token_hex(32)
    # Keep the keychain outside TemporaryDirectory. Restore the user settings
    # and confirm them before deleting the keychain, even on cancellation.
    directory = Path(tempfile.mkdtemp()).resolve()
    store = str(directory / "decodex.keychain-db")
    certificate = directory / "developer.p12"
    try:
        certificate.write_bytes(payload)
        security("create-keychain", "-p", key, store)
        security("unlock-keychain", "-p", key, store)
        security("import", str(certificate), "-k", store, "-P", password,
                 "-T", "/usr/bin/codesign", "-T", "/usr/bin/security")
        certificate.unlink()
        security("list-keychains", "-d", "user", "-s", store)
        security("default-keychain", "-d", "user", "-s", store)
        if settings() != ([store], store):
            raise SystemExit("Could not isolate the signing keychain")
        security("set-key-partition-list", "-S", "apple-tool:,apple:", "-s", "-k", key, store)
        identities = security("find-identity", "-v", "-p", "codesigning", store)
        matches = re.findall(r'^\s*\d+\) ([0-9A-Fa-f]{40}) "([^"]+)"', identities, re.M)
        if len(matches) != 1 or not re.fullmatch(rf"Developer ID Application: .+ \({TEAM}\)", matches[0][1]):
            raise SystemExit(f"Expected one Developer ID Application identity for team {TEAM}")
        for path, options in components(APP):
            run("/usr/bin/codesign", "--force", "--options", "runtime", "--timestamp",
                "--sign", matches[0][0], "--keychain", store, *options, path)
    finally:
        certificate.unlink(missing_ok=True)
        try:
            security("list-keychains", "-d", "user", "-s", *original[0])
        finally:
            security("default-keychain", "-d", "user", "-s", original[1])
        if settings() != original:
            raise SystemExit("Could not restore user keychains")
        if Path(store).exists():
            security("delete-keychain", store)
        shutil.rmtree(directory)
        if settings() != original:
            raise SystemExit("User keychain settings changed after cleanup")
    verify_app(APP)


def cancel_on_signal():
    def cancel(*_):
        for sig in signals:
            signal.signal(sig, signal.SIG_IGN)
        raise SystemExit("Release cancelled")

    signals = (signal.SIGINT, signal.SIGTERM, signal.SIGHUP)
    for sig in signals:
        signal.signal(sig, cancel)


if __name__ == "__main__":
    cancel_on_signal()
    sign()
