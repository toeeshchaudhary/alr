#!/usr/bin/env bash
# Build Tachyon, the ARM64 translator, for `alr run`: ~/.cache/alr/bootstrap/libtachyon.so
# With it, apps that only ship ARM64 code run on an x86-64 computer. Needs the rust-src package.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${ALR_BOOTSTRAP_CACHE:-$HOME/.cache/alr/bootstrap}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR_NB:-/tmp/tachyon-android-nb}"
"$ROOT/alr/tachyon/build-android.sh" "$ROOT/alr/tachyon/nb"
install -D -m 0644 "$CARGO_TARGET_DIR/x86_64-linux-android/release/libtachyon.so" "$OUT/libtachyon.so"
echo "Tachyon: $OUT/libtachyon.so"
