#!/usr/bin/env bash
# ALR Phase 1 end-to-end demo.
#
# Builds the workspace, generates real signed fixture APKs (DEX, binary manifest,
# resources.arsc, native .so, v2 signature block), then exercises the CLI:
# inspect -> install -> run -> logs -> update -> uninstall, plus rejection cases.
#
# Everything happens inside demo/ (ALR_ROOT and XDG_DATA_HOME are redirected) so your
# real ~/.local/share/alr registry is untouched.
set -u

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORK="$ROOT/demo/.work"
export ALR_ROOT="$WORK/root"
export XDG_DATA_HOME="$WORK/xdg"
ALR="$ROOT/alr/target/debug/alr"
FIXTURES="$WORK/fixtures"

say() { printf '\n\033[1m== %s ==\033[0m\n' "$*"; }
run() { printf '\033[36m$ %s\033[0m\n' "$*"; "$@"; }

rm -rf "$WORK"
mkdir -p "$WORK"

say "1. Build workspace"
(cd "$ROOT/alr" && cargo build --workspace 2>&1 | tail -2)

say "2. Generate signed fixture APKs (no Android SDK used)"
run "$ROOT/alr/target/debug/alr-fixtures" "$FIXTURES"
ls -l "$FIXTURES"/*.apk

say "3. Doctor — host capabilities and honest Phase 1 backend status"
run "$ALR" doctor

say "4. Inspect a DEX-only APK (binary manifest, label from resources.arsc, v2 signature)"
run "$ALR" inspect "$FIXTURES/hello-dex.apk"

say "5. Inspect a native APK with two ABIs (ELF inspection + ABI selection)"
run "$ALR" inspect "$FIXTURES/hello-native.apk"

say "6. Inspect an ARM64-only APK — translated route required, currently unavailable"
run "$ALR" inspect "$FIXTURES/arm64-only.apk"

say "7. Inspect a split APK set as one package"
run "$ALR" inspect "$FIXTURES/split-base.apk" "$FIXTURES/split_config.x86_64.apk"

say "8. Tampered APK is detected by the v2 chunked digest"
run "$ALR" inspect "$FIXTURES/tampered.apk"

say "9. Install and RUN a DEX-only app (Phase 1 DEX interpreter + framework stubs)"
run "$ALR" install "$FIXTURES/hello-dex.apk"
run "$ALR" run com.example.hello

say "10. Install and RUN a native app (DEX -> System.loadLibrary -> dlopen -> JNI_OnLoad -> JNI)"
run "$ALR" install "$FIXTURES/hello-native.apk"
run "$ALR" run com.example.nativeapp

say "11. App state, logs, permissions, launcher entry"
run "$ALR" list
run "$ALR" permissions com.example.nativeapp
run "$ALR" logs com.example.hello -n 10
echo "desktop entry:"
cat "$XDG_DATA_HOME/applications/com.example.hello.desktop"

say "12. Update preserves app data; signature change is rejected"
mkdir -p "$ALR_ROOT/apps/com.example.hello/data"
echo "player-save-data" > "$ALR_ROOT/apps/com.example.hello/data/save.txt"
run "$ALR" install "$FIXTURES/hello-dex-v2.apk"
echo "data after update: $(cat "$ALR_ROOT/apps/com.example.hello/data/save.txt")"
printf '=> installing an APK signed by a different key over the existing package:\n'
run "$ALR" install "$FIXTURES/hello-dex-other.apk"

say "13. ARM64-only install is refused with an actionable message (no silent fallback)"
run "$ALR" install "$FIXTURES/arm64-only.apk"

say "14. Uninstall keeps data unless --purge"
run "$ALR" uninstall com.example.hello
ls "$ALR_ROOT/apps/com.example.hello/data"
run "$ALR" uninstall --purge com.example.nativeapp

say "15. Logs directory / registry layout"
find "$ALR_ROOT" -maxdepth 4 | sort

say "16. Kernel Binder device in a user namespace (binderfs + BINDER_VERSION)"
run "$ALR" binder probe

say "17. Isolated app run (user/mount/net/ipc/uts namespaces)"
run "$ALR" run com.example.hello --isolate || true

SYSROOT="${ALR_ANDROID_SYSROOT:-$HOME/.cache/alr/android16/sysroot}"
if [ -d "$SYSROOT/system" ]; then
  say "18. Real Android 16 Bionic on the host kernel (no translation)"
  run "$ALR" bionic --sysroot "$SYSROOT" /system/bin/toybox echo bionic-on-linux-ok

  say "19. Real Android 16 ART (dalvikvm64) executing a fixture DEX + JNI"
  run "$ALR" art --sysroot "$SYSROOT" "$FIXTURES/HelloMain.dex" Hello
  run "$ALR" art --sysroot "$SYSROOT" --lib "$FIXTURES/jni/libhello.so" "$FIXTURES/HelloJni.dex" Hello
else
  echo
  echo "(Android 16 sysroot not found at $SYSROOT — skipping Bionic/ART spikes."
  echo " Run scripts/fetch-android16-sysroot.sh to enable them.)"
fi

say "20. Phase 3 probes: host GPU (EGL/GLES2 render sanity) and PipeWire audio"
run "$ALR" gpu probe || true
run "$ALR" audio probe || true

ARM="$HOME/.cache/alr/android16-arm64/sysroot"
if [ -d "$ARM/system" ] && [ -x "$HOME/.cache/alr/qemu/qemu-aarch64-static" ]; then
  say "21. Phase 4: ARM64-only APK installed (route=dbt) and run on ARM64 ART via qemu-aarch64"
  run "$ALR" install "$FIXTURES/arm64-only.apk" || true
  run "$ALR" run com.example.armonly --engine art || true
else
  echo
  echo "(ARM64 sysroot / qemu-aarch64-static not found — skipping Phase 4 DBT demo."
  echo " Run scripts/fetch-android16-sysroot.sh \$HOME/.cache/alr/android16-arm64 arm64-v8a && scripts/fetch-qemu-aarch64.sh)"
fi

say "22. Phase 5: integration app — own canvas frame + desktop notification + clipboard"
run "$ALR" install "$FIXTURES/hello-integ.apk" || true
run "$ALR" run com.example.integ --engine art --window --seconds 2 || true

say "23. Phase 5: permissions (grant/revoke/enforce) + compatibility matrix"
run "$ALR" install "$FIXTURES/hello-native.apk" || true
run "$ALR" run com.example.nativeapp --enforce-permissions || true
run "$ALR" grant com.example.nativeapp CAMERA || true
run "$ALR" permissions com.example.nativeapp || true
run "$ALR" compat run || true

say "Done. Test suite: (cd alr && cargo test --workspace; packaging: scripts/package.sh)"
