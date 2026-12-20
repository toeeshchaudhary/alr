# tachyon-sys — REPORT

arm64-Linux/Bionic -> x86-64 Linux syscall and ABI translation layer for
TACHYON. `std` only, no external crates, built/tested offline on x86-64 Linux.

Build/test command used:

```sh
cd /home/toeesh/documents/droidcompat/alr/tachyon/sys
export CARGO_TARGET_DIR=/tmp/tachyon-target-sys
cargo build --offline
cargo test --offline          # 44 passed, 0 failed (also passes in --release)
```

## What is implemented

### 1. Complete arm64 syscall number table (`src/sysnr.rs`)

* Dense const lookup table `SYSCALL_TABLE: [Action; 473]` (arm64 asm-generic
  numbering, slots `0..=472`; `__NR_syscalls` = 473) plus parallel
  `SYSCALL_NAMES: [&str; 473]`.
* Source: Android-16 arm64 uapi `asm/unistd_64.h` (318 assigned syscalls) plus
  new Linux 7.x slots `463..=472` from `asm-generic/unistd.h`.
* 328 assigned entries: 314 `Action::Direct(x86_nr)` and 14 `Action::Handler`.
* Unassigned slots return `Action::Unassigned` -> `-ENOSYS`:
  `244..=259` (arch-specific/unused), `295..=402` (unused generic range),
  `403..=423` (32-bit-only `*_time64` compat syscalls not in the 64-bit arm64
  ABI), `473+` out of range.
* Handlers (syscalls needing struct/flag fixups):
  `fstat` (80->5), `newfstatat` (79->262), `openat` (56->257),
  `openat2` (437->437), `fcntl` (25->72), `pipe2` (59->293),
  `epoll_ctl` (21->233), `epoll_pwait` (22->281),
  `epoll_pwait2` (441->441), `mmap` (222->9), `mprotect` (226->10),
  `pkey_mprotect` (288->329), `prctl` (167->157),
  `rt_sigaction` (134->13).
* Every other assigned arm64 syscall maps directly to its x86-64 number
  (e.g. `read` 63->0, `write` 64->1, `openat` handler, `statx` 291->332,
  `renameat` 38->264, `renameat2` 276->316, `rseq` 293->334,
  `clone3` 435->435, `epoll_pwait2` handler). There is no arm64 `open`,
  `stat`, `lstat`, `poll`, `dup2`, `pipe`, `fork`, `vfork`; the table test
  asserts they are absent.
* Helper APIs: `lookup(nr)`, `nr_by_name(name)`, `name_of(nr)`,
  `arm64_nr_to_x86_exec(nr)` (returns the underlying x86 number even for
  handlers), `x86_nr_to_arm64(x86_nr)` (linear reverse scan, used by
  siginfo/seccomp translation), `Handler::x86_nr()`.
* `tools/gen_sysnr.py` regenerates `src/sysnr.rs` from the uapi headers.

### 2. Dispatch (`src/dispatch.rs`)

* `translate_and_call(nr: u64, args: [u64; 6]) -> isize`: table lookup then
  either a direct inline-asm x86-64 `syscall` or a handler.
* Returns the raw Linux kernel result (negative `-errno` in `[-4095, -1]`),
  matching the arm64 raw-syscall ABI, not libc's `-1`/errno split.
  `raw_syscall6(nr, a1..a6)` is public for direct host calls.
* Common hot path is allocation-free and has no dynamic dispatch (one table
  load + match + `syscall`). Only `openat2` with `size > 64` uses a Vec fallback
  (sizes > 1 MiB return `-E2BIG`).
