# compatibility

Versioned compatibility results, app corpus and hardware/driver profiles (PRD §12.3, COMP-01).

## Results (ALRMini, headless, host x86-64)

![corpus](corpus-sheet.png)

11 real, unmodified F-Droid apps (pure Java/Views, Material, Jetpack Compose, Kotlin, apps with
bundled native libraries). Left to right, top to bottom: Droid-ify, Flashlight, BinaryEye, F-Droid,
Fossify Clock, Gallery, Notes, Dicer, Ruler, Sudoku, Tasks.

| result | apps |
|---|---|
| real UI rendered | Droid-ify, Flashlight, BinaryEye, F-Droid, Fossify Clock / Gallery / Notes, Dicer, Ruler, Sudoku |
| blank frame (no error logged) | Tasks (Compose Multiplatform + Koin + Room; ComposeView stays 0x0) |
| Torch Client (Rust/wgpu, ARM64-only, via Tachyon + host Vulkan) | renders its real UI; see `alr/tachyon/docs/TORCH.md` |

The four apps that bundle ARM64 JNI libraries (Gallery, BinaryEye, Droid-ify, Tasks) also render when
those libraries are forced through Tachyon (`alr/tachyon/nb/e2e/torch.sh <apk>`).

What real apps needed beyond the first Compose bring-up:

- window-attached decor: bare `AttachInfo` + a real `ViewRootImpl` over an inert `IWindowSession`
  (also what `Dialog`/`PopupWindow` need), a synthetic-vsync Choreographer shim (API 36 `doFrame`
  dereferences a null `DisplayEventReceiver` without SurfaceFlinger)
- `startActivity` inside the app (splash -> main), activity Start/Resume, manifest ContentProviders
  (`androidx.startup`, compose-resources) + `getProviderInfo`, `<application android:theme>` inheritance
- stub services: empty `IPackageInstaller` session lists, `account`, AppOps `checkOperation*`
  (answers MODE_IGNORED: nothing is ever approved), a SensorManager that reports no sensors
  (the real one blocks forever waiting for `sensorservice`)
- best-effort thread priorities on by default (apps raise priorities; the sandbox has no CAP_SYS_NICE)
- window mode streams Java apps live and forwards touch/keys (`input.events`); verified by injecting
  a tap headlessly (`ALR_FORCE_INTERACTIVE=1`)
- debugging: `ALR_DUMP_VIEWS=1` view tree, `ALR_INPUT_TRACE=1`, `ALR_TRACE_WINDOW=1`, a watchdog that
  logs the main thread stack if no frame appears, uncaught exceptions logged before app handlers
