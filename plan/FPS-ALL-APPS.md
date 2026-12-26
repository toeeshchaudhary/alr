# More fps in every app

26 December 2026. All steps are built except what is listed as open under each. Measured in a private copy of the sysroot on the
Ryzen 3 3300X and GTX 1060.

Rule: no step may check a package name. If a change helps only one app, it does not belong in this plan.

## What limits each kind of app

| Kind of app | Main limit | Steps that help |
|---|---|---|
| Java, Kotlin, Compose, React Native UI | Drawn on the CPU, on the app's main thread; Java code starts out uncompiled | 1, 2, 3, 4, 5 |
| Native x86_64 games | Frame copies, Vulkan bridge | 5, 6 |
| ARM64-only games | One translated game thread, then copies | 5, 6, 7 |
| Video, maps, camera in a view | Frames composed pixel by pixel in Java (`SurfaceFeed.compose`) | 1, 5 |

## Measured: step 1

`scripts/app-frames.py`, 720x1600, headless, 4 s of swipes, two runs each of old and new, alternated:

| App | Launch to first frame | Mean draw while swiping | p95 between frames |
|---|---:|---:|---:|
| Droid-ify | 2.29 → 1.22 s | 6.83 → 5.09 ms | 28.5 → 30.0 ms |
| Fossify Notes | 2.22 → 1.14 s | 5.37 → 4.09 ms | no scrolling |
| Binary Eye | 2.23 → 1.12 s | 8.20 → 6.89 ms | 21.7 → 18.2 ms |
| Sudoku | 2.04 → 1.15 s | 8.50 → 5.88 ms | 22.4 → 19.1 ms |
| Tasks | 2.23 → 1.58 s | not enough draws | no scrolling |
| Fossify Clock | 1.79 → 1.16 s (second run) | 6.26 → 5.64 ms | 18.7 → 18.2 ms |

- These apps were already near 60 fps, so fps hardly moves. Droid-ify's p95 did not improve.
- Clock's first runs took 6 to 8 s in both builds: `build-java-helpers.sh` puts file paths in its stamp, so calling it
  by another path compiles the runtime jar again. Unrelated, still open.
- Two runs per app show the direction. They do not support small differences.

## Steps, in order

### 0. One benchmark for all apps (started)
`scripts/app-frames.py` makes the same swipes in every app and reports launch, draw time, fps, p95 and p99. Still
to do: tap past welcome screens, and cover plain views, Compose, React Native, a WebView,
video, a native game and an ARM64 game.
**Done when:** two runs of the same build agree within 5%.

### 1. Let ART use Android's precompiled framework (done)
ART refused the boot image in every run, so framework code started interpreted. Two causes, both needed fixing:
- `propserv.c`, which every run uses, never reads `/product/etc/build.prop`, and `propinit.c` looks for it in the
  wrong place, so `ro.dalvik.vm.enable_uffd_gc=true` is never set. Load only its `ro.dalvik.` settings.
- The sandbox blocked `userfaultfd` (`manager/src/sys.rs`). It is now allowed only with `UFFD_USER_MODE_ONLY`.

**Risk:** the rest of that file is the emulator's identity, so it stays out. `userfaultfd` widens the sandbox slightly; the alternative is to recompile the boot image for the other collector and keep the block.
**Checked:** no `imageless` in the new runs, Rust tests, app corpus. **Not yet:** the 276 F-Droid apps, Zenless Zone Zero.

### 2. Compile apps when they are installed (done)
No compiled app code was found in the sysroot, so apps lean on the JIT at each launch. `dex2oat64` is already there. Run it
in the background after install, and again when the boot image changes. Compare `speed` with `speed-profile`.
**Done when:** first-scroll p95 improves in the benchmark without delaying installs.

### 3. Fix late frames in the Choreographer shim (done)
From the stack trace, a late frame makes `Choreographer` read a display receiver that is null, and the rest of
that frame's callbacks are lost. Seen 6 times in one short NutriAI session. Give it a receiver backed by the existing
`VsyncChannel`, and then drop the hand-written frame loop if that proves enough.
**Done when:** no `synthetic frame failed` across the corpus.

### 4. Draw app UIs on the GPU (done, on by default)
**Checked:** 276 F-Droid apps, 267 pass as before; 247 of them drew on the GPU and none fell back. Pictures compared with
the CPU-drawn run: the 36 that differed most, by eye, differed only in content. Repeated on the final build of 26 December: same result. **Open:** p95 at 1080x2400.

The largest change for normal apps. `DecorLoop` redraws the whole window on the CPU for every change, and
`MiniRuntime` turns `ThreadedRenderer` off. Android's own renderer (HWUI) redraws only what changed, on its own
thread. Cost now grows with pixels: 5.9 ms at 720x1600 could be about 13 ms at 1080x2400 (estimate, not measured).
- Give each window a real Surface from an `ImageReader`, as `SurfaceFeed` does, and let HWUI draw into it.
- Start with one activity, then dialogs and popups, then windows with a SurfaceView.
- Keep software drawing as the automatic fallback, behind a setting.

**Risk:** highest for correctness, since it touches every screen. Compare pictures between both paths.
**Done when:** 1080x2400 scrolling has p95 under 8 ms and no corpus app looks different.

### 5. Stop copying frames through the CPU (done)
Built without DMA-BUF: the buffers are files in shared memory, the GPU imports them (`VK_EXT_external_memory_host`), and
the window gets the file under a new name. `ALR_FRAME_COPY=1` copies again. **Open:** frames above 2048x2048 are still
not possible, and the window composes SurfaceViews as before. The plan was:

Each software UI frame is read out of the bitmap twice, compared, written to a file, then read by the window. GPU frames
are read back to memory first. Share GPU buffers (DMA-BUF) with the window instead, and compose SurfaceViews there.
Prove it on this NVIDIA driver with a small prototype first. The file path stays for screenshots and as fallback.
**Done when:** no full-frame CPU copy between app and window.

### 6. Vulkan bridge (done)
Calls that report nothing, and submits, no longer wait (`ALR_VK_COALESCE=0` waits again). Mapped memory is now shared on every
device an app creates, not only the first; that alone gave most of the gain. Shattered Pixel Dungeon, uncapped, two
alternated runs each: 174 and 216 → 882 and 936 fps. The plan was:

Compute shaders on buffers in system memory run on copies in the card's memory (`compute.h`, `ALR_VK_COMPUTE_COPY=0` turns
it off): engines made for phones put everything there, and the card reads it over PCI Express word by word. That was 79% of
the GPU's time in Zenless Zone Zero. **Open:** draws still read vertices from system memory.

Rank calls per frame by how long the app waits for replies, then batch the ones that return nothing. Measure
`ALR_VK_COALESCE` across games and make it the default only if none regress.

### 7. ARM64 translation (done for now)
Vector registers stay in host registers within a block, and four more general ones are pinned. Eight workloads against the
same code built for x86: 3.2 → 2.7 times slower. Physics 128 → 56 ms, matrices 9.8 → 6.9 ms, sorting 25 → 28 ms.
Flags were already computed only when used. Saving translations is not worth it: all 42,950 blocks of Luanti take 59 ms.
**Open:** keep vector registers across a loop's own jump, and fewer NaN checks. The plan was:

Keep more guest registers in host registers, compute flags only when used, and save translations between launches.
Tried without gain, do not repeat: denser blocks, and translating all again once settled so that hot code lies together
(2% fewer cycles standing, nothing while moving).
Slowest work with the least certain gain, and it helps only ARM64-only apps.

### 8. Refresh rate above 60 (done)
`refresh` is 60 by default, so no app is offered more. After 4 and 5, follow the monitor. Games with their own cap stay there.

## Fit with 1.0

Steps 0 to 3 are contained and help every app: do them before 1.0. Step 4 is the big win for ordinary apps but can
break any of them: ship it off by default first. Steps 5 to 8 can follow 1.0.
