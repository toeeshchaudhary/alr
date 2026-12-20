#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
SDK="${ALR_TOOLS_CACHE:-$HOME/.cache/alr/tools}/android36.jar"
ALR_BOOTSTRAP_CACHE="$WORK" "$ROOT/scripts/build-java-helpers.sh"
python3 - "$WORK/miniruntime.jar" <<'PY'
import sys, zipfile
with zipfile.ZipFile(sys.argv[1]) as jar:
    dex = b"".join(jar.read(n) for n in jar.namelist() if n.endswith(".dex"))
    assert b"Lalr/MiniRuntime;" in dex
    assert b"Lcom/google/android/gms/" not in dex
PY
javac --release 17 -cp "$SDK" -d "$WORK" \
    "$ROOT/alr/platform/bootstrap/java/alr/"*.java \
    "$ROOT/scripts/gms-probe/PackageVisibilityTest.java"
run_visibility_test() {
    java -ea -cp "$WORK:$SDK" alr.PackageVisibilityTest "$1"
}
unset ALR_MICROG ALR_MICROG_DIR
run_visibility_test false
ALR_MICROG=0 run_visibility_test false
ALR_MICROG=1 run_visibility_test false
ALR_MICROG_DIR=/data/alr-framework/gms-fixture run_visibility_test true
echo 'Package visibility and runtime DEX checks passed'
