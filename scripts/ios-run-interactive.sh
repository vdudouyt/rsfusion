#!/bin/bash
# Build one example and launch it as a real .app in the iOS Simulator.
#
# Unlike scripts/ios-run.sh this does NOT snapshot or exit: the app runs its
# normal event loop, so it can be tapped, typed into and quit by hand. Use it
# for the manual pass on a Mac with a visible simulator.
#
#     scripts/ios-run-interactive.sh counter
#     scripts/ios-run-interactive.sh counter /tmp/my-ios-apps
#
# Set IOS_SIM_DEVICE to pick a specific simulator (UDID or unique device name);
# otherwise a booted simulator or the first available iPhone is used. Set
# IOS_SIM_APPEARANCE=light|dark to switch the simulator appearance before launch;
# unlike ios-run.sh it is left in that appearance for the interactive session.
set -euo pipefail

name="${1:?usage: ios-run-interactive.sh <example> [outdir]}"
out="${2:-/tmp/rsfusion-ios-apps}"
appearance="${IOS_SIM_APPEARANCE:-}"
if [ -n "$appearance" ]; then
    case "$appearance" in
        light|dark) ;;
        *)
            echo "ios-run-interactive: IOS_SIM_APPEARANCE must be 'light' or 'dark' (got '$appearance')" >&2
            exit 1
            ;;
    esac
fi
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

target="${IOS_TARGET:-x86_64-apple-ios}"
target_dir="${CARGO_TARGET_DIR:-target}"
case "$target_dir" in
    /*) ;;
    *) target_dir="$root/$target_dir" ;;
esac

if ! command -v xcrun >/dev/null 2>&1; then
    echo "ios-run-interactive: xcrun not found; run this on a Mac with Xcode installed" >&2
    exit 1
fi

echo "ios-run-interactive: building $name for $target"
cargo build --example "$name" --target "$target"

bin="$target_dir/$target/debug/examples/$name"
if [ ! -f "$bin" ]; then
    echo "ios-run-interactive: missing built executable $bin" >&2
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
    echo "ios-run-interactive: ad-hoc codesign failed for $app" >&2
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
    echo "ios-run-interactive: no iOS Simulator found; install an iOS Simulator runtime in Xcode or set IOS_SIM_DEVICE" >&2
    exit 1
fi

echo "ios-run-interactive: booting simulator $device"
xcrun simctl boot "$device" >/dev/null 2>&1 || true
if ! xcrun simctl bootstatus "$device" -b >/dev/null; then
    echo "ios-run-interactive: simulator $device failed to boot" >&2
    exit 1
fi
open -a Simulator >/dev/null 2>&1 || true
if [ -n "$appearance" ]; then
    if ! xcrun simctl ui "$device" appearance "$appearance" >/dev/null; then
        echo "ios-run-interactive: warning: failed to set simulator appearance to $appearance" >&2
    fi
fi

echo "ios-run-interactive: installing $app"
if ! xcrun simctl install "$device" "$app"; then
    echo "ios-run-interactive: failed to install $app on simulator $device" >&2
    exit 1
fi

xcrun simctl terminate "$device" "$bundle_id" >/dev/null 2>&1 || true
if ! xcrun simctl launch "$device" "$bundle_id" >/dev/null; then
    echo "ios-run-interactive: failed to launch $bundle_id on simulator $device" >&2
    exit 1
fi
echo "launched: $app"
echo "ios-run-interactive: simulator $device, bundle $bundle_id"
