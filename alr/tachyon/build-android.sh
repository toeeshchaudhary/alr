#!/usr/bin/env bash
# Build a Tachyon crate as an Android (Bionic) x86_64 shared library, using real std via -Zbuild-std.
# Needs: `pacman -S rust-src`, network for std's own crates.io deps, and the Android sysroot's Bionic stubs.
# usage: build-android.sh <crate-dir>        output: $CARGO_TARGET_DIR/x86_64-linux-android/release/*.so
set -euo pipefail
CRATE="${1:?crate dir}"
SYS="${ALR_ANDROID_SYSROOT:-$HOME/.cache/alr/android16/sysroot}"
STUBS="${TACHYON_ANDROID_STUBS:-${TMPDIR:-/tmp}/tachyon-android-stubs}"
mkdir -p "$STUBS"
B="$SYS/apex/com.android.runtime/lib64/bionic"   # system/lib64/libc.so is a dangling symlink on the host
cp "$B/libc.so" "$B/libdl.so" "$B/libm.so" "$STUBS/"
[ -f "$SYS/system/lib64/liblog.so" ] && cp "$SYS/system/lib64/liblog.so" "$STUBS/"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/tmp/tachyon-android-$(basename "$CRATE")}"
cd "$CRATE"
RUSTC_BOOTSTRAP=1 RUSTFLAGS="-C linker=gcc -C link-arg=-nostartfiles -C link-arg=-nodefaultlibs -C link-arg=-L$STUBS -C link-arg=-lc -C link-arg=-lm -C link-arg=-ldl -C link-arg=-llog -C link-arg=-Wl,--allow-shlib-undefined -C panic=abort" \
  cargo build -Zbuild-std=std,panic_abort --target x86_64-linux-android --release
