# tachyon-nb ABI overrides — REPORT (work package `abi`)

## Files changed

- `tachyon/nb/src/overrides_abi.rs` — implementation + unit/guest-driven tests.
- `tachyon/nb/Cargo.toml` — added path dependency `tachyon-sys = { path = "../sys" }`.
- `tachyon/nb/REPORT-abi.md` — this report.

`tachyon/nb/Cargo.lock` was updated automatically by Cargo to record the
`tachyon-nb -> tachyon-sys` dependency edge when building with the new
`Cargo.toml`. No other files were edited.

No integration tests were added under `tachyon/nb/tests/abi_*.rs` because the
`tachyon-nb` crate is `crate-type = ["cdylib"]` only (no rlib for integration
tests to link against) and the ownership rules limited `Cargo.toml` changes to
adding path dependencies. Tests live inside `src/overrides_abi.rs` as
`#[cfg(test)]` instead, and are run with `cargo test --lib`.

## Design

`overrides_abi::lookup(name)` returns the address of an `extern "C"` SysV
function implemented in this module. Most wrappers use
`tachyon_sys::translate_and_call(arm64_nr, args)`, which performs the
arm64->x86-64 syscall number/flag/struct conversions already implemented in
`tachyon-sys` and returns the raw kernel result (`-errno` in `[-4095, -1]`).
Each wrapper converts that to libc semantics (`-1` + host errno) or to the
function's POSIX return convention (`MAP_FAILED`, positive error for
`pthread_sigmask`, etc.).

Errno handling: the guest's `errno` access goes through Bionic's `__errno()`
(and possibly `__errno_location()`). `lookup` overrides both names with a
wrapper that returns the host libc errno location, resolved once with
`dlsym(RTLD_DEFAULT, "__errno_location")` and then `"__errno"` (glibc uses the
former, Bionic the latter). A thread-local fallback exists if neither symbol is
found. All error-producing wrappers write that same errno cell, so guest code
observing `*__errno()` sees the error. Linux errno numbers are identical on
arm64 and x86-64 (`tachyon-sys` confirms identity translation), so the errno
value is passed through unchanged.

## Implemented imports

### Filesystem / stat
- `stat`, `stat64` (and `__stat`, `__stat64`) -> arm64 `newfstatat(AT_FDCWD, path, buf, 0)` with `tachyon-sys` arm64 `struct stat` conversion (128-byte arm64 layout).
- `lstat`, `lstat64` (and `__lstat*`) -> same with `AT_SYMLINK_NOFOLLOW`.
- `fstat`, `fstat64` (and `__fstat*`) -> arm64 `fstat`, converted to arm64 `struct stat`.
- `fstatat`, `fstatat64` (and `__fstatat*`) -> arm64 `newfstatat`.
- `statx` -> arm64 `statx` (256-byte struct is identical on both ABIs).
- `statfs`, `statfs64`, `fstatfs`, `fstatfs64` (+ `__statfs*` aliases) -> arm64 syscalls (struct layout identical).
- `open`, `open64` (+ `__open*`, `__open_2`), `openat`, `openat64` (+ `__openat*`, `__openat_2`) -> arm64 `openat`; flags translated by `tachyon-sys` (`O_DIRECTORY`/`O_NOFOLLOW`/`O_DIRECT`/`O_LARGEFILE` bit permutation and `O_TMPFILE`).
- `openat2` -> arm64 `openat2`; `open_how.flags` translated by `tachyon-sys`.
- `creat`, `creat64` -> `open` with `O_CREAT|O_WRONLY|O_TRUNC`.
- `fcntl`, `fcntl64` (+ `__fcntl*`) -> arm64 `fcntl`; `F_GETFL`/`F_SETFL` translate the four arch-dependent `O_*` bits.
- `mmap`, `mmap64` (+ `__mmap*`) -> arm64 `mmap` (strips arm64-only `PROT_BTI`/`PROT_MTE`; returns `MAP_FAILED` + errno on error).
- `mprotect`, `pkey_mprotect` -> arm64 syscalls with `PROT_BTI`/`PROT_MTE` stripped.
- `munmap` -> arm64 `munmap`.

### epoll
- `epoll_create1` (+ `__epoll_create1`), `epoll_create` (validates `size > 0`, then `epoll_create1(0)`).
- `epoll_ctl` -> arm64 handler converts the 16-byte arm64 `epoll_event` to x86-64's packed 12-byte event.
- `epoll_wait` -> arm64 `epoll_pwait` with NULL sigmask, events expanded in place to arm64 16-byte layout.
- `epoll_pwait` -> arm64 `epoll_pwait` with Bionic 8-byte sigset and sigsetsize 8.
- `epoll_pwait2` -> arm64 `epoll_pwait2` with timespec timeout.

