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
# available iPhone is used. Set IOS_SIM_APPEARANCE=light|dark to switch the
# simulator appearance for the run; the previous appearance is restored when
# the script exits.
#
# Exit code is non-zero if the app did not produce a snapshot.
set -euo pipefail

name="${1:?usage: ios-run.sh <example> [outdir]}"
out="${2:-/tmp/rsfusion-ios-shots}"
appearance="${IOS_SIM_APPEARANCE:-}"
if [ -n "$appearance" ]; then
    case "$appearance" in
        light|dark) ;;
        *)
            echo "ios-run: IOS_SIM_APPEARANCE must be 'light' or 'dark' (got '$appearance')" >&2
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

previous_appearance=""
restore_appearance() {
    if [ -n "${previous_appearance:-}" ]; then
        xcrun simctl ui "$device" appearance "$previous_appearance" >/dev/null 2>&1 || true
        previous_appearance=""
    fi
}
trap restore_appearance EXIT
if [ -n "$appearance" ]; then
    previous_appearance="$(xcrun simctl ui "$device" appearance 2>/dev/null | tr -d '[:space:]' || true)"
    case "$previous_appearance" in
        light|dark) ;;
        *) previous_appearance="" ;;
    esac
    if ! xcrun simctl ui "$device" appearance "$appearance" >/dev/null; then
        echo "ios-run: warning: failed to set simulator appearance to $appearance" >&2
        previous_appearance=""
    fi
fi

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

log="$out/$name.log"
rm -f "$log"

echo "ios-run: launching $name"
xcrun simctl terminate "$device" "$bundle_id" >/dev/null 2>&1 || true
# `--console` blocks until the app exits and captures its stdout/stderr; keep
# it in the background so the snapshot poll and timeout still work as before.
xcrun simctl launch --console "$device" "$bundle_id" --rsfusion-snapshot "$sim_png" >"$log" 2>&1 &
launch_pid=$!

found=0
exited=0
for _ in $(seq 1 120); do
    if [ -s "$sim_png" ]; then
        found=1
        break
    fi
    if ! kill -0 "$launch_pid" 2>/dev/null; then
        exited=1
        break
    fi
    sleep 0.25
done

if [ "$found" -ne 1 ]; then
    xcrun simctl terminate "$device" "$bundle_id" >/dev/null 2>&1 || true
    kill "$launch_pid" 2>/dev/null || true
    if [ "$exited" -eq 1 ]; then
        launch_status=0
        wait "$launch_pid" 2>/dev/null || launch_status=$?
        echo "ios-run: $name exited before producing a snapshot (status $launch_status)" >&2
    else
        wait "$launch_pid" 2>/dev/null || true
        echo "ios-run: $name produced no snapshot in 30s (expected $sim_png)" >&2
    fi
    if [ -s "$log" ]; then
        echo "ios-run: captured app output ($log):" >&2
        tail -n 40 "$log" >&2
    else
        echo "ios-run: no app output was captured" >&2
    fi
    echo "ios-run: inspect simulator logs with: xcrun simctl spawn $device log stream --predicate 'process == \"$name\"'" >&2
    exit 1
fi

cp "$sim_png" "$png"
sleep 0.2
xcrun simctl terminate "$device" "$bundle_id" >/dev/null 2>&1 || true
wait "$launch_pid" 2>/dev/null || true
rm -f "$log"
echo "ios-run: $png"
