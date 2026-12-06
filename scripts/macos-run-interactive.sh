#!/bin/bash
# Launch one example as a real .app on the current macOS desktop.
#
# Unlike scripts/macos-run.sh this does NOT snapshot or exit: the app runs its
# normal event loop, so it can be clicked, typed into and quit by hand. Use it
# for the manual pass on a Mac with a visible session.
#
#     scripts/macos-run-interactive.sh counter
#     scripts/macos-run-interactive.sh table_demo /tmp/my-apps
#
# `open -n` returns immediately; the app stays until you quit it (Command-Q or
# the window's close button).
set -euo pipefail

name="${1:?usage: macos-run-interactive.sh <example> [outdir]}"
out="${2:-/tmp/widgetlab-apps}"
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

target_dir="${CARGO_TARGET_DIR:-target}"
cargo build --example "$name" >/dev/null

app="$out/$name.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
cp "$target_dir/debug/examples/$name" "$app/Contents/MacOS/$name"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>$name</string>
<key>CFBundleIdentifier</key><string>dev.widgetlab.run.$name.$$</string>
<key>CFBundleName</key><string>$name</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>NSPrincipalClass</key><string>NSApplication</string>
<key>NSHighResolutionCapable</key><true/>
<key>LSMinimumSystemVersion</key><string>11.0</string>
</dict></plist>
PLIST

open -n "$app"
echo "launched: $app"
