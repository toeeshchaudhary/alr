#!/usr/bin/env bash
# End-to-end: an ARM64-only JNI library runs on Tachyon inside Android 16's x86-64 ART.
# Needs: alr built (alr/target/debug/alr), the x86-64 Android sysroot, demo/fixtures/arm64-native.apk,
# javac, and the cached D8 (~/.cache/alr/tools). Passes if the Java side prints what the ARM code returned.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"; ROOT="$(cd "$HERE/../../../.." && pwd)"
SYS="${ALR_ANDROID_SYSROOT:-$HOME/.cache/alr/android16/sysroot}"
T="${TMPDIR:-/tmp}/tachyon-e2e"; rm -rf "$T"; mkdir -p "$T/out" "$T/dex" "$T/arm"
"$ROOT/alr/tachyon/build-android.sh" "$ROOT/alr/tachyon/nb" >/dev/null
SO="${CARGO_TARGET_DIR_NB:-/tmp/tachyon-android-nb}/x86_64-linux-android/release/libtachyon.so"
(cd "$T/arm" && unzip -q -o "$ROOT/demo/fixtures/arm64-native.apk" 'lib/arm64-v8a/*' && cp lib/arm64-v8a/libarm64native.so "$T/libhello.so")
javac --release 17 -d "$T/out" "$HERE/com/example/arm64native/MainActivity.java"
jar --create --file "$T/cls.jar" -C "$T/out" .
java -cp "$HOME/.cache/alr/tools/r8.jar" com.android.tools.r8.D8 --min-api 36 --lib "$HOME/.cache/alr/tools/android36.jar" --output "$T/dex" "$T/cls.jar"
cp "$SO" "$SYS/system/lib64/"; : > "$SYS/data/tachyon-bridge.log"
trap 'rm -f "$SYS/system/lib64/libtachyon.so" "$SYS/data/tachyon-bridge.log"' EXIT
OUT="$(ALR_ART_FLAGS='-XX:NativeBridge=libtachyon.so -Xforce-nb-testing' "$ROOT/alr/target/debug/alr" art --sysroot "$SYS" --lib "$T/libhello.so" "$T/dex/classes.dex" com.example.arm64native.MainActivity 2>&1)"
echo "$OUT"; grep '^\[tachyon\]' "$SYS/data/tachyon-bridge.log" || true
echo "$OUT" | grep -q 'native said: hello from native JNI' && echo "E2E PASS" || { echo "E2E FAIL"; exit 1; }
