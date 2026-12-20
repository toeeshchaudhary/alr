#!/usr/bin/env bash
# build-fixtures.sh — Compile ComputeLoop.java to class files, then convert to DEX
# using system javac (JDK 27 on PATH) and r8 D8 from ~/.cache/alr/tools/r8.jar.
#
# Output: out/classes/  (.class files) and out/classes.dex
#
# Verifies the D8 invocation path exists in r8.jar; if missing, documents the
# exact command and a fallback.

set -euo pipefail

BASEDIR="$(cd "$(dirname "$0")" && pwd)"
JAR="$HOME/.cache/alr/tools/r8.jar"
OUTDIR="$BASEDIR/out"
CLASSES="$OUTDIR/classes"
SRC="$BASEDIR/fixture/ComputeLoop.java"

echo "=== build-fixtures.sh ==="
echo "r8.jar : $JAR"
echo "output : $OUTDIR"

# --- Verify r8.jar D8 path exists ---
if [ ! -f "$JAR" ]; then
    echo "WARNING: r8.jar not found at $JAR"
    echo "D8 invocation cannot be verified. Document the exact command manually:"
    echo "  java -cp path/to/r8.jar com.android.tools.r8.D8 --output <out> <class-pattern>"
    echo "Fallback: ensure r8.jar is downloaded or the lead provides the path."
    exit 1
fi

D8_PATH="com/android/tools/r8/D8.class"
if ! jar tf "$JAR" | grep -x "$D8_PATH" >/dev/null; then
    echo "WARNING: D8 class not found in r8.jar at $D8_PATH"
    echo "The lead will run the D8 command manually; document the exact command:"
    echo "  java -cp ~/.cache/alr/tools/r8.jar com.android.tools.r8.D8 --output out out/classes/ComputeLoop*.class"
    echo "Fallback: ensure r8.jar contains com.android.tools.r8.D8"
    exit 1
fi
echo "D8 class verified in r8.jar."

# --- Compile Java to class files using javac (JDK 27) ---
echo "Compiling ComputeLoop.java with javac..."
mkdir -p "$CLASSES"
javac --release 8 -d "$CLASSES" "$SRC"
echo "Class files written to $CLASSES/"

# --- Convert class files to DEX using r8 D8 ---
echo "Converting class files to DEX with D8..."
mkdir -p "$OUTDIR"
java -cp "$JAR" com.android.tools.r8.D8 --output "$OUTDIR" "$CLASSES"/ComputeLoop*.class
echo "DEX written to $OUTDIR/classes.dex"

echo "=== Done. ==="
ls -la "$OUTDIR/"