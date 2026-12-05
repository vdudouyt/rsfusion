#!/bin/bash
# Render one example's window to a PNG on macOS and exit.
#
# Run from the repository root on the Mac (or in a synced copy):
#
#     scripts/macos-run.sh counter /tmp/widgetlab-shots
#
# The example is built, wrapped in a minimal .app bundle (LaunchServices is the
# only way to reach the GUI session over SSH), launched with
# `--widgetlab-snapshot`, and the PNG is left in <outdir>/<example>.png.
#
# Exit code is non-zero if the app did not produce a snapshot.
set -euo pipefail

name="${1:?usage: macos-run.sh <example> [outdir]}"
out="${2:-/tmp/widgetlab-shots}"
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
<key>CFBundleIdentifier</key><string>dev.widgetlab.shot.$name.$$</string>
<key>CFBundleName</key><string>$name</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>NSPrincipalClass</key><string>NSApplication</string>
<key>NSHighResolutionCapable</key><true/>
<key>LSMinimumSystemVersion</key><string>11.0</string>
</dict></plist>
PLIST

png="$out/$name.png"
rm -f "$png"
# Not `open -W`: a widget that enters a modal loop would hang the harness.
# The app writes the PNG and exits on its own; the loop is the watchdog.
open -n "$app" --args --widgetlab-snapshot "$png" >/dev/null 2>&1 || true
for _ in $(seq 1 80); do
    [ -s "$png" ] && break
    sleep 0.25
done
pkill -f "$app/Contents/MacOS/$name" >/dev/null 2>&1 || true

if [ ! -s "$png" ]; then
    echo "macos-run: $name produced no snapshot" >&2
    exit 1
fi
echo "macos-run: $png"
