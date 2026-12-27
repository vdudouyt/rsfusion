#!/bin/bash
# Build an Android example, run it on the emulator and capture a PNG snapshot.
#
#     scripts/android-run.sh counter [outdir]
#
# With RSFUSION_ANDROID_SSH set (e.g. user@host) the APK is copied to that Mac,
# which must have the emulator/adb under $HOME/Library/Android/sdk. Without it,
# a local adb/emulator is used. An already-running emulator (AVD selected by
# RSFUSION_ANDROID_AVD, default rsfusion_api34) is reused; if none is running,
# one is started headless and the script waits for sys.boot_completed=1.
#
# The APK is installed, HostActivity is launched with
# --es rsfusion_snapshot <file>, and the PNG written under the app's external
# files dir (or internal files dir fallback) is pulled to
# <outdir>/<example>.png. Progress goes to stderr; the final PNG path is printed
# on stdout. Failures stop the app, save logcat to <outdir>/<example>.log, print
# useful excerpts, and exit non-zero. A snapshot timeout prevents hangs.
set -euo pipefail

name="${1:?usage: android-run.sh <example> [outdir]}"
out_arg="${2:-/tmp/opencode/android-shots}"
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

case "$out_arg" in
    /*) out="$out_arg" ;;
    *) out="$root/$out_arg" ;;
esac
mkdir -p "$out"
out="$(cd "$out" && pwd)"

log() { echo "android-run: $*" >&2; }

quote_one() {
    local s="$1"
    s="${s//\'/\'\\\'\'}"
    printf "'%s'" "$s"
}

remote="${RSFUSION_ANDROID_SSH:-}"
remote_adb_cmd='$HOME/Library/Android/sdk/platform-tools/adb'
remote_emulator_cmd='$HOME/Library/Android/sdk/emulator/emulator'
ssh_opts=(-o BatchMode=yes -o ConnectTimeout=15 -o StrictHostKeyChecking=accept-new -o ServerAliveInterval=15)
scp_opts=(-o BatchMode=yes -o ConnectTimeout=15 -o StrictHostKeyChecking=accept-new)
if [ -n "${RSFUSION_ANDROID_SSH_PORT:-}" ]; then
    ssh_opts+=(-p "$RSFUSION_ANDROID_SSH_PORT")
    scp_opts+=(-P "$RSFUSION_ANDROID_SSH_PORT")
fi

if [ -z "$remote" ]; then
    if [ -z "${ANDROID_HOME:-}" ]; then
        if [ -n "${ANDROID_SDK_ROOT:-}" ]; then
            ANDROID_HOME="$ANDROID_SDK_ROOT"
        elif [ -d "$HOME/Android/sdk" ]; then
            ANDROID_HOME="$HOME/Android/sdk"
        fi
    fi
    adb_bin="${ANDROID_ADB:-}"
    if [ -z "$adb_bin" ]; then
        for candidate in \
            "${ANDROID_HOME:+$ANDROID_HOME/platform-tools/adb}" \
            "$HOME/Android/sdk/platform-tools/adb" \
            "$(command -v adb 2>/dev/null || true)"; do
            if [ -n "$candidate" ] && [ -x "$candidate" ]; then
                adb_bin="$candidate"
                break
            fi
        done
    fi
    if [ -z "$adb_bin" ] || [ ! -x "$adb_bin" ]; then
        echo "android-run: adb not found; set ANDROID_HOME or ANDROID_ADB" >&2
        exit 1
    fi
    emulator_bin="${ANDROID_EMULATOR:-}"
    if [ -z "$emulator_bin" ]; then
        for candidate in \
            "${ANDROID_HOME:+$ANDROID_HOME/emulator/emulator}" \
            "$HOME/Android/sdk/emulator/emulator"; do
            if [ -n "$candidate" ] && [ -x "$candidate" ]; then
                emulator_bin="$candidate"
                break
            fi
        done
    fi
    emulator_bin="${emulator_bin:-$HOME/Android/sdk/emulator/emulator}"
fi

device_adb() {
    if [ -n "$remote" ]; then
        local cmd="$remote_adb_cmd"
        local arg
        for arg in "$@"; do
            cmd+=" $(quote_one "$arg")"
        done
        ssh "${ssh_opts[@]}" "$remote" "$cmd"
    else
        "$adb_bin" "$@"
    fi
}

avd="${RSFUSION_ANDROID_AVD:-rsfusion_api34}"
pkg="dev.rsfusion.android.host"
remote_apk=""

cleanup_remote_apk() {
    if [ -n "$remote_apk" ] && [ -n "$remote" ]; then
        ssh "${ssh_opts[@]}" "$remote" "rm -f $(quote_one "$remote_apk")" >/dev/null 2>&1 || true
        remote_apk=""
    fi
}
trap cleanup_remote_apk EXIT

# Fail fast on SSH auth/connectivity (BatchMode=yes prevents password prompts).
if [ -n "$remote" ]; then
    log "checking SSH connection to $remote"
    if ! ssh "${ssh_opts[@]}" "$remote" "true" >/dev/null 2>&1; then
        echo "android-run: SSH probe failed for $remote (check non-interactive key/agent auth)" >&2
        exit 1
    fi
    if ! ssh "${ssh_opts[@]}" "$remote" \
        "test -x $remote_adb_cmd && test -x $remote_emulator_cmd" >/dev/null 2>&1; then
        echo "android-run: remote Mac is missing \$HOME/Library/Android/sdk/platform-tools/adb or emulator/emulator" >&2
        exit 1
    fi
fi

log "building $name"
apk="$("$root/scripts/android-build.sh" "$name")"
if [ ! -f "$apk" ]; then
    echo "android-run: android-build did not produce an APK (got '$apk')" >&2
    exit 1
fi

show_emulator_log() {
    if [ -n "$remote" ]; then
        log "emulator log tail (/tmp/rsfusion-emulator.log on $remote):"
        ssh "${ssh_opts[@]}" "$remote" "tail -n 40 /tmp/rsfusion-emulator.log 2>/dev/null || true" >&2 2>/dev/null || true
    else
        log "emulator log tail ($root/target/android/emulator.log):"
        tail -n 40 "$root/target/android/emulator.log" >&2 2>/dev/null || true
    fi
}

start_emulator() {
    log "no running emulator; starting AVD $avd headless"
    if [ -n "$remote" ]; then
        ssh "${ssh_opts[@]}" "$remote" \
            "nohup $remote_emulator_cmd -avd $(quote_one "$avd") -no-window -no-audio -no-boot-anim -no-snapshot -gpu swiftshader_indirect -memory 2048 -cores 2 -no-metrics </dev/null >/tmp/rsfusion-emulator.log 2>&1 &" \
            >/dev/null 2>&1
    else
        if [ ! -x "$emulator_bin" ]; then
            echo "android-run: emulator binary not found at $emulator_bin" >&2
            exit 1
        fi
        nohup "$emulator_bin" -avd "$avd" -no-window -no-audio -no-boot-anim \
            -no-snapshot -gpu swiftshader_indirect -memory 2048 -cores 2 -no-metrics \
            </dev/null >"$root/target/android/emulator.log" 2>&1 &
    fi
}

boot_timeout="${RSFUSION_ANDROID_BOOT_TIMEOUT:-240}"
boot_deadline=$(( $(date +%s) + boot_timeout ))
last_boot_log=$(date +%s)
device_serial=""
start_checked=0
while [ "$(date +%s)" -le "$boot_deadline" ]; do
    if [ -z "$device_serial" ]; then
        listed="$(device_adb devices 2>/dev/null | tr -d '\r' || true)"
        device_serial="$(printf '%s\n' "$listed" | awk 'NR>1 && $2 == "device" { print $1; exit }')"
        any_known="$(printf '%s\n' "$listed" | awk 'NR>1 && $1 != "" { print $1; exit }')"
        if [ -z "$any_known" ] && [ "$start_checked" -eq 0 ]; then
            start_emulator
            start_checked=1
        elif [ -n "$any_known" ] && [ "$start_checked" -eq 0 ]; then
            log "waiting for existing device $any_known to boot"
            start_checked=1
        fi
    fi
    if [ -n "$device_serial" ]; then
        state="$(device_adb -s "$device_serial" get-state 2>/dev/null | tr -d '\r\n' || true)"
        if [ "$state" = "device" ]; then
            boot="$(device_adb -s "$device_serial" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r\n' || true)"
            if [ "$boot" = "1" ]; then
                break
            fi
        elif [ -z "$state" ]; then
            device_serial=""
        fi
    fi
    now=$(date +%s)
    if [ $((now - last_boot_log)) -ge 15 ]; then
        log "waiting for emulator boot_completed=1 (${avd})"
        last_boot_log=$now
    fi
    sleep 2
done

if [ -z "$device_serial" ]; then
    echo "android-run: no emulator device appeared within ${boot_timeout}s" >&2
    device_adb devices >&2 2>&1 || true
    show_emulator_log
    exit 1
fi
boot="$(device_adb -s "$device_serial" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r\n' || true)"
if [ "$boot" != "1" ]; then
    echo "android-run: emulator $device_serial did not finish booting within ${boot_timeout}s" >&2
    device_adb devices >&2 2>&1 || true
    show_emulator_log
    exit 1
fi
log "using device $device_serial"

dev_adb() {
    device_adb -s "$device_serial" "$@"
}

snap_name=""
cleanup_snapshot_files() {
    if [ -n "${device_serial:-}" ] && [ -n "${snap_name:-}" ]; then
        dev_adb shell rm -f "/sdcard/Android/data/$pkg/files/$snap_name" >/dev/null 2>&1 || true
        dev_adb shell run-as "$pkg" rm -f "files/$snap_name" >/dev/null 2>&1 || true
    fi
}

collect_failure() {
    local reason="$1"
    log "FAILED: $reason"
    if [ -n "$device_serial" ]; then
        dev_adb shell am force-stop "$pkg" >/dev/null 2>&1 || true
    fi
    local logfile="$out/$name.log"
    if [ -n "$device_serial" ]; then
        dev_adb logcat -d -v threadtime -t 1000 >"$logfile" 2>/dev/null || true
    else
        : >"$logfile"
    fi
    log "logcat saved to $logfile"
    if [ -s "$logfile" ]; then
        {
            grep -E "rsfusion|AndroidRuntime|FATAL EXCEPTION|dev\.rsfusion" "$logfile" | tail -n 100 || true
            echo "--- logcat tail ---"
            tail -n 40 "$logfile"
        } >&2
    fi
    log "adb devices:"
    device_adb devices >&2 2>&1 || true
    cleanup_snapshot_files
    cleanup_remote_apk
    exit 1
}

log "installing $name"
if [ -n "$remote" ]; then
    remote_apk="/tmp/rsfusion-android-$name-$$.apk"
    if ! scp "${scp_opts[@]}" "$apk" "$remote:$remote_apk" >&2; then
        collect_failure "scp of APK to $remote failed"
    fi
    install_target="$remote_apk"
else
    install_target="$apk"
fi
if ! install_out="$(dev_adb install -r "$install_target" 2>&1)"; then
    printf '%s\n' "$install_out" >&2
    collect_failure "adb install failed"
fi
if ! grep -q "Success" <<<"$install_out"; then
    printf '%s\n' "$install_out" >&2
    collect_failure "adb install did not report Success"
fi

snap_name="rsfusion-$name-$$.png"
log "launching $pkg/.HostActivity (snapshot $snap_name)"
dev_adb shell am force-stop "$pkg" >/dev/null 2>&1 || true
dev_adb logcat -c >/dev/null 2>&1 || true
dev_adb shell rm -f "/sdcard/Android/data/$pkg/files/$snap_name" >/dev/null 2>&1 || true
launch_status=0
launch_out="$(dev_adb shell am start -W -n "$pkg/.HostActivity" \
    --es rsfusion_snapshot "$snap_name" 2>&1)" || launch_status=$?
if [ "$launch_status" -ne 0 ] || grep -q "Error" <<<"$launch_out"; then
    printf '%s\n' "$launch_out" >&2
    collect_failure "am start failed"
fi

device_process_alive() {
    local pid
    pid="$(dev_adb shell pidof "$pkg" 2>/dev/null | tr -d '\r\n' || true)"
    if [ -n "$pid" ]; then
        return 0
    fi
    dev_adb shell ps -A 2>/dev/null | tr -d '\r' | grep -q "$pkg"
}

snapshot_timeout="${RSFUSION_ANDROID_SNAPSHOT_TIMEOUT:-40}"
snap_deadline=$(( $(date +%s) + snapshot_timeout ))
launch_epoch=$(date +%s)
result_path=""
snap_failed=0
failure_reason=""
poll_sleep="0.5"
[ -n "$remote" ] && poll_sleep="1"
while [ "$(date +%s)" -le "$snap_deadline" ]; do
    logcat_tail="$(dev_adb logcat -d -v brief -s rsfusion:V AndroidRuntime:E libc:E 2>/dev/null || true)"
    result_path="$(printf '%s\n' "$logcat_tail" | tr -d '\r' \
        | grep -F "RSFUSION_SNAPSHOT " | grep -F "$snap_name" \
        | sed -n 's/.*RSFUSION_SNAPSHOT \([^ ]*\).*/\1/p' | tail -n 1 || true)"
    if [ -n "$result_path" ]; then
        break
    fi
    if grep -qE \
        "RSFUSION_SNAPSHOT_FAILED|RSFUSION_SNAPSHOT_ERROR|RSFUSION_START_FAILED|nativeStart panic|nativeStart init failed|nativeStart spawn failed|core thread panic|FATAL EXCEPTION|Process: dev\.rsfusion\.android\.host|Fatal signal" \
        <<<"$logcat_tail"; then
        snap_failed=1
        failure_reason="app reported a start/snapshot failure"
        break
    fi
    if [ $(( $(date +%s) - launch_epoch )) -ge 1 ] && ! device_process_alive; then
        snap_failed=1
        failure_reason="process $pkg exited before producing a snapshot"
        break
    fi
    sleep "$poll_sleep"
