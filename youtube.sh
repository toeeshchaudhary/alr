#!/usr/bin/env bash
# Start YouTube on ALR. Optional argument: frame size (default 1080x1920, portrait).
# Full-screen video turns the window on its side and back. Log: ~/.cache/alr/youtube.log
set -u
ROOT="$HOME/documents/droidcompat"; LOG="$HOME/.cache/alr/youtube.log"; HOURS=8
if pgrep -f 'scripts/corpus.py|alr framework activity' >/dev/null; then
  echo "ALR is already running an app (or its app tests). Close that first."; exit 1
fi
[ -x "$ROOT/alr/target/release/alr" ] || { echo "Build ALR first: cd $ROOT/alr && cargo build --release -p alr"; exit 1; }
S=$((HOURS * 3600))
echo "Starting YouTube, the home feed takes about 40 s. Close the window to quit. Log: $LOG"
export ALR_MICROG_APK="$HOME/.cache/alr/microg-dl/com.google.android.gms-252432036.apk"
export ALR_MICROG_SHA256=1094fa60ace2367ac52bd08d1bd4f33fa8144ba930e355121b28234b8ebbf382
export EXTRA_ARGS="--host-network --size ${1:-1080x1920} --audio" WINDOW=1 ALR_BIN="$ROOT/alr/target/release/alr"
export ALR_MEMORY_MIB=6144 ALR_FORCE_INTERACTIVE=1
export SECS=$S ALR_EXIT_SECONDS=$S TIMEOUT=$((S + 150)) TAIL=100000 LOGTAIL=60 WIDTH=300
systemd-run --user --scope -q -p MemoryMax=7G -p MemorySwapMax=0 "$ROOT/alr/tachyon/nb/e2e/torch.sh" \
  "$HOME/.cache/alr/apks/com.google.android.youtube_1557278144.apk" >"$LOG" 2>&1
code=$?
grep -a 'alr: error' "$LOG" | tail -1 | cut -c1-200
echo "YouTube closed (exit $code)."
