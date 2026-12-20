# ALR performance handoff · 20 December 2026
See the [QEMU dispatch and Vulkan wait measurements](runs/qemu-fences/README.md) for the latest staged tests.

> **Staging update, 20 December.** See the [ARM CPU trials and reviewed fixes](runs/arm-models-dec20/README.md).
> The live merge remains on hold. Normal builds now exclude Google client doubles.
> See the [experimental microG pass](MICROG.md). Earlier synthetic provider settings below are historical.

Written before integrating the two Pi batches. See the final section for the
integration checkpoint. Read [PERFORMANCE.md](PERFORMANCE.md) for run settings,
limitations and the complete historical table. The checkout began at e1d6525
with uncommitted runtime work. Preserve the working tree. Do not reset it.

## Mission and current evidence

Run unmodified APKs on Linux through generic ALR. Never use app source or
a recompiled desktop port as a substitute. Torch Client 0.1.15 is one test,
not a runtime dependency. Keep app settings and visual quality fixed.
Target 60 displayed FPS at 1080p, p95 below 20 ms and p99 below 33 ms first.
Then test 90 and 120 Hz. Near-native means at least 90% of matched native
throughput with p95 within 15% and at most one extra refresh of input lag.
No matched native gameplay reference exists yet. Respect app caps, background
power management, permissions and isolation. Keep host Vulkan opt-in for trusted
apps. The experimental packet bridge is not a security boundary.

- Ryzen 3 3300X, GTX 1060 6 GB, 1920×1080 at 240 Hz. Hyprland floats class
  alr at 1600×900. Check actual scene, Android buffer and output independently.
- Prior 56–60 FPS results were menus. Verified gameplay in a copied world
  varied from 26.91 to 46.66 acquired FPS during short swipes. The two normal
  runtime samples gave 26.91 and 40.50. The latter had 29.72 ms p95 and
  32.54 ms p99. One windowed session presented 2920 frames in 70 seconds,
  41.70 FPS including loading, zero compositor discards.
- One repeat averaged 23% whole-GPU load including startup. Terrain generation
  and meshing sometimes occupied four guest threads. Long fence waits and CPU
  contention varied together. Skipping readback changed swipe throughput by
  about 1.8 FPS in one comparison. It did not remove the bottleneck.
- The repeat host log covered 74.1 s, 17,451 Vulkan calls/s, 10,799 replies/s,
  and 34,902 socket reads/s. At 40 FPS, saving 8.33 ms to reach 60 would take
  roughly 31 microseconds per reply if all 270 replies per frame were on the
  critical path. Measure actual stall time first. Counts alone cannot prove it.
- Prior batch I/O, release batching and display overrides have no repeatable
  FPS win. Keep experimental switches off by default. A disconnect panic and
  a destroyed-mutex warning after Quit remain unresolved. Preserve saves.

## Next experiments in priority order

1. Establish a controlled benchmark. Use a new private registry copy per run,
   identical APKs, same saved world, same camera route and 60 s of warmed
   terrain. Verify a fresh level-loaded log and visible terrain. Alternate
   baseline/candidate order for at least three pairs, one instance at a time.
   Include cold starts separately. Record revisions, flags, CPU/GPU clocks,
   other load, input sequence and timestamps. Compare paired medians, p95/p99,
   hitches, discarded and pending frames, RSS and time to first usable frame.
   Measure instrumentation overhead against an uninstrumented control.
2. Attribute guest time. Measure thread CPU and runnable delays on the actual
   guest PID (its process name can change), helper and presenter. Distinguish
   run queue delays from blocked I/O. Compare RPC time, mutex wait and host
   handler time per opcode. These intervals overlap. Do not add them. Match
   client and host counts, excluding deferred commands. Check log truncation.
3. If bridge waiting dominates, rank synchronous calls per frame. First test
   coalescing output-free records and reducing avoidable descriptor and command
   buffer churn. Preserve return values, errors, cross-thread ordering,
   deep-copied inputs, handle retirement and synchronization. Measure shared
   transport only after quantifying socket overhead. Retain socket fallback.
