#!/usr/bin/env bash
# Start Zenless Zone Zero on ALR. Optional argument: window size (default 1920x1080).
# Log: ~/.cache/alr/zzz.log
set -u
ROOT="$HOME/documents/droidcompat"; Z="$HOME/.cache/alr/apks/zzz"; LOG="$HOME/.cache/alr/zzz.log"; HOURS=8
if pgrep -f 'scripts/corpus.py|alr framework activity' >/dev/null; then
  echo "ALR is already running an app (or its app tests). Close that first."; exit 1
fi
[ -x "$ROOT/alr/target/release/alr" ] || { echo "Build ALR first: cd $ROOT/alr && cargo build --release -p alr"; exit 1; }
S=$((HOURS * 3600))
echo "Starting ZZZ, the window takes about 10 s. Close the window to quit. Log: $LOG"
export APK_SPLITS="$Z/split_config.arm64_v8a.apk $Z/split_UnityDataAssetPack.apk $Z/split_gpdeku.apk $Z/split_gpdeku.config.arm64_v8a.apk"
export ALR_MICROG_APK="$HOME/.cache/alr/microg-dl/com.google.android.gms-252432036.apk"
export ALR_MICROG_SHA256=1094fa60ace2367ac52bd08d1bd4f33fa8144ba930e355121b28234b8ebbf382
export EXTRA_ARGS="--host-network --size ${1:-1920x1080} --audio" WINDOW=1 ALR_VK_COALESCE=1 ALR_BIN="$ROOT/alr/target/release/alr"
export ALR_MEMORY_MIB=8192 ALR_FORCE_INTERACTIVE=1 ALR_FPS_LOG=1
export SECS=$S ALR_EXIT_SECONDS=$S TIMEOUT=$((S + 150)) TAIL=100000 LOGTAIL=60 WIDTH=300
systemd-run --user --scope -q -p MemoryMax=9G -p MemorySwapMax=0 "$ROOT/alr/tachyon/nb/e2e/torch.sh" "$Z/base.apk" >"$LOG" 2>&1
code=$?
grep -a 'alr: error' "$LOG" | tail -1 | cut -c1-200
echo "ZZZ closed (exit $code)."
