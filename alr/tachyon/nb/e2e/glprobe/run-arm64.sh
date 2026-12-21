#!/usr/bin/env bash
# The same GLES probe as run.sh, built for AArch64 and run as *translated* code through the Tachyon
# native bridge (loaded via the app's own class loader after launch, so the bridge sees it).
# NOJIT=1 forces the interpreter. Needs the ARM64 cross toolchain (scripts/fetch-arm64-cross.sh).
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../../../.." && pwd)"
SA="${ALR_ARM64_SYSROOT:-$HOME/.cache/alr/android16-arm64/sysroot}"
B="$HOME/.cache/alr/bootstrap"
W="${CLAUDE_JOB_DIR:-/tmp}/tmp/glprobe"; mkdir -p "$W"
APK="${APK:-$(ls "$HOME"/.cache/alr/apks/*fossify.notes*.apk | head -1)}"   # any app that renders; hosts the probe
PKG="$(basename "$APK" .apk | sed 's/_[0-9]*$//')"
"$HOME/.cache/alr/qemu/cross/arm64-clang" -shared -fPIC -O1 -DGLPROBE_NO_JNI_H -I/usr/include \
  -L"$B/blib-arm64" -lc -L"$SA/system/lib64" -lEGL -lGLESv2 -llog -Wl,--allow-shlib-undefined \
  -Wl,-soname,libglprobe-arm64.so "$HERE/glprobe.c" -o "$W/libglprobe-arm64.so"
ALR_EXTRA_NATIVE_LIBS="$W/libglprobe-arm64.so" ALR_POST_LAUNCH_SO="/data/alr-app/$PKG/lib/libglprobe-arm64.so" \
  ALR_EXIT_SECONDS=20 SECS=20 TAIL=3 LOGTAIL=0 TIMEOUT=300 "$ROOT/alr/tachyon/nb/e2e/torch.sh" "$APK" >/dev/null 2>&1 || true
S="${ALR_ANDROID_SYSROOT:-$HOME/.cache/alr/android16/sysroot}"
tr '\0' ' ' < "$S/data/fw-logs.txt" | sed 's/\x1b[^m]*m//g' | grep -a 'GLPROBE\|post-launch' | cut -c1-260
