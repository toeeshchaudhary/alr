#!/usr/bin/env bash
# Download the 5 pinned, unmodified FOSS APKs used for the real-app triage
# (Phase: real APK triage). Sources: F-Droid repository (https://f-droid.org/repo).
# Licenses: Privacy Friendly apps (Secuso) and Simple Mobile Tools are GPL-3.0+;
# F-Droid client is GPL-3.0+. Binaries are test inputs only (cached, not committed).
set -euo pipefail
OUT="${1:-$HOME/.cache/alr/apks}"
mkdir -p "$OUT" && cd "$OUT"
fetch() { # name sha256 url
  local name="$1" sha="$2" url="$3"
  [ -f "$name" ] || curl -fL --retry 3 -o "$name" "$url"
  echo "$sha  $name" | sha256sum -c -
}
fetch org.secuso.privacyfriendlydicer_12.apk \
  d8f31dc6832e38c4e2b47477ccc32044fb4e0cfff41d0c246275c048b19f15d9 \
  https://f-droid.org/repo/org.secuso.privacyfriendlydicer_12.apk
fetch org.secuso.privacyfriendlysudoku_19.apk \
  c2a582760a33b1c84d9de7247293091aea74832ab2c804337af56e21b3f06ba0 \
  https://f-droid.org/repo/org.secuso.privacyfriendlysudoku_19.apk
fetch com.simplemobiletools.flashlight_64.apk \
  f68f34b639417e9b835616a01723402bc09759476b9a8eb3c27724054f6651d4 \
  https://f-droid.org/repo/com.simplemobiletools.flashlight_64.apk
fetch org.secuso.privacyfriendlyruler_5.apk \
  6138235ff15a8ee17a4e7a704b32b71530823a240e5ffda4fe8d809294916719 \
  https://f-droid.org/repo/org.secuso.privacyfriendlyruler_5.apk
fetch org.fdroid.fdroid_2000051.apk \
  83d3fe522281c3cb89fce3bc05038f81b3c3b32c108536941f184c5f9bb53778 \
  https://f-droid.org/repo/org.fdroid.fdroid_2000051.apk
echo "5 APKs pinned in $OUT"