4. If translated compute dominates, verify host-native ABI selection whenever
   supplied by a signed APK split. Compare identical generic DEX fixtures on
   ARM64 and x86-64 ART, then matched native library workloads. Audit actual
   QEMU binary/version, translation cache churn and syscall cost. Avoid
   weakening isolation, forcing affinity or tuning specifically for Torch.
5. If upload work dominates, repeat the missing import audit. Check coherent
   type eligibility, alignment, sealed memfd bounds, offset/size validation,
   failed-import cleanup, maps/unmaps, non-coherent flush and invalidate,
   GPU-written bytes and fallback scans. Compare ALR_VK_NO_IMPORT=1. Run the
   dirty-range oracle with sanitizers. Test a second GPU and driver.
6. If fence waiting dominates, instrument GPU timestamps around render and
   transfer. Test two independent staging slots only with a valid Android
   release fence or equivalent completion contract. Keep buffers alive until
   all readers release them. Cover device loss, resize, shutdown and remapping.
   Never publish unfinished pixels. Evaluate DMA-BUF or host swapchain only
   after compatibility checks and evidence that readback costs enough.
7. If Java export dominates, measure callback, file creation, writes and rename
   separately. Compare pre-created files to a bounded shared ring with explicit
   consumer release. Do not overwrite compositor-owned inodes. Validate pixels,
   stride, alpha, color, memory pressure, capture and CPU fallback.
8. Measure input event to visible output with per-event sequence IDs and a
   common clock. Test rapid touches, key repeats, focus loss, cancellation,
   stale events, resize, rotated surfaces and multi-monitor refresh changes.
   Keep polling as a fallback. Distinguish compositor feedback from commits.
9. Measure launch phases including verification, extraction, helper compilation
   and ART startup. Cache only immutable verified artifacts keyed by all APKs,
   ABI, toolchain and runtime versions. Test split changes, rollback, stale
   locks, concurrent installs and interrupted writes. Never skip verification.
10. Test audio under load and idle. Measure wakeups, underruns, A/V skew and
    shutdown with an absent or stalled PipeWire consumer. Also test storage,
    network opt-in, offline mode and split upgrades while retaining app data.
11. Release checks: 30-minute world soak and over 100,000 queue submissions,
    stable FD/RSS/handle usage, pause/resume, minimize, resize, reconnect,
    disconnect, Quit and relaunch. Test a second Vulkan APK, Canvas/ART,
    software renderer and at least one native ABI APK. No default switch
    until results exceed noise without regressions in latency or correctness.

## Where to resume

The live executable in this checkout is alr/target/release/alr. Android helpers
are under ~/.cache/alr/bootstrap and ~/.cache/alr/android16-arm64/sysroot.
Use the same source revision for guest and host. No system-wide alr was on PATH.
Use a copied registry, never the player's writable original. Existing installs
and the APK cache are separate. The APK SHA-256 is in PERFORMANCE.md.

```sh
cargo build --offline --manifest-path alr/Cargo.toml --workspace
cargo build --release --offline --manifest-path alr/Cargo.toml --bin alr
cargo test --offline --manifest-path alr/Cargo.toml --workspace -- --test-threads=1
ALR_BUILD_VULKAN_BRIDGE=1 ALR_BUILD_OPENSL=1 scripts/bootstrap-framework.sh ~/.cache/alr/android16-arm64/sysroot
scripts/build-java-helpers.sh
```

Integration tests need the actual Wayland socket and writable test caches.
Capture the frame directory printed on stderr. Archive frame.trace before the
next launch on that sysroot. See README.md for sinks and environment switches.
Use ALR_PRESENT_STATS=1 for displayed frames and ALR_FRAME_TRACE=1 for acquired
frames. ALR_VK_PROFILE=1 enables helper timing. ALR_VK_GUEST_PROFILE=1 is the
candidate guest profiler. Never compare a headless sink directly to displayed FPS.

## Pi handoff

