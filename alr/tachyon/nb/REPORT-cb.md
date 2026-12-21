# REPORT-cb — callback / function-pointer libc wrappers

Scope: `tachyon/nb/src/overrides_cb.rs`, helper additions in `tachyon/nb/src/lib.rs`,
`tachyon/nb/Cargo.toml`, tests in `tachyon/nb/tests/callbacks.rs`, this report.

Status: implemented and tested. 17 integration tests pass in both `--release` and
debug (`cargo test --offline -- --test-threads=1`). No changes were made to
`tachyon/bridge` or `tachyon/core`.

## Approach

`overrides_cb::lookup(name)` returns the address of a Rust `extern "C"` SysV
wrapper for each libc/pthread function that accepts guest function pointers.
`overrides.rs` consults this table before host `dlsym`.

Every guest callback address is converted lazily (and cached per guest address
in a global `Mutex<HashMap<u64,u64>>`) into a host-callable x86-64 trampoline
using `tachyon_bridge::thunk::make_trampoline`.  The `TrampolineCtx` uses the
`Interp` executor from `nb/src/lib.rs` (`CallKind::NativeMethod`,
`entry = guest address`), so the thunk converts SysV arguments to AAPCS64 and
executes the guest callback on the Tachyon interpreter.  Thunks are leaked for
the process lifetime (small, cacheable; no unmap races).

Changes outside `overrides_cb.rs`:
- `nb/src/lib.rs`: added `Interp::make_thunk(entry, name)`, made `Interp` and
  `overrides_cb` `pub(crate)`/`pub` (for tests), imported `CallKind`.
- `nb/Cargo.toml`: `crate-type = ["cdylib", "rlib"]` so integration tests can
  link `tachyon::overrides_cb`.
- No bridge/core API changes are required for what is implemented.

## Implemented wrappers (exact names accepted by `lookup`)

- Sorting/searching: `qsort`, `qsort_r`, `bsearch`, `lsearch`, `lfind`.
- Exit / TLS destructors: `atexit`, `at_quick_exit`, `__cxa_atexit`,
  `__cxa_thread_atexit_impl`, `on_exit`.
  - `atexit` is forwarded through host `__cxa_atexit` with a NULL dso handle
    (Bionic has no exported `atexit` symbol).
  - `at_quick_exit` uses host `at_quick_exit` when present (Bionic), else glibc's
    `__cxa_at_quick_exit`.
  - `on_exit` uses host `on_exit` when present (glibc), else registers through
    `__cxa_atexit` with a small host trampoline (Bionic; exit status passed as 0).
- pthreads: `pthread_create`, `pthread_once`, `pthread_key_create`,
  `pthread_atfork`, `__register_atfork`, and cleanup helpers under
  `__pthread_cleanup_push`/`__pthread_cleanup_pop`,
  `_pthread_cleanup_push`/`_pthread_cleanup_pop`,
  `pthread_cleanup_push`/`pthread_cleanup_pop`.
  - Cleanup helpers keep a host-TLS LIFO of `(guest thunk, arg)`; `pop(execute
    != 0)` calls the guest routine via its thunk.
- Signals: `signal`, `bsd_signal`, `sysv_signal`, `sigaction`, `sigaction64`.
  - Recorded only in a process table; guest handler addresses are never given
    to the kernel. `signal` sets `sa_flags = SA_RESTART` and clears mask/restorer
    to match Bionic's `signal()` implementation; `sigaction` uses Bionic's
    32-byte LP64 layout (`flags@0, pad, handler@8, mask@16, restorer@24`).
- Tree callbacks: `tsearch`, `tfind`, `tdelete`, `twalk`, `twalk_r`, `tdestroy`.
- Directory callbacks: `scandir`, `scandir64`, `scandirat`, `scandirat64`
  (forwarded to host; Linux/Bionic dirent layout matches the host x86-64
  layout), `ftw`, `ftw64`, `nftw`, `nftw64` (implemented in Rust, converting
  metadata to the arm64 128-byte `struct stat`).
- Globbing: `glob`, `glob64`, `globfree`, `globfree64` — host `glob_t` is kept
  locally and only Bionic's 24-byte `{gl_pathc, gl_pathv, gl_offs}` is copied to
  guest memory; `globfree` rebuilds a host `glob_t` from those fields.
- `fts_open` (comparator thunk forwarded to host `fts_open`).
- `dl_iterate_phdr` (callback thunk forwarded to host `dl_iterate_phdr`).

## Tests

`tachyon/nb/tests/callbacks.rs` assembles AArch64 snippets with `llvm-mc` +
`llvm-objcopy`, installs a `Loader` whose `contains_address` covers the test
code so `Interp` executes callback thunks, and runs guest code through
`tachyon_core::Machine` with wrapper addresses returned by
`overrides_cb::lookup`:

- qsort, qsort_r (context argument verified via descending order), bsearch,
  lsearch.
- pthread_create (guest start routine runs on a new host thread), pthread_once
  (init runs once), pthread_key_create destructor on host thread exit,
  pthread_cleanup_push/pop.
- signal/sigaction return values and record-only behavior, Bionic sigaction
  layout offsets.
- tsearch/tfind/twalk/tdelete.
- scandir filter/compar callbacks, nftw callback + arm64 `st_size` conversion.
- glob/globfree with a 24-byte guest `glob_t`; fts_open; dl_iterate_phdr.
- Registration return paths for atexit/at_quick_exit/__cxa_atexit/
  __cxa_thread_atexit_impl/on_exit/pthread_atfork/__register_atfork (a safe
  leaked guest `ret` callback so process exit exercises the host atexit path).

## Known limitations / unimplemented

- `dl_iterate_phdr` forwards to the host loader, so it enumerates host modules
  only; guest ELF modules mapped by the bridge's custom loader are not
  included. (Bridge currently exposes no library-enumeration API; a
  `Loader::modules()`/snapshot method would be the exact change needed.)
- Guest callbacks run in a fresh `Machine` (fresh 1 MiB interpreter stack) and
  `tpidr_el0 = 0`; guest TLS state is not propagated into callbacks from the
  calling guest thread. Core would need an API to share/pass `Cpu`/TPIDR state
  to callback invocations to fix this.
- `pthread_cleanup_push/pop` uses its own host-TLS stack; cancellation/unwinding
  through `pthread_exit` does not run those handlers yet.
- `pthread_atfork`/`__register_atfork` callbacks are installed in the host libc;
  a guest `fork` performed through tachyon-sys raw syscalls will not trigger
  them.
- `ftw`/`nftw` are a Rust walker: basic pre/post-order, `FTW_PHYS`, `FTW_DEPTH`,
  `FTW_MOUNT`, `FTW_ACTIONRETVAL` and `FTW_*` typeflags are handled
  approximately; `FTW_CHDIR` is ignored and symlink loops rely on recursion
  rather than descriptor-based cycle detection.
- `fts_open` forwards to the host FTS implementation, which assumes the guest
  `FTS`/`FTSENT` field layout matches the host's (not verified field-by-field
  between Bionic and glibc).
- Signal dispositions are record-only (by task requirement): no kernel handler
  is installed and registered guest handlers are not delivered signals.
- Not wrapped: cookie/printf callback APIs (`fopencookie`, `funopen`,
  `register_printf_function`), `sigvec`, deferred cleanup variants
  (`pthread_cleanup_push_defer_np` et al.), `__libc_register_thread_exit_callback`.
