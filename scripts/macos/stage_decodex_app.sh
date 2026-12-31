#!/bin/sh
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
STAGE_ROOT=${DECODEX_APP_STAGE_DIR:-"$ROOT/target/decodex-app"}
APP="$STAGE_ROOT/Decodex.app"
CONTENTS="$APP/Contents"
MACOS="$CONTENTS/MacOS"
RESOURCES="$CONTENTS/Resources"
FRAMEWORKS="$CONTENTS/Frameworks"
HELPERS="$CONTENTS/Helpers"
NATIVE_PACKAGE="$ROOT/apps/decodex-client/native"
# Running services can start dictation after the app is updated. Keep their library path.
NATIVE_LIBRARY="libDecodexMenuBar.dylib"
DEFAULT_SIGN_IDENTITY="4EBCADF6B4D513E45CE33EC6934C08DBB0F03D7F"
DEFAULT_SIGN_TEAM_IDENTIFIER="4N949UKQ55"
SIGN_IDENTITY=${DECODEX_APP_SIGN_IDENTITY:-$DEFAULT_SIGN_IDENTITY}
SIGN_TEAM_IDENTIFIER=${DECODEX_APP_SIGN_TEAM_IDENTIFIER:-$DEFAULT_SIGN_TEAM_IDENTIFIER}
DEVELOPER_DIR=${DEVELOPER_DIR:-$(xcode-select --print-path)}
export DEVELOPER_DIR

if [ "$SIGN_IDENTITY" = "-" ]; then
	echo "Decodex.app requires a stable Apple codesigning identity; ad-hoc signing is unsupported." >&2
	exit 2
fi

verify_signing_team() {
	signed_path=$1
	details=$(codesign -dvvv "$signed_path" 2>&1)
	actual_team=$(printf '%s\n' "$details" | sed -n 's/^TeamIdentifier=//p')
	if [ "$actual_team" != "$SIGN_TEAM_IDENTIFIER" ]; then
		echo "Decodex signing team '$actual_team' does not match '$SIGN_TEAM_IDENTIFIER'." >&2
		exit 2
	fi
}

# Packaging selects a requirement; it never builds or embeds Codex.
case "${DECODEX_BUILD_CHANNEL:-daily}" in
    daily) RUNTIME_LOCK=${DECODEX_RUNTIME_LOCK_PATH:-"$ROOT/codex-runtime.lock.json"} ;;
    release)
        RUNTIME_LOCK=${DECODEX_RUNTIME_LOCK_PATH:-"$ROOT/codex-runtime.release.lock.json"}
        # Validate against the approved daily lock before changing the stage.
        env -u DECODEX_RUNTIME_LOCK_PATH cargo +stable run --locked --quiet -p decodex-components -- \
            check-release "$RUNTIME_LOCK" "$ROOT/codex-runtime.lock.json"
        ;;
    *) echo "DECODEX_BUILD_CHANNEL must be daily or release." >&2; exit 2 ;;
esac
DECODEX_RUNTIME_LOCK_PATH=$RUNTIME_LOCK
export DECODEX_RUNTIME_LOCK_PATH

BUILD_ROOT=$(cargo +stable metadata --locked --no-deps --format-version 1 | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')

case "$APP" in
	/Decodex.app) exit 2 ;;
	*/Decodex.app) ;;
	*) exit 2 ;;
esac
rm -rf -- "$APP"
mkdir -p "$MACOS" "$RESOURCES" "$FRAMEWORKS" "$HELPERS"
cp "$RUNTIME_LOCK" "$RESOURCES/codex-runtime.lock.json"

cargo +stable build --locked --release --bin decodex-client
cargo +stable build --locked --release --bin decodex
cargo +stable build --locked --release -p decodex-pro-bridge --bin decodex-pro-bridge
SWIFT_BIN=$(swift build --package-path "$NATIVE_PACKAGE" --force-resolved-versions -c release --product DecodexNative --show-bin-path)
swift build --package-path "$NATIVE_PACKAGE" --force-resolved-versions -c release --product DecodexNative

