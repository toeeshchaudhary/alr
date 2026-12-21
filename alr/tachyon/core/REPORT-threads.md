# REPORT — threads (multi-threaded guest support)

Status: **COMPLETE** (all requested functionality implemented and tested; limitations listed below).

Owned files touched: `core/src/threads.rs` (new), `core/src/syscalls.rs`, `core/src/cpu.rs`,
`core/src/machine.rs`, `core/src/lib.rs` (exports only), `core/tests/threads.rs`,
`core/REPORT-threads.md`. Nothing else was edited; `interp.rs` was left untouched.

## What was implemented

### `threads.rs` (new)
- **`Process`** — per-process shared state behind an `Arc`, held by `Machine` and reachable
  from every `Cpu` (`Cpu::proc: Option<Arc<Process>>`):
  - the `is_guest` predicate (`Fn(u64) -> bool + Send + Sync`),
  - the guest signal-action table (`[SigactionArm64; 65]`) recorded from `rt_sigaction`,
  - a pending-signal list (`kill`/`tgkill` to self),
  - the `exit_group` exit code (`AtomicI32`, `i32::MIN` = running),
  - `host_exit_group` flag (default **true**; `Machine::set_host_exit_group(false)` for tests),
  - `live_threads` counter and `child_fault` diagnostic slot.
- **`GuestTls`** — 4 KiB zeroed guest TLS block (Bionic TCB, documented layout):
  - `0x00`: self pointer = block address (`TLS_SLOT_SELF`),
  - `0x08`: DTV pointer = 0,
  - `0x28`: 64-bit random stack-protector canary (nonzero),
  - rest zero. Randomness from std's OS-seeded `RandomState` + a counter.
- **`spawn`** — turns `clone`/`clone3` arguments into a host `std::thread` that runs its own
  fresh `Cpu` in the same address space (identity-mapped memory, same `is_guest` predicate):
  - child starts from a copy of the parent's register state (like the kernel) with `x0 = 0`,
    `sp = child_stack` (if nonzero; a zero stack inherits the parent SP, kernel-style),
    `pc = instruction after the svc`, `x30` preserved, exclusive monitor and `exit` cleared,
  - `tpidr_el0 = tls` when `CLONE_SETTLS` with a nonzero `tls`, otherwise a fresh `GuestTls`
    block,
  - the child's host `gettid()` is the guest tid; parent writes it to `parent_tid`
    (`CLONE_PARENT_SETTID`) and `child_tid` (`CLONE_CHILD_SETTID`),
  - parent/child handoff via two channels so the child cannot clear `child_tid` before the
    parent has written it,
  - on thread exit (guest `exit`, fault, or process exit): **CHILD_CLEARTID** semantics —
    store 0 (u32) to `child_tid`, `SeqCst` fence, futex-wake with both `FUTEX_WAKE` (1) and
    `FUTEX_WAKE_PRIVATE` (129), so Bionic `pthread_join`-style `futex_wait` wakes up,
  - `clear_child_tid` is a `Cpu` field set by `CLONE_CHILD_CLEARTID` / `set_tid_address`.
- **`run_guest_thread`** — the child run loop: stops on `cpu.exit` or process exit, handles
  host calls via `machine::host_call_at` (shared free function), records interpreter faults
  in `Process::child_fault` instead of panicking.
- **`host_gettid` / `host_getpid`** via `tachyon_sys` (arm64 178 / 172).

### `syscalls.rs`
| arm64 nr | syscall | behaviour |
|---|---|---|
| 220 | `clone(flags, child_stack, parent_tid, tls, child_tid)` | thread creation via `threads::spawn` |
| 435 | `clone3(clone_args*, size)` | reads `tachyon_sys::CloneArgs`; `child_stack = stack + stack_size`; same `spawn` |
| 93 | `exit(code)` | ends only the calling thread (`cpu.exit = Some(code)`); run loop does CHILD_CLEARTID |
| 94 | `exit_group(code)` | records process exit code, stops all guest threads; default flushes stdout/stderr and calls host x86-64 `exit_group` through `tachyon_sys` |
| 96 | `set_tid_address` | records `cpu.clear_child_tid`, returns host `gettid()` (see deviation note) |
| 178 | `gettid` | pass-through to `tachyon_sys` (guest tids == host tids) |
| 98 | `futex` | pass-through to `tachyon_sys` (identity-mapped memory, all guest threads are host threads) |
| 134 | `rt_sigaction` | records guest `SigactionArm64` in `Process`; queries return recorded action; **never** installed in the host kernel; requires `sigsetsize == 8` |
| 135 | `rt_sigprocmask` | pass-through to `tachyon_sys` |
| 132 | `sigaltstack` | pass-through to `tachyon_sys` |
| 129 | `kill(pid, sig)` | to self/own group (`pid == getpid()` or `pid == 0`): record pending, return 0; otherwise pass-through |
| 131 | `tgkill(tgid, tid, sig)` | `tgid == getpid()`: record pending, return 0; otherwise pass-through |
| other | all | pass-through `tachyon_sys::translate_and_call` (unchanged behaviour) |

