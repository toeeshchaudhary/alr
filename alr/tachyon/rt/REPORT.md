# tachyon-rt — DBT runtime plumbing REPORT

Crate: `/home/toeesh/documents/droidcompat/alr/tachyon/rt` (`tachyon-rt`, edition 2021,
std only, no external crates, libc via hand-written `extern "C"` declarations).

All work is inside this crate. Tested on Linux x86-64 (AMD Ryzen 3 3300X, Arch,
rustc 1.100.1) with `cargo test --offline` and `--release`, using
`CARGO_TARGET_DIR=/tmp/tachyon-target-rt`.

---

## What is implemented

### 1. Executable code cache — `src/codecache.rs`
- `CodeCache::new(capacity)` maps a sparse `memfd_create` file **twice**:
  - RW alias (`PROT_READ|PROT_WRITE`, `MAP_SHARED`) for writing code,
  - RX alias (`PROT_READ|PROT_EXEC`, `MAP_SHARED`) for executing it.
  Neither mapping is simultaneously writable and executable (W^X); stores through
  the RW alias are coherent with fetches through the RX alias. If memfd is
  unavailable it falls back to a single RWX anonymous mapping (`is_dual() == false`).
- Lock-free bump allocator (`CAS` loop, single-writer convention) with arbitrary
  power-of-two alignment (`CodeAlloc { offset, len, rw, rx }`).
- `write`, `write_and_flush`, `rw_ptr`, `rx_ptr`, `offset_of_rx`, `contains_rx`.
- `flush` / `flush_range`: SeqCst fence (x86-64 icache is coherent).
- `reset()` rewinds to 0; `reset_to(offset)` rewinds to a reserved offset
  (used by `Runtime::reset` to keep the trampoline stubs at cache offsets 0..47).
- Bounds-checked writes; clean `Drop` unmaps and closes memfd.

### 2. Block lookup and inline cache — `src/blockmap.rs`
- **`BlockMap`**: power-of-two open-addressed hash table (`keys`/`vals`,
  `AtomicU64`), Fibonacci-style hash of `pc >> 2`.
  - Reads: lock-free `Acquire` loads, bounded probe loop, no allocation/locks.
  - Insert: single-writer; value written before key (`Release`).
  - Remove: clears value then marks tombstone; trailing tombstone collapsed to
    `EMPTY` when the next slot is `EMPTY`. Tombstones are reused on insert.
  - Hard capacity limit = `capacity / 2` live entries (`Err(RtError::Full)`),
    so probe chains stay short and `EMPTY` slots always remain.
- **`InlineCache`**: direct-mapped, 16-byte slots, usable directly from generated
  x86-64 code. ABI/layout:
  - `slot = base + idx * 16`,
    `idx = (((guest_pc >> 12) ^ (guest_pc >> 2)) & mask)`
    (`inline_slot_index(pc, mask)` / `InlineCache::index_of`).
  - `[slot + 0]` = `u64` tag (guest PC; `0` = empty; guest PC 0 cannot be
    cached), `[slot + 8]` = `u64` host RX target. `box` allocation is 16-byte aligned.
  - Single-writer protocol: `tag = 0; target = T; tag = pc` (Release stores).
  - Generated-code reader protocol: load tag; compare PC; load target; **reload
    tag**; compare again; `jmp target` (double tag check makes concurrent
    replacement/invalidation safe without 16-byte atomics).
  - `lookup`, `insert`, `invalidate_page` (scans slots atomically, signal-handler
    safe), `clear`.

### 3. Block registry and page tracking — `src/registry.rs`, `src/runtime.rs`
- **`BlockRegistry`**: pre-allocated `BlockMeta` array (guest PC, host start/end,
  alive flag, intrusive `next_on_page`). Blocks are appended in bump-allocation
  order, so entries are sorted by host start address. `find_host(host_rip)` is a
  lock-free binary search returning `GuestLocation { guest_pc, host_start,
  host_end, offset, block_index, alive }`; usable from a signal handler.
- **`PageTable`**: power-of-two hash table of `PageEntry` keyed by guest page
  number (`addr >> 12`): intrusive list head of blocks on the page plus flags
  (bit 0 = PROT_WRITE stripped by us; bits 4..7 = original `PROT_*` bits).
  Reads lock-free / signal-handler safe; insert/remove single-writer; tombstones
  reused.
- **`Runtime` / `RuntimeCore`** (core is `Box`ed for a stable address):
  - `add_block(guest_pc, x86_code)`:
    1. ensures guest page tracked; queries original protection via
       `/proc/self/maps` (`mem::page_protection`), and if writable `mprotect`s it
       to `orig & !PROT_WRITE` (preserving read/exec), before publishing;
    2. allocates 16-byte-aligned space in the code cache, copies code, flushes;
    3. appends registry meta, inserts `BlockMap`, links page list, inserts
       `InlineCache`; returns `BlockHandle { guest_pc, host_rx, host_rw,
       code_offset, code_len, block_index, guest_page }`.
    Failures (`Unmapped`, `OutOfCache`, `OutOfRegistry`, `Full`) roll back the
    registry push / page protection when applicable.
  - `invalidate_page(page_addr)` / `invalidate_range(addr, len)` (page-granular;
    hook for guest `IC IVAU` / `__clear_cache`): walks the page's block list,
    marks metas dead, removes `BlockMap` entries, clears matching inline-cache
    tags, restores the page's original protection via raw `mprotect` syscall
    (async-signal-safe), and removes the page entry.
  - `reset()`: invalidates all live pages (restores protections), clears tables,
    rewinds cache to just after the trampoline stubs, resets stats.
  - `lookup`, `lookup_inline`, `host_to_guest`, stats snapshot.
  - `Drop` uninstalls signals, restores guest page protections and frees mappings.

### 4. Signal handling — `src/signal.rs`, `src/libc.rs`
- libc struct layouts verified against glibc headers (tests assert exact sizes /
  offsets): `sigaction` 152 / handler@0 / mask@8 / flags@136 / restorer@144,
  `siginfo_t` 128 / `si_addr@16`, `ucontext_t` 968 / `uc_mcontext@40` /
  `uc_sigmask@296`, `mcontext_t` 256 / `gregs@0` / `fpregs@184`, greg indices
  (`REG_RIP=16`, `REG_RSP=15`, `REG_RAX=13`, `REG_R15=7`, `REG_ERR=19`, ...).
- Installs `SIGSEGV`, `SIGBUS`, `SIGILL`, `SIGFPE` with `sigaction` + `SA_SIGINFO`
  (saving previous dispositions); returns `AlreadyInstalled` on double install.
- Handler flow:
  1. On `SIGSEGV` write fault (`siginfo.si_addr` in a page entry with protected
     bit set and x86 error-code write bit set): invalidates all blocks on that
     page (block map, registry `alive=false`, inline cache), raw-`mprotect`s the
     page back to its original protection, records the fault, returns so the
     faulting instruction is retried. No hook call and no allocation/locks in
     this path.
  2. Otherwise builds `FaultContext { signal, fault_addr, host_rip, guest_pc,
     block_start, block_end, host_offset, siginfo, ucontext }` (guest PC resolved
     via the block registry; `guest_pc = u64::MAX` if not in a block) and calls
     the optional `FaultHook`.
     - `FaultContext` exposes `uc()` -> `&mut UContext`, `rip/set_rip/skip`,
       `reg/set_reg`, `set_rax`, etc., so a hook can inspect/modify registers and
       RIP.
     - Hook returns `FAULT_HANDLED` (resume) or `FAULT_FALLBACK` (chain).
  3. Chains to the previously installed handler (calls it with `SA_SIGINFO`
     args if it had that flag, or just `sig`); for `SIG_DFL` restores default
     disposition and returns (instruction re-faults and process dies); `SIG_IGN`
     returns.
- `UContext` accessors for all GPR fields, `rip/rsp/rax/rdi/rsi/rdx/rcx/rbx/rbp/
  r8..r15`, `err()`, `trapno()`, `cr2()`.
- Last-fault record (lock-free seqlock snapshot): `last_fault()` returns
  `FaultSummary { signal, fault_addr, host_rip, guest_pc, has_guest,
  block_start, block_end, host_offset, block_alive, handled_by }`;
  `handled_by` is `HANDLED_BY_PAGE_INVALIDATION` / `HANDLED_BY_HOOK` /
  `HANDLED_BY_FALLBACK`. `clear_last_fault()`.
- Per-runtime atomic stats: blocks added/invalidated, page invalidations, pages
  write-protected/unprotected, total faults, guest write faults, hook faults,
  fallback faults.

### 5. Context pointer convention and trampoline — `src/ctx.rs`, `src/trampoline.rs`
- `ThreadContext` (`#[repr(C, align(64))]`): guest `x0..x30`, `sp`, `pc`, `nzcv`,
  `tpidr_el0`, `fpcr`, `fpsr`, `v0..v31` (32 × 16 bytes), `exit_stub`,
  `guest_pc`, `host_scratch`, reserved. Offsets exported as `CTX_*_OFF`
  constants via `offset_of!` (verified in tests).
