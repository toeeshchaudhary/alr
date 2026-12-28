#!/usr/bin/env bash
# Build the Android 16 framework bootstrap helpers and generate the Bionic property
# info descriptor for an extracted sysroot.
#
#   scripts/bootstrap-framework.sh [sysroot]
#
# Produces in $ALR_BOOTSTRAP_CACHE (default ~/.cache/alr/bootstrap):
#   propgen        host tool serialising plat_property_contexts -> property_info
#   libpropinit.so bionic JNI_OnLoad library that creates /dev/__properties__ entries
# and writes <sysroot>/dev/__properties__/property_info.
#
# Building propgen needs the AOSP android-16.0.0_r1 sources under
# $ALR_AOSP_CACHE (default ~/.cache/alr/aosp/x); missing directories are fetched
# from android.googlesource.com.
set -euo pipefail

S="${1:-$HOME/.cache/alr/android16/sysroot}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
B="${ALR_BOOTSTRAP_CACHE:-$HOME/.cache/alr/bootstrap}"
AOSP="${ALR_AOSP_CACHE:-$HOME/.cache/alr/aosp/x}"
TAG="refs/tags/android-16.0.0_r1"
mkdir -p "$B" "$S/dev/__properties__"

if [ ! -f "$AOSP/system_core/property_service/libpropertyinfoserializer/property_info_file.cpp" ]; then
  mkdir -p "$AOSP/system_core/property_service"
  curl -fsSL "https://android.googlesource.com/platform/system/core/+archive/$TAG/property_service.tar.gz" \
    | tar xz -C "$AOSP/system_core/property_service"
fi
if [ ! -f "$AOSP/libbase/strings.cpp" ]; then
  mkdir -p "$AOSP/libbase"
  curl -fsSL "https://android.googlesource.com/platform/system/libbase/+archive/$TAG.tar.gz" \
    | tar xz -C "$AOSP/libbase"
fi

P="$AOSP/system_core/property_service"
if [ ! -x "$B/propgen" ] || [ "$ROOT/alr/platform/bootstrap/propgen_main.cpp" -nt "$B/propgen" ]; then
  g++ -std=c++20 -O2 \
    -include algorithm -include cstring -include string -include vector \
    -I "$P/libpropertyinfoserializer" -I "$P/libpropertyinfoserializer/include" \
    -I "$P/libpropertyinfoparser" -I "$P/libpropertyinfoparser/include" \
    -I "$AOSP/libbase/include" \
    "$ROOT/alr/platform/bootstrap/propgen_main.cpp" \
    "$ROOT/alr/platform/bootstrap/propgen_stubs.cpp" \
    "$P/libpropertyinfoserializer/property_info_file.cpp" \
    "$P/libpropertyinfoserializer/property_info_serializer.cpp" \
    "$P/libpropertyinfoserializer/trie_builder.cpp" \
    "$P/libpropertyinfoserializer/trie_serializer.cpp" \
    "$P/libpropertyinfoparser/property_info_parser.cpp" \
    "$AOSP/libbase/strings.cpp" \
    -o "$B/propgen"
fi

CTX="$S/system/etc/selinux/plat_property_contexts"
if [ ! -f "$CTX" ]; then
  echo "bootstrap-framework: $CTX not found" >&2
  exit 1
fi
"$B/propgen" "$CTX" "$S/dev/__properties__/property_info"

ARM=false
if readelf -h "$S/apex/com.android.runtime/lib64/bionic/libc.so" 2>/dev/null | grep -q "AArch64"; then
  ARM=true
fi
if [ "$ARM" = true ]; then
  OUT="$B/arm64"
  BLIB="$B/blib-arm64"
  CC="${ALR_ARM64_CC:-$HOME/.cache/alr/qemu/cross/arm64-clang}"
  [ -x "$CC" ] || { echo "bootstrap-framework: arm64 compiler missing: $CC" >&2; exit 1; }
else
  OUT="$B"
  BLIB="$B/blib"
  CC="gcc"
