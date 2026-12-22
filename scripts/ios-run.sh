#!/bin/bash
# Render one example's window to a PNG in an iOS Simulator and exit.
#
# Run from the repository root on the Mac (or in a synced copy):
#
#     scripts/ios-run.sh counter /tmp/rsfusion-ios-shots
#
# The example is built for the x86_64 iOS Simulator, wrapped in a minimal .app
# bundle, ad-hoc signed, installed into a booted simulator and launched with
# `--rsfusion-snapshot <path-inside-app-tmp>`. The PNG is copied out to
# <outdir>/<example>.png. Set IOS_SIM_DEVICE to pick a specific simulator
# (UDID or unique device name); otherwise a booted simulator or the first
# available iPhone is used.
#
# Exit code is non-zero if the app did not produce a snapshot.
set -euo pipefail

name="${1:?usage: ios-run.sh <example> [outdir]}"
out="${2:-/tmp/rsfusion-ios-shots}"
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

target="${IOS_TARGET:-x86_64-apple-ios}"
target_dir="${CARGO_TARGET_DIR:-target}"
case "$target_dir" in
    /*) ;;
    *) target_dir="$root/$target_dir" ;;
esac

if ! command -v xcrun >/dev/null 2>&1; then
    echo "ios-run: xcrun not found; run this on a Mac with Xcode installed" >&2
    exit 1
fi

echo "ios-run: building $name for $target"
cargo build --example "$name" --target "$target"

bin="$target_dir/$target/debug/examples/$name"
if [ ! -f "$bin" ]; then
    echo "ios-run: missing built executable $bin" >&2
    exit 1
fi

mkdir -p "$out"
app="$out/$name.app"
rm -rf "$app"
mkdir -p "$app"
cp "$bin" "$app/$name"

bundle_id="dev.rsfusion.ios.$name.$$"
cat > "$app/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>$name</string>
<key>CFBundleIdentifier</key><string>$bundle_id</string>
<key>CFBundleName</key><string>$name</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>1.0</string>
<key>CFBundleVersion</key><string>1</string>
<key>MinimumOSVersion</key><string>15.0</string>
<key>CFBundleSupportedPlatforms</key><array><string>iPhoneSimulator</string></array>
<key>UILaunchScreen</key><dict/>
<key>LSRequiresIPhoneOS</key><true/>
<key>UISupportedInterfaceOrientations</key><array>
<string>UIInterfaceOrientationPortrait</string>
<string>UIInterfaceOrientationLandscapeLeft</string>
<string>UIInterfaceOrientationLandscapeRight</string>
</array>
<key>UISupportedInterfaceOrientations~ipad</key><array>
<string>UIInterfaceOrientationPortrait</string>
<string>UIInterfaceOrientationPortraitUpsideDown</string>
<string>UIInterfaceOrientationLandscapeLeft</string>
<string>UIInterfaceOrientationLandscapeRight</string>
</array>
</dict></plist>
PLIST

if ! codesign --force --sign - "$app"; then
    echo "ios-run: ad-hoc codesign failed for $app" >&2
    exit 1
fi

# Resolve the simulator (UDID or a unique device name from IOS_SIM_DEVICE).
if [ -n "${IOS_SIM_DEVICE:-}" ]; then
    device="$IOS_SIM_DEVICE"
    if [ "$device" = "booted" ]; then
        device="$(xcrun simctl list devices | awk -F '[()]' '/Booted/ {print $2; exit}')"
    fi
    if ! xcrun simctl list devices | grep -qF "($device)"; then
        device="$(xcrun simctl list devices available | awk -v name="$device" -F '[()]' 'index($1, name) {print $2; exit}')"
    fi
else
    device="$(xcrun simctl list devices | awk -F '[()]' '/Booted/ {print $2; exit}')"
    if [ -z "$device" ]; then
        device="$(xcrun simctl list devices available | awk -F '[()]' '/iPhone/ {print $2; exit}')"
    fi
fi
if [ -z "$device" ]; then
    echo "ios-run: no iOS Simulator found; install an iOS Simulator runtime in Xcode or set IOS_SIM_DEVICE" >&2
    exit 1
fi

echo "ios-run: booting simulator $device"
xcrun simctl boot "$device" >/dev/null 2>&1 || true
if ! xcrun simctl bootstatus "$device" -b >/dev/null; then
    echo "ios-run: simulator $device failed to boot" >&2
    exit 1
fi
open -a Simulator >/dev/null 2>&1 || true

echo "ios-run: installing $app"
if ! xcrun simctl install "$device" "$app"; then
    echo "ios-run: failed to install $app on simulator $device" >&2
    exit 1
fi

container="$(xcrun simctl get_app_container "$device" "$bundle_id" data || true)"
if [ -z "$container" ] || [ ! -d "$container" ]; then
    echo "ios-run: could not locate app data container for $bundle_id" >&2
    exit 1
fi
sim_tmp="$container/tmp"
mkdir -p "$sim_tmp"
sim_png="$sim_tmp/$name.png"
rm -f "$sim_png"
png="$out/$name.png"
rm -f "$png"

echo "ios-run: launching $name"
xcrun simctl terminate "$device" "$bundle_id" >/dev/null 2>&1 || true
if ! xcrun simctl launch "$device" "$bundle_id" --rsfusion-snapshot "$sim_png" >/dev/null; then
    echo "ios-run: failed to launch $bundle_id on simulator $device" >&2
    exit 1
fi

found=0
for _ in $(seq 1 120); do
    if [ -s "$sim_png" ]; then
        found=1
        break
    fi
    sleep 0.25
done

if [ "$found" -ne 1 ]; then
    xcrun simctl terminate "$device" "$bundle_id" >/dev/null 2>&1 || true
    echo "ios-run: $name produced no snapshot in 30s (expected $sim_png)" >&2
    echo "ios-run: inspect simulator logs with: xcrun simctl spawn $device log stream --predicate 'process == \"$name\"'" >&2
    exit 1
fi

cp "$sim_png" "$png"
sleep 0.2
xcrun simctl terminate "$device" "$bundle_id" >/dev/null 2>&1 || true
echo "ios-run: $png"
