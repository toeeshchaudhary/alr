#!/usr/bin/env bash
# Fetch a statically-linked qemu-aarch64 (Phase 4 DBT backend) from the Arch Linux
# `qemu-user-static` package (GPL-2.0). Extracts qemu-aarch64-static into the ARM64 sysroot
# root so `alr bionic` / `alr art` / `alr run --engine art` can translate ARM64 binaries on
# an x86-64 host (no root needed).
set -euo pipefail
VER="${QEMU_PKG_VER:-11.1.4-1}"
URL="https://geo.mirror.pkgbuild.com/extra/os/x86_64/qemu-user-static-${VER}-x86_64.pkg.tar.zst"
OUT="${1:-$HOME/.cache/alr/android16-arm64}"
QDIR="$HOME/.cache/alr/qemu"
mkdir -p "$QDIR" "$OUT"
if [ ! -x "$QDIR/usr/bin/qemu-aarch64-static" ]; then
  curl -fL --retry 3 -o "$QDIR/qemu-user-static.pkg.tar.zst" "$URL"
  bsdtar -xf "$QDIR/qemu-user-static.pkg.tar.zst" -C "$QDIR" usr/bin/qemu-aarch64-static
fi
cp "$QDIR/usr/bin/qemu-aarch64-static" "$QDIR/qemu-aarch64-static"
if [ -d "$OUT/sysroot" ]; then
  cp "$QDIR/qemu-aarch64-static" "$OUT/sysroot/qemu-aarch64-static"
fi
echo "qemu-aarch64-static: $QDIR/qemu-aarch64-static ($( "$QDIR/usr/bin/qemu-aarch64-static" --version | head -1 ))"
