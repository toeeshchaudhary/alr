#!/bin/sh
# Build the cdylib + fixture generator, compile the C harness with gcc and run it.
set -eu
cd "$(dirname "$0")/.."
: "${CARGO_TARGET_DIR:=/tmp/tachyon-target-bridge}"
export CARGO_TARGET_DIR
cargo build --offline
cargo build --offline --example mkfixture
FIXTURE="$CARGO_TARGET_DIR/tachyon-fixture-arm64.so"
"$CARGO_TARGET_DIR/debug/examples/mkfixture" "$FIXTURE"
HARNESS="$CARGO_TARGET_DIR/tachyon-harness"
gcc -O2 -Wall -Wextra tests/harness.c -o "$HARNESS" -ldl
"$HARNESS" "$CARGO_TARGET_DIR/debug/libtachyon_bridge.so" "$FIXTURE"