* Fixups performed in handlers:
  * `fstat`/`newfstatat`: host x86 `struct stat` -> arm64 `struct stat`
    conversion into guest buffer (null buffer passes through).
  * `openat`/`openat2`/`pipe2`/`fcntl` (`F_GETFL`/`F_SETFL`): arm64 O_* flag
    translation (including O_TMPFILE).
  * `epoll_ctl`: arm64 16-byte event -> x86 packed 12-byte event.
  * `epoll_pwait`/`epoll_pwait2`: host writes packed 12-byte events into guest
    arm64-sized buffer, then expands in place backwards to 16-byte arm64 events.
  * `mmap`/`mprotect`/`pkey_mprotect`: strip arm64-only `PROT_BTI`/`PROT_MTE`.
  * `prctl`: arm64-only options (FP mode, SVE, SME, PAC, tagged-addr/TBI) return
    `-EINVAL` (same as an x86-64 kernel rejecting an unknown option); all other
    options pass through to x86 `prctl`.
  * `rt_sigaction`: kernel sigaction layouts are identical (`{handler, flags,
    restorer, mask}`, 32 bytes on both); SA_* flags go through the table. The
    x86-64 kernel needs `SA_RESTORER` for non-DEFAULT/IGNORE handlers, so when
    the arm64 action lacks it the handler injects `SA_RESTORER` + a tiny
    built-in x86 `rt_sigreturn` restorer (`host_restore_rt_addr()`). When that
    synthetic old action is queried back, the flag/restorer are cleared again.
* `rt_sigaction` test installs an arm64-layout action, raises `SIGUSR1`,
  verifies the handler ran and returned cleanly through the restorer, and
  compares the queried handler with glibc `sigaction`.

### 3. Flags, constants, errno (`src/flags.rs`, `src/errno.rs`)

* **open flags**: the four permuted bits are translated (`O_DIRECTORY`
  0x4000<->0x10000, `O_NOFOLLOW` 0x8000<->0x20000, `O_DIRECT`
  0x10000<->0x4000, `O_LARGEFILE` 0x20000<->0x8000); `O_TMPFILE` follows
  automatically (`0x404000` <-> `0x410000`). `OPEN_FLAG_TABLE` lists all
  documented pairs and the test checks every pair plus combinations.
* **fcntl**: commands, `F_*` constants, `FD_CLOEXEC`, lock types, `LOCK_*`,
  `AT_*` flags.
* **mmap**: `PROT_*` (arm64 `PROT_BTI` 0x10 / `PROT_MTE` 0x20 stripped for
  x86), `MAP_*` (shared values; x86-only `MAP_32BIT`/`MAP_ABOVE4G` noted),
  `MREMAP_*`, `MCL_*`, `MADV_*`, pkey access filtering.
* **signals**: full 1..31 table (`SIGNAL_TABLE`), `SIGRTMIN/MAX`; signal
  numbers are identity (asm-generic == x86-64); `SA_*` table and translators
  (identity values, including `SA_RESTORER` 0x04000000); `SIG_BLOCK` etc;
  `SS_*`; `AUDIT_ARCH_AARCH64`/`AUDIT_ARCH_X86_64`.
* **clone**: `CLONE_*` constants, `CLONE_ARGS_SIZE_VER*`, identity translator.
* **futex**: all `FUTEX_*` commands, private/realtime flags, `FUTEX2_*`,
  `FUTEX_OP_*`, `futex_wake_op_decode(val3)`, identity op translator.
* **prctl**: common option constants, `ARM64_ONLY_PRCTL` list and
  `prctl_is_arm64_only`.
* **ioctl**: `_IOC` encode helpers (`ioc/io/ior/iow/iowr`), common tty/net/
  termios ioctls plus Android binder/ashmem values, `IOCTL_TABLE`.
  arm64 and x86-64 both use asm-generic ioctls and 64-bit request structs are
  the same size, so `arm64_ioctl_to_x86(cmd) == cmd`.
* **misc**: epoll event flag constants/`EPOLL_CTL_*`, eventfd/timerfd/
  signalfd/inotify/memfd flags, `RLIMIT_*`/`RLIM_INFINITY`, `RUSAGE_*`,
  `W*` wait flags, `P_*` idtypes, rseq/openat2/statx constants.
* **errno**: all generic Linux errno constants (1..134, with aliases
  `EWOULDBLOCK`/`EDEADLOCK`/`ENOTSUP`), canonical `ERRNO_TABLE`
  (ascending numeric entries), `arm64_to_x86`/`x86_to_arm64` (identity on
  Linux), `is_error`, `errno_of`, `errno_name`. Identity is tested in the
  table-consistency test.

### 4. Struct layouts and converters (`src/structs.rs`, `src/signal.rs`)

