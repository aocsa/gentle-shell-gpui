#!/usr/bin/env bash
# Regenerates every checked-in icon from Icon.swift, the phone client's too.
# macOS only (AppKit draws them; iconutil builds the .icns).
# CI never runs this: the outputs are committed.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

swift "$here/Icon.swift" "$work" "$here/../../crates/server/web"

cp "$work/1024.png" "$here/icon-1024.png"
cp "$work/512.png" "$here/icon-512.png"

iconutil --convert icns --output "$here/AppIcon.icns" "$work/AppIcon.iconset"

python3 "$here/ico.py" "$here/icon.ico" \
  "$work/16.png" "$work/24.png" "$work/32.png" "$work/48.png" \
  "$work/64.png" "$work/128.png" "$work/256.png"

echo "icons written to ${here#"$PWD"/}"
