#!/usr/bin/env bash
# Fetch a minimal AArch64 cross C compiler (clang + lld from Arch packages, no root) for
# building ARM64 JNI fixtures (Phase 4 translated-JNI tests). Output:
#   ~/.cache/alr/qemu/cross/arm64-clang   (wrapper that runs clang with --target=aarch64)
set -euo pipefail
VER="${CLANG_VER:-23.1.7-2}"
MIRROR="${MIRROR:-https://geo.mirror.pkgbuild.com/extra/os/x86_64}"
OUT="${1:-$HOME/.cache/alr/qemu/cross}"
mkdir -p "$OUT" && cd "$OUT"
fetch() { [ -f "$1" ] || curl -fL --retry 3 -o "$1" "$MIRROR/$1"; }
fetch "clang-${VER}-x86_64.pkg.tar.zst"
fetch "llvm-libs-${VER}-x86_64.pkg.tar.zst"
fetch "clang-libs-${VER}-x86_64.pkg.tar.zst"
bsdtar -xf "clang-${VER}-x86_64.pkg.tar.zst" usr/bin/clang-23 usr/lib/clang || true
bsdtar -xf "llvm-libs-${VER}-x86_64.pkg.tar.zst" usr/lib/libLLVM-23.so usr/lib/libLLVM.so usr/lib/libLLVM.so.23.1 || true
bsdtar -xf "clang-libs-${VER}-x86_64.pkg.tar.zst" usr/lib/libclang-cpp.so usr/lib/libclang-cpp.so.23.1 || true
cat > "$OUT/arm64-clang" <<WRAP
#!/bin/sh
C="\$(cd "\$(dirname "\$0")" && pwd)"
exec env LD_LIBRARY_PATH="\$C/usr/lib" "\$C/usr/bin/clang-23" --target=aarch64-linux-android -nostdlib -fuse-ld=lld "\$@"
WRAP
chmod +x "$OUT/arm64-clang"
echo "arm64 cross compiler: $OUT/arm64-clang"