All converters are pure `unsafe fn` taking raw pointers (`read_unaligned`/
`write_unaligned`/`ptr::copy`), so unaligned guest buffers work.

`src/structs.rs`:
* `StatArm64` (128 bytes) <-> `StatX86` (144 bytes): `stat_arm64_to_x86`,
  `stat_x86_to_arm64` (full field mapping; nlink/blksize narrowed as the arm64
  layout requires).
* `Statx` (256 bytes): `statx_arm64_to_x86`/`statx_x86_to_arm64` (checked
  identical-layout copy); `StatxTimestamp`.
* `Timespec`/`Timeval` (16 bytes): identity converters.
* `Rlimit` (16 bytes): identity converters.
* `Sysinfo` (112 bytes): identity converters.
* `Utsname` (390 bytes): identity converters.
* `EpollEventArm64` (16 bytes, data @8) <-> `EpollEventX86` (packed, 12 bytes,
  data @4): single and batch converters, including
  `epoll_events_x86_inplace_expand` for host-written event arrays.
* `Iovec`, `Msghdr` (56 bytes), `Cmsghdr` (16 bytes): identity converters,
  `cmsg_align`, `cmsg_first`, `cmsg_next` traversal helper.
* `Flock` (32 bytes): identity converters.
* `Dirent64Entry` + offsets/constants: `dirent64_decode`, `dirent64_next`,
  `dirent64_validate`, `dirent64_arm64_to_x86`/`dirent64_x86_to_arm64`
  (validating byte copies; layout identical).
* `CloneArgs` (88 bytes), `FutexWaitv` (24 bytes), `RseqCs` (32 bytes,
  align 32), `Rseq` (32 bytes, align 32): identity converters.
* `OpenHow` (24 bytes): `open_how_arm64_to_x86`/`open_how_x86_to_arm64`
  translate `flags` via the open-flag mapping and copy `mode`/`resolve`.

`src/signal.rs`:
* `KernelSigset` (u64 bitmask) helpers `sigset_kernel_bit/add/del/has`,
  arm64<->x86 identity converters, kernel<->glibc 128-byte sigset,
  kernel<->Bionic LP64 8-byte sigset.
* `SigactionArm64`/`SigactionX86` (kernel layout, 32 bytes) converters with
  SA_* flag translation; `BionicSigaction` (LP64 user layout: int flags,
  handler, mask, restorer) <-> kernel converters
  (`bionic_sigaction_to_kernel`, `kernel_sigaction_to_bionic`).
* `StackT` (24 bytes) converters.
* `Siginfo` (128 bytes, align 8) structure + offset constants/accessors;
  `siginfo_x86_to_arm64` / `siginfo_arm64_to_x86` copy the identical generic
  layout and rewrite `si_arch` (`AUDIT_ARCH_X86_64` <-> `AUDIT_ARCH_AARCH64`)
  and `si_syscall` (x86 nr <-> arm64 nr) for SIGSYS/seccomp frames.
* `SigcontextArm64` (4384), `UcontextArm64` (4560), `SigcontextX86` (256),
  `UcontextX86` (304) with exact kernel layouts (clang-verified offsets;
  arm64 `uc_mcontext` @176, arm64 `__reserved` @288, x86 `uc_mcontext` @40,
  x86 `uc_sigmask` @296).
* Both-way converters `sigcontext_x86_to_arm64`, `sigcontext_arm64_to_x86`,
  `ucontext_x86_to_arm64`, `ucontext_arm64_to_x86` (the latter writes the
  converted FXSAVE state to a caller-provided location and points x86
  `fpstate` at it).
* FP state: `FpsimdContext` (528 bytes, magic 0x46508001) and `FpstateX86`
  (512-byte FXSAVE area) converters `fpsimd_to_fpstate_x86` /
  `fpstate_x86_to_fpsimd`; xmm0..15 <-> v0..15 low 128 bits; `fpcr`<->MXCSR
  control bits (exception-enable inverted into mask bits, rounding-mode
  encoding swapped) and `fpsr`<->MXCSR status bits; `sigcontext_arm64_fpsimd`
  scanner and `sigcontext_arm64_set_fpsimd` writer.
