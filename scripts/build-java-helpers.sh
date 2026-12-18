#!/usr/bin/env bash
# Compile the ALR Java framework helper (MiniRuntime) to DEX/JAR using javac + d8/r8.
# Tools are cached under ~/.cache/alr/tools (r8.jar from Google Maven, android.jar from
# the API 36 platform SDK zip). Output: $ALR_BOOTSTRAP_CACHE/miniruntime.jar.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
B="${ALR_BOOTSTRAP_CACHE:-$HOME/.cache/alr/bootstrap}"
T="${ALR_TOOLS_CACHE:-$HOME/.cache/alr/tools}"
mkdir -p "$B" "$T"
if [ ! -f "$T/r8.jar" ]; then
  curl -fsSL -o "$T/r8.jar" "https://dl.google.com/dl/android/maven2/com/android/tools/r8/9.6.3/r8-9.6.3.jar"
fi
if [ ! -f "$T/android36.jar" ]; then
  curl -fsSL -o "$T/platform-36.zip" "https://dl.google.com/android/repository/platform-36_r02.zip"
  unzip -p "$T/platform-36.zip" android-36/android.jar > "$T/android36.jar"
fi
SRC="$ROOT/alr/platform/bootstrap/java/alr/MiniRuntime.java"
OUT="$B/miniruntime.jar"
if [ -f "$OUT" ] && [ "$OUT" -nt "$SRC" ]; then
  exit 0
fi
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK/classes"
javac -source 17 -target 17 -cp "$T/android36.jar" -d "$WORK/classes" "$SRC" 2>/dev/null
java -cp "$T/r8.jar" com.android.tools.r8.D8 --min-api 36 --output "$WORK/miniruntime.jar" \
  "$WORK"/classes/alr/*.class >/dev/null
mv "$WORK/miniruntime.jar" "$OUT"
echo "build-java-helpers: wrote $OUT"
