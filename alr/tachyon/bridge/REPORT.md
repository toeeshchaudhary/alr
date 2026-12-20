# tachyon-bridge — Android NativeBridge shim (report)

Crate: `alr/tachyon/bridge` → builds `libtachyon_bridge.so` (cdylib + rlib).
Target: x86-64 Android 16 ART, interface v8 (`NativeBridgeItf`).

## ABI verification (Android 16 / real `libnativebridge.so`)

- Header read from `~/.cache/alr/aosp/x/art/libnativebridge/include/nativebridge/native_bridge.h`.
- `~/.cache/alr/android16/sysroot/apex/com.android.art/lib64/libnativebridge.so` was disassembled with
  `objdump -d`. The offsets used by the real library match our `#[repr(C)] NativeBridgeCallbacks`:
  `version` @0x00, `initialize` @0x08, `loadLibrary` @0x10, `getTrampoline` @0x18,
  `isSupported` @0x20, `getAppEnv` @0x28, `isCompatibleWith` @0x30, `getSignalHandler` @0x38,
  `unloadLibrary` @0x40, `getError` @0x48, `isPathSupported` @0x50,
  `unused_initAnonymousNamespace` @0x58, `createNamespace` @0x60, `linkNamespaces` @0x68,
  `loadLibraryExt` @0x70, `getVendorNamespace` @0x78, `getExportedNamespace` @0x80,
  `preZygoteFork` @0x88, `getTrampolineWithJNICallType` @0x90,
  `getTrampolineForFunctionPointer` @0x98, `isNativeBridgeFunctionPointer` @0xa0.
  Struct size is asserted to be 168 bytes.
- `NativeBridgeRuntimeValues` is defined in `native_bridge.cc` (not the public header). Disassembly
  of `InitializeNativeBridge` confirms `cpu_abi` @0x08, `cpu_abi2` @0x10, `abi_count` @0x20
  (size 40); asserted in unit tests.
- `version = 8`, `isCompatibleWith(v)` accepts `1..=8`, rejects 0 and >8. libnativebridge calls
  `isCompatibleWith(3)` at load and `isCompatibleWith(2..8)` before individual APIs; all pass.

## Implemented callbacks

| Callback | Implementation |
|---|---|
| `initialize` | Stores runtime callbacks (copy), `private_dir` (app code-cache dir) and ISA string. Idempotent/Mutex-protected. Accepts `arm64` and `arm64-v8a`; other/null ISA rejected with error. Accepts null runtime callbacks/private dir. |
| `loadLibrary` | Parses/loads the path through the active `Loader` (default: from-scratch ELF64 AArch64 loader), runs `DT_INIT` + `DT_INIT_ARRAY` through the active `Executor::run_init`, returns the opaque handle. On init failure unloads and returns null + error. |
| `loadLibraryExt` | Same, forwards the namespace pointer to `Loader::load`; the default loader uses namespace search paths and `linkNamespaces` links for `DT_NEEDED` lookup. |
| `getTrampoline` / `getTrampolineWithJNICallType` | Resolves the symbol through the loader and returns an emitted host-callable x86-64 thunk. `JNICallType` and shorty/len are passed through to the `Executor`. `JNI_OnLoad` is tagged `CallKind::JniOnLoad`. |
| `getTrampolineForFunctionPointer` | Emits a thunk for a raw guest function pointer (no symbol lookup), with shorty/len/JNICallType. |
| `isSupported` | True if the path has a directory component `arm64` / `arm64-v8a`, or points at an AArch64 ELF64 file (magic/class/machine checked). |
| `isPathSupported` | Every colon-separated component must pass the same check. |
| `getAppEnv` | For `arm64` / `arm64-v8a` returns static values: `os_arch="arm64"`, `cpu_abi="arm64-v8a"`, `cpu_abi2=NULL`, `supported_abis={"arm64-v8a","armeabi-v7a","armeabi"}`, `abi_count=3`. NULL otherwise. |
| `isCompatibleWith` | `1 <= version <= 8`. |
| `unloadLibrary` | Calls `Loader::unload`; 0 on success, nonzero + error on null/unknown/failure. |
| `getError` | Thread-local last error string (initial `""`, sanitized NULs). Pointer valid until the next error on that thread. Not cleared on success. |
| `createNamespace` | Allocates/stores a bridge-side `Namespace` (name, ld path, default path, type, permitted path, parent) and returns an opaque pointer. Duplicate names return the existing pointer. |
| `linkNamespaces` | Stores a from→to sharing record with parsed soname list (`:`/space/comma separated) for the default loader's dependency search. Validates both pointers. |
| `getExportedNamespace` | Looks up created/exported namespaces; lazily creates `system`/`default`, `vendor`/`sphal`, `classloader-namespace` with default arm64 paths. Unknown → NULL. |
| `getVendorNamespace` | Returns the `sphal` namespace (lazy). |
| `preZygoteFork` | Stub: no-op. |
| `initAnonymousNamespace` | Stub: returns true, ignores arguments (unused by libnativebridge v3+). |
| `getSignalHandler` | Stub: returns NULL for every signal. |
| `isNativeBridgeFunctionPointer` | True if the address lies in any segment mapped by the active loader (default loader: all loaded library PT_LOAD ranges). |

