#!/bin/bash
# Build one example as a signed debug APK for the Android emulator.
#
#     scripts/android-build.sh counter [outdir]
#
# Output goes to <outdir>/<example>.apk (default target/android/). Build
# intermediates live under target/android/build and target/<rust-target>/.
# Progress is printed to stderr; the final APK path is printed to stdout.
#
# The Java host is compiled once with javac against android.jar, dexed with d8,
# and repackaged with the Rust cdylib from android/harness. No Gradle/AndroidX
# is used. A debug keystore is generated under target/android/ if missing.
set -euo pipefail

name="${1:?usage: android-build.sh <example> [outdir]}"
out_arg="${2:-}"

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

# Keep stdout clean for the final APK path; all progress and tool output goes to
# stderr. fd 3 keeps the original stdout for the last line.
exec 3>&1
exec 1>&2
log() { echo "android-build: $*"; }

if [ ! -f "$root/examples/$name.rs" ]; then
    echo "android-build: unknown example '$name' (no examples/$name.rs)" >&2
    exit 1
fi

if [ -z "${JAVA_HOME:-}" ] && [ -x "$HOME/Android/jdk-17/bin/javac" ]; then
    export JAVA_HOME="$HOME/Android/jdk-17"
fi
if [ -n "${JAVA_HOME:-}" ] && [ -d "$JAVA_HOME/bin" ]; then
    export PATH="$JAVA_HOME/bin:$PATH"
fi
javac="${JAVA_HOME:+$JAVA_HOME/bin/javac}"
keytool="${JAVA_HOME:+$JAVA_HOME/bin/keytool}"
if [ -z "${javac:-}" ] || [ ! -x "$javac" ]; then
    echo "android-build: javac not found; set JAVA_HOME (e.g. $HOME/Android/jdk-17)" >&2
    exit 1
fi
if [ -z "${keytool:-}" ] || [ ! -x "$keytool" ]; then
    echo "android-build: keytool not found under JAVA_HOME=$JAVA_HOME" >&2
    exit 1
fi

if [ -z "${ANDROID_HOME:-}" ]; then
    if [ -n "${ANDROID_SDK_ROOT:-}" ]; then
        ANDROID_HOME="$ANDROID_SDK_ROOT"
    elif [ -d "$HOME/Android/sdk" ]; then
        ANDROID_HOME="$HOME/Android/sdk"
    else
        echo "android-build: ANDROID_HOME/ANDROID_SDK_ROOT not set and $HOME/Android/sdk missing" >&2
        exit 1
    fi
fi
export ANDROID_HOME
export ANDROID_SDK_ROOT="${ANDROID_SDK_ROOT:-$ANDROID_HOME}"

if [ -z "${ANDROID_NDK_HOME:-}" ]; then
    if [ -d "$ANDROID_HOME/ndk" ]; then
        ANDROID_NDK_HOME="$(find "$ANDROID_HOME/ndk" -mindepth 1 -maxdepth 1 -type d 2>/dev/null | sort -V | tail -n 1 || true)"
    fi
fi
if [ -z "${ANDROID_NDK_HOME:-}" ] || [ ! -d "$ANDROID_NDK_HOME" ]; then
    echo "android-build: Android NDK not found; set ANDROID_NDK_HOME" >&2
    exit 1
fi
export ANDROID_NDK_HOME

platform_jar="${ANDROID_PLATFORM_JAR:-$ANDROID_HOME/platforms/android-34/android.jar}"
if [ ! -f "$platform_jar" ]; then
    candidate="$(find "$ANDROID_HOME/platforms" -name android.jar 2>/dev/null | sort -V | tail -n 1 || true)"
    if [ -n "$candidate" ]; then
        platform_jar="$candidate"
    fi
fi
if [ ! -f "$platform_jar" ]; then
    echo "android-build: platform android.jar not found under $ANDROID_HOME/platforms" >&2
    exit 1
fi

