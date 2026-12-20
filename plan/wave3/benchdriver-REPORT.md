# benchdriver.py report

## What was added

- `benchdriver.py` (stdlib-only, executable): deterministic benchmark driver for ALR runs.
- Pure, unit-testable statistics functions: `parse_timestamps`, `percentile`, `summarize_timestamps`, `summarize_trace_bytes` (same math as `alr-frame-trace.py`: FPS from big-endian u64 ns deltas, linear-interpolated percentiles for frame ms p50/p95/p99).
- Built-in `--test` mode (unittest) covering parsing, percentile interpolation, regular/variable/empty traces, `--set` parsing, trace slicing, and input event packing.

## Behavior (matches assignment)

- Safety: refuses if `--out` already exists (`os.path.lexists` + `mkdir exist_ok=False`); never modifies template; no `shell=True`.
- Copies template registry to `OUT/registry` via `shutil.copytree`.
- Env: sets `ALR_ROOT=OUT/registry`, `ALR_HOST_VULKAN=1`, `ALR_MEMORY_MIB=3072`, `ALR_FRAME_SIZE=1920x1080`, `ALR_FRAME_TRACE=1`, `ALR_DISPLAY_REFRESH=240`, `ALR_VK_PROFILE=1`; adds `ALR_PRESENT_STATS=1` only with `--window`; applies each `--set KEY=VALUE` last (override).
- Launches: `ALR run <package> --engine framework [--window|--no-window] --seconds N` with stdout/stderr appended to `OUT/run.log`. Records pid, wall start/end, monotonic start/end. On exit path, reaps process; terminates then kills on timeout.
- Parses frame dir from `alr: frame directory ` line in `run.log`; waits up to 120s for `frame.trace` to exist and contain >=240 records (8-byte records).
- Input: writes big-endian `>BBHH` events to `frame_dir/input.events` (type 0 down, 1 up, 2 move; u16 x,y). Tap (960,328) hold 0.09s, wait 1s, tap (840,66) hold 0.09s. Then waits up to 60s for `OUT/registry/apps/<pkg>/data/external/Android/data/<pkg>/files/logs/latest.log` to contain `PlayerLoaded sent`.
- Warmup: sleeps `--warmup` seconds (default 12).
- Still phase: records for 12s; slices `frame.trace` bytes by start/end file offset to `OUT/still.trace`.
- Motion phase: records for 12s; 12 swipes alternating x=1300/1600 at y=515, 50 move events every 18ms, 6px per event in swipe direction, release, 90ms pause; pads to 12s if needed; slices to `OUT/motion.trace`.
- CPU sampling: during each phase samples `/proc/<pid>/task/<tid>/stat` every 0.5s for processes/threads whose comm/task comm matches/references `qemu-aarch64` or `alr-vk-host` (includes all threads of matching processes). Computes % of one core from tick deltas / `SC_CLK_TCK` / interval. Saves aggregate + samples to `OUT/metrics.json`.
- Copies guest `latest.log` to `OUT/latest.log`; keeps `OUT/run.log`.
- Prints one JSON object to stdout with `phases.still`/`phases.motion` stats (`fps`, `frame_ms_p50/p95/p99`, `samples`, durations), run exit state, env used (ALR_*), paths, and metadata. Progress goes to stderr.

## How the lead runs it

```bash
# Unit tests (no device needed)
python3 benchdriver.py --test

# Real benchmark run (example; template must be a prepared registry copy source)
python3 benchdriver.py \
  --template /path/to/template-registry \
  --alr /path/to/alr \
  --out /tmp/opencode/alr-bench-run1 \
  --seconds 120 \
  --warmup 12 \
  --label baseline \
  --no-window

# Windowed run (adds ALR_PRESENT_STATS=1)
python3 benchdriver.py --template ... --alr ... --out /tmp/opencode/alr-bench-run2 --window

# Extra env overrides
python3 benchdriver.py --template ... --alr ... --out /tmp/opencode/alr-bench-run3 --set ALR_SOME_FLAG=1
```

Notes: `--seconds` should be >= warmup + still + motion + input/setup margin (the driver also terminates/reaps on timeout). Each run needs a fresh `--out`.

## Evidence

- `python3 -m py_compile benchdriver.py` passed.
- `python3 benchdriver.py --test` passed (9 tests, OK).
- `python3 benchdriver.py --help` shows required CLI.

No live ALR/device run was executed in this environment (no template registry / ALR binary provided here). The driver is structured for the lead to run on the target host.

## Risks / caveats

- Frame directory is parsed as the raw path from the log line; if ALR emits a relative path, it is used as-is (expected to be absolute in normal runs).
- Trace slicing uses file offsets at phase boundaries; if the trace has incomplete trailing bytes, stats ignore them (reported). This is deterministic given the same trace bytes.
- CPU sampling uses `/proc` tick deltas and `SC_CLK_TCK`; it reports per-thread % of one core for matching comm names (`qemu-aarch64`, `alr-vk-host`, and threads of matching processes). It does not require root but depends on `/proc` readability.
- The driver waits fixed timeouts (120s for frame dir/trace readiness, 60s for `PlayerLoaded sent`, fixed sleeps for taps/swipes/warmup/phases). If the app stalls, it fails with a timeout rather than hanging indefinitely.
- Input event format assumes the task-specified `>BBHH` (type, pad, x, y) = 6 bytes; this matches the assignment but should be confirmed against the runtime's expected layout.
- `--seconds` is passed through to ALR; if too small ALR may exit before phases complete (driver now errors if process exits early before warmup).

## Remaining work for lead

- Run on the target host with a real template registry and ALR binary.
- Confirm input event format/coordinates match the current runtime build and target scene.
- If CPU attribution needs broader process names, extend via a small code change (kept simple/deterministic now).
- Use repeated runs and the existing PERFORMANCE.md protocol for measurement claims (this driver only collects; it does not claim performance wins).