Thread-creation flags accepted: `CLONE_VM|FS|FILES|SIGHAND|THREAD|SYSVSEM|SETTLS|
PARENT_SETTID|CHILD_CLEARTID|CHILD_SETTID`. Any other flag, or a clone without `CLONE_VM`,
returns `-ENOSYS` (fork-like/semaphore/namespace clones are not implemented).

### `cpu.rs`
Added fields (both defaulted):
- `pub proc: Option<Arc<Process>>` — shared process state,
- `pub clear_child_tid: u64` — address to clear at guest-thread exit.

`Cpu` remains `Clone` (required for the kernel-like register copy into a child thread).

### `machine.rs`
- `Machine` now owns `Arc<Process>` and a persistent `GuestTls` block.
- `Machine::call` gives each call a fresh `Cpu` wired to `proc`, and sets `tpidr_el0` to the
  Machine's TLS block when the caller did not supply one (`self.tpidr_el0 == 0`), otherwise
  honours `self.tpidr_el0`. The final `tpidr_el0` is written back (existing behaviour).
- Run loop also stops when the process executed `exit_group`.
- On thread exit (`exit`/`exit_group`) performs CHILD_CLEARTID for `cpu.clear_child_tid`.
- `host_call_at` is now a free `pub(crate) fn` shared with spawned guest threads.
- New accessors: `process()`, `tls_addr()`, `tls_canary()`, `set_host_exit_group(bool)`.

### `lib.rs`
Added `pub mod threads;` and `pub use threads::{GuestTls, Process};` (plus existing exports).

## Deviations / design notes (honest list)
1. **`set_tid_address` is emulated, not passed through** to the host kernel (despite the task
   wording). Pass-through with the guest pointer overwrites the *host thread's own*
   `clear_child_tid`, which is how the Rust runtime's `std::thread` join wakes up — this
   deadlocked the host test harness. It still returns the calling thread's host tid (via
   `tachyon_sys` `gettid`), and the address is cleared by TACHYON at guest-thread exit.
2. **TLS for clone without `CLONE_SETTLS`**: the child gets a fresh 4 KiB block as the task
   requests, instead of inheriting the parent's `tpidr_el0` as the real kernel would. With
   `CLONE_SETTLS` and a nonzero `tls` argument the caller's pointer is used verbatim. A
   `CLONE_SETTLS` with `tls == 0` is treated as "no TLS supplied" and gets a fresh block.
3. **`clone3` limitations**: `set_tid`/`set_tid_size` != 0 returns `-EINVAL`; `pidfd != 0`
   returns `-ENOSYS` (no pidfd is allocated); `exit_signal` is ignored (threads only);
   `stack_size == 0` with `stack != 0` uses `stack` as the child SP; `stack == 0` inherits
   the parent's SP (kernel-like). A struct size >= 88 is required; bytes past 88 are ignored.
4. **Signals are recorded, not delivered** (as specified): `rt_sigaction` never calls the
   host kernel, `kill`/`tgkill` to our own process only append to `Process::pending`.
   Delivery/`rt_sigreturn` is left for the later task.
5. **`rt_sigprocmask` and `sigaltstack` pass through** to the host kernel (as requested).
   Consequence worth knowing: a guest `rt_sigprocmask` changes the calling *host* thread's
   signal mask, and `sigaltstack` installs the guest stack pointer as the host thread's
   alternate stack (harmless while guest handlers are not installed in the host kernel).
6. **Guest pids/tids are host pids/tids** (`getpid`/`gettid` pass through), with guest
   threads being host threads. `kill`/`tgkill` targeting other processes therefore use the
   real host pid namespace.