* `pstate_to_eflags` / `eflags_to_pstate` map NZCV <-> SF/ZF/CF/OF.
  Register mapping (documented in `sigcontext_x86_to_arm64`):
  rdi/rsi/rdx/rcx/r8/r9 -> x0..x5, rax->x8, r10->x9, r11->x10,
  rbx->x19, rbp->x29, r12..r15 -> x20..x23, rsp->sp, rip->pc,
  cr2->fault_address; other arm64 registers become 0.

## Public API summary

```rust
// Dispatch
pub fn translate_and_call(nr: u64, args: [u64; 6]) -> isize;
pub unsafe fn raw_syscall6(nr, a1..a6: usize) -> isize;
pub fn host_restore_rt_addr() -> u64;

// Table
pub const SYSCALL_TABLE: [Action; 473];
pub const SYSCALL_NAMES: [&str; 473];
pub const fn lookup(nr: u64) -> Action;
pub fn nr_by_name(name: &str) -> Option<u32>;
pub fn name_of(nr: u32) -> Option<&'static str>;
pub const fn arm64_nr_to_x86_exec(nr: u32) -> Option<u32>;
pub fn x86_nr_to_arm64(x86_nr: u32) -> Option<u32>;

// Flags / errno
arm64_open_flags_to_x86 / x86_open_flags_to_arm64
arm64_prot_to_x86 / arm64_mmap_flags_to_x86 / arm64_pkey_access_to_x86
arm64_signal_to_x86 / arm64_sa_flags_to_x86 / arm64_clone_flags_to_x86
arm64_futex_op_to_x86 / futex_wake_op_decode / arm64_prctl_option_to_x86
arm64_ioctl_to_x86 / ioc, io, ior, iow, iowr
errno constants + arm64_to_x86/x86_to_arm64/is_error/errno_of/errno_name

// Structs and signal converters (all raw-pointer, unaligned-safe)
stat_arm64_to_x86 / stat_x86_to_arm64 / statx_* / timespec_* / timeval_*
rlimit_* / sysinfo_* / utsname_* / epoll_event_* / epoll_events_*
epoll_events_x86_inplace_expand / msghdr_* / cmsghdr_* / cmsg_first/cmsg_next
flock_* / dirent64_* / clone_args_* / futex_waitv_* / open_how_* / rseq_* / rseq_cs_*
sigaction_* / bionic_sigaction_to_kernel / kernel_sigaction_to_bionic
sigset_* / stackt_* / siginfo_* / sigcontext_* / ucontext_*
fpsimd_to_fpstate_x86 / fpstate_x86_to_fpsimd / fpsimd_to_fpstate_x86
```

## Tests and results

`cargo test --offline` (debug) and `cargo test --release --offline`: **44 passed,
0 failed** (one ignored doc example). Also passes with default parallel test
threads and with `--test-threads=1`.

Coverage highlights:

* **Table consistency** (5 tests): table/name array lengths, every direct
  entry has valid x86 nr <=472 and a name, every handler is unique and attached
  to the expected arm64 name, counts (328 assigned = 314 direct + 14 handlers,
  145 unassigned), known mappings, required arm64 names present, absent
  x86-only names (`open`, `stat`, `lstat`, `pipe`, `fork`, ...),
  reverse-lookup roundtrip, errno table integrity, open-flag exhaustive
  roundtrip and bit positions, flag tables, ioctl encoding.