build_tools="${ANDROID_BUILD_TOOLS:-$ANDROID_HOME/build-tools/34.0.0}"
if [ ! -d "$build_tools" ]; then
    candidate="$(find "$ANDROID_HOME/build-tools" -mindepth 1 -maxdepth 1 -type d 2>/dev/null | sort -V | tail -n 1 || true)"
    if [ -n "$candidate" ]; then
        build_tools="$candidate"
    fi
fi
if [ ! -d "$build_tools" ]; then
    echo "android-build: Android build-tools not found under $ANDROID_HOME/build-tools" >&2
    exit 1
fi
for tool in aapt2 d8 zipalign apksigner; do
    if [ ! -x "$build_tools/$tool" ]; then
        echo "android-build: missing $build_tools/$tool" >&2
        exit 1
    fi
done
export PATH="$build_tools:$PATH"

android_target="${RSFUSION_ANDROID_TARGET:-x86_64-linux-android}"
case "$android_target" in
    x86_64-linux-android)
        abi="x86_64"
        clang_prefix="x86_64-linux-android24"
        ;;
    aarch64-linux-android)
        abi="arm64-v8a"
        clang_prefix="aarch64-linux-android24"
        ;;
    *)
        echo "android-build: unsupported RSFUSION_ANDROID_TARGET '$android_target'" >&2
        exit 1
        ;;
esac

toolchain_root="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt"
if [ -d "$toolchain_root/linux-x86_64" ]; then
    host_tag="linux-x86_64"
else
    host_tag="$(find "$toolchain_root" -mindepth 1 -maxdepth 1 -type d 2>/dev/null | head -n 1 | xargs -r basename || true)"
fi
clang="$toolchain_root/${host_tag:-linux-x86_64}/bin/${clang_prefix}-clang"
ar_bin="$toolchain_root/${host_tag:-linux-x86_64}/bin/llvm-ar"
if [ ! -x "$clang" ]; then
    echo "android-build: NDK clang not found at $clang" >&2
    exit 1
fi

