#!/usr/bin/env bash
# Fetch Google's Play Store APK, for `alr play`. It is Google's, not part of ALR, and is not to be passed on: this
# takes it from the Android 16 emulator image that Google offers for download (1.8 GB; about 6 GB of space while it
# runs), under the terms at https://developer.android.com/studio/terms.
#
# Usage: fetch-play-store.sh OUT.apk        Needs: curl, python3, and the fsck.erofs of the Android 16 that ALR set up
set -euo pipefail
OUT="${1:?usage: fetch-play-store.sh OUT.apk}"
URL="https://dl.google.com/android/repository/sys-img/google_apis_playstore/x86_64-36_r07.zip"
SHA1="16fa3c441d29fde6c9eea2f766eecf77032d68b4"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# Android brings the tool that unpacks its images, and it runs here with Android's own linker and libraries.
SYS="${ALR_ANDROID_SYSROOT:-$HOME/.cache/alr/android16/sysroot}"
LINKER="$SYS/apex/com.android.runtime/bin/linker64"
[ -x "$LINKER" ] && [ -f "$SYS/system/bin/fsck.erofs" ] || { echo "fetch-play-store: no Android 16 in $SYS, run scripts/setup.sh first" >&2; exit 1; }
unpack() { # IMAGE DIRECTORY
  LD_LIBRARY_PATH="$SYS/apex/com.android.runtime/lib64/bionic:$SYS/system/lib64" "$LINKER" "$SYS/system/bin/fsck.erofs" --extract="$2" --overwrite "$1"
}

mkdir -p "$(dirname "$OUT")"
WORK="$(dirname "$OUT")/play-store-work"
mkdir -p "$WORK"
ZIP="${ALR_PLAY_IMAGE:-$WORK/image.zip}"
if [ ! -f "$ZIP" ]; then
  echo "Downloading Google's Android 16 image (1.8 GB)"
  curl -fL --proto =https --retry 3 -C - -o "$ZIP.part" "$URL"
  mv "$ZIP.part" "$ZIP"
fi
echo "$SHA1  $ZIP" | sha1sum -c --quiet - || { echo "fetch-play-store: $ZIP is damaged, remove it and try again" >&2; exit 1; }
python3 -I - "$HERE" "$ZIP" "$WORK" <<'PY'
import os, sys, zipfile
sys.path.insert(0, sys.argv[1])
import assemble_sysroot as a
work = sys.argv[3]
with zipfile.ZipFile(sys.argv[2]) as z:
    z.extract("x86_64/system.img", work)
image = os.path.join(work, "x86_64/system.img")
first, last = a.parse_gpt_partitions(image)["super"]
a.dump_partition(image, first * 512, a.parse_super_logical(image, first * 512, (last - first + 1) * 512)["product"],
                 os.path.join(work, "product.img"))
os.remove(image)
PY
echo "Unpacking the Play Store"
unpack "$WORK/product.img" "$WORK/product" >"$WORK/unpack.log" 2>&1 || { tail -5 "$WORK/unpack.log" >&2; exit 1; }
mv -f "$WORK/product/priv-app/Phonesky/Phonesky.apk" "$OUT"
rm -rf "$WORK"
echo "$OUT"
