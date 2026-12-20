# DBT.md — ARM64 QEMU launch, ABI routing, CPU constraints

Audit scope: the supplied copies of `main.rs` and `sys.rs` only. No runtime
change, no build, no measurements run here. All performance claims below are
either code facts (with line evidence) or labelled hypotheses.

## 1. What the launch path actually does (arm64-v8a on x86-64)

### 1a. Framework/activity path (the path installed games use)

- `run_installed_framework` (`main.rs:1118`) picks the sysroot:
  `--sysroot` override (`1125-1126`), else `rec.abi == "arm64-v8a"` ->
  `arm64_sysroot()` (`1127-1128`), else `default_sysroot()` with an
  `arm64_sysroot()` fallback (`1130-1131`). Sysroot is canonicalized (`1133`).
- `arm64_sysroot()` (`main.rs:2338-2350`) checks `ALR_ANDROID_SYSROOT_ARM64`
  (`2339-2342`) then `$HOME/.cache/alr/android16-arm64/sysroot` (`2344-2348`).
- The ABI is re-derived from the sysroot's linker ELF, not trusted from the
  record (`main.rs:1137`), and a mismatch with `rec.abi` is a hard error
  (`1138-1142`). `is_arm64_sysroot()` reads
  `apex/com.android.runtime/bin/linker64` (`main.rs:2968-2974`).
- Native libs are extracted for that sysroot-derived ABI (`main.rs:3169-3179`).
- The activity runs via `framework_probe_locked`, which calls
  `run_dalvik_uid(sysroot, "framework-probe", Some(0), ...)`
  (`main.rs:3608`).

### 1b. Translator discovery and invocation

- `qemu_for_sysroot()` (`main.rs:2307-2335`):
  - If `<sysroot>/qemu-aarch64-static` already exists, return
    `"/qemu-aarch64-static"` immediately (`2308-2310`).
  - Otherwise, only on an x86-64 build with a sysroot present (`2311`), it
    checks whether the linker ELF is arm64 (`2313-2318`), then searches
    `ALR_QEMU_AARCH64`, `~/.cache/alr/qemu/qemu-aarch64-static`,
    `~/.cache/alr/qemu/usr/bin/qemu-aarch64-static` (`2319-2322`), copies the
    first hit into the sysroot root (`2323-2329`), and returns the fixed path
    `"/qemu-aarch64-static"` (`2309`/`2328`).
- `run_dalvik_uid()` (`main.rs:2685-...`) calls `qemu_for_sysroot` (`2701`) and
  prepends the result to the command:
  `full_cmd = [qemu, cmd...]` (`2715-2719`). The actual spawn is
  `ALR __sysroot-init` (`2731-2734`, `2767`).
- Inside the chroot, `cmd_sysroot_exec()` (`main.rs:2449`) detects the copied
  translator at `/qemu-aarch64-static` (`2536-2540`).

**No QEMU options are passed anywhere.** The command is built as
`[qemu] + cmd` verbatim (`main.rs:2715-2719`); daemon spawns are
`Command::new(q)` plus Android argv only (`2547-2554`, `2577-2584`,
`2595-2603`). No `-cpu`, `-smp`, `-accel`, `-m`, `-thread` or other option
string appears in either file. Whatever QEMU's defaults are, this code adds
nothing.

### 1c. One translator per guest process

In the framework daemon branch (`main.rs:2543-2642`), the same qemu binary is
spawned as a fresh process for:

- property service: qemu + `dalvikvm64 PropServ` (`main.rs:2547-2554`)
- servicemanager: qemu + `/system/bin/linker64 /system/bin/servicemanager`
  (`2577-2584`)
- each `getprop servicemanager.ready` poll: a new qemu + linker64 + getprop
  process per iteration, up to 100 iterations with 20 ms sleeps
  (`2594-2613`)
- `--graphics-service`: qemu + `rest` + `--graphics-service`
  (`2619-2628`)
- the target: qemu + `rest` (`2630-2641`)

Hard structural fact: each of these is a separate qemu process, so each starts
with its own translator state (no shared translation cache between them).
Cost of that cold start is a hypothesis (H1 below), not measured here.

### 1d. Other routes

- `alr run --engine art` (`run_engine_art`, `main.rs:1410`): cross-ISA is
  exactly `rec.abi == "arm64-v8a" && host_arch() == "x86_64"`
  (`main.rs:1415-1416`); it requires `arm64_sysroot` (`1417-1420`) and a
  present translator (`1427-1429`). Other combinations use `default_sysroot`
  (`1422`).
