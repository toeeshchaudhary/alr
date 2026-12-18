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

mkdir -p "$B/blib"
ln -sf "$S/apex/com.android.runtime/lib64/bionic/libc.so" "$B/blib/libc.so"
build_so() { # src out extra-ldflags...
  local src="$1" out="$2"; shift 2
  if [ ! -f "$out" ] || [ "$src" -nt "$out" ] || [ "$ROOT/alr/platform/bootstrap/selinux_shim.map" -nt "$out" ]; then
    gcc -nostdlib -shared -fPIC -O2 -fno-stack-protector \
      -L"$B/blib" -lc -Wl,--allow-shlib-undefined "$src" "$@" -o "$out"
  fi
}
build_so "$ROOT/alr/platform/bootstrap/propinit.c" "$B/libpropinit.so" -Wl,-soname,libpropinit.so
build_so "$ROOT/alr/platform/bootstrap/propserv.c" "$B/libpropserv.so" -Wl,-soname,libpropserv.so
build_so "$ROOT/alr/platform/bootstrap/selinux_shim.c" "$B/libselinux_shim.so" \
  -Wl,--version-script="$ROOT/alr/platform/bootstrap/selinux_shim.map"
echo "bootstrap-framework: helpers in $B, property_info written to $S/dev/__properties__/"
