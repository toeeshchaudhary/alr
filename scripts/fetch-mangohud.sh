#!/usr/bin/env bash
# Pinned MangoHud Vulkan layer for the ALR window overlay, unpacked without root into
# ~/.cache/alr/mangohud. A system-wide MangoHud is used instead when one is installed.
# Source: Arch Linux package archive (MIT licence, https://github.com/flightlessmango/MangoHud)
set -euo pipefail
OUT="${1:-$HOME/.cache/alr/mangohud}"
NAME="mangohud-0.8.4-1-x86_64.pkg.tar.zst"
SHA="9ba9cfb057d1ec49a359e818d0068e7caf3b137b384664f3dd47d2cfdd6057be"
[ "$(uname -m)" = x86_64 ] || { echo "pinned MangoHud build is x86_64 only; install your distro's package" >&2; exit 1; }
mkdir -p "$OUT/layer"
TMP="$(mktemp -d "$OUT/fetch.XXXXXX")"; trap 'rm -rf "$TMP"' EXIT
curl -fL --retry 3 -o "$TMP/$NAME" "https://archive.archlinux.org/packages/m/mangohud/$NAME"
echo "$SHA  $TMP/$NAME" | sha256sum -c -
tar --zstd -xf "$TMP/$NAME" -C "$TMP" usr/lib/mangohud/libMangoHud.so \
  usr/share/vulkan/implicit_layer.d/MangoHud.x86_64.json usr/share/licenses/mangohud/LICENSE
if ldd "$TMP/usr/lib/mangohud/libMangoHud.so" | grep "not found"; then
  echo "MangoHud needs the libraries above; install them or your distro's mangohud package" >&2; exit 1
fi
install -m755 "$TMP/usr/lib/mangohud/libMangoHud.so" "$OUT/libMangoHud.so"
install -m644 "$TMP/usr/share/licenses/mangohud/LICENSE" "$OUT/LICENSE"
# The manifest goes last: ALR treats its presence as "installed". The path is relative to it.
sed 's#"/usr/lib/mangohud/libMangoHud.so"#"../libMangoHud.so"#' \
  "$TMP/usr/share/vulkan/implicit_layer.d/MangoHud.x86_64.json" > "$OUT/layer/MangoHud.x86_64.json"
echo "MangoHud layer installed in $OUT"
