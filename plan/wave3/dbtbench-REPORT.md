# DBT Benchmark Report — Matched ARM64-under-qemu vs native x86-64 ART

## Experiment Overview

Reproducible micro-benchmark comparing ARM64 guest compute under qemu translation vs native x86-64 ART execution, using an identical DEX binary. No runtime changes, no QEMU flags, no visual/settings modifications. The DEX is app-agnostic compute-only code (ComputeLoop.java).

## Files Produced

| File | Purpose |
|---|---|
| `fixture/ComputeLoop.java` | Deterministic main class with two selectable workloads: `int` (long integer hash/loop over fixed array with shift/add/xor/multiply mixing, ~5M iterations) and `float` (float[] multiply-add accumulation over fixed array, ~5M iterations). Prints a single stable checksum on stdout — the only I/O. |
| `build-fixtures.sh` | Compiles ComputeLoop.java to Java 8-compatible class files via `javac -source 8 -target 8`, then converts to DEX via `java -cp ~/.cache/alr/tools/r8.jar com.android.tools.r8.D8 --output out out/classes/ComputeLoop*.class`. Verifies the D8 invocation path exists in r8.jar; documents the exact command and fallback if the path is missing. |
| `dbtbench.py` | Benchmark driver that runs the lead's `alr art` route serially, alternating arm order each repetition to cancel drift. Records every sample's elapsed_ms from stderr ("alr art: dalvikvm64 finished ok in N ms"). Computes p50/p95 per arm and the ARM64/native ratio. Exits non-zero on checksum mismatch between arms. Supports `--alr BIN --x86 SYSROOT --arm64 SYSROOT --mode {int,float} --iterations N --reps R --json` and `--test` for synthetic statistics. |

## How the Lead Runs the Experiment

1. **Build the matched DEX**: `bash build-fixtures.sh` (produces `out/ComputeLoop.dex`).
2. **Ensure sysroots are present**: ARM64 sysroot at `~/.cache/alr/android16-arm64/sysroot` (must contain `qemu-aarch64-static` and `dalvikvm64`); x86-64 sysroot at `~/.cache/alr/android16/sysroot`.
3. **Execute repetitions**: For `R` repetitions, alternate arm order each rep:
   - Run ARM64 arm: `alr art --sysroot <ARM64_SYSROOT> [--lib none] out/ComputeLoop.dex ComputeLoop <mode> <iterations>` — stderr prints `alr art: dalvikvm64 finished ok in N ms`.
   - Run x86-64 arm: `alr art --sysroot <X86_SYSROOT> [--lib none] out/ComputeLoop.dex ComputeLoop <mode> <iterations>` — same stderr output.
   - Both runs are serial because each sysroot is locked via `.alr-art.lock` for the whole run.
4. **Collect samples**: Record every sample's elapsed_ms.
5. **Compute statistics**: p50 and p95 for each arm separately; ARM64/native ratio from p50 and p95.
6. **Report**: Output p50/p95 per arm and the ratio. Exit non-zero if ComputeLoop checksums mismatch between arms.

## Target Metrics (lead measurement)

- Target: 60 displayed FPS, p95 below 20ms, p99 below 33ms.
- Native parity requires a matched native baseline (x86-64 ART).
- The ARM64/native p95 ratio is the DBT compute multiplier and ceiling for CPU-bound guest work.
- Compare the ratio against the 16.67 ms frame budget and against the ~2 cores already consumed by world generation.

## Precondition Check

Before trusting existing baselines, export `ALR_MEMORY_MIB=3072` for the framework path, or confirm from the run's cgroup that `memory.max` was 3221225472; otherwise the default 1024 MiB applies.

## Risks

- DEX execution requires the lead's full ALR environment with valid sysroots and qemu translator; without them the benchmark cannot run.
- No CPU quota or affinity is set in the supplied files; run-to-run variation may include host load.
- The `ALR_DISABLE_DBT` claim at `main.rs:371` is not verified herein.
- Repeated per-process qemu cold translation adds startup cost (H1 hypothesis); steady-state impact is unknown.
- seccomp deny-list and cgroup caps (RLIMIT_NPROC=256, RLIMIT_NOFILE=1024) apply to guest children.

## Remaining Work

The lead builds, measures, and validates all results. The reusable files herein (fixture, build script, benchmark driver) provide the experiment framework. After lead measurement, the ARM64/native p95 ratio will indicate whether DBT overhead permits 60 FPS parity at unchanged visual quality, or if further ALR changes are needed.