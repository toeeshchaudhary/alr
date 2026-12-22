#!/usr/bin/env bash
# Everything `alr run` needs on an x86-64 computer, in order. Safe to run again: finished downloads
# are kept, the rest is rebuilt. Nothing here needs root; it all lands in ~/.cache/alr.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SYS="${ALR_ANDROID_SYSROOT:-$HOME/.cache/alr/android16/sysroot}"
step() { printf '\n%s\n' "$1"; }

missing=()
for t in cargo gcc g++ python3 curl debugfs java javac; do command -v "$t" >/dev/null || missing+=("$t"); done
[ -f "${ALR_VK_XML:-/usr/share/vulkan/registry/vk.xml}" ] || missing+=("vk.xml (Vulkan headers)")
if [ ${#missing[@]} -gt 0 ]; then printf 'Missing: %s\n' "${missing[@]}"; exit 1; fi

step "1/5  Android 16 image"
[ -x "$SYS/system/bin/app_process64" ] || "$ROOT/scripts/fetch-android16-sysroot.sh"
step "2/5  ALR"
(cd "$ROOT/alr" && cargo build --release -p alr)
step "3/5  Android framework"
"$ROOT/alr/target/release/alr" framework setup --sysroot "$SYS"
step "4/5  Vulkan bridge"
bash "$ROOT/alr/tachyon/nb/e2e/build-vk-x86.sh"
step "5/5  Tachyon, the ARM64 translator"
"$ROOT/scripts/build-tachyon.sh"

printf '\nReady. Try:  %s install APP.apk\n' "$ROOT/alr/target/release/alr"