- `alr art` / `alr bionic` via `run_in_sysroot` (`main.rs:2237-2245`) and
  `run_in_sysroot_output` (`2353-2361`) prepend qemu whenever
  `qemu_for_sysroot()` returns `Some`, independent of the guest ELF arch.
- `host_arch()` is compile-time `std::env::consts::ARCH` (`main.rs:36-42`).

### 1e. Capability string vs code

`capabilities.insert("native-cross-isa-dbt", "... ALR_DISABLE_DBT=1 disables")`
is `main.rs:371`. Neither `main.rs` nor `sys.rs` reads `ALR_DISABLE_DBT`
anywhere else; `qemu_for_sysroot` (`2307-2335`) and the cross-ISA check
(`1415-1429`) do not consult it. Hard inconsistency in these files unless it is
checked outside them.

## 2. CPU and resource constraints (sys.rs + call sites)

- Namespaces/UID: `sandbox_setup_uid_with_network` (`sys.rs:179-204`) calls
  `unshare` with user/mount/ipc/uts/pid (and net unless host network)
  (`180-189`); id map is `{ns_uid} {host_uid} 1` (`sys.rs:154-159`). Per-package
  in-namespace UID is an FNV-1a hash mod 30000 + 10000 (`sys.rs:241-249`).
  The framework/game path explicitly uses in-namespace UID `0`
  (`main.rs:3608`, resolved at `2723`).
- rlimits applied after chroot (`main.rs:2479`; `sys.rs:444-455`):
  `RLIMIT_CORE=0`, `RLIMIT_NOFILE=1024`, `RLIMIT_NPROC=256` (`sys.rs:447`,
  echoed at `453-455`). Hard caps; all guest children inherit them.
- seccomp deny-list (`sys.rs:387-407`, selected by host `cfg!` at `409-415`,
  installed at `457-479`): 32 host-facing syscalls return EPERM, default allow.
  Includes `perf_event_open`, `io_uring_setup`, `process_vm_readv/writev`,
  `userfaultfd`, `bpf`, `personality`, `kcmp`, `chroot`, `mount`. Because qemu
  is an x86-64 host process on this host, the x86-64 table (`387-396`) is the
  one its syscalls are filtered against.
- cgroup v2, best-effort: `cgroup_prepare` (`sys.rs:758-780`) writes only
  `memory.max` (`770`, `772`) and `pids.max = 512` (`771`, `773`). No `cpu.max`
  or `cpu.weight` is written. Returns `None` if no delegated subtree
  (`sys.rs:779`); callers tolerate that (`main.rs:2730`, `2743`).
- Memory cap value: `memory_mib` is read from `ALR_MEMORY_MIB` (default 1024,
  valid 256..=8192) **only when `key == "framework-probe"`**; every other key
  gets a hard-coded `1024` (`main.rs:2725-2730`). The game path uses key
  `"framework-probe"` (`main.rs:3608`), so the documented 3072 MiB only holds
  if `ALR_MEMORY_MIB=3072` is actually set. OOM kills are checked/reported at
  `main.rs:2776-2783`.
- No CPU affinity, nice value, `taskset`, `sched_setaffinity` or cgroup CPU
  rate appears in either supplied file. There is no ALR-imposed CPU quota.
- Serialization: `.alr-art.lock` is acquired before staging (`main.rs:2703`)
  and dropped only after the run completes (`main.rs:2789`);
  `.alr-framework.lock` is acquired at `main.rs:3152` and held through the
  activity run. Concurrent runs sharing a sysroot therefore serialize for the
  whole run, not just setup.

## 3. Hard limits vs hypotheses

Hard (code-verifiable):
- H1. arm64-v8a on x86-64 requires an ARM64 sysroot with an ARM64 linker and a
  translator; absence is a hard error, no fallback (`main.rs:1417-1429`,
  `1125-1142`).
- H2. No QEMU options are supplied; defaults only (`main.rs:2715-2719`,
  `2547-2554`, `2577-2584`, `2595-2603`).
- H3. Per-run memory cap is 1024 MiB unless `key == "framework-probe"` and
  `ALR_MEMORY_MIB` is set (`main.rs:2725-2730`, `sys.rs:770-773`); cgroup must
  be delegated or no cap exists (`sys.rs:760-780`).
- H4. `RLIMIT_NPROC=256`, `RLIMIT_NOFILE=1024`, cgroup `pids.max=512`
  (`sys.rs:447-455`, `770-773`). Threads and fd creation fail at these caps.
