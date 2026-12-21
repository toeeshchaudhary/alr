#!/usr/bin/env bash
# Download the 11 pinned, unmodified FOSS APKs used for the real-app triage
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
# Added later (sha256 recorded when first downloaded from the F-Droid repo over TLS).
fetch com.looker.droidify_780.apk \
  bb23d12e8b82a5cba906e61def49dc39c11468d2333633a72e107ca422e8f879 \
  https://f-droid.org/repo/com.looker.droidify_780.apk
fetch de.markusfisch.android.binaryeye_186.apk \
  e56dbf9c27b5445c2bd030d114421f56ac66847ba623a1121981f17184bc65f5 \
  https://f-droid.org/repo/de.markusfisch.android.binaryeye_186.apk
fetch org.fossify.clock_10.apk \
  43cf9f0ec45f1f1ff2df47286622e5b8f3acedaeb07b7f7641b5243dbedca079 \
  https://f-droid.org/repo/org.fossify.clock_10.apk
fetch org.fossify.gallery_50.apk \
  2d330eda61579d2ae499bc2accab6e4d6bb77de96d2877ff90e481fac96e1b76 \
  https://f-droid.org/repo/org.fossify.gallery_50.apk
fetch org.fossify.notes_13.apk \
  5a56e0e39cc488e1f3b947d3801006d3b7450ec73c67f03195c64c5fd3b6bced \
  https://f-droid.org/repo/org.fossify.notes_13.apk
fetch org.tasks_151414.apk \
  fdd4218676647140275706018a5e8f7ef94047d73bd40a25c4db75cfc0a11611 \
  https://f-droid.org/repo/org.tasks_151414.apk
echo "11 APKs pinned in $OUT"