* **Real syscall tests through the dispatcher** and comparisons with direct
  libc:
  * `openat`/`read`/`write`/`lseek`/`close`: file roundtrip; `fstat` and
    `newfstatat` (path + `AT_EMPTY_PATH`) compared field-by-field with libc
    `fstat`; libc `open`/`read` also compared.
  * open flag translation: arm64 `O_DIRECTORY` on `/` succeeds and on a regular
    file gives `ENOTDIR`; arm64 `O_NOFOLLOW` on a symlink gives `ELOOP`;
    arm64 `O_DIRECT` accepted; `fcntl F_GETFL` reports arm64 `O_LARGEFILE`
    (0x20000) and `F_SETFL` round-trips `O_NONBLOCK`/`O_DIRECT`.
  * `openat2` with `OpenHow`: arm64 `O_DIRECTORY`/`O_NOFOLLOW` in `how.flags`
    are translated (ENOTDIR / ELOOP), normal open succeeds.
  * `pipe2` with `O_CLOEXEC|O_NONBLOCK`, `O_DIRECT` translation, pipe I/O,
    nonblocking `EAGAIN`; compared with libc `pipe2`/`write`/`read`.
  * `mmap` with `PROT_BTI|PROT_MTE` (stripped), write/read 4 KiB,
    `mprotect` with MTE bit, `munmap`; invalid munmap -> `EINVAL`.
  * `clock_gettime`/`clock_getres` compared with libc within tolerance.
  * `futex`: `FUTEX_WAIT_PRIVATE` wrong value -> `EAGAIN`; `FUTEX_WAKE` -> 0;
    thread wait + wake across threads; timeout -> `ETIMEDOUT`; compared with
    libc `syscall(SYS_futex,...)`/errno.
  * `epoll_create1`/`epoll_ctl`/`epoll_pwait`/`epoll_pwait2` with arm64 16-byte
    events, verifying event data/event bits survive packed 12-byte conversion;
    compared with libc `epoll_create1`/`epoll_ctl`/`epoll_wait` using packed
    x86 events.
  * `rt_sigaction` install via arm64 kernel layout (no `SA_RESTORER`), query
    compared with glibc `sigaction`, `raise(SIGUSR1)` handler execution and
    restorer return, restore old action.
  * `statx` through dispatcher (mode/size/uid), `uname`, `sysinfo`,
    `getrlimit` compared with libc, `prctl` `PR_SET_NAME`/`PR_GET_NAME` and
    arm64-only option -> `EINVAL`, `ioctl` `FIONREAD` compared with libc,
    `getdents64` directory listing parsed with `dirent64_next`, `socketpair` +
    `sendmsg`/`recvmsg` with `Msghdr`/`Iovec`, `flock` lock/unlock,
    `getpid`/`gettid`/`getuid`.
* **Pure converter tests**: stat field mapping + unaligned pointers, epoll
  single/batch/in-place expansion, dirent64 parsing/validation, open_how flag
  translation, timespec/rlimit/utsname/clone_args/rseq copies, sigset helpers,
  sigaction kernel/Bionic roundtrip, FP state conversion + MXCSR/FPCR/FPSR
  mapping, pstate/eflags roundtrip, full arm64 ucontext -> x86 -> arm64
  roundtrip including fpsimd, siginfo identity + SIGSYS arch/syscall
  translation, cmsg traversal, flock/stack_t copies, layout offset assertions.
* Layouts were independently checked with `arm64-clang -target aarch64-linux-gnu`
  and `-target x86_64-linux-gnu` against the AOSP bionic kernel uapi headers
  (size and offset `_Static_assert`s all passed for arm64: stat 128, statx 256,
  sigaction 32, ucontext 4560, sigcontext 4384, siginfo 128, epoll_event 16,
  sysinfo 112, utsname 390, rlimit 16, rseq 32, open_how 24, flock 32,
  msghdr 56, cmsghdr 16; x86-64: stat 144, sigcontext 256, ucontext 304,
  epoll_event 12, fpstate 512, etc.).

## Known gaps / unfinished / untested (honest)

1. **Guest pointer faults in handler-side struct access.** Handlers read/write
   guest structs directly with Rust raw pointers (`openat2` input, `epoll_ctl`
   input, `rt_sigaction` input/output, `fstat`/`fstatat` output conversion). An
   invalid/unmapped guest pointer to one of these can fault in the translator
   instead of returning `-EFAULT` like the kernel's `copy_from_user` would.
   Direct-mapped syscalls let the host kernel handle EFAULT correctly. A runtime
   with identity mapping will normally fault to its own SIGSEGV handler; a
   truly fault-proof converter needs the translator's memory accessor.
2. **`rt_sigreturn` (139) is mapped directly to x86 `rt_sigreturn` (15).** The
   syscall layer provides the ucontext/sigcontext/fpsimd converters both ways,
   but `translate_and_call` does not synthesize an x86 signal frame (it has no
   access to the guest SP/register context). The `rt` crate must intercept
   `rt_sigreturn` for translated handlers and use the converters. Signal
   *delivery* with a host x86 handler was exercised only with the injected
   host restorer and a native x86 handler function, not with a full translated
   guest frame.