- H5. seccomp deny-list applies to the host processes hosting qemu
  (`sys.rs:387-407`, `457-479`).
- H6. One translator process per guest process, including the
  `--graphics-service` process and each startup `getprop` poll
  (`main.rs:2547-2641`).
- H7. No CPU quota/affinity/nice is set in these files.
- H8. `ALR_DISABLE_DBT` claim at `main.rs:371` is not honored here.

Hypotheses (not established by this audit; need measurement):
- Hy1. Repeated per-process qemu cold translation adds startup cost (propserv,
  servicemanager, each getprop poll, graphics-service, target). Steady-state
  per-frame impact is unknown.
- Hy2. The two world-generation threads near 95% of a core each (PERFORMANCE.md)
  may contend on translator code-generation or scheduling. Code shows no ALR
  CPU limit causing this; whether it is TCG-bound needs the matched baseline.
- Hy3. The linear seccomp BPF list (~34 instructions/syscall) adds small
  per-syscall cost on top of translation. Likely small, must be measured.
- Hy4. If `ALR_MEMORY_MIB` was not set for the game runs, the 1024 MiB cap (not
  3072) applied, which could add allocator pressure. Check the environment
  before trusting any baseline.
- Hy5. `RLIMIT_NPROC=256` / `pids.max=512` may bind thread-heavy apps; current
  Torch thread counts look far below them.
- Hy6. The `getprop` readiness poll can add up to ~2 s of startup latency
  (100 x 20 ms) under slow translation; startup only, not per-frame.
- Hy7. If a qemu binary is left in a sysroot, `ALR_QEMU_AARCH64` is ignored and
  the stale copy is used (`main.rs:2308-2310`). Reproducibility risk.
- Hy8. A 60 FPS ceiling is not explained by anything in these two files
  (no CPU cap, no QEMU options). Consistent with PERFORMANCE.md pointing at
  app/winit/Android pacing; verify outside this scope.

## 4. Best safe cross-app experiment

**Matched ARM64-under-qemu vs native x86-64 ART on one identical DEX, using the
existing `alr art` route.** No runtime change, no QEMU flags, no visual/settings
change, app-agnostic (the DEX is not game code).

Why this one: the audit shows there is no ALR CPU quota and no QEMU option to
tune, so the only untested variable in these files is the cost of translation
itself. `alr art` runs the same ART binary on either sysroot through
`run_dalvik_uid` (`main.rs:3692-3772`, `3744-3752`), with wall time reported as
`elapsed_ms` (`3765`). Both arms get the same `art-cli` key, same 1024 MiB cap
(`2725-2730`), and same per-run UID logic, so they are matched except for
qemu-vs-native.

Procedure:
1. Pick one small fixed DEX class with a deterministic compute loop (no I/O,
   no rendering), same class and arguments for both runs.
2. Ensure the ARM64 sysroot has its linker and qemu cache; ensure the x86-64
   sysroot exists (`default_sysroot`, `main.rs:2205-2216`). Use separate
   sysroots/temp copies if running arms concurrently (the sysroot lock is held
   for the whole run, `2703`/`2789`), otherwise alternate serially.
3. Run each arm at least 7 times, alternating order, with the same iteration
   count; record wall time (`elapsed_ms`) and process CPU time.
4. Readout: p50/p95 of `elapsed` and the ARM64/native ratio. That ratio is the
   DBT compute multiplier and the ceiling for CPU-bound guest work. Compare it
   against the 16.67 ms budget and against the ~2 cores already consumed by
   world generation before adding any file/presentation path.

Precondition check (zero risk, do it before trusting existing baselines):
export `ALR_MEMORY_MIB=3072` for the framework path, or confirm from the run's
cgroup that `memory.max` was 3221225472; otherwise the default 1024 MiB applies
(`main.rs:2725-2730`, `sys.rs:770-773`).

Secondary confirmation for rollout: repeat the same comparison on a second,
non-game workload (and, for the FPS side, a second Vulkan app) to separate
shared DBT overhead from app-specific pacing. Do not use `ALR_DISABLE_DBT`
until its claim at `main.rs:371` is verified.

## 5. Not covered here

- `alr_apk` ABI/route selection at install time (sets `AppRecord.abi/route`,
  `main.rs:101-102`); not in the supplied files.
- `alr bench`, `gpu_bridge`, `window`, `MiniRuntime.java`: outside this audit.
- No builds and no measurements were run; all timings above are unverified.
