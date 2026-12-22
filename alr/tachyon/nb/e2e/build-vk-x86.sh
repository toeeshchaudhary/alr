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
# Rebuild when missing OR when the bridge/generator sources are newer (a stale host silently
# disables every new wire feature: the guest falls back to blocking calls).
if [ ! -x "$B/alr-vk-host" ] || [ -n "$(find "$VK" -maxdepth 1 -newer "$B/alr-vk-host" -name '*.[chp]*')" ]; then
  gcc -O3 -fno-strict-aliasing -I"$GEN" "$VK/bridge.c" -lvulkan -lpthread -o "$B/alr-vk-host"
fi
mkdir -p "$S/vendor/lib64/hw"
gcc -nostdlib -shared -fPIC -O2 -fno-stack-protector -fno-strict-aliasing -DGUEST -D__errno_location=__errno \
  -I"$GEN" -isystem /usr/include "$VK/bridge.c" "$ROOT/alr/platform/bootstrap/vulkan_alr.c" \
  -L"$BLIB" -lc -L"$S/system/lib64" -llog -lnativewindow -lsync \
  -Wl,--allow-shlib-undefined -Wl,-soname,vulkan.alrhost.so -o "$GEN/vulkan.alrhost.so"
readelf -h "$GEN/vulkan.alrhost.so" | grep -q 'X86-64'
install -m 0644 "$GEN/vulkan.alrhost.so" "$S/vendor/lib64/hw/vulkan.alrhost.so"
echo "x86-64 vulkan.alrhost.so staged in $S/vendor/lib64/hw; host server: $B/alr-vk-host"

# Software gralloc mapper (libui opens it as passthrough HAL "mapper"/"alr"). Without it the loader's
# swapchain path blocks forever waiting for a HIDL mapper service (libhidlbase property wait).
gcc -nostdlib -shared -fPIC -O2 -fno-stack-protector -L"$BLIB" -lc -Wl,--allow-shlib-undefined \
  "$ROOT/alr/platform/bootstrap/mapper_alr.c" -L"$S/system/lib64" -lsync -Wl,-soname,mapper.alr.so \
  -o "$GEN/mapper.alr.so"
readelf -h "$GEN/mapper.alr.so" | grep -q 'X86-64'
install -m 0755 "$GEN/mapper.alr.so" "$S/vendor/lib64/hw/mapper.alr.so"
mkdir -p "$S/vendor/etc/vintf/manifest"
printf '<manifest version="9.0" type="device">\n    <hal format="native">\n        <name>mapper</name>\n        <fqname>@5.0/alr</fqname>\n    </hal>\n</manifest>\n' \
  > "$S/vendor/etc/vintf/manifest/mapper.alr.xml"
echo "x86-64 mapper.alr.so + vintf manifest staged"