Use provider refuseless, model deepseek-v4.1-flash-abliterated exactly, never
the Fast variant. Keep tasks small and changes isolated. Use copies of ALR
sources only. The lead reviews, builds and measures. No Torch source work.
Temporary locations below may disappear after reboot.

- /tmp/alr-native-pi.HMFDxabF contains benchmark, CPU, DBT, present, readback
  and RPC work. /tmp/alr-wave2.RDQxUkLE contains input, audio, export, dirty,
  import, pacing, startup and soak work. Each has TASK, report and sessions.
- /tmp/alr-review.VPciJt2Y holds corrected RPC, FileObserver input and soak
  candidates. The raw proposals had unsupported Android APIs, a guest NULL
  compile error, wrong opcode indexing and duplicate milestones counted as gaps.
- /tmp/alr-team-next.EasBQhbG contains the old traces, metrics, run logs and
  route.py. That script is specific to the old temporary paths and coordinates.
  It expects an isolated run directory with registry and run.log. Recheck those
  assumptions before use. Never replay touches against a user's live session.
- 11 sessions completed. CPU and DBT timed out with usable output. Import
  timed out without a deliverable. Prior review passed 19 manager tests,
  16 CPU, 5 paired-comparison and 9 corrected analyzer tests, plus 1591 dirty
  cases. A compile or unit test does not establish a runtime speedup.

## Integration checkpoint

Pre-merge handoff complete. Verify the files and test results below on resume.

### Merged in the working tree, 20 December

The debug and release binaries were rebuilt. The live ARM64 cache has the new
host and guest Vulkan helpers, OpenSL helper and merged MiniRuntime jar. No
commit was made. Do not restore old files over these changes. The six reports
in reviews/ describe pre-integration source snapshots. Line numbers, proposed
flags and agent claims in those notes need checking against the live code.

- Adopted Wayland interval statistics, a wake-on-shutdown idle audio receiver,
  the CPU profiler, paired comparison, Vulkan log analyzer and dirty test.