### dirent / readdir
- `getdents64` -> arm64 `getdents64`; `linux_dirent64` layout is identical on both ABIs.
- `readdir`, `readdir64` -> delegates to the host libc `readdir`/`readdir64` via `dlsym` (LP64 `struct dirent` is byte-identical: `d_ino:u64, d_off:i64, d_reclen:u16, d_type:u8,d_name[256]`); `DIR*` stays consistent with host `opendir`.
- `readdir_r`, `readdir64_r` -> same host delegation (returns host error number).

### Signals
- Bionic LP64 `sigset_t` is 8 bytes, and Bionic's user `struct sigaction` is
  `{ int sa_flags; pad; handler; u64 sa_mask; restorer; }` (32 bytes), unlike
  the host x86-64 glibc `sigaction` (`handler, 128-byte mask, flags,
  restorer`). `sigaction`/`__sigaction` converts Bionic<->arm64 kernel layout
  (`{handler, flags, restorer, mask}`) with `tachyon-sys` and calls arm64
  `rt_sigaction`; `tachyon-sys` also injects an x86 `rt_sigreturn` restorer
  and hides it on query.
- `signal` -> implemented in terms of `abi_sigaction` with `SA_RESTART`.
- `sigprocmask`/`__sigprocmask` -> arm64 `rt_sigprocmask` with sigsetsize 8.
- `pthread_sigmask` -> same syscall, returns 0 or positive error number.
- `sigaltstack` -> arm64 `sigaltstack` (24-byte `stack_t` identical layout).
- `sigemptyset`, `sigfillset`, `sigaddset`, `sigdelset`, `sigismember`,
  `sigisemptyset` operate on Bionic's 8-byte sigset directly (host glibc's
  versions would touch 128 bytes).

### System info / limits / process
- `uname`/`__uname` -> arm64 `uname`; after success rewrites `machine` to
  `"aarch64"` (guest expects AArch64).
- `sysinfo`/`__sysinfo` -> arm64 `sysinfo` (112-byte layout identical).
- `getrlimit`, `getrlimit64`, `setrlimit`, `setrlimit64`, `prlimit`,
  `prlimit64` (+ `__*` aliases) -> arm64 syscalls; 16-byte rlimit layout.
- `prctl` -> arm64 `prctl`; arm64-only options (SVE/SME/PAC/MTE/TBI/FP mode)
  return `-EINVAL` as handled by `tachyon-sys`.

### ioctl / tty
- `ioctl`/`__ioctl` -> arm64 `ioctl`. arm64 and x86-64 both use asm-generic
  ioctl numbers (`TCGETS`, `FIONREAD`, `TIOCGWINSZ`, `TCSETS*`, etc.), so the
  sys layer translation is identity; routing through the raw syscall keeps
  Bionic's kernel-layout `struct termios` untouched.
