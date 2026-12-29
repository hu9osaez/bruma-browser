#!/bin/sh
# Builds build/Bruma.app from scratch. Safe to run again at any time.
set -eu
cd "$(dirname "$0")"
cargo build --release
app=build/Bruma.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
cp Info.plist "$app/Contents/"
cp -R locales "$app/Contents/Resources"
cp "${CARGO_TARGET_DIR:-target}/release/bruma" "$app/Contents/MacOS/"
# The accent of Bruma, for the controls of the system, and its icon.
xcrun actool Colors.xcassets icon/Icon.xcassets --compile "$app/Contents/Resources" --platform macosx --minimum-deployment-target 26.0 \
	--accent-color AccentColor --app-icon AppIcon --output-partial-info-plist "${CARGO_TARGET_DIR:-target}/assets.plist" >/dev/null
# With this runtime no other program can put its code in Bruma, and use the camera or the folders that the person gave it.
codesign --force --options runtime --entitlements Bruma.entitlements --sign - "$app"
