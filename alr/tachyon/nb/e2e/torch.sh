#!/usr/bin/env bash
# Run an ARM64-only APK (default: Torch Client) on the x86-64 Android 16 framework with the
# Tachyon native bridge translating its ARM64 libraries. Logs: $SYS/data/tachyon-bridge.log
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"; ROOT="$(cd "$HERE/../../../.." && pwd)"
SYS="${ALR_ANDROID_SYSROOT:-$HOME/.cache/alr/android16/sysroot}"
APK="${1:-$HOME/.cache/alr/apks/com.torchclient.game_15.apk}"
SECS="${SECS:-20}"
"$ROOT/alr/tachyon/build-android.sh" "$ROOT/alr/tachyon/nb" >/dev/null
SO="${CARGO_TARGET_DIR_NB:-/tmp/tachyon-android-nb}/x86_64-linux-android/release/libtachyon.so"
cp "$SO" "$SYS/system/lib64/"; : > "$SYS/data/tachyon-bridge.log"
rm -f "$SYS/data/tachyon-nojit"; [ -n "${NOJIT:-}" ] && : > "$SYS/data/tachyon-nojit"
trap 'rm -f "$SYS/system/lib64/libtachyon.so" "$SYS/data/tachyon-nojit"' EXIT
ALR_HOST_VULKAN="${ALR_HOST_VULKAN:-1}" ALR_BEST_EFFORT_PRIORITY=1 ALR_NATIVE_ABI=arm64-v8a \
ALR_APP_PROCESS_FLAGS='-XX:NativeBridge=libtachyon.so -Xforce-nb-testing' \
  timeout "${TIMEOUT:-600}" "${ALR_BIN:-$ROOT/alr/target/debug/alr}" framework activity --sysroot "$SYS" $([ -n "${WINDOW:-}" ] && echo --window || echo --no-window) --seconds "$SECS" ${EXTRA_ARGS:-} ${ACTIVITY:+--activity "$ACTIVITY"} "$APK" ${APK_SPLITS:-} 2>&1 | tail -${TAIL:-25} | cut -c1-${WIDTH:-600}
echo "--- bridge log (tail) ---"; tail -${LOGTAIL:-30} "$SYS/data/tachyon-bridge.log" | cut -c1-300