## Pluggable interfaces (Rust API)

- `loader::Loader` trait: `load(path, flag, ns) -> Result<*mut c_void, String>`, `unload`, `resolve`,
  `init_functions`, `contains_address`, `tls_info`, `path` (last three have defaults).
- `executor::Executor` trait: `invoke(&CallInfo, &HostArgs) -> HostRet`, `run_init(handle, func)`.
  `HostArgs` holds rdi,rsi,rdx,rcx,r8,r9, xmm0..7, the caller stack pointer (stack args at
  `stack_ptr+8`) and the return address. `HostRet` holds `rax` and `xmm0`.
- Default implementations: `elf::ElfLoader` and `executor::NoopExecutor`; tests use
  `mock::MockLoader` and `executor::MockExecutor`.
- Root API: `set_loader`, `set_loader_arc`, `clear_loader`, `set_executor`, `set_executor_arc`,
  `clear_executor`, `reset_bridge`, `load_library_str`, `unload_library`,
  `get_trampoline_for_symbol`, `get_trampoline_for_ptr`, `is_bridge_function_pointer`,
  `is_supported_path`, `is_path_supported`, `app_env`, `runtime_callbacks`, `app_data_dir`,
  `instruction_set`, `is_initialized`, `is_compatible_with`, `set_error`, `get_error_ptr`,
  `last_error_string`.
- Exported C symbol: `#[no_mangle] pub static NativeBridgeItf: NativeBridgeCallbacks`.
  `nm -D` shows `D NativeBridgeItf`.

## Default ELF64 AArch64 loader (`src/elf.rs`)

Implemented from scratch with `std` only + raw libc `mmap/mprotect/munmap/dlsym`:

- ELF64 little-endian `ET_DYN` and `ET_EXEC`, `EM_AARCH64`; strict bounds checks on header, phdrs,
  segment file ranges and dynamic pointers (malformed files return errors, no panics).
- PT_LOAD mapping with **identity addresses**: segments are mapped into one anonymous RW region
  spanning `[align_down(min_vaddr), align_up(max_end)]`; `load_bias` is chosen so guest virtual
  address == host virtual address. `ET_DYN` reserves a fresh region via `mmap(NULL)`; `ET_EXEC`
  maps at fixed `p_vaddr` using `MAP_FIXED_NOREPLACE` (conflict returns an error, no clobbering).
- Segment contents copied from the file; bss zeroed; per-page protections computed as the union of
  all overlapping PT_LOAD flags; PT_GNU_RELRO clears write on covered whole pages. 4096-byte page
  granularity is assumed (host x86-64).
- Dynamic section parsed in mapped memory (`DT_*` pointers bias-adjusted): `NEEDED`, `SONAME`,
  `STRTAB/STRSZ`, `SYMTAB/SYMENT`, `HASH`, `GNU_HASH`, `RELA/RELASZ/RELAENT`, `JMPREL/PLTRELSZ/PLTREL`,
  `RELR/RELRSZ/RELRENT`, `INIT`, `INIT_ARRAY/INIT_ARRAYSZ`.
- Symbol count from `DT_HASH` (`nchain`) or `DT_GNU_HASH` (bucket/chain walk), fallback strtab−symtab.
  Exports built into a `HashMap` (global/weak defined symbols; TLS exports carry modid/offsets).
  `resolve()` also searches the dependency graph breadth-first.
- Relocations: `R_AARCH64_NONE`, `ABS64`, `ABS32`, `GLOB_DAT`, `JUMP_SLOT`, `RELATIVE`,
  `TLS_DTPMOD64`, `TLS_DTPREL64`, `TLS_TPREL64`, plus `DT_RELR` (direct and bitmap forms).
  `R_AARCH64_TLSDESC` and `R_AARCH64_IRELATIVE` return explicit errors (not silently skipped).
  Unsupported relocation types return an error naming the type and offset.
- Symbol resolution: defined symbols in the object; undefined symbols resolved through `DT_NEEDED`
  dependency graph; weak unresolved → 0; strong unresolved → error. Last-resort host
  `dlsym(RTLD_DEFAULT, name)` fallback (enabled by default; `ElfLoader::set_host_fallback(false)`
  disables) for thunked bionic symbols.
