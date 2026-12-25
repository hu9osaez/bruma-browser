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
codesign --force --sign - "$app"