done

if [ -z "$result_path" ]; then
    if [ "$snap_failed" -eq 1 ]; then
        collect_failure "${failure_reason:-app reported a start/snapshot failure}"
    fi
    collect_failure "no snapshot produced within ${snapshot_timeout}s"
fi

tmp_png="$out/.$name.$$.png"
rm -f "$tmp_png"
png="$out/$name.png"
rm -f "$png"
fetched=0

try_pull() {
    local device_path="$1"
    rm -f "$tmp_png"
    if [ -n "$remote" ]; then
        local remote_tmp="/tmp/rsfusion-pull-$$.png"
        ssh "${ssh_opts[@]}" "$remote" \
            "$remote_adb_cmd -s $(quote_one "$device_serial") pull $(quote_one "$device_path") $(quote_one "$remote_tmp")" \
            >/dev/null 2>&1 || true
        scp "${scp_opts[@]}" "$remote:$remote_tmp" "$tmp_png" >/dev/null 2>&1 || true
        ssh "${ssh_opts[@]}" "$remote" "rm -f $(quote_one "$remote_tmp")" >/dev/null 2>&1 || true
    else
        "$adb_bin" -s "$device_serial" pull "$device_path" "$tmp_png" >/dev/null 2>&1 || true
    fi
    if [ -s "$tmp_png" ]; then
        if [ "$(head -c 8 "$tmp_png" | od -An -tx1 | tr -d ' \n')" = "89504e470d0a1a0a" ]; then
            fetched=1
            return 0
        fi
    fi
    rm -f "$tmp_png"
    return 1
}