- Convention: **r15 = `*mut ThreadContext`** (`CONTEXT_POINTER_REG = 15`), also
  passed as `rdi` to translated blocks; `rsp % 16 == 0` at translated entry and
  exit so SysV `call`s work directly. Block returns by jumping to the address in
  `ctx.exit_stub` with result in `rax` and balanced stack.
- Hand-encoded stubs written into the cache at startup (`ENTER_STUB` 19 bytes,
  `EXIT_STUB` 15 bytes, exported for cross-checking):
  - enter (`extern "C" fn(ctx: *mut ThreadContext, entry_rx: u64) -> u64`):
    saves rbx/rbp/r12..r15, `sub rsp,8`, `mov r15,rdi`, `jmp rsi`;
  - exit: `add rsp,8`, pops those regs, `ret`.
- `Trampoline::call(&mut ctx, entry_rx)` sets `ctx.exit_stub` and calls;
  `enter_raw` allows manual control. Enter/exit stubs are position independent.

### 6. Memory helpers — `src/mem.rs`
- `PAGE_SIZE = 4096`, `page_down/up`, `align_up/align_down`.
- `mmap_anon`, `reserve_fixed(addr, len)` (PROT_NONE, `MAP_FIXED_NOREPLACE`),
  `commit_fixed(addr, len, prot)` (`MAP_FIXED`), `map_fixed_rw(addr, len)`,
  `protect(addr, len, prot)` (alignment checks, len rounded up), `unmap`,
  `page_protection(addr)` and `is_mapped(addr)` via `/proc/self/maps`.
- Errors are `RtError::Os(errno)` / `InvalidAddress`.

---

## Tests and results

`cargo test --offline` and `cargo test --offline --release`:
**19 unit + 10 integration + 1 doctest = 30 passed, 0 failed**, repeated runs in
both debug and release (no warnings, no external deps).

Unit tests (`src/*.rs`):
- `libc::tests::struct_layout_matches_glibc_x86_64` — exact sizes/offsets of
  `sigaction`, `siginfo_t`, `sigaltstack`, `mcontext_t`, `ucontext_t`.
- `mem` tests: page math, anon mmap + mprotect read/exec, fixed reserve/commit/
  map_fixed_rw/unmap, alignment errors.
- `codecache` tests: dual-map RW stores observable via RX alias; alignment,
  exhaustion, `reset`, bounds checks; **executes a hand-written x86 function from
  the code cache** and rewrites it through the RW alias then executes the new code.
- `ctx` tests: context layout offsets and accessors.
- `blockmap` tests: collisions, insert/replace/remove/reinsert (tombstone reuse),
  fill-to-`Full` and replace at full load, insert/remove churn; **concurrent
  readers + single writer** test (3 reader threads, 300 entries, removals while
  readers probe); inline cache layout/offset/stride/hash formula, collision
  overwrite, page invalidation.
- `registry` tests: host RIP binary search (boundaries, offset, dead-but-mapped
  block), capacity; page table insert/find/collision/TOMB/reinsert/iteration/clear.
- `trampoline` tests: hand-written translated block executed via trampoline,
  verifies result, x1 writeback, **r15 equals context pointer**, `ctx.exit_stub`
  set; host callee-saved registers (rbx, rbp, r12..r15) preserved across a block
  that clobbers them and returns via the exit stub.

Integration tests (`tests/runtime.rs`, serialized because signal state/`ACTIVE_RT`
is process-global):
- `block_lookup_host_mapping_and_page_protection` — lookup/inline lookup/host->
  guest mapping, write-protection of guest page, invalidate page/range, re-protect
  on re-translate, reset restores protections and trampoline survives reset.
- `invalidate_range_clear_cache_behavior` — page-granular `__clear_cache` hook,
  only affected page invalidated/unprotected, len 0 no-op.
- `guest_write_triggers_invalidation_and_unprotect` — **real write to a
  write-protected guest page** faults, handler invalidates all blocks on page,
  restores write permission, retried write succeeds; other page unaffected; hook
  not called; stats and last-fault fields checked; protect/fault cycle repeats
  after re-translation.
- `fault_in_translated_block_caught_and_mapped_to_guest_pc` — hand-written
  translated block executed via trampoline loads from NULL; SIGSEGV caught by
  hook, **host RIP mapped back to guest PC/block/offset**, saved ucontext r15
  equals context pointer, hook skips the faulting instruction and sets RAX, block
  then completes; last-fault and stats verified.
- `fault_outside_registry_with_hook_and_ucontext` — write fault on a normal
  `mprotect`ed buffer (not a tracked guest page, not in registry): hook sees
  `has_guest=false`, faulting address/host RIP/ucontext RIP, makes page writable,
  stub completes.
- `sigill_and_sigfpe_hooks` — `ud2` and `div by zero` caught via hooks that skip
  the faulting instruction; last-fault and stats checked.
- `inline_cache_probe_from_generated_code` — a hand-written x86 block runs the
  documented generated-code probe against the `InlineCache` and tail-jumps into
  the target block on a hit; invalidation causes a clean miss; re-translation
  hits again.
- `chains_to_previous_signal_handler` — previous SIGSEGV handler installed
  before the runtime is invoked on an unhandled fault and its ucontext edits
  (skip + RAX) take effect; `handled_by=FALLBACK`.
- `default_fallback_terminates_process_with_sigsegv` — `fork()` child faults with
  no hook; handler chains to SIG_DFL and the child dies with SIGSEGV.
- `add_block_error_cases` — unmapped guest page `Unmapped` (using a high fixed
  address helper to avoid other threads reusing a freed low mmap address),
  registry full, block map full (registry rollback), cache exhausted + error
  rollback restores page protection.

Honesty notes about testing:
- The runtime tests use a global mutex because `ACTIVE_RT`/`last_fault` are
  process-global and there is one active fault-handling runtime per process.
- The unmapped-page test picks a high fixed address and our fixed-map tests use
  high addresses because parallel test threads can otherwise reuse a just-unmapped
  low address from the kernel mmap allocator (this actually caused a flaky test
  before being fixed).
- SIGBUS is installed and routed through the same handler, but no test triggers
  a real SIGBUS (hard to do portably); its path is identical to the generic hook/
  chain path tested with SIGILL/SIGFPE.
- `sigaltstack`/`SA_ONSTACK` is not used/tested (see gaps).
- No performance benchmark is included; hot lookup paths are allocation-free,
  lock-free, and use only atomics/precomputed pointers.

---

## Public API (high level)

```rust
pub use blockmap::{inline_slot_index, BlockMap, InlineCache, InlineSlot};
pub use codecache::{CodeAlloc, CodeCache};
pub use ctx::{current_context, ThreadContext, CONTEXT_POINTER_REG, CTX_*_OFF ...};
pub use registry::{BlockMeta, BlockRegistry, GuestLocation, PageEntry, PageTable};
pub use runtime::{BlockHandle, Runtime, RuntimeConfig, RuntimeCore, Stats,
                  StatsSnapshot, FAULT_HANDLED, FAULT_FALLBACK};
pub use signal::{clear_last_fault, last_fault, FaultContext, FaultHook, FaultSummary,
                 HANDLED_BY_HOOK, HANDLED_BY_PAGE_INVALIDATION, HANDLED_BY_FALLBACK};
pub use trampoline::{Trampoline, ENTER_STUB, EXIT_STUB};
pub enum RtError { Os(i32), OutOfMemory, OutOfCache, OutOfRegistry, PageTableFull,
                   Full, InvalidAlign, InvalidCapacity, InvalidAddress, Unmapped,
                   AlreadyInstalled }
```

Key entry points:
- `Runtime::new(RuntimeConfig)` / `new_default()`, `RuntimeConfig { cache_size,
  blockmap_capacity, registry_capacity, page_table_capacity, inline_capacity }`.
- `Runtime::add_block(guest_pc, &code) -> Result<BlockHandle, RtError>`,
  `lookup(pc) -> Option<u64>`, `lookup_inline(pc)`, `host_to_guest(rip)`,
  `invalidate_page(addr)`, `invalidate_range(addr, len)`, `reset()`,
  `install_signal_handlers()`, `uninstall_signal_handlers()`,
  `set_fault_hook(Option<FaultHook>)`, `stats()`, `last_fault()`,
  `trampoline()`, `inline_cache()`, `blockmap()`, `registry()`, `page_table()`,
  `cache()`.
- `CodeCache::{new, alloc, write, write_and_flush, flush, flush_range, reset,
  reset_to, rw_ptr, rx_ptr, offset_of_rx, contains_rx, is_dual}`.
- `BlockMap::{new, get, insert, remove, clear, len, capacity}`.
- `InlineCache::{new, lookup, insert, invalidate_page, clear, base_addr, mask,
  index_of}` + `InlineSlot { tag, target }`.
- `BlockRegistry::{new, push, rollback_push, get, find_host, reset, len}`,
  `PageTable::{new, find, find_or_insert, for_each_live, clear}`, `PageEntry`.
- `Trampoline::{emit, call, enter_raw, enter_rx, exit_rx}`.
- `FaultHook = extern "C" fn(*mut FaultContext) -> i32`; `FaultContext` fields
  and `uc()/rip/set_rip/skip/reg/set_reg`.
- `mem::{mmap_anon, reserve_fixed, commit_fixed, map_fixed_rw, protect, unmap,
  page_protection, is_mapped, PAGE_SIZE}`; raw `libc` module with constants,
  `SigAction`, `SigInfo`, `UContext`, `SigSet`, `StackT`, `MContext`, externs.

---

## Known gaps / limitations (be aware)

1. **Single-writer translation assumption.** `BlockMap`/`PageTable`/
   `BlockRegistry`/`InlineCache` inserts and removes are single-writer. Lock-free
   readers are safe concurrently with one writer, but two threads translating or
   invalidating at the same time are not supported without external locking.
   In particular, translating a block on a page while another thread writes that
   same guest page (triggering the write-fault invalidation) is racy: the page
   list link and the fault invalidation can interleave. Typical DBT flow
   (translate-then-execute, serialize translation) is fine.
2. **Fixed capacities.** Registry, block map, page table, inline cache and code
   cache are fixed at construction; no resizing/rehash. `BlockMap` allows at most
   `capacity/2` live entries and returns `Full` beyond that. Tombstones are
   reused and trailing tombstones reclaimed, but long-running churn can leave
   tombstones; a `reset` clears everything. `PageTable` can return
   `PageTableFull`.
3. **Page protection tracking is one-shot.** We read `/proc/self/maps` only when
   a page is first tracked. If a guest page already had no `PROT_WRITE` (e.g. RX
   code page), we track it for invalidation but cannot write-protect it; a later
   guest write is a genuine SIGSEGV (falls through to hook/chain). Conversely, if
   a guest `mprotect`s a tracked/untracked code page to writable later, the
   runtime is not notified automatically — the guest `mprotect`/`__clear_cache`
   thunk must call `invalidate_range`/`invalidate_page`. Also `/proc` must be
   available; otherwise `add_block` returns `Unmapped`.
4. **Signal handler specifics.** Only one runtime can be the active signal
   handler per process (`AlreadyInstalled` on second install); other `Runtime`
   instances still work for code cache/lookup but won't receive faults.
   `sigaltstack` is not installed, so faults on an overflowed host stack are not
   handled specially. The default-chain path calls glibc `sigaction` from the
   handler (works in tests, but not strictly async-signal-safe); user
   `FaultHook`s must themselves be signal-safe (no allocation/blocking). Live r15
   is not guaranteed inside a C/Rust hook (compiler may reuse r15); read saved
   `ucontext.r15()` instead. `current_context()` is reliable in translated code.
   Handler assumes the x86 page-fault error-code write bit for write-protect
   faults.
5. **Signal set.** `SIGSEGV`, `SIGBUS`, `SIGILL`, `SIGFPE` are installed as
   requested; `SIGTRAP` is not. A real SIGBUS is not exercised by tests.
6. **Inline cache corner cases.** Guest PC `0` cannot be cached (tag 0 means
   empty); `InlineCache` slot index formula must be kept in sync with generated
   code (`(((pc >> 12) ^ (pc >> 2)) & mask)`, 16-byte stride, tag@0/target@8,
   double tag check reader). If the runtime's inline capacity is changed, the
   emitted mask must change accordingly (tests use 4096 slots / mask 0xFFF for
   the hand-written probe).
7. **W^X scope.** W^X is achieved by dual RW/RX aliases of the whole memfd; each
   alias spans the full cache, not per-page. The code cache never reclaims
   individual blocks; only bump allocation + `reset`. If memfd falls back to RWX
   anonymous mapping, W^X is not enforced (flag `is_dual()` reports this).
8. **Page-granular invalidation.** `invalidate_range` invalidates every block on
   every page touched by the range, not just PCs inside the exact byte range.
   `add_block` aligns host blocks to 16 bytes.
9. **`Runtime::reset` keeps the trampoline stubs** reserved at the start of the
   cache (`trampoline_end`), whereas standalone `CodeCache::reset()` rewinds to
   0 and will overwrite stubs unless re-emitted.
10. **Fault recovery of signals** is via ucontext modification; no guest signal
    frame conversion (host ucontext <-> guest ucontext) is done here — that
    belongs to the bridge/process layer.
