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
# With this runtime no other program can put its code in Bruma, and use the camera or the folders that the person gave it.
codesign --force --options runtime --entitlements Bruma.entitlements --sign - "$app"
