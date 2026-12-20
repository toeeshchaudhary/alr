# ALR agent work audit · 20 December 2026

> **Staging update, 20 December.** See the [ARM CPU trials and reviewed fixes](runs/arm-models-dec20/README.md).
> The live merge remains on hold. Normal builds now exclude Google client doubles.
> See the [experimental microG pass](MICROG.md). Earlier synthetic provider settings below are historical.

Reviewed the working tree against e1d6525, including untracked runtime, benchmark, test and planning files. Hold the live merge. The second-latest droidcompat Pi session by modification time was 2026-12-19T14-07-58-583Z_01a28ea1-8076-779f-a4c8-2ee78ac10961.jsonl. It identified a previous title-screen versus gameplay mix-up. Keep the original ARM APK, verify world entry before sampling, and target hardware-relative performance across apps. No Torch source or desktop build was used.

## Blockers

1. **Benchmark cleanup can delete original data.** scripts/benchdriver.py:100–105 preserves symlinks in the template copy. Lines 653–663 then unlink latest.log through the copied directory tree. Reproduced with a temporary registry and an absolute apps/com.example/data link. The copy and original log passed samefile(). No user log was touched. An absolute package argument also resets os.path.join outside the registry. Validate package components, reject linked writable paths before copying, and verify containment before cleanup and launch. Add regression tests that preserve an external sentinel and ensure saves stay isolated.
2. **Disabling Google services leaves replacement classes visible.** scripts/build-java-helpers.sh:18–34 bundles the com.google.android.gms tree with MiniRuntime. alr/manager/src/main.rs:2542–2552 adds the runtime classpath to the boot path without checking ALR_MICROG. Parent-first lookup can shadow an APK's own library and produce missing-method failures. MiniRuntime.java:64,634–652 defaults the service on and returns the hosted app for unknown package queries, including disabled GMS. Separate the shims, default them off, prefer APK classes, and return absence for unknown packages. Test both settings with an independent APK containing a marker class and another missing the dependency. The same-jar probe cannot establish class precedence.
3. **Simulated sign-in reports a local identity as authenticated.** Under alr/platform/bootstrap/java/com/google/android/gms, auth/api/signin/GoogleSignInClient.java:37–51 caches a synthetic account with requested scopes and literal token values. auth/GoogleAuthUtil.java:30–48 supplies placeholders. Apps can advance into signed-in flows that fail against real services. Restrict simulated success to explicit test fixtures. Report unavailable services and failed tasks until backed by a provider. Cover offline sign-in, absent permissions and sign-out.

## Performance evidence

Saved plan/runs/*/metrics.json and corresponding run.log files give the following FPS. The first two columns use about 12 seconds each of frame traces. The last column uses Wayland feedback across the run. These windows differ, so subtracting the columns would give an invalid estimate of presentation overhead.

| Run | Still | Motion | Wayland |
|---|---:|---:|---:|
| base1 | 37.2 | 35.7 | 20.00 |
| base2 | 27.9 | 24.6 | 8.46 |
| base3 | 26.9 | 25.8 | 23.10 |
| base4 | 45.2 | 39.2 | 30.52 |
| coalesce | 29.5 | 25.8 | 32.47 |
| cpu72 | 47.8 | 46.0 | 33.40 |
| fs1 | 41.0 | 41.8 | 26.57 |
| r02 | 43.3 | 35.7 | 32.68 |
| r03 | 46.9 | 47.2 | 32.23 |
| refresh60 | 35.7 | 35.3 | 36.05 |

cpu72 logged 1,152 presentations, 3,189 discarded feedback events and p95/p99 intervals of 45.91/116.67 ms. This warrants investigating pacing. The logs alone cannot attribute discards to a particular bottleneck. Only one saved metrics file explicitly selects cortex-a72. The paired 5–6% result in NEXT.md:345–353 lacks matching raw runs here. Keep CPU changes experimental.

- Align presentation timestamps, frame acquisition, world-ready markers and input on one timeline. Run randomized paired trials at native resolution with 60-second warmed phases, identical saves, refresh settings and app caps. Record build IDs, host load and GPU utilization during each phase. Compare presented FPS, p95/p99 and input latency with a matched reference before claiming parity.
- plan/runs/run-bench.py:1–9,142–146 embeds local paths, records arbitrary ALR environment values and samples GPU state after exit. Use the portable driver and allowlist recorded settings. scripts/benchdriver.py:468–498 averages only samples where a thread ranks in the top 15. Report coverage or sample all relevant threads.
- alr/bridges/graphics/vk/bridge.c:238–250,453–480 accumulates marshaling for buffered calls while counting synchronous responses separately. NEXT.md:372–384 cannot isolate per-call marshaling or removable socket cost from those totals. Instrument queue wait, host execution, scheduling and GPU waits separately.
- alr/bridges/graphics/vk/generate.py:131–142 buffers vkUpdateDescriptorSets under ALR_VK_COALESCE. Updates for pending work can be delayed until another transaction. Keep it disabled and exclude descriptor updates until update-after-bind and flush ordering tests pass. Bound and validate spin values in bridge.c:79–96 and handle terminal receive errors.

## Integration and verification

- alr/manager/src/main.rs:3290–3322 and window.rs:133–134,1279–1325 use different strict shutdown switches. Presenter failures can be logged while the guest exits successfully. Test compositor disconnect, early guest exit and teardown under load, then propagate failures to the benchmark.
- The new Java tree and benchmark tools are untracked. The WSA notes under docs are ignored. scripts/dbtbench/out contains generated class and DEX files. Include intended sources and fixtures explicitly, exclude generated output, and verify a clean checkout rebuild. Invalidate helper caches on removed or renamed sources.
- Passed 20 Rust manager tests, 49 Python tests across five suites, 1,591 dirty-diff cases, fresh Java/D8 compilation, host and ARM guest Vulkan builds, and git diff --check. These checks do not cover APK class precedence, real Google services, compositor teardown or native-speed parity.
- No live deployment or fresh gameplay run during this audit. The earlier live merge log was unavailable, so its final exit and FPS remain unverified.
