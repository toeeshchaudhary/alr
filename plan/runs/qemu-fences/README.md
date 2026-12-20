# QEMU dispatch and Vulkan waits · 20 December 2026

The live build and CPU defaults remain unchanged. Results are from a private Android 16 ARM64 runtime using QEMU 11.1.4. The game tests used the original Torch Client APK and fresh copies of one saved world. No application source was used.

## Why the synthetic loop slows down

The [feature screen](feature-screen.txt) ran 3 million iterations of ComputeLoop once per configuration. Max took 4.76 seconds, A710 4.90, A76 2.56 and A78AE 2.49. Disabling SVE, SME or LPA2 individually on max left times between 4.68 and 4.84 seconds. Each produced the same checksum.

The [TimedLoop experiment](art-timings.txt) used a separate integer kernel, 200,000 warmup iterations and three 600,000-iteration samples timed **inside ART**. Default median was 600.85 ms on max and 189.90 ms on A76. The gap persisted with explicit JIT settings and with the JIT disabled. These switches were supplied in a temporary diagnostic build. The experiment does not establish whether ART compiled that method. All six configurations and a host Java checksum control agreed.

The [bounded execution trace](dispatch.json) gives a more specific lead. A full trace exceeded the 512 MiB diagnostic cap during startup. A second 50,000-iteration run completed through a FIFO retaining the last 128 MiB. The retained 1,804,313 QEMU trace entries contain 40,914 exact repetitions of the 30-opcode ComputeLoop integer loop. The comparison uses the observed 128-byte interpreter-handler spacing and the DEX sequence at the loop back edge, excluding operand words. The corresponding candidate table in this libart.so starts at file offset 0x680a00. Its handlers contain indirect jumps through x16 and x10. This is direct evidence of repeated interpreted dispatch in the traced run. Trace logging affects speed, so these counts are separate from timings.

| CPU | Counted branch | Indirect x6 | Indirect x16 |
|---|---:|---:|---:|
| A76 | 2.37 ms | 12.58 ms | 12.58 ms |
| A78AE | 2.34 ms | 12.61 ms | 12.68 ms |
| A710 | 2.34 ms | 27.27 ms | 19.47 ms |
| max | 2.35 ms | 27.36 ms | 19.42 ms |

Each cell is the median of eight rotated runs of a million iterations. On max and A710 the [x6 translation](branches.json) contains guarded_page_br and guarded_page_check helper calls. The [x16 variant](x16.json) has only guarded_page_check. Neither appeared for A76 or A78AE. The counted loops and the counted loop with a call/return were nearly tied across models. Indirect dispatch is a measurable contributor. These tests do not account for the entire ART gap or quantify the fraction attributable to each helper.

The next engine experiment should measure repeated indirect dispatch in a local QEMU source build with per-helper counters. Preserve architectural checks, mapping changes and translation invalidation. No emulator source was available in this checkout and no QEMU binary was patched. Keep a full-feature model available for APKs requiring newer instructions.

## Where the Vulkan time went

The generated guest bridge tags the HAL's private presentation wait. With ALR_VK_PROFILE enabled the host now records wall time, thread CPU time, count and peak separately for presentation and other vkWaitForFences calls. The single guest bridge lock serializes callers during synchronous waits. The presentation wait includes earlier rendering, semaphore dependencies, the image copy, driver wakeup and any host descheduling. It cannot measure GPU copy cost alone.

| Configuration | Presented still / motion FPS | Mean present wait still / motion | Mean other wait still / motion |
|---|---:|---:|---:|
| [A76](fence76.json) | 47.03 / 46.58 | 1.897 / 1.958 ms | 0.203 / 0.236 ms |
| [max](fencemax.json) | 43.65 / 45.17 | 1.805 / 1.735 ms | 0.225 / 0.262 ms |
| [A76 signal-only](signal76.json) | 46.99 / 47.66 | 1.937 / 1.986 ms | 0.164 / 0.153 ms |

The scene and Android buffer were 1920×1080 at 100% scale. The floating window was 1600×900. PlayerLoaded preceded a 15-second warmup and two 12-second phases. FPS uses Wayland presentation timestamps. Wait averages include only complete profiler intervals inside each phase. Each presentation wait consumed about 0.011–0.012 ms of host thread CPU. These runs did not reproduce the worst earlier stalls. Historical logs cannot identify which type of wait dominated those episodes.

ALR_VK_SIGNAL_ONLY=1 uses a queue submission with no command buffers for the HAL acquire signal. This preserves the semaphore and fence outputs while skipping reset, begin and end command-buffer RPCs. The guest log confirmed activation. In motion, replies per presentation wait fell from 303.49 to 299.80. The motion FPS difference is one sample per configuration and still p95 was 25.01 ms in both. Keep this experiment opt-in. This does not change readback synchronization.

See the [pre-change lifecycle review](fence-review.md) for risks in asynchronous readback. Do not return an image early without a release fence understood by the actual consumer. Verify lost-device handling, teardown and image lifetime under load before expanding the experiment.

## Reproduction

Build the staged host helper and ARM guest together. Use scripts/benchdriver.py with a private registry, the same settings as the previous [model trials](../arm-models-dec20/README.md), --seconds 77, --warmup 15 and --window. Run the following from the repository root, with QEMU and the cross compiler pointing to local executables.

```sh
"$CC_ARM64" -static scripts/dbtbench/tcg-probe.S -o "$WORK/probe"
python3 scripts/dbtbench/branch-cost.py "$QEMU" "$WORK/probe"
"$CC_ARM64" -static -Wa,-defsym,USE_X16=1 scripts/dbtbench/tcg-probe.S -o "$WORK/probe16"
python3 scripts/dbtbench/branch-cost.py "$QEMU" "$WORK/probe16"
python3 scripts/dbtbench/fence-phases.py "$BENCH_DIRECTORY"
```

The branch probe self-checks all four checksums. The profile extracts alongside each JSON include both wait categories and the whole-run presentation summary. Three Pi agents delivered the branch probe, Java timing fixture and fence lifecycle review. The fourth agent timed out on the host-offload review. The signal-only change was implemented and tested separately.