fi
mkdir -p "$OUT" "$BLIB"
ln -sf "$S/apex/com.android.runtime/lib64/bionic/libc.so" "$BLIB/libc.so"
elf_has_arch() { # file expected-readelf-arch
  [ -f "$1" ] && readelf -h "$1" 2>/dev/null | grep -q "$2"
}
stage_atomic() { # src dest expected-arch
  local src="$1" dest="$2" arch="$3" tmp
  tmp="$(mktemp "${dest}.tmp.XXXXXX")"
  if ! cp -f "$src" "$tmp" || ! elf_has_arch "$tmp" "$arch"; then
    echo "bootstrap-framework: invalid or non-$arch ELF: $src" >&2
    rm -f "$tmp"
    return 1
  fi
  chmod 0644 "$tmp"
  mv -f "$tmp" "$dest"
}
EXPECT_ARCH="X86-64"
[ "$ARM" = true ] && EXPECT_ARCH="AArch64"
build_so() { # src out extra-ldflags...
  local src="$1" out="$2"; shift 2
  if ! elf_has_arch "$out" "$EXPECT_ARCH" || [ "$0" -nt "$out" ] || [ "$src" -nt "$out" ] || [ "${src%.c}.map" -nt "$out" ] || [ "$ROOT/alr/platform/bootstrap/selinux_shim.map" -nt "$out" ] || [ "$ROOT/alr/platform/bootstrap/identity.h" -nt "$out" ] || [ "$ROOT/alr/platform/bootstrap/pixels.h" -nt "$out" ] || [ "$ROOT/alr/platform/bootstrap/images.h" -nt "$out" ]; then
    local tmp
    tmp="$(mktemp "${out}.tmp.XXXXXX")"
    if [ "$CC" = gcc ]; then
      gcc -nostdlib -shared -fPIC -O2 -fno-stack-protector \
        -L"$BLIB" -lc -Wl,--allow-shlib-undefined "$src" "$@" -o "$tmp"
    else
      "$CC" -shared -fPIC -O2 -fno-stack-protector \
        -L"$BLIB" -lc -Wl,--allow-shlib-undefined "$src" "$@" -o "$tmp"
    fi
    if ! elf_has_arch "$tmp" "$EXPECT_ARCH"; then
      echo "bootstrap-framework: $src built with wrong architecture (want $EXPECT_ARCH)" >&2
      rm -f "$tmp"
      return 1
    fi
    chmod 0755 "$tmp"
    mv -f "$tmp" "$out"
  fi
}
build_so "$ROOT/alr/platform/bootstrap/priority.c" "$OUT/libalr_priority.so" \
  -Wl,--version-script="$ROOT/alr/platform/bootstrap/priority.map"
build_so "$ROOT/alr/platform/bootstrap/propinit.c" "$OUT/libpropinit.so" -Wl,-soname,libpropinit.so
build_so "$ROOT/alr/platform/bootstrap/surface_alr.c" "$OUT/libalr_surface.so" \
  -L"$S/system/lib64" -landroid -lnativewindow -lutils -lgui -Wl,-soname,libalr_surface.so
build_so "$ROOT/alr/platform/bootstrap/bitmaps_alr.c" "$OUT/libalr_bitmaps.so" \
  -Wl,--no-as-needed "$S/system/lib64/bootstrap/libdl.so" -Wl,-soname,libalr_bitmaps.so
build_so "$ROOT/alr/platform/bootstrap/propserv.c" "$OUT/libpropserv.so" -Wl,-soname,libpropserv.so
build_so "$ROOT/alr/platform/bootstrap/selinux_shim.c" "$OUT/libselinux_shim.so" \
  -Wl,--version-script="$ROOT/alr/platform/bootstrap/selinux_shim.map"
ensure_opensl_headers() { # dir
  local dir="$1" name sha tmp got
  mkdir -p "$dir"
  while IFS=: read -r name sha; do
    [ -n "$name" ] || continue
    if [ -f "$dir/$name" ]; then
      got="$(sha256sum "$dir/$name" | awk '{print $1}')"
      [ "$got" = "$sha" ] && continue
    fi
    tmp="$(mktemp "$dir/$name.tmp.XXXXXX")"
    if ! curl -fsSL "https://android.googlesource.com/platform/frameworks/wilhelm/+/$TAG/include/SLES/$name?format=TEXT" \
        | base64 -d > "$tmp"; then
      echo "bootstrap-framework: failed to fetch OpenSL header: $name" >&2
      rm -f "$tmp"
      return 1
    fi
    got="$(sha256sum "$tmp" | awk '{print $1}')"
    if [ "$got" != "$sha" ]; then
      echo "bootstrap-framework: OpenSL header $name sha256 mismatch: $got" >&2
      rm -f "$tmp"
      return 1
    fi
    chmod 0644 "$tmp"
    mv -f "$tmp" "$dir/$name"
  done <<'EOF'
OpenSLES.h:580dca493bdf75a0541ed18b7d05b9e087e1bf95fe5e8d52695584670de03e20
OpenSLES_Platform.h:993bd76a087fd99e12205b9872c19567b0a17098f124ff71800bb1a3e5fef28a
EOF
}