- `DT_NEEDED` search: requesting library's directory, namespace `ld_library_path`/`default_library_path`,
  linked namespace paths (when soname matches), `TACHYON_LIB_PATH`, and
  `/system/lib64/arm64`, `/vendor/lib64/arm64`, `/system/lib64`, `/vendor/lib64`.
  Missing `DT_NEEDED` is non-fatal until a relocation against one of its symbols fails.
- TLS: PT_TLS modules get sequential modids (from 1) and packed TP offsets aligned to `p_align`;
  `TlsInfo` exposes modid, tp_offset, size, align, image address/size. Per-thread TP setup and image
  copying are the translator's responsibility.
- `DT_INIT` then `DT_INIT_ARRAY` entries collected after relocation (0 and all-ones entries skipped)
  and returned via `Loader::init_functions`; the bridge runs them through `Executor::run_init`.
- `unload` unmaps the region and removes maps/indexes; no dependency refcounting.

## Trampolines (`src/thunk.rs`)

`getTrampoline*` emits x86-64 SysV machine code (hand-encoded) into an RWX mmap arena (64 KiB bump
chunks, never freed yet):
spills 6 GPR args + 8 XMM args + stack pointer/return address into `HostArgs` (192 bytes, layout
asserted), calls a Rust `extern "C"` dispatcher with `(ctx, &args, &ret)`, loads `rax`/`xmm0` from
`HostRet`, restores the stack and returns. Dispatch catches panics and returns zeroes. The hot path
is a single indirect call through the captured `Arc<dyn Executor>`; no allocation or locking per
call. `TrampolineCtx` (executor, handle, entry, name, shorty, len, call type, kind) is leaked.

## Tests and results

Run from the crate directory with `export CARGO_TARGET_DIR=/tmp/tachyon-target-bridge`:

- `cargo test --offline` — **all pass**:
  - 12 unit tests (`src/*`): ABI struct sizes/offsets vs real libnativebridge, HostArgs/HostRet
    layout vs asm, thunk GPR/XMM/stack-arg forwarding + panic catch, namespace store, app-env,
    path checks, version/compat.
  - 21 integration tests (`tests/bridge.rs`): initialize/idempotency/state, all callback paths
    with MockLoader + MockExecutor (trampolines for JNI_OnLoad / native / critical-native / raw
    function pointer), namespace callbacks, ELF loader relocations (RELATIVE/ABS64/ABS32/GLOB_DAT/
    JUMP_SLOT/TLS_TPREL/DTPMOD/DTPREL/DT_RELR direct+bitmap), GNU-hash-only and SysV hash, init
    array order + init failure abort, DT_NEEDED recursive loading, namespace path/link dependency
    search, ET_DYN identity mapping + /proc/self/maps permission checks (text r-x, rodata r--, data
    rw-, RELRO r--), ET_EXEC fixed mapping + conflict cleanup, malformed ELF/unsupported reloc
    errors + loader recovery, weak/strong unresolved symbols, TLS module ordering, and loading the
    real Android 16 arm64 `ld-android.so` from the sysroot (automatically skipped if absent).
  - 1 `dlopen` integration test (`tests/dlopen.rs`): `dlopen`s the built `libtachyon_bridge.so`,
    `dlsym`s `NativeBridgeItf`, checks all 20 function pointers and runs the callbacks end to end
    including namespace APIs, loading a test AArch64 ELF fixture via `loadLibrary`, trampoline
    creation/invocation (Noop executor returns 0), error strings and unload.
  - Doc-tests: none.
- `cargo build --offline --release` — passes.
- C harness (`tests/harness.c`, compiled with gcc 16, `-ldl`): **all ~48 checks pass**
  (run via `tests/run_c_harness.sh`, or compile manually). It repeats the version/layout checks,
  initialize, isCompatibleWith, getAppEnv values, isSupported/isPathSupported, namespace callbacks,
  error path for a missing library, Noop trampoline invocation, fixture load/trampoline/unload and
  double-unload failure.
- Manual real-world check: `examples/try_load.rs` loaded
  `~/.cache/alr/android16-arm64/sysroot/system/lib64/ld-android.so` (real 16 KB-aligned Android 16
  arm64 ELF, GNU_HASH, RELRO, no DT_NEEDED) and resolved its `__loader_*` symbols at base+0x4000.
  Loading full bionic `liblog.so`/`libc.so` currently stops at linker-provided / C++ runtime
  symbols such as `__loader_shared_globals` and `__cxa_guard_acquire` (see gaps).

## Known gaps / unfinished (honest list)

