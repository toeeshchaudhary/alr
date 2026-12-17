#!/usr/bin/env bash
# Fetch and assemble an Android 16 (API 36) x86_64 sysroot from the public AOSP emulator
# system image, for the Phase 0/1 spikes (`alr bionic`, `alr art`, and `alr audit`).
#
# Output: $OUT/sysroot (default $HOME/.cache/alr/android16/sysroot)
# Needs: curl, unzip/python3, debugfs (e2fsprogs). No Android SDK, no root.
set -euo pipefail

ARCH="${2:-x86_64}"    # x86_64 (default) or arm64-v8a
if [ "$ARCH" = "arm64-v8a" ]; then
  OUT="${1:-$HOME/.cache/alr/android16-arm64}"
  URL="https://dl.google.com/android/repository/sys-img/android/arm64-v8a-36_r02.zip"
  SHA1="62ad6714df790f89c8a8ad32552ffe20bb16fe87"
else
  OUT="${1:-$HOME/.cache/alr/android16}"
  URL="https://dl.google.com/android/repository/sys-img/android/x86_64-36_r02.zip"
  SHA1="829c076e8ff448a336097ae25a355b495ba36e2c"
fi
ZIP="$OUT/sysimg.zip"

mkdir -p "$OUT"
if [ ! -f "$ZIP" ] || [ "$(sha1sum "$ZIP" | cut -d' ' -f1)" != "$SHA1" ]; then
  echo "downloading Android 16 x86_64 system image ($URL)"
  curl -fL --retry 3 -o "$ZIP.part" "$URL"
  echo "$SHA1  $ZIP.part" | sha1sum -c -
  mv "$ZIP.part" "$ZIP"
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
python3 "$SCRIPT_DIR/assemble_sysroot.py" "$ZIP" "$OUT"

echo
echo "sysroot: $OUT/sysroot"
echo "try:  ALR_ANDROID_SYSROOT=$OUT/sysroot alr art ../demo/fixtures/HelloMain.dex Hello"
echo "      ALR_ANDROID_SYSROOT=$OUT/sysroot alr bionic /system/bin/toybox echo hi"
