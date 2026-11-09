#!/bin/bash
# Builds a universal, ad-hoc signed CopyBoard DMG for hand-shared testing.
# Uses hdiutil directly, so it does not need Automation access to Finder.
set -euo pipefail

cd "$(dirname "$0")/.."

npm run tauri build -- --target universal-apple-darwin --bundles app

BUNDLE_DIR="src-tauri/target/universal-apple-darwin/release/bundle"
APP="$BUNDLE_DIR/macos/CopyBoard.app"
VERSION="$(node -p "require('./package.json').version")"
OUTPUT_DIR="$BUNDLE_DIR/dmg"
OUTPUT="$OUTPUT_DIR/CopyBoard_${VERSION}_universal.dmg"

STAGING="$(mktemp -d)"
trap 'rm -rf "$STAGING"' EXIT

ditto "$APP" "$STAGING/CopyBoard.app"
ln -s /Applications "$STAGING/Applications"

mkdir -p "$OUTPUT_DIR"
rm -f "$OUTPUT"
hdiutil create -volname "CopyBoard" -srcfolder "$STAGING" -format UDZO -quiet "$OUTPUT"

echo "Created $OUTPUT"