# AudioTrack and AudioRecord need the JNI declarations of any JDK (the function table is the same on Android).
JNI_H="$(dirname "$(readlink -f "$(command -v javac)")")/../include"
for part in audiotrack audiorecord; do
  [ "$ROOT/alr/platform/bootstrap/${part}_alr.c" -nt "$OUT/libaaudio.so" ] && rm -f "$OUT/libaaudio.so"
done
build_so "$ROOT/alr/platform/bootstrap/aaudio_alr.c" "$OUT/libaaudio.so" \
  "$ROOT/alr/platform/bootstrap/audiotrack_alr.c" "$ROOT/alr/platform/bootstrap/audiorecord_alr.c" -I"$JNI_H" -I"$JNI_H/linux" \
  -U_FORTIFY_SOURCE -fvisibility=hidden -Wl,-soname,libaaudio.so

# OpenSL ES plays through the libaaudio.so above.
OPENSL_INC="${ALR_OPENSL_HEADERS:-$B/opensl}"
[ -n "${ALR_OPENSL_HEADERS:-}" ] || ensure_opensl_headers "$OPENSL_INC"
build_so "$ROOT/alr/platform/bootstrap/opensl_alr.c" "$OUT/libOpenSLES.so" -I"$OPENSL_INC" \
  -U_FORTIFY_SOURCE -L"$OUT" -Wl,--no-as-needed -laaudio -Wl,-soname,libOpenSLES.so

if [ "$ARM" = true ]; then
  HW="$S/vendor/lib64/hw"
  mkdir -p "$HW"
  build_so "$ROOT/alr/platform/bootstrap/mapper_alr.c" "$HW/mapper.alr.so" \
    -mno-outline-atomics -L"$S/system/lib64" -lsync -Wl,-soname,mapper.alr.so
  if [ "${ALR_BUILD_VULKAN_BRIDGE:-0}" = 1 ]; then
    VK="$ROOT/alr/bridges/graphics/vk"
    GEN="$(mktemp -d "$B/vkbuild.XXXXXX")"
    python3 "$VK/generate.py" "${ALR_VK_XML:-/usr/share/vulkan/registry/vk.xml}" > "$GEN/generated.h"
    gcc -O3 -fno-strict-aliasing -I"$GEN" "$VK/bridge.c" -lvulkan -lpthread -o "$GEN/alr-vk-host"
    "$CC" -shared -fPIC -O2 -fno-stack-protector -fno-strict-aliasing -DGUEST \
      -I"$GEN" -isystem /usr/include "$VK/bridge.c" "$ROOT/alr/platform/bootstrap/vulkan_alr.c" \
      -L"$BLIB" -lc -L"$S/system/lib64" -llog -lnativewindow -lsync \
      -Wl,-soname,vulkan.alrhost.so -o "$GEN/vulkan.alrhost.so"
    stage_atomic "$GEN/vulkan.alrhost.so" "$HW/vulkan.alrhost.so" AArch64
    mv "$GEN/alr-vk-host" "$OUT/alr-vk-host"
    rm -f "$GEN/generated.h" "$GEN/vulkan.alrhost.so"
    rmdir "$GEN"
  fi
  SS="$S/vendor/lib64/libvk_swiftshader.so"
  if [ -n "${ALR_SWIFTSHADER_LIB:-}" ] && [ ! -f "$SS" ]; then
    # Keep any existing vendor ICD/config untouched; only supply the missing lib.
    stage_atomic "$ALR_SWIFTSHADER_LIB" "$SS" AArch64
  fi
  if [ -f "$SS" ]; then
    elf_has_arch "$SS" AArch64 || { echo "Invalid ARM64 SwiftShader library: $SS" >&2; exit 1; }
    build_so "$ROOT/alr/platform/bootstrap/vulkan_alr.c" "$HW/vulkan.alr.so" \
      -L"$S/vendor/lib64" -lvk_swiftshader -L"$S/system/lib64" -lnativewindow -lsync \
      -Wl,-soname,vulkan.alr.so
  fi
fi
echo "bootstrap-framework: helpers ($([ "$ARM" = true ] && echo arm64 || echo x86_64)) in $OUT, property_info written to $S/dev/__properties__/"