cp "$ROOT/apps/decodex-client/packaging/Info.plist" "$CONTENTS/Info.plist"
cp "$BUILD_ROOT/release/decodex-client" "$MACOS/decodex-client"
cp "$BUILD_ROOT/release/decodex" "$HELPERS/decodex"
cp "$BUILD_ROOT/release/decodex-pro-bridge" "$HELPERS/decodex-pro-bridge"
SERVICE_ARCH=$(lipo -archs "$HELPERS/decodex")
python3 "$ROOT/scripts/macos/stage_layerfs.py" "$SERVICE_ARCH" "$BUILD_ROOT/layerfs" "$CONTENTS"
cp "$SWIFT_BIN/libDecodexNative.dylib" "$FRAMEWORKS/$NATIVE_LIBRARY"
install_name_tool -id "@rpath/$NATIVE_LIBRARY" "$FRAMEWORKS/$NATIVE_LIBRARY"
SPARKLE_FRAMEWORK=$(find "$NATIVE_PACKAGE/.build/artifacts" -type d -path '*/macos-arm64_x86_64/Sparkle.framework' -print -quit)
test -n "$SPARKLE_FRAMEWORK"
ditto "$SPARKLE_FRAMEWORK" "$FRAMEWORKS/Sparkle.framework"
if [ -n "${DECODEX_SPARKLE_PUBLIC_KEY:-}" ]; then
	plutil -insert SUPublicEDKey -string "$DECODEX_SPARKLE_PUBLIC_KEY" "$CONTENTS/Info.plist"
	plutil -insert SUEnableAutomaticChecks -bool true "$CONTENTS/Info.plist"
	plutil -insert SUAutomaticallyUpdate -bool true "$CONTENTS/Info.plist"
fi
mkdir -p "$RESOURCES/ThirdPartyNotices"
cp "$NATIVE_PACKAGE/.build/checkouts/Sparkle/LICENSE" "$RESOURCES/ThirdPartyNotices/Sparkle-LICENSE.txt"
cp "$ROOT/assets/licenses/libwebrtc.txt" "$RESOURCES/ThirdPartyNotices/libwebrtc.txt"
cp "$ROOT/assets/licenses/nsh-LICENSE-APACHE.txt" "$RESOURCES/ThirdPartyNotices/nsh-LICENSE-APACHE.txt"
cp "$ROOT/assets/licenses/ondine.txt" "$RESOURCES/ThirdPartyNotices/ondine.txt"
cp "$ROOT/assets/licenses/katex-LICENSE.txt" "$RESOURCES/ThirdPartyNotices/katex-LICENSE.txt"
cp "$ROOT/assets/licenses/vscode-neovide-cursor.txt" "$RESOURCES/ThirdPartyNotices/vscode-neovide-cursor.txt"
cp "$ROOT/assets/licenses/ratex-LICENSE.txt" "$RESOURCES/ThirdPartyNotices/ratex-LICENSE.txt"
cp "$ROOT/assets/licenses/codex-LICENSE.txt" "$RESOURCES/ThirdPartyNotices/codex-LICENSE.txt"
cp "$ROOT/assets/licenses/codex-NOTICE.txt" "$RESOURCES/ThirdPartyNotices/codex-NOTICE.txt"
"$ROOT/scripts/macos/compile_decodex_app_icon.sh" "$RESOURCES"
ICON_VARIANT=$(cat "$ROOT/assets/app-icon/default-variant")
cp "$ROOT/assets/app-icon/liquid-glass/$ICON_VARIANT/StatusBarIcon.png" "$RESOURCES/StatusBarIcon.png"
cp "$ROOT/assets/app-icon/liquid-glass/$ICON_VARIANT/StatusBarIcon-22.png" "$RESOURCES/StatusBarIcon-22.png"
cp "$ROOT/assets/app-icon/liquid-glass/$ICON_VARIANT/StatusBarIcon-22@2x.png" "$RESOURCES/StatusBarIcon-22@2x.png"
plutil -insert DecodexIconVariant -string "$ICON_VARIANT" "$CONTENTS/Info.plist"
plutil -insert DecodexIconBuildKind -string native-liquid-glass "$CONTENTS/Info.plist"
chmod 755 \
	"$MACOS/decodex-client" \
	"$HELPERS/decodex" \
	"$HELPERS/decodex-pro-bridge" \
	"$FRAMEWORKS/$NATIVE_LIBRARY"

