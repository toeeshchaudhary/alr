# ARM model and presentation trials · 20 December 2026

Keep the live build on hold. All trials ran in a private ARM64 sysroot with copied data. The selected APK was com.torchclient.game 0.1.15 with SHA-256 `544ab8106e1537c292af733876a1d696a187838fc9fe44ac86a1500652e2ab06`. The installed and cached APKs matched. No app source, desktop port or custom application binary was used.

## Method and results

Each run started from a fresh copy of the same saved world. Only the private template's settings were changed to select 100% render scale and GUI scale 1. The original template had 50% scale and automatic GUI sizing. Two menu-only diagnostics were excluded. The logs confirm 1920×1080 internal rendering after startup, a 1920×1080 Android buffer and a floating 1600×900 Wayland surface. This tests full scene resolution with compositor scaling. Render distance was 17, VSync on, synthetic display refresh 240 Hz and memory limit 3072 MiB.

All reported trials reached PlayerLoaded. A 15-second warmup preceded approximately 12 seconds still and 12 seconds of alternating swipes. Recording order was A76, A72, max. The first three runs used the compatibility changes and the previous Vulkan bridge. Their Wayland feedback covers the whole run, including startup. The two phase columns are frame acquisition rates.

| CPU | Still | Moving | Whole-run presented | Discarded |
|---|---:|---:|---:|---:|
| Cortex-A76 | 24.09 | 28.39 | 30.60 | 0 |
| Cortex-A72 | 43.28 | 47.56 | 43.93 | 188 |
| max | 40.30 | 43.79 | 40.71 | 0 |

The follow-up A76 trials used a rebuilt bridge, a manager with presentation tracing, and scripts/benchdriver.py. The staged hashes apply to these follow-ups. Compare within this second group. The driver counts actual Wayland presentations in each phase against CLOCK_MONOTONIC. The acquisition traces use big-endian u64 nanosecond timestamps. The presentation traces use the same format and cover the full run. Missing presentation statistics indicate unavailable feedback. All new runtime controls default off.

| A76 configuration | Acquired still | Acquired moving | Presented still | Presented moving |
|---|---:|---:|---:|---:|
| Control | 43.88 | 47.66 | 43.83 | 47.67 |
| Direct packing | 24.43 | 27.82 | 24.41 | 27.83 |
| Wayland pacing | 46.73 | 47.10 | 46.75 | 47.08 |

With pacing enabled, the still phase's p95 presentation interval was 25.02 ms, compared with 32.96 ms in the control. Motion p95 was 25.01 ms in both. Across the whole paced run, Wayland reported 3,524 presentations and one discard. Pacing remains opt-in pending repeated tests.

The direct-packing trial was slower. A similar slow run occurred before this change with A76. The final two Vulkan log intervals in the slow trial spent about 845 ms per two seconds in vkWaitForFences, versus 252–259 ms in the control. These are wall times inside handlers. They do not identify whether GPU execution, scheduling or other work caused the wait. No default CPU or packing change is justified by this sample.

## CPU control

Each integer workload ran three times per model in rotating order. All models produced matching checksums for each workload. Times are medians in milliseconds including ART startup. See [short control](short.json) and [long workload](cpu.json).

| CPU | 10,000 iterations | 5,000,000 iterations |
|---|---:|---:|
| Cortex-A72 | 1,218 | 3,392 |
| Cortex-A76 | 1,221 | 3,419 |
| max | 1,304 | 6,954 |

The max versus A76 gap grows from 83 ms to 3,535 ms. Startup alone does not explain the difference. Profile translation of the loop and ART execution separately before attributing this to an extension or specific code path. The CPU fixture is a synthetic workload. Its speed ratio does not predict gameplay FPS.

## Staged changes

- Six isolated Pi sessions used `refuseless/deepseek-v4.1-flash-abliterated`. The reviewed work covered registry isolation, package visibility, Wayland failures, pacing, a CPU benchmark and Vulkan mapping. The proposed static recvmsg buffers and extra mapped-memory scan were left out. The scan would repeat work for dirty blocks. The static buffers would retain mutable state between receives.
- Normal helper builds exclude synthetic Google client classes. Runtime and probe classpaths stay off the boot path. Unknown packages and UIDs report absence. ALR_MICROG=1 opts into test metadata only. The separate probe contains the simulated authentication code.
- The benchmark rejects linked registry entries, nested output, traversal and ALR_ROOT overrides. It records allowlisted settings, includes idle periods in CPU averages, waits for normal teardown and propagates presenter failures.
- ALR_PRESENT_TRACE selects a new file for monotonic Wayland timestamps. ALR_WINDOW_PACE=1 limits direct presentation to the latest publication while feedback is pending, with a 50 ms escape. The software fallback remains unchanged.
- ALR_VK_DIRECT_PACK=1 writes aligned Vulkan arguments directly into the pending packet stream under the existing lock, skipping a guest-side copy. Unaligned packets use a separate aligned scratch area. The host protocol stays unchanged. Descriptor updates remain synchronous. Spin attempts are bounded.
- scripts/dbtbench/compare-cpus.py rotates the order of the three QEMU models and checks the same DEX checksum output. This measures the complete ART command including startup and translation.

## Reproduction

Use the staged manager, guest library, host helper and helper DEX together in a separate sysroot and bootstrap cache. Run the following with the original saved-world registry and fresh output directories. For direct packing or pacing change one switch at a time.

```sh
python3 scripts/benchdriver.py --alr "$STAGED_ALR" --template "$TEMPLATE" \
  --out "$FRESH_OUT" --window --warmup 15 --seconds 77 \
  --set 'ALR_QEMU_ARGS=-cpu cortex-a76' --set ALR_VK_DIRECT_PACK=0
bash scripts/dbtbench/build-fixtures.sh
python3 scripts/dbtbench/compare-cpus.py --alr "$STAGED_ALR" \
  --arm64 "$ALR_ANDROID_SYSROOT_ARM64" --mode int --iterations 5000000 --reps 3 --json
```

Repeat with randomized order and longer measurement phases before choosing defaults. Track GPU clocks and utilization, host contention, CPU time by thread, and fence waits within the measured phases. The runs here were sequential with uncontrolled background load. They do not establish native parity or a statistically reliable CPU ranking.


## Verification

The 21 manager tests, 20 benchmark driver tests, 40 other Python tests and the CPU runner self-test passed. The helper isolation test exercised default, disabled and opt-in metadata and inspected the DEX. It did not exercise an independent APK with its own Google SDK. The Vulkan packet test passed 20,000 cases with address and undefined-behavior sanitizers. All six gameplay trials exited successfully. Compositor loss during play and extended soak testing remain unverified.