out="${out_arg:-$root/target/android}"
case "$out" in
    /*) ;;
    *) out="$root/$out" ;;
esac
mkdir -p "$out"
out="$(cd "$out" && pwd)"
work="$root/target/android/build"
mkdir -p "$work"
apk="$out/$name.apk"

profile="${RSFUSION_ANDROID_PROFILE:-release}"
case "$profile" in
    debug) cargo_profile_args=() ;;
    release) cargo_profile_args=(--release) ;;
    *)
        echo "android-build: RSFUSION_ANDROID_PROFILE must be debug or release (got '$profile')" >&2
        exit 1
        ;;
esac

log "building $name for $android_target ($profile)"
triple_upper="$(printf '%s' "$android_target" | tr '[:lower:]-' '[:upper:]_')"
export CARGO_TARGET_DIR="$root/target"
export "CARGO_TARGET_${triple_upper}_LINKER=$clang"
export "CARGO_TARGET_${triple_upper}_AR=$ar_bin"
RSFUSION_ANDROID_EXAMPLE="$name" cargo build --locked \
    --manifest-path "$root/android/harness/Cargo.toml" \
    --target "$android_target" \
    "${cargo_profile_args[@]}" >&2
so="$root/target/$android_target/$profile/librsfusion_app.so"
if [ ! -f "$so" ]; then
    echo "android-build: missing built cdylib $so" >&2
    exit 1
fi

host_dir="$root/android/host"
classes="$work/classes"
dex_dir="$work/dex"
java_stamp="$work/java.stamp"

# Hash the complete source list/content plus tool/platform paths and metadata,
# so edits, deletions, renames or tool/platform changes all invalidate the
# cached Java classes and dex output.
java_cache_key() {
    local keyfile="$work/java-cache-input.txt"
    : >"$keyfile"
    {
        echo "javac=$javac"
        "$javac" -version 2>&1 || true
        echo "platform=$platform_jar"
        echo "build_tools=$build_tools"
        "$build_tools/d8" --version 2>&1 || true
        stat -c '%n %s %Y' "$platform_jar" "$javac" "$keytool" \
            "$build_tools/aapt2" "$build_tools/d8" "$build_tools/zipalign" \
            "$build_tools/apksigner" 2>/dev/null || true
    } >>"$keyfile"
    while IFS= read -r source; do
        printf 'source=%s\n' "$source" >>"$keyfile"
        sha256sum "$source" >>"$keyfile"
    done < <(find "$host_dir/src" -name '*.java' | LC_ALL=C sort)
    sha256sum "$host_dir/AndroidManifest.xml" >>"$keyfile"
    local key
    key="$(sha256sum "$keyfile" | awk '{print $1}')"
    rm -f "$keyfile"
    printf '%s' "$key"
}

java_key="$(java_cache_key)"
need_java=1
if [ -f "$java_stamp" ] && [ "$(cat "$java_stamp")" = "$java_key" ] && [ -d "$classes" ] && [ -f "$dex_dir/classes.dex" ]; then
    need_java=0
fi
if [ "$need_java" -eq 1 ]; then
    log "compiling Java host"
    rm -rf "$classes" "$dex_dir"
    mkdir -p "$classes" "$dex_dir"
    java_sources=()
    while IFS= read -r source; do
        java_sources+=("$source")
    done < <(find "$host_dir/src" -name '*.java' | sort)
    if [ "${#java_sources[@]}" -eq 0 ]; then
        echo "android-build: no Java sources under $host_dir/src" >&2
        exit 1
    fi
    "$javac" -source 8 -target 8 -Xlint:-options \
        -classpath "$platform_jar" -d "$classes" "${java_sources[@]}" >&2
    class_files=()
    while IFS= read -r class_file; do
        class_files+=("$class_file")
    done < <(find "$classes" -name '*.class' | sort)
    "$build_tools/d8" --release --lib "$platform_jar" --min-api 24 \
        --output "$dex_dir" "${class_files[@]}" >&2
    printf '%s\n' "$java_key" >"$java_stamp"
fi

base="$work/base-unsigned.apk"
rm -f "$base"
log "linking manifest and resources"
"$build_tools/aapt2" link \
    -o "$base" \
    -I "$platform_jar" \
    --manifest "$host_dir/AndroidManifest.xml" \
    --min-sdk-version 24 \
    --target-sdk-version 34 >&2

stage="$work/stage"
rm -rf "$stage"
mkdir -p "$stage/lib/$abi"
cp "$dex_dir/classes.dex" "$stage/classes.dex"
cp "$so" "$stage/lib/$abi/librsfusion_app.so"
(
    cd "$stage"
    zip -q -0 "$base" classes.dex "lib/$abi/librsfusion_app.so"
) >&2

aligned="$work/aligned.apk"
rm -f "$aligned"
"$build_tools/zipalign" -f -p 4 "$base" "$aligned" >&2

keystore="$root/target/android/debug.keystore"
if [ ! -f "$keystore" ]; then
    log "generating debug keystore under target/android/"
    mkdir -p "$(dirname "$keystore")"
    "$keytool" -genkeypair \
        -keystore "$keystore" \
        -storepass android -keypass android \
        -alias androiddebugkey \
        -keyalg RSA -keysize 2048 -validity 10000 \
        -dname "CN=Android Debug,O=Android,C=US" >&2
fi

rm -f "$apk"
"$build_tools/apksigner" sign \
    --ks "$keystore" \
    --ks-pass pass:android --key-pass pass:android \
    --out "$apk" "$aligned" >&2
"$build_tools/apksigner" verify "$apk" >&2

if [ ! -f "$apk" ]; then
    echo "android-build: APK was not produced at $apk" >&2
    exit 1
fi
log "built $apk"
echo "$apk" >&3
