#!/usr/bin/env bash
# GLES probe through the framework probe path (so the host Vulkan bridge is up).
# ALR_EGL=angle -> ANGLE over the Vulkan HAL; default -> emulator driver.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../../../.." && pwd)"
S="${ALR_ANDROID_SYSROOT:-$HOME/.cache/alr/android16/sysroot}"
B="$HOME/.cache/alr/bootstrap"
T="$HOME/.cache/alr/tools"
W="${CLAUDE_JOB_DIR:-/tmp}/tmp/glprobe"; mkdir -p "$W/classes"
JNI="$(find /usr/lib/jvm -name jni.h | head -1)"; JNID="$(dirname "$JNI")"
gcc -shared -fPIC -O1 -nostdlib -I"$JNID" -I"$JNID/linux" -L"$B/blib" -lc -L"$S/system/lib64" -lEGL -lGLESv2 -llog \
  -Wl,--allow-shlib-undefined -Wl,-soname,libglprobe.so "$HERE/glprobe.c" -o "$W/libglprobe.so"
mkdir -p "$S/data/alr-framework"; install -m 0755 "$W/libglprobe.so" "$S/data/alr-framework/libglprobe.so"
APK="${APK:-$HOME/.cache/alr/apks/com.simplemobiletools.flashlight_64.apk}"
ALR_HOST_VULKAN=1 ALR_BEST_EFFORT_PRIORITY=1 ALR_EGL="${ALR_EGL:-}" ALR_PRELOAD_SO=/data/alr-framework/libglprobe.so \
  timeout 180 "$ROOT/alr/target/debug/alr" framework activity --sysroot "$S" --no-window --seconds "${SECS:-30}" "$APK" 2>&1 | tail -${TAIL:-3} | cut -c1-300 || true
tr '\0' ' ' < "$S/data/fw-logs.txt" | sed 's/\x1b[^m]*m//g' | grep -a 'GLPROBE\|libEGL\|ANGLE\|angle' | cut -c1-300 | head -${LOGTAIL:-30}
