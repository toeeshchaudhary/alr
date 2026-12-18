#!/usr/bin/env bash
# Pinned Torch Client (com.torchclient.game) F-Droid APK — the ALR real-app goal.
# Source: https://f-droid.org/en/packages/com.torchclient.game/ (GPL-3.0+)
set -euo pipefail
OUT="${1:-$HOME/.cache/alr/apks}"
mkdir -p "$OUT" && cd "$OUT"
NAME="com.torchclient.game_15.apk"
SHA="544ab8106e1537c292af733876a1d696a187838fc9fe44ac86a1500652e2ab06"
[ -f "$NAME" ] || curl -fL --retry 3 -o "$NAME" "https://f-droid.org/repo/$NAME"
echo "$SHA  $NAME" | sha256sum -c -