3. **ucontext register/FP mapping is lossy/approximate.** x86-64 has 16 GPRs
   vs arm64's 31, so only a fixed subset survives the roundtrip (table in
   `src/signal.rs`); `pstate`/`eflags` only map NZCV <-> SF/ZF/CF/OF; x87 state
   is not converted; v16..v31 are lost when converting arm64->x86; FPCR/FPSR
   <-> MXCSR mapping is structural/approximate (exception enables inverted to
   mask bits, rounding encodings swapped, denormal/DAZ details not emulated).
   Exact FP semantics belong to the `fp` crate / translator.
4. **Bionic user layout vs kernel layout.** Dispatch handlers work on the
   kernel ABI layouts (what raw `svc #0` from translated code sees). Bionic's
   LP64 userspace `struct sigaction` has a different field order; converters
   (`bionic_sigaction_to_kernel` / `kernel_sigaction_to_bionic`) are provided
   for thunked libc calls. No Bionic x86 userspace ucontext type was added
   (x86 kernel ucontext layout is defined).
5. **ptrace register layouts are not converted** (`ptrace` 117->101 is a
   direct mapping). User-area/register structs differ between arm64 and x86-64;
   debugger paths were out of scope.
6. **seccomp BPF programs are not rewritten.** `seccomp`/`prctl(PR_SET_SECCOMP)`
   map directly, but a filter that checks `AUDIT_ARCH_AARCH64` or matches arm64
   syscall numbers will see the host x86-64 arch/number and can kill the
   process. Only SIGSYS `siginfo` `si_arch`/`si_syscall` fields are translated.
7. **ioctl table is identity** (generic tty/net/termios plus common Android
   binder/ashmem values). Arch-specific driver ioctls whose request number
   embeds a differently-sized arch struct (e.g. KVM register ioctls) would need
   explicit entries; `arm64_ioctl_to_x86` is the single place to add them.
8. **arm64-only prctl options are not emulated** (TBI/tagged addresses,
   MTE, SVE/SME, PAC, FP mode return `-EINVAL`). In particular
   `PR_GET_TAGGED_ADDR_CTRL` returns `-EINVAL` rather than an emulated zero;
   callers that probe it should fall back to untagged pointers. x86-only
   prctls pass through.
9. **clone/clone3 and execve are table-mapped but not exercised by tests.**
   `clone` argument order and `clone_args` layout are identical, but child
   stack/TLS/thread-start semantics belong to the runtime/bridge. Newest
   syscalls 463..=472 (`setxattrat` ... `fchroot`) are mapped by number direct
   and untested (not present in the Android-16 kernel snapshot).
10. **Other same-layout structs are passed straight through** rather than
    converted: `statfs` (120 bytes), `rusage` (144), `timex`, `itimerspec`,
    `signalfd_siginfo`, `mqueue` types, SysV IPC `*id64_ds`, `clone_args`
    beyond the converter copy, etc. Layouts were spot-checked against the
    arm64/x86-64 uapi headers; any future mismatch would need a converter.
11. **No arm64 execution test.** Tests run on the host x86-64 kernel issuing
    real syscalls; arm64 layouts/constants come from the uapi headers and were
    validated with clang `-target aarch64-linux-gnu` static asserts. The static
    qemu-aarch64 under `~/.cache/alr/qemu` was not needed/used for this crate.
12. `fstat`/`fstatat` conversion narrows arm64 `st_nlink` (u32) and
    `st_blksize` (i32) as required by the arm64 layout; values beyond 32 bits
    would truncate.
13. `openat2` allocates a `Vec` for `size > 64`; normal size 24 is stack-only.
    `size > 1 MiB` returns `-E2BIG`.
14. `errno` numbering is identical between arm64 and x86-64 (asm-generic), so
    the translation functions are identity; only the table/helpers are provided.
15. `epoll_pwait`/`epoll_pwait2` in-place expansion relies on the arm64 ABI
    guaranteeing the guest buffer is `maxevents * 16` bytes, so the host kernel
    writing `maxevents * 12` packed bytes into it is in bounds.
