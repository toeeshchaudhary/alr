# Opt-in QEMU translator argument passthrough

Assignment: `ALR_QEMU_ARGS` environment passthrough for every guest qemu
invocation, default-safe. Source inspection only; no build and no measurements
were run here.

## Summary

`ALR_QEMU_ARGS` is split on whitespace (no shell quoting, empty tokens dropped)
and inserted directly after the qemu binary, before any guest program argument.
Unset or empty produces an empty vector, so every command line is unchanged.

## Files and exact lines changed

Only `main.rs`.

| Final lines | Change |
|---|---|
| 2339-2348 | New `split_qemu_args(raw: &str)` splitter and `qemu_extra_args()` env reader |
| 2239-2242 | `run_in_sysroot`: extras pushed after `q`, before the guest command (capacity updated) |
| 2368-2371 | `run_in_sysroot_output`: same wrapping (capacity updated) |
| 2556 | `cmd_sysroot_exec`: one `let qemu_extra = qemu_extra_args();` |
| 2565 | propserv spawn: `c.args(&qemu_extra)` after qemu, before dalvikvm64 |
| 2596 | servicemanager spawn: after qemu, before linker64 |
| 2615 | each getprop poll: after qemu, before linker64 |
| 2639-2643 | `--graphics-service`: build the command, add extras when `prog` is qemu, then guest args |
| 2654-2656 | framework target: extras between qemu and guest args |
| 2671-2673 | non-daemon target: same |
| 3055-3073 | `#[cfg(test)] #[test]` splitter test alongside the existing test |

`cmd_sysroot_exec` is the only spawner for the `run_dalvik_uid` path, so the
extras are inserted there exactly once and are not pre-inserted into
`full_cmd`; that avoids duplicate options on the target and graphics service.
`run_in_sysroot` / `run_in_sysroot_output` do not pass through
`cmd_sysroot_exec`, so they wrap independently.

## Behaviour of the splitter

- `""` or whitespace-only -> `[]`
- `"-cpu max"` -> `["-cpu", "max"]`
- `"  -tb-size\t512M \n -d  in_asm "` -> `["-tb-size", "512M", "-d", "in_asm"]`
- `"-cpu 'max'"` -> `["-cpu", "'max'"]` (quotes are literal, not shell syntax)

## Suggested experiment matrix for the lead

Use the same world copy, scene, settings, resolution and run length for every
arm; alternate arm order; at least 7 runs each; 60 s windows after warm-up.

| Arm | `ALR_QEMU_ARGS` | Purpose |
|---|---|---|
| 0 | unset | Default baseline; must reproduce current results within noise |
| 1 | `-tb-size 512M` | Translation-cache size only; no guest-visible change |
| 2 | `-cpu max` | Upper bound of emulated CPU features |
| 3 | `-cpu cortex-a72` | Older, narrower feature set (close to common Android SoCs) |
| 4 | `-cpu max -tb-size 512M` | Combined best-case check |
| 5 | optional `-tb-size 1G` or `256M` | Confirm the tb-size curve rather than one point |

Record FPS, p50/p95/p99 frame intervals, startup-to-first-frame, and daemon
readiness time. For each CPU arm also capture guest `/proc/cpuinfo` and
`getauxval(AT_HWCAP/AT_HWCAP2)` so a speedup can be attributed correctly. Do
not use debug options (`-d`, `-strace`, `-singlestep`) for benchmarks.

## Correctness risks

- `-cpu` changes guest-visible CPU features: HWCAP/hwcap2, `/proc/cpuinfo`,
  ART's feature detection, JIT/AOT choices and library dispatch. A model
  missing a feature the app uses can cause SIGILL or subtle behaviour changes.
  It applies to propserv, servicemanager and getprop as well as the target.
- `-tb-size` only changes the TCG translation cache size and its memory use;
  it should not change guest semantics, but a too-small cache can regress
  performance and a too-large one raises RSS.
- A malformed value with a non-option token (for example a stray path) makes
  qemu treat that token as the guest program, breaking the invocation. There
  is deliberately no validation or default.
- Quoting is not supported; quotes are passed literally.
- Unset/empty is default-safe: empty vectors add no argv entries.

## How to test

Build the manager as usual, then run one baseline and each arm with the same
APK, world copy and 60 s camera route. Confirm the guest command line (for
example with a temporary `-d` run or qemu `-strace` only outside timing runs)
shows the options immediately after `qemu-aarch64-static`. Compare FPS and
p95/p99 against the baseline, and re-check daemon startup and crash logs. The
unit test is `main.rs::qemu_args_split_on_whitespace_without_shell_quoting`.

## Remaining work

- Matched native baseline (required before claiming parity).
- Repeat on a second Vulkan app and the software fallback.
- 30-minute world soak, resize/minimize/focus/disconnect/relaunch checks.
- Decide whether any arm's gain exceeds noise before making it opt-in default.