- Guest RPC diagnostics now use the generated one-based core opcode table
  (the loader's alias list would mislabel calls). ALR_VK_GUEST_PROFILE=1
  emits two-second summaries and top operations via Android logging. Timing
  covers enqueue through receiving reply data. Mutex waits are independent,
  and can overlap another thread's RPC. The clock calls and logging cost time.
- ALR_INPUT_INOTIFY=1 uses FileObserver plus an 8 ms fallback. The raw agent
  version used unavailable SDK symbols. ALR_FRAME_EXPORT_POOL=1 prepares
  four fresh files in a worker and still publishes by rename. Both default
  off. Neither switch implies a measured reduction in latency.
- The memory-import audit and asynchronous readback implementation remain
  pending. SYNC.md is a design review only. DBT.md and STARTUP.md are audits.
- Merged tests passed: 66 Rust, 40 Python and 1,591 dirty-range cases.
  Integration logs are temporarily in /tmp/alr-merge.Wqn6s9tk.
  Rust builds still have three existing warnings. Java uses deprecated APIs.

### Commands for the next session

```sh
python3 scripts/profile-threads.py "$GUEST_PID" "$HELPER_PID" --duration 60 --interval 1
python3 scripts/alr_vk_profile.py "$RUN/run.log" --json
python3 scripts/compare-runs.py --pair "$BASE" "$CANDIDATE"
python3 scripts/test_profile_threads.py
python3 scripts/test_alr_vk_profile.py
python3 scripts/compare-runs.py --test
python3 scripts/alr-frame-trace.py --test
cc -std=c11 -O2 -Wall -Wextra -o /tmp/alr-dirty-check alr/bridges/graphics/vk/tests/dirty_diff_test.c
/tmp/alr-dirty-check
```

Use real process IDs and one directory per run containing still.trace and
motion.trace. Repeat --pair for independent samples. The rolling Wayland
percentiles use the most recent 4,096 valid intervals. Hitch counts and
maximum interval span the full session. Explicitly separate callback, host
commit and actual presented FPS. Never attribute a combined smoke test to
one switch.

## Wave 3 — 20 December, after the integration checkpoint

Executed with eight opencode/pi subagents (`opencode/*` models, isolated
copies in `/tmp/alr-w3.VZpnEIoC`, tasks and answers archived in `plan/wave3/`).
No commit was made. Merges are in the working tree.

### Merged into the tree

- `qemuopts` — `ALR_QEMU_ARGS` (whitespace-split extra args) applied after the
  qemu binary for every guest spawn; default empty keeps argv identical; unit
  test added (`split_qemu_args`).
- `importaudit` — `plan/reviews/IMPORT.md`. Fixed `mapped.h` fallback memfd
  never set `header.map_offset=0` (SIGBUS risk on non-zero map offset) and
  `import.h` synthetic memory type staying visible after `vkCreateDevice`
  failure (`direct.disabled` + `query`/`device` ordering). Still open:
  hardcoded 4096 alignment, no real non-coherent flush/invalidate, GPU-written
  bytes visibility in the coherent fallback, dirty oracle not re-audited here.
- `pacing` — `plan/reviews/PACING2.md`; opt-in `ALR_EXTRA_DISPLAY_MODES`
  (adds extra `Display.Mode`s at the same size; default single mode unchanged).
- `rpc` — `plan/reviews/RPC2.md`; `ALR_VK_COALESCE=1` (implies batch IO +
  batch releases) elides replies for additional void output-free calls
  (`vkUpdateDescriptorSets`, more `vkDestroy*`, except device/instance).
  Generated header and both bridge ends rebuilt.
- `shutdownbug` — `plan/reviews/SHUTDOWN.md`; opt-in
  `ALR_WINDOW_STRICT_SHUTDOWN`, `ALR_SHUTDOWN_STRICT`, `ALR_AUDIO_DRAIN_MS`.
  Both shutdown symptoms remain only probably explained; needs the
  disconnect/quit/relaunch sequence with switches off/on to confirm.
- `asyncreadback` — `plan/reviews/ASYNC.md` (reported after timeout, not yet
  built or reviewed): `ALR_VK_READBACK_ASYNC=1` two-slot readback pipeline in
  the copied `vulkan_alr.c`, g_lock released around fence wait and memcpy.
  Not merged.
- Lead fix in `alr/platform/bootstrap/java/alr/MiniRuntime.java`:
  `findActivity()` prefers a `NativeActivity`; `scheduleRender()` keeps polling
  for it while posting the Java decor once. Without this the manifest launcher
  `com.torchclient.game.CrashReport` can be picked first and the game is never
  started (its Java decor draw also throws `Failed to initialize display event
  receiver. status=-19`). `build-java-helpers.sh` rebuilt the cache jar.
- Test gate after merges: 67 Rust (`--test-threads=1`), 40 Python (16+10+9+5),
  1,591 dirty cases pass. Vulkan guest+host and OpenSL rebuilt with
  `ALR_BUILD_VULKAN_BRIDGE=1 ALR_BUILD_OPENSL=1 scripts/bootstrap-framework.sh`.

New lead scripts: `scripts/benchdriver.py` (subagent deliverable, fixed input
record layout, `--activity android.app.NativeActivity`, fresh `latest.log`
check, `--fullscreen`), `scripts/dbtbench/` (DEX fixture + ARM64 vs x86-64 ART
driver), `plan/runs/run-bench.py` (the driver used for the runs below; accepts
`--window`, `key=value` env sets, `warmup=`, `fullscreen=1`, `seconds=`).

### Important new facts about running the app

- Launch MUST pass `--activity android.app.NativeActivity`; the manifest
  launcher is `CrashReport` and never advances to the game in the current
  runtime.
- Input records are 6 bytes: `kind` (2 = touch), `action` (0 down, 1 up,
  2 move), big-endian u16 x, y. The 8 ms InputPump fallback is fine.
- A 60 s warm-up gives ~43–47 FPS; 40 s is usually enough. Short 12 s settle
  leaves world-gen/meshing at ~90% on 4 threads and drops FPS to ~20–27.
- `ALR_PRESENT_STATS=1` reports presented/discarded with the new
  wp_presentation feedback accounting: **every commit gets feedback but ~67%
  is discarded** (p50 interval 29 ms) while commits are ~40/s. The old
  "2,920 presented, zero discards" figure predates this code and is not
  reproducible with it.

### Measurements (fullscreen unless noted; warmup 40–60 s; 1920x1080; 240 Hz)

| run | config | still fps | motion fps | note |
|---|---|---|---|---|
| r02 | pre-wave3 build, warmup 60 | 43.3 | 35.7 | floating? no, window |
| r03 | pre-wave3 build, guest profiler | 46.9 | 47.2 | |
| base1 | new build, floating 1600x900 | 37.2 | 35.7 | |
| fs1 | new build, fullscreen | 41.0 | 41.8 | fullscreen helps |
| base2 | fullscreen | 27.9 | 24.6 | slow run |
| base3 | fullscreen | 26.9 | 25.8 | slow run |
| coalesce | `ALR_VK_COALESCE=1` | 29.5 | 25.8 | no clear gain |
| refresh60 | `ALR_DISPLAY_REFRESH=60` | 35.7 | 35.3 | |
| cpu72 | `ALR_QEMU_ARGS=-cpu cortex-a72` | 47.8 | 46.0 | candidate |
| base4 | fullscreen | 45.2 | 39.2 | fast run |

Single runs are not conclusive: **between consecutive identical runs FPS
varies 27–47**. `-tb-size 512M` was rejected by qemu 11.1.4 (plain MB:
`-tb-size 512`). `ALR_QEMU_ARGS=-cpu cortex-a72` is being re-tested with
paired alternating runs (`/tmp/alr-lead/exp2.sh`).

### Guest-side profile (r03, `ALR_VK_GUEST_PROFILE=1`)

Per 2 s window: 23,674 sync replies, 655 ms total RPC wait, 89 ms lock wait.
Top: `vkWaitForFences` 183/275 ms, `vkCreateBuffer` 2207/56 ms,
`vkEndCommandBuffer` 3034/59 ms, `vkBeginCommandBuffer` 3034/46 ms,
`vkGetBufferMemoryRequirements` 2208/33 ms, `vkBindBufferMemory` 2208/29 ms,
`vkAllocateDescriptorSets` 1564/28 ms, `vkDestroyBuffer` 2184/22 ms.
The render thread spends ~14 ms of translated CPU + ~4 ms RPC wait + ~3 ms
fence wait per ~21 ms frame; other threads total ~2 cores; GPU 13–24 %.
Slow runs have `vkWaitForFences` handler time up to 676 ms/2 s (6 ms/call) and
the render thread's CPU share drops to ~50 % — the render thread is waiting
longer, not working more. Host load/GPU clock (1252–1923 MHz) varied; not yet
attributed.

### Next

- Confirm or reject `-cpu cortex-a72` (pairs), then `-cpu max,sve=off`,
  `cortex-a76`, `neoverse-n1`, `-tb-size 512`.
- Test `ALR_DISPLAY_REFRESH` (60/240/1000) against the 20.83 ms = 5×4.167 ms
  quantization hypothesis; hoist host refresh instead of env if it holds.
- Explain the 27 vs 47 FPS bimodality (runnable delay vs fence wait).
- Review/build/measure `ALR_VK_READBACK_ASYNC`, then bridge RPC work
  (`vkGetBufferMemoryRequirements` cache, reply spin, helper blocking on
  `vkWaitForFences` convoying other calls behind the global guest mutex).
- Harvest triage and own microG/GMS provider in wave 4 (`/tmp/alr-w4.OMIt12zj`):
  `docs/wsa-applicability.md` and `alr-gms` Java provider; see `plan/wave4/`.

## Wave 4 — 20 December later (harvest triage, own microG, QEMU pairs)

Harvest reference checkout at `temp/wsa-next` (gitignored). Triage in
`docs/wsa-applicability.md`; tasks/answers in `plan/wave4/`.

### Harvest triage (docs/wsa-applicability.md)

Most WSA "take now" items target SurfaceFlinger/RRO/DisplayModeDirector, which
ALR replaces with `MiniRuntime` stubs, or need a rebuild pipeline for prebuilt
AOSP components. Useful now: `dexcompat.py`/`dexmodel.py` (zero-dep DEX API
scanner, not yet ported); feature XMLs (MiniRuntime has no
`getSystemAvailableFeatures`); the refresh-rate analogue is only
`ALR_DISPLAY_REFRESH` + synthetic `getDisplayStats` (nanoTime phase-locked, not
host vsync). Everything else is sysroot-rebuild backlog.

### Own microG / GMS provider (`alr-gms`), merged in the tree

- `alr/platform/bootstrap/java/com/google/android/gms/**` (94 classes):
  common (GoogleApiAvailability/GooglePlayServicesUtil/ConnectionResult/Status/
  CommonStatusCodes/ApiException/GoogleApiAvailabilityLight), common.api
  (GoogleApiClient/Builder, Api/ApiOptions, PendingResult, Result, callbacks),
  tasks (Task/TaskCompletionSource/Tasks/listeners), location (LocationServices,
  FusedLocationProviderClient over LocationManager, LocationRequest, callbacks,
  SettingsClient, ActivityRecognitionClient stub), auth (GoogleAuthUtil,
  GoogleSignIn/Client/Options/Account/Result), dynamic (ObjectWrapper), and
  common.internal.Preconditions.
- `scripts/build-java-helpers.sh` now compiles the whole
  `alr/platform/bootstrap/java` tree into miniruntime.jar (same output path).
- `MiniRuntime.java`: PackageManager reports `com.google.android.gms`
  (versionCode 240000000, versionName 24.0.0-alr, non-Google signature,
  hosted uid) via getPackageInfo/getApplicationInfo/getInstalledPackages/
  getPackagesForUid, behind `ALR_MICROG=0` opt-out (default on).
- `alr/manager/src/main.rs`: the runtime jar (MiniRuntime + GMS) is appended
  to BOOTCLASSPATH in the framework child, so app class loaders (whose parent
  is the boot class loader) can resolve the classes; CLASSPATH unchanged.
- `scripts/gms-probe/GmsProbe.java` + `scripts/gms-probe/`: probe main class.
  Verified on-device under ARM64 ART (QEMU) via
  `ALR_FRAMEWORK_JAR=/tmp/gmsprobe/probe.jar ALR_FRAMEWORK_MAIN=GmsProbe alr framework probe --sysroot ~/.cache/alr/android16-arm64/sysroot`:
  prints availability=0 resolvable=true, client connected callbacks=1, pending
  delivered, tasks combined=2, location/signin/auth/dynamic ok, PASS.
  Game run after the merge: 46.4 still / 41.5 motion FPS, no regression.
- Known limits (see plan/reviews/MICROG.md): no zz*/binder internals, synthetic
  auth tokens, no Play Store/Integrity, no GMS resource APK, GMS signature not
  Google's.

### QEMU model pairs (4 alternating pairs, fullscreen, warmup 40 s)

max: still 44.0 44.3 46.7 46.4 (mean 45.35); motion 42.0 44.0 44.2 42.9 (43.28)
a72: still 48.9 47.0 46.0 48.7 (47.65); motion 45.7 46.1 43.7 47.5 (45.75)
-> cortex-a72 ~ +5% still, +6% motion, 3/4 pairs faster; weak-moderate.
`-cpu max,sve=off` ≈ max (46.5/44.6, 28.0/26.7 in a slow run). So SVE is not
the cause of the a72 gain. `ALR_DISPLAY_REFRESH=1000` ≈ 240 (47.0/45.3 vs
46.6/44.5), so the 20.8 ms cluster is not a 240 Hz synthetic-grid artifact.

### Slow/fast bimodality (26–47 fps, same config)

Slow runs show: render thread CPU share 46–50% (vs 65–68%), `vkWaitForFences`
handler time 676–766 ms/2 s vs 205–225 ms, host CPU busy 51% vs 40–42%, GPU
utilization mean 46% vs 25–31%, SM clock 1923 vs 1073–1708 MHz, more
mesh0/mesh1 activity (10–14% vs 2–7%). Not caused by QEMU flags or refresh.
Not yet attributed to a specific host process; `plan/runs/run-bench.py` now
samples GPU util/clocks and per-process CPU during each phase
(`top_procs`, `gpu`, `host_cpu_busy_pct` in metrics.json). A fast run's top
other processes: Hyprland 35%, pi 9%, spotify 8%, vesktop 8%, quickshell 7%,
steamwebhelper 3% (~1.1 cores outside the game).

### Guest bridge marshalling profiler

`ALR_VK_GUEST_PROFILE=1` now also reports `marshal=` (guest time from mutex
acquired to transact start) per op and per 2 s; rebuilt bridge. Measure
before optimizing the bridge.

### Guest bridge marshal timing + reply spin (20 Dec, later)

`ALR_VK_GUEST_PROFILE=1` now includes `marshal=` (mutex acquired to transact
start = guest argument marshalling + wrap). One profile run (prof1, 45.8 FPS):
per 2 s: 24,238 sync replies, 599 ms rpc wait, 77 ms lock wait, 33.8 ms
marshal. Top ops: `vkWaitForFences` 183/224 ms (GPU wait), `vkCreateBuffer`
2337/56 ms, `vkEndCommandBuffer` 3035/59 ms, `vkBindBufferMemory` 2336/31 ms,
`vkBeginCommandBuffer` 3034/42 ms, `vkGetBufferMemoryRequirements` 2336/32 ms,
`vkAllocateDescriptorSets` 1554/26 ms, `vkDestroyBuffer` 2360/22.6 ms.
=> marshalling is small (~1.4 us/call, 0.4 ms/frame). The cost is the
socket round trip: ~15.6 us per non-fence reply (375 ms/2 s = ~4.2 ms/frame).
Lock wait ~77 ms/2 s is mostly `vkCreateBuffer`/`vkBindBufferMemory`
contention behind the single guest mutex.

Added opt-in guest reply spin: `ALR_VK_SPIN=N` (nonblocking recv attempts
before blocking); default 0 = unchanged. Bridge rebuilt. Paired runs
(exp5) were swamped by background host load (see below): base 41.1 (host
busy 56%) vs spin 37.6 (host 65%, helium 195% CPU); base 36.4 (host 67%,
spotify 146%) vs spin 44.5 (host 49%). Inconclusive. A profile run with
spin=16 (prof2, slow host) gave 40.5 us per non-fence reply vs 15.6 us
(prof1, fast host) — also confounded.

### Host-load correlation (likely cause of the 26–47 FPS bimodality)

`plan/runs/run-bench.py` now samples GPU util/clocks and per-process CPU per
phase (`gpu`, `top_procs`, `host_cpu_busy_pct` in metrics.json).
Fast run (g_test 46.4 fps): host busy 42%, GPU 25% avg / 1708 MHz, top non-game
procs Hyprland 35%, pi 9, spotify 8, vesktop 8, quickshell 7.
Slow run (m8 26.7 fps): host busy 51%, GPU 46% / 1923 MHz, mesh threads 10–14%.
xb1 (41.1): host 56%, GPU 37%. xs1 (37.6): host 65%, helium 195% CPU.
xb2 (36.4): host 67%, spotify 146%, helium 58%. xs2 (44.5): host 49%,
spotify 61%. So the desktop's own audio/video load (Spotify, Helium, Steam)
is a major, uncontrolled covariate: background load raises GPU util and
`vkWaitForFences` handler time and lowers FPS ~20%. Future paired runs must
record and match `host_cpu_busy_pct` (or run when the host is quiet) before
attributing a delta to a runtime change.