7. **`exit_group` default kills the host process** (that is the intended production
   behaviour). Tests use `Machine::set_host_exit_group(false)` or a subprocess.
8. Child-thread interpreter faults are recorded in `Process::child_fault` and end that
   thread; they do not propagate as `Err` out of `Machine::call` on the main thread.
9. `clone` copies the parent's full register/FP/SIMD state (kernel behaviour) rather than
   zeroing the other registers; `x0`, `sp`, `pc`, `tpidr_el0`, exclusive monitor and `exit`
   are overridden as described.

## Tests (`core/tests/threads.rs`, all passing)
Guest code is assembled with `llvm-mc` through `tests/common::assemble` (a small local label
resolver in the test file turns `@label` into numeric byte offsets before calling it).
1. `clone_child_increments_atomic_counter_and_parent_futex_joins` — clone with a small guest
   stack; child increments a shared counter with `ldaxr`/`stlxr` and `ldadd` (3 iterations =
   6 increments), records its `tpidr_el0`, canary and TCB self pointer, exits via `exit(93)`;
   parent `futex(FUTEX_WAIT_PRIVATE)` waits on the child tid, then returns the counter (== 6).
   Checks child TLS block is distinct from main's and has the self pointer/canary.
2. `machine_call_has_guest_tls_block_with_canary` — main thread `mrs tpidr_el0`; `ldr x,[x,#0x28]`
   equals `Machine::tls_canary()`; TCB self pointer equals `Machine::tls_addr()`; reused on a
   second call.
3. `four_threads_ldadd_exact_count` — 4 clone threads, each doing 5000 `ldadd` increments;
   parent joins all four over futex; final count exactly 20000; all tid slots cleared.
4. `clone3_creates_a_thread` — clone3 with a `CloneArgs` struct (flags, stack base + size,
   parent/child tid); child does 777 `ldadd` increments; parent futex-joins; returns 777.
5. `exit_ends_only_the_calling_thread` — `exit(93)` stops the thread with code 7, trailing
   code not executed, process not exited.
6. `exit_group_ends_the_process_and_other_threads` — main calls `exit_group(42)` while a
   child spins forever; exit code recorded, child thread stops (live_threads reaches 0).
   (`host_exit_group` disabled to keep the test process alive.)
7. `exit_group_terminates_host_process_by_default` — default `host_exit_group(true)`: runs the
   guest `exit_group(9)` in a subprocess of the test binary and checks the host process
   really exits with status 9.
8. `set_tid_address_and_gettid` — tid returned by both is the same nonzero value; the slot
   registered with `set_tid_address` (and made nonzero by the guest) is cleared to 0 on
   thread exit.
9. `signal_syscalls_record_guest_state` — `rt_sigaction(10, ...)` installs handler
   0x12345678 (query returns it, `Process::handler(10)` has it), `rt_sigprocmask` returns 0,
   `tgkill(self,self,10)` and `kill(self,12)` return 0 and appear in `pending_signals()`.

## Verification run
- `cargo test --offline --release --test threads` → 9 passed.
- Repeated the threads test binary 10× (race check) → 9 passed each time.
- `cargo test --offline --release` (full crate: lib unit tests, `asm_smoke`, `diff`
  (`alu/shift/bitfield/muldiv/csel/loads_stores` vs qemu-aarch64), `machine`, `threads`,
  doc-tests) → all passed. No new difftest categories were needed since no new guest
  instructions were added; the qemu helpers serialise as before.
- Build command used: `CARGO_TARGET_DIR=/tmp/tw-target-threads cargo ... --offline`.

## Not implemented / untested
- Fork-like `clone` (without `CLONE_VM`), namespaces, `CLONE_PIDFD`/pidfd allocation.
- Signal delivery to guest handlers, `rt_sigreturn`, `rt_sigtimedwait`, `signalfd`, wait4/pid
  reaping for threads (guest threads need no reaping; `exit` signals are not sent).
- Robust futex list (`set_robust_list` passes through to the host kernel with guest pointer;
  not exercised here) — note pass-through stores a guest pointer in the *host* thread's
  robust_list, which is identity-mapped and safe in practice, but owner-death handling is not
  tested.
- `rt_sigprocmask` per-thread isolation is the host kernel's (acceptable, not differential
  tested against qemu).
- `tgkill`/`kill` delivery timing: pending signals are queued but never consumed.
