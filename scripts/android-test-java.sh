#!/bin/bash
# Compile the Android Java host and run the lightweight Java host tests.
#
#     scripts/android-test-java.sh
#
# Requires JAVA_HOME (or $HOME/Android/jdk-17) and ANDROID_HOME/ANDROID_SDK_ROOT
# (or $HOME/Android/sdk) with a platform android.jar.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

export JAVA_HOME="${JAVA_HOME:-$HOME/Android/jdk-17}"
export PATH="$JAVA_HOME/bin:$PATH"
javac="$JAVA_HOME/bin/javac"
java="$JAVA_HOME/bin/java"
if [ ! -x "$javac" ] || [ ! -x "$java" ]; then
    echo "android-test-java: JDK not found at JAVA_HOME=$JAVA_HOME" >&2
    exit 1
fi

android_home="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Android/sdk}}"
platform_jar="${ANDROID_PLATFORM_JAR:-$android_home/platforms/android-34/android.jar}"
if [ ! -f "$platform_jar" ]; then
    candidate="$(find "$android_home/platforms" -name android.jar 2>/dev/null | sort -V | tail -n 1 || true)"
    platform_jar="$candidate"
fi
if [ -z "$platform_jar" ] || [ ! -f "$platform_jar" ]; then
    echo "android-test-java: platform android.jar not found under $android_home/platforms" >&2
    exit 1
fi

work="$(mktemp -d "${TMPDIR:-/tmp}/rsfusion-java-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/classes" "$work/test-classes"

"$javac" -source 8 -target 8 -Xlint:all,-options -Xlint:-options -classpath "$platform_jar" \
    -d "$work/classes" $(find android/host/src -name '*.java' | sort)
"$javac" -source 8 -target 8 -Xlint:-options -classpath "$work/classes:$platform_jar" \
    -d "$work/test-classes" $(find android/host/test -name '*.java' | sort)
"$java" -classpath "$work/test-classes:$work/classes:$platform_jar" \
    dev.rsfusion.android.host.NativeShortcutsTest