# The release job validates the ABI before the signing identity is available.
# Repair the library's linker signature after install_name_tool. Never ship this input.
if [ "${1:-}" = "--release-input" ]; then
    test "${DECODEX_BUILD_CHANNEL:-daily}" = release
    codesign --force --sign - "$FRAMEWORKS/$NATIVE_LIBRARY"
    python3 "$ROOT/scripts/macos/verify_decodex_bundle_contracts.py" \
        --service "$HELPERS/decodex" --app-info "$CONTENTS/Info.plist" \
        --native-library "$FRAMEWORKS/$NATIVE_LIBRARY" --stamp-app-info
    exit 0
fi

# Re-sign nested Sparkle code before its enclosing framework for library validation.
for sparkle_code in \
    "$FRAMEWORKS/Sparkle.framework/Versions/B/XPCServices/Downloader.xpc" \
    "$FRAMEWORKS/Sparkle.framework/Versions/B/XPCServices/Installer.xpc" \
    "$FRAMEWORKS/Sparkle.framework/Versions/B/Autoupdate" \
    "$FRAMEWORKS/Sparkle.framework/Versions/B/Updater.app" \
    "$FRAMEWORKS/Sparkle.framework"
do
    codesign --force --preserve-metadata=identifier,entitlements --options runtime --timestamp=none --sign "$SIGN_IDENTITY" "$sparkle_code"
done
codesign --force --options runtime --timestamp=none --sign "$SIGN_IDENTITY" \
	--identifier box.acg.decodex.cli "$HELPERS/decodex"
codesign --force --options runtime --timestamp=none --sign "$SIGN_IDENTITY" \
	--identifier box.acg.decodex.research "$HELPERS/decodex-pro-bridge"
for helper in layerfs layerfs-daemon; do
	lipo "$HELPERS/layerfs/$helper" -verify_arch "$SERVICE_ARCH"
	codesign --force --options runtime --timestamp=none --sign "$SIGN_IDENTITY" \
		--identifier "box.acg.decodex.$helper" "$HELPERS/layerfs/$helper"
done
codesign --force --options runtime --timestamp=none --sign "$SIGN_IDENTITY" \
	--identifier box.acg.decodex.native "$FRAMEWORKS/$NATIVE_LIBRARY"
python3 "$ROOT/scripts/macos/verify_decodex_bundle_contracts.py" \
	--service "$HELPERS/decodex" \
	--app-info "$CONTENTS/Info.plist" \
	--native-library "$FRAMEWORKS/$NATIVE_LIBRARY" \
	--stamp-app-info

codesign --force --options runtime --timestamp=none --sign "$SIGN_IDENTITY" \
    --entitlements "$ROOT/apps/decodex-client/packaging/Decodex.entitlements" "$APP"
for signed_path in \
	"$HELPERS/decodex" \
	"$HELPERS/decodex-pro-bridge" \
	"$HELPERS/layerfs/layerfs" \
	"$HELPERS/layerfs/layerfs-daemon" \
	"$FRAMEWORKS/$NATIVE_LIBRARY"
do
	codesign --verify --strict --verbose=2 "$signed_path"
	verify_signing_team "$signed_path"
done
codesign --verify --deep --strict --verbose=2 "$APP"
verify_signing_team "$APP"
plutil -lint "$CONTENTS/Info.plist"
test "$(plutil -extract CFBundleIdentifier raw "$CONTENTS/Info.plist")" = box.acg.decodex
test "$(plutil -extract CFBundleExecutable raw "$CONTENTS/Info.plist")" = decodex-client
test "$(plutil -extract CFBundleName raw "$CONTENTS/Info.plist")" = Decodex
test "$(plutil -extract CFBundleDisplayName raw "$CONTENTS/Info.plist")" = Decodex
test -f "$RESOURCES/AppIcon.icns"
test -s "$RESOURCES/Assets.car"
test -f "$RESOURCES/StatusBarIcon.png"
test ! -e "$CONTENTS/Library/LoginItems"
test -x "$HELPERS/decodex"
test -x "$HELPERS/decodex-pro-bridge"
test -x "$FRAMEWORKS/$NATIVE_LIBRARY"

printf '%s\n' "$APP"
