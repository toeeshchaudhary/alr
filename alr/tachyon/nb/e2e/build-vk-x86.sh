#!/usr/bin/env bash
# Build the host-Vulkan bridge guest ICD for the x86-64 Android sysroot (the repo's bootstrap
# script only builds it for ARM64). Host server: reuse/build alr-vk-host (a native program).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../../../.." && pwd)"
S="${ALR_ANDROID_SYSROOT:-$HOME/.cache/alr/android16/sysroot}"
B="${ALR_BOOTSTRAP_CACHE:-$HOME/.cache/alr/bootstrap}"
VK="$ROOT/alr/bridges/graphics/vk"
BLIB="$B/blib"
GEN="$(mktemp -d "$B/vkbuild-x86.XXXXXX")"
trap 'rm -rf "$GEN"' EXIT
python3 "$VK/generate.py" "${ALR_VK_XML:-/usr/share/vulkan/registry/vk.xml}" > "$GEN/generated.h"
if [ ! -x "$B/alr-vk-host" ]; then
  gcc -O2 -fno-strict-aliasing -I"$GEN" "$VK/bridge.c" -lvulkan -o "$B/alr-vk-host"
fi
mkdir -p "$S/vendor/lib64/hw"
gcc -nostdlib -shared -fPIC -O2 -fno-stack-protector -fno-strict-aliasing -DGUEST -D__errno_location=__errno \
  -I"$GEN" -isystem /usr/include "$VK/bridge.c" "$ROOT/alr/platform/bootstrap/vulkan_alr.c" \
  -L"$BLIB" -lc -L"$S/system/lib64" -llog -lnativewindow -lsync \
  -Wl,--allow-shlib-undefined -Wl,-soname,vulkan.alrhost.so -o "$GEN/vulkan.alrhost.so"
readelf -h "$GEN/vulkan.alrhost.so" | grep -q 'X86-64'
install -m 0644 "$GEN/vulkan.alrhost.so" "$S/vendor/lib64/hw/vulkan.alrhost.so"
echo "x86-64 vulkan.alrhost.so staged in $S/vendor/lib64/hw; host server: $B/alr-vk-host"