case "$result_path" in
    /sdcard/*|/storage/*|/mnt/*|/data/local/*)
        try_pull "$result_path" || true
        ;;
esac
if [ "$fetched" -eq 0 ]; then
    try_pull "/sdcard/Android/data/$pkg/files/$snap_name" || true
fi
if [ "$fetched" -eq 0 ]; then
    rel="files/$snap_name"
    case "$result_path" in
        */files/*)
            rel="files/${result_path#*/files/}"
            ;;
    esac
    rm -f "$tmp_png"
    if [ -n "$remote" ]; then
        ssh "${ssh_opts[@]}" "$remote" \
            "$remote_adb_cmd -s $(quote_one "$device_serial") exec-out run-as $(quote_one "$pkg") cat $(quote_one "$rel")" \
            >"$tmp_png" 2>/dev/null || true
    else
        "$adb_bin" -s "$device_serial" exec-out run-as "$pkg" cat "$rel" >"$tmp_png" 2>/dev/null || true
    fi
    if [ -s "$tmp_png" ] && [ "$(head -c 8 "$tmp_png" | od -An -tx1 | tr -d ' \n')" = "89504e470d0a1a0a" ]; then
        fetched=1
    else
        rm -f "$tmp_png"
    fi
fi

if [ "$fetched" -ne 1 ]; then
    collect_failure "could not retrieve snapshot from device (marker: $result_path)"
fi

mv "$tmp_png" "$png"
dev_adb shell am force-stop "$pkg" >/dev/null 2>&1 || true
cleanup_snapshot_files
cleanup_remote_apk
rm -f "$out/$name.log"
log "snapshot saved to $png"
echo "$png"