- **Stubs**: `getSignalHandler` always NULL; `preZygoteFork` no-op; `initAnonymousNamespace` returns
  true no-op. No guest signal handling or crash-reporter ucontext translation.
- **Namespaces are bridge-side bookkeeping**, not Android linker namespaces: `createNamespace` /
  `linkNamespaces` / `getExportedNamespace` / `getVendorNamespace` only store paths/sonames used by
  the default ELF loader's `DT_NEEDED` search. `loadLibraryExt` forwards the ns pointer to the
  `Loader` trait; custom loaders decide what to do with it.
- **ELF loader gaps**:
  - `R_AARCH64_TLSDESC` and `R_AARCH64_IRELATIVE` return errors.
  - `STT_GNU_IFUNC` symbols are exported/used as their resolver address without being invoked.
  - No symbol versioning (`.gnu.version`/verneed/verdef ignored); first symbol name match wins.
  - No `DT_PREINIT_ARRAY`, no `DT_FINI_ARRAY`/fini execution on unload, no `DT_RUNPATH`/`RPATH`
    handling beyond directory/namespace/env/default search.
  - No dependency reference counting: unloading a library leaves its `DT_NEEDED` libraries loaded
    (and their maps entries), and dropping a dependency while a dependent is loaded leaves dangling
    pointers (caller must unload dependents first).
  - Mapping uses anonymous pages + copy (not file-backed; no shared page cache); loaded memory is
    never shared between processes. Assumes 4096-byte host page granularity for protection runs
    (segment vaddrs aligned to 16 KB still work).
  - Unresolved strong symbols fail the load; host `dlsym` fallback only finds host-visible symbols.
    Full bionic `libc.so` needs linker-provided symbols (`__loader_shared_globals`, ...) and
    C++/bionic runtime thunks (`__cxa_guard_acquire`, ...), which are Phase 2 work.
  - Missing `DT_NEEDED` is tolerated until an actual symbol reference fails.
  - TLS is metadata only: modids/tp offsets are assigned (starting at TP offset 0, sequential) and
    the initial image is exposed, but no per-thread TLS block/TP register is installed. Cross-module
    TLS relocations use the export's owner modid/offset, but actual TLS runtime support is the
    translator's job. `TPREL` base convention must be matched by the translator.
- **Trampoline gaps**: RWX 64 KiB arenas and `TrampolineCtx` boxes are leaked (never freed);
  replacing the executor does not update already-created trampolines (they capture the `Arc` at
  creation); only SysV integer+XMM argument capture and `rax`/`xmm0` return are supported (enough
  for JNI; no struct returns/stack sret handling); host thunk is x86-64 only, as intended.
- **init_array**: runs inside `loadLibrary`/`loadLibraryExt` via `Executor::run_init`; with the
  default `NoopExecutor` this silently succeeds (no guest code executed). No init function is run
  for a library that fails relocation (the whole load is aborted and unmapped).
- **Build target**: tested only as native host x86-64 Linux (glibc) cdylib via `dlopen`. The crate
  uses only `std` + bionic-compatible libc symbols (`mmap`, `mprotect`, `munmap`, `dlsym`,
  `RTLD_DEFAULT`, Linux MAP/PROT constants), but an Android-target std (e.g.
  `x86_64-linux-android`) is not installed in this environment, so cross-target linking into an
  Android x86-64 system image was not run here.
- `isSupported` / `isPathSupported` are path/ELF-header heuristics (no architecture check of every
  file in a directory path).
- `getError` is thread-local and not cleared on success; pointer invalidated by the next error.
- `initialize` accepts null runtime callbacks (stores `None`); only `arm64`/`arm64-v8a` ISAs are
  accepted (no 32-bit ARM bridge).
- Default `ElfLoader` uses `std::collections::HashMap` for exports/dependency maps (allocation only
  on cold load/resolve paths; thunk hot path does not allocate or lock).

## Build / run

```sh
cd alr/tachyon/bridge
export CARGO_TARGET_DIR=/tmp/tachyon-target-bridge
cargo build --offline                 # -> /tmp/tachyon-target-bridge/debug/libtachyon_bridge.so
cargo test --offline                  # unit + bridge + dlopen tests
cargo build --offline --example mkfixture
/tmp/tachyon-target-bridge/debug/examples/mkfixture /tmp/tachyon-fixture-arm64.so
gcc -O2 -Wall -Wextra tests/harness.c -o /tmp/tachyon-harness -ldl
/tmp/tachyon-harness /tmp/tachyon-target-bridge/debug/libtachyon_bridge.so /tmp/tachyon-fixture-arm64.so
# or: ./tests/run_c_harness.sh
```
