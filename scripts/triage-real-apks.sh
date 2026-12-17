#!/usr/bin/env bash
# Real-APK triage: install + run each pinned F-Droid APK on the ART engine and print the
# first failure point. Uses an isolated registry (does not touch ~/.local/share/alr).
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ALR="$ROOT/alr/target/debug/alr"
APKS="${1:-$HOME/.cache/alr/apks}"
"$ROOT/scripts/fetch-apks.sh" "$APKS"
WORK="$(mktemp -d /tmp/alr-triage-XXXXXX)"
trap 'rm -rf "$WORK"' EXIT
export ALR_ROOT="$WORK/root" XDG_DATA_HOME="$WORK/xdg"
for apk in "$APKS"/*.apk; do
  name=$(basename "$apk")
  echo "=== $name"
  if "$ALR" install "$apk" --json > "$WORK/$name.install.json" 2> "$WORK/$name.install.err"; then
    pkg=$(python3 -c "import json,sys;print(json.load(open('$WORK/$name.install.json'))['package'])")
    echo "  install: ok ($pkg)"
    if timeout -k 5 90 "$ALR" run "$pkg" --engine art --no-enforce-permissions --json \
         > "$WORK/$name.run.json" 2> "$WORK/$name.run.err"; then
      echo "  run: ok"
    else
      echo "  run: FAILED"
      head -c 320 "$WORK/$name.run.err" | tr '\n' ' '; echo
    fi
  else
    echo "  install: FAILED"
    head -c 320 "$WORK/$name.install.err" | tr '\n' ' '; echo
  fi
done
