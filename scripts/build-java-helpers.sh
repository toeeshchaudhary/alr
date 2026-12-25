#!/usr/bin/env bash
# Package runtime helpers only. Google test doubles belong to the standalone probe.
# Tools are cached under ~/.cache/alr/tools (r8.jar from Google Maven, android.jar from
# the API 36 platform SDK zip). Output: $ALR_BOOTSTRAP_CACHE/miniruntime.jar.
set -euo pipefail
ROOT="$(cd -P "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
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
SRC_DIR="$ROOT/alr/platform/bootstrap/java"
OUT="$B/miniruntime.jar"
mapfile -d '' -t SOURCES < <(find "$SRC_DIR/alr" -name '*.java' -print0 | sort -z)
# By content and name inside the repository: the path this script was called by must not matter.
STAMP="$(cd "$ROOT" && sha256sum scripts/build-java-helpers.sh "${SOURCES[@]#"$ROOT"/}" | sha256sum)"
if [[ -f "$OUT" && -f "$OUT.inputs" && "$(<"$OUT.inputs")" == "$STAMP" ]]; then
  exit 0
fi
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK/classes"
javac --release 17 -cp "$T/android36.jar" -d "$WORK/classes" "${SOURCES[@]}"
# D8 consumes archives; packing first keeps the command line bounded as the
# provider grows.
jar --create --file "$WORK/classes.jar" -C "$WORK/classes" .
java -cp "$T/r8.jar" com.android.tools.r8.D8 --min-api 36 --output "$WORK/miniruntime.jar" \
  "$WORK/classes.jar" >/dev/null
mv "$WORK/miniruntime.jar" "$OUT"
printf '%s\n' "$STAMP" > "$OUT.inputs"
echo "build-java-helpers: wrote $OUT"