- `tcgetattr` -> `ioctl(TCGETS)` with the guest's Bionic termios buffer
  (Bionic LP64 termios is kernel layout, `NCCS=19`, not glibc's `NCCS=32`).
- `tcsetattr` -> `ioctl(TCSETS/TCSETSW/TCSETSF)` based on `TCSANOW`/
  `TCSADRAIN`/`TCSAFLUSH` (same numeric values).

### Sockets
- `socket`, `socketpair` -> arm64 syscalls; `SOCK_*` type/flag values match.
- `setsockopt`, `getsockopt` -> arm64 syscalls with explicit level/option
  translation table. `SOL_SOCKET` and the common `SO_*` values are identical
  on Linux arm64 and x86-64 (both asm-generic), so the table is currently
  identity; it is the single place to patch if a divergence is ever found.
- `sendmsg`, `recvmsg` -> arm64 syscalls. `struct msghdr` (56 bytes),
  `struct iovec` (16), `struct cmsghdr` (16) and the `MSG_*`/`SCM_*`/`SOL_*`
  control/option constants are identical on arm64 and x86-64; no deep copy or
  control-message rewrite is needed. Tested with `SCM_RIGHTS`.

### poll / pipes / timers / inotify / eventfd
- `poll` -> host x86-64 `poll(2)` syscall directly (arm64 has no poll syscall).
  `struct pollfd` is 8 bytes and identical.
- `ppoll` -> arm64 `ppoll` with Bionic 8-byte sigmask and sigsetsize 8.
- `pselect` -> arm64 `pselect6` with `{ sigset*, sigsetsize }` argument (8-byte
  Bionic sigset); `fd_set` layout is identical.
- `pipe`, `pipe2` -> arm64 `pipe2`; `O_CLOEXEC`/`O_NONBLOCK` unchanged and
  other arch-dependent `O_*` bits translated by `tachyon-sys`.
- `eventfd` -> arm64 `eventfd2`; `eventfd_read`/`eventfd_write` use arm64
  read/write syscalls on the 8-byte `eventfd_t`.
- `timerfd_create`, `timerfd_settime`, `timerfd_gettime` -> arm64 syscalls;
  `struct itimerspec` layout identical (32 bytes).
- `inotify_init`, `inotify_init1`, `inotify_add_watch`, `inotify_rm_watch` ->
  arm64 syscalls (`IN_CLOEXEC`/`IN_NONBLOCK` equal `O_CLOEXEC`/`O_NONBLOCK` on
  both ABIs).

## Tests and results

Command used (own target dir, offline):

```sh
cd tachyon/nb
export CARGO_TARGET_DIR=/tmp/tw-target-abi
cargo test --offline --lib
cargo test --offline --lib --release
cargo build --offline
```

Results (host x86-64 Linux/glibc, run at the time of writing):

- `cargo test --offline --lib`: **21 passed, 0 failed**.
- `cargo test --offline --lib --release`: **21 passed, 0 failed**.
- `cargo build --offline`: cdylib builds successfully.

Test coverage includes real kernel operations (no mocks) plus direct struct
layout checks through the arm64-layout buffers passed to wrappers:

- errno identity with host errno via `__errno()` wrapper.
- `open`/`openat`/`creat`/`openat2`/`fcntl` flag translation
  (`O_DIRECTORY` -> `ENOTDIR`, `O_NOFOLLOW` -> `ELOOP`, `F_GETFL`/`F_SETFL`
  arm64 flag positions, `openat2` `OpenHow.flags`).
- `stat`/`lstat`/`fstat`/`fstatat`/`statx` into hand-built arm64-layout
  buffers, compared against actual file metadata (size/mode/ino, symlink
  detection, `AT_EMPTY_PATH`, `AT_SYMLINK_NOFOLLOW`).
- `mmap` with `PROT_BTI|PROT_MTE`, `mprotect`, `munmap`, error -> `MAP_FAILED`
  + errno.
- `epoll_ctl`/`epoll_wait`/`epoll_pwait`/`epoll_pwait2` with 16-byte arm64
  events and data/pad verification (packed 12-byte x86 conversion).
- `getdents64` parsing with `tachyon-sys` dirent helpers; `readdir` and
  `readdir64` listing the same directory through host `opendir`.
- `ioctl(FIONREAD)` on a pipe; `tcgetattr`/`tcsetattr` on `/dev/ptmx` when
  available.
- `uname` machine == `aarch64`; `sysinfo`; `getrlimit`/`prlimit64`/`setrlimit`.
- `sigemptyset`/`sigfillset`/`sigaddset`/`sigdelset`/`sigismember`/invalid
  signal handling; `sigprocmask` block/query/restore; `pthread_sigmask` return
  convention; `sigaction` Bionic<->kernel layout roundtrip and restore;
  `sigaltstack` install/query/restore.
- `socketpair`, `setsockopt`/`getsockopt` (`SO_REUSEADDR`, `SO_TYPE`,
  `SO_RCVBUF`), `sendmsg`/`recvmsg` with iovec + `SCM_RIGHTS` transferring a
  real file descriptor and inode match.
- `poll`/`ppoll`/`pselect` on a pipe; `pipe2` `O_NONBLOCK`/`O_CLOEXEC` flags
  observed via `fcntl`.
- `eventfd` read/write/EAGAIN; `timerfd_create`/`settime`/`gettime`;
  `inotify_init1`/`add_watch`/event read/`rm_watch`.
- `prctl(PR_SET_NAME/PR_GET_NAME)` and arm64-only `PR_GET_TAGGED_ADDR_CTRL`
  -> `EINVAL`.
- Guest-driven test through `tachyon_core::Machine`: assembled AArch64 stub
  (`movz/movk x9, addr; br x9`) branches into the resolved wrapper for
  `__errno`, `uname` and `open`; verifies AAPCS64->SysV marshalling, rewritten
  machine string, and guest-visible `-1` + errno on failure.

No AArch64 instructions were added or changed in this work package, so the
qemu differential instruction tests / difftest generators (`FpScalar`, `Neon`)
are not applicable here.

## Known gaps / honest notes

1. **Invalid guest pointers in host-side struct conversions** (inherited from
   `tachyon-sys`): wrappers that pass pointers straight to the kernel
   (`open`, `read`/`write`, `sendmsg`, etc.) get kernel `EFAULT` handling, but
   conversions done on the host side (`stat`/`fstat`/`fstatat`, `statx` output
   through syscall direct is kernel-safe, `epoll_ctl` input, `epoll_pwait`
   expansion, `openat2` input, `sigaction` conversion) can fault in the host
   process if the guest gives an unmapped pointer instead of returning `EFAULT`.
   This is the same gap documented by `tachyon-sys`.
2. **No real signal delivery test.** `sigaction` installs/queries/restores a
   handler and compares layouts, but no signal is raised and no translated
   guest signal frame/restorer is exercised (that machinery belongs to `rt`).
3. **`readdir`/`readdir64`/`readdir_r` rely on identical LP64 `struct dirent`
   layout** and delegate to host libc via `dlsym`; verified on host glibc.
   `dlsym` is currently done per call for readdir (performance later).
4. **ioctl request numbers are identity** on arm64 vs x86-64 (both use
   asm-generic). The wrapper routes through the syscall layer and the
   `tachyon-sys` ioctl table; tested `FIONREAD` and `TCGETS`/`TCSETS`.
   Driver-specific ioctls with arch-dependent struct sizes (not in the table)
   are not converted.
5. **Socket option/level translation table is identity** for common
   `SOL_SOCKET`/`SO_*` entries; no divergence was needed for Linux arm64 vs
   x86-64. `IPPROTO_*`/`TCP_*`/`IP_*` option numbers are passed through.
6. **`tcgetattr`/`tcsetattr` assume Bionic LP64 `struct termios` is the kernel
   layout (36 bytes, `NCCS=19`, no c_ispeed/c_ospeed)**; other termios helpers
   (`tcflush`, `tcdrain`, `cfsetispeed`, ...) are not overridden and fall back
   to host libc. `tcgetattr` did work on `/dev/ptmx` in tests.
7. **`uname` only rewrites `machine` to `aarch64`**; `sysname`, `release`,
   `version`, `nodename`, `domainname` come from the host kernel.
8. **Not implemented in this module** (lookup returns `None`, so the bridge
   falls back to host `dlsym`): pthread types whose layouts differ
   (`pthread_mutex_t`, `pthread_cond_t`, `pthread_attr_t`, ...), Bionic stdio
   globals (`__sF`), locale/iconv/ctype internals, `ptrace`, `binder`, etc.
   Those are outside this work package's minimum list.
9. **`epoll_create`** is implemented as `size <= 0 -> EINVAL`, else
   `epoll_create1(0)`; no `epoll_create1` flag translation is needed
   (`EPOLL_CLOEXEC` == `O_CLOEXEC` on both ABIs).
10. **`eventfd_read`/`eventfd_write`** return `-1` with `EIO` on a short
    (non-8-byte) read/write, matching glibc behavior.
11. **`statfs`/`fstatfs`, `sysinfo`, `uname`, rlimit, itimerspec, msghdr,
    cmsghdr, iovec, pollfd, flock** are passed through assuming identical
    64-bit layouts (verified against kernel/uapi headers and `tachyon-sys`;
    direct tests cover sysinfo/uname/rlimit/msghdr/cmsghdr/poll/statfs only
    indirectly or not all individually).
12. **Android target build was not run here** (host x86-64 glibc build/test
    only). The module uses `std`, `dlsym` (linked by the Android build script's
    `-ldl`), and portable extern "C" wrappers; errno discovery tries
    `__errno_location` then `__errno`.
13. `tachyon/nb/Cargo.lock` changed automatically because of the new
    `tachyon-sys` path dependency; no manual API changes were needed in
    `tachyon-bridge`, `tachyon-core` or `tachyon-sys`.

## Needed API changes in other crates

None. The existing `bridge::set_symbol_override` hook and `tachyon-sys`
converters/flags were sufficient. (The only possible future improvement is
fault-safe guest memory access in struct converters, which is a `tachyon-sys`
API extension; noted above.)
