# ALR native translator plan · replacing qemu-aarch64 · 20 December 2026

Status: proposal. Nothing here is built. Estimates assume one lead plus Pi agents on isolated pieces.

## 0. Decision first: what are we replacing?

Today the whole ARM64 Android userspace (Bionic, ART, framework, game) runs under qemu-aarch64. Two costs follow:

1. ART's interpreter and JIT output run through TCG. Measured in plan/runs/qemu-fences: `max` is 2-3x slower than A76 on interpreter dispatch.
2. Every Vulkan call crosses a socket bridge because the guest is ARM and the driver is x86.

A "faster qemu-user" only attacks (1) partly. The bigger win is to **stop translating things that don't need translating**:

| Option | Translates | Fixes ART cost | Fixes Vulkan socket | Effort |
|---|---|---|---|---|
| A. Faster full-process translator | everything | no (still interprets/JITs ARM ART) | no | very high |
| **B. Native bridge** (x86-64 ART + translator only for the app's ARM `.so`) | only app native code | **yes**, ART runs native x86-64 with a real JIT | **yes**, thunk libvulkan/libEGL to host | high |

Plan = **B**. ART's NativeBridge interface (`libnativebridge`, `ro.dalvik.vm.native.bridge`) is the supported hook for exactly this, and it is how Houdini and ndk_translation work. We already ship an x86-64 Android 16 sysroot (`~/.cache/alr/android16`).

## 1. Phase 0 · measure and de-risk (1-2 weeks)

- Profile Torch under current qemu: share of time in ART/Java vs app native `.so`. If native game code is under ~30%, B gives little for this app but still wins on ART; if it is over 70%, translator quality dominates. This sets the order of everything below.
- Check whether an existing translator can be used or studied before writing one: AOSP's `frameworks/libs/binary_translation`, Android-x86's libndk_translation, and Intel libhoudini (proprietary, licensing). Verify availability and license; do not assume. Waydroid ships one of these, so it is proven feasible.
- Spike: x86-64 ART with a stub native bridge that loads an ARM-only APK and fails cleanly. Proves the boot path and the `NativeBridgeCallbacks` plumbing before any translator exists.
- Gate: if an acceptable licensed translator exists, wire it in and skip to Phase 6 for validation. Otherwise continue.

## 2. Phase 1 · bridge skeleton and ABI boundary (3-4 weeks)

- Implement `NativeBridgeItf` (initialize, loadLibrary, getTrampoline, isSupported, getAppEnv, ...). ART calls it for each ARM `.so` the APK ships.
- Run guest code on **host threads**: one translated-code context per Java thread; no separate address-space emulation. Guest pointers = host pointers (identity mapping, 48-bit VA both sides), so JNI `jobject`/`JNIEnv*` pass through with no marshalling of data, only calling-convention switches.
- JNI trampolines both ways: guest `JNIEnv` function table points at thunks that call the real x86 ART functions; Java-to-native calls enter translated code through `getTrampoline`.
- Execution engine v0: a plain **interpreter** for A64 so the whole path works end to end before JIT work. Slow, but it is also the correctness oracle later.

## 3. Phase 2 · libc and graphics thunks (3-4 weeks, overlaps Phase 1)

Translated `.so` files want ARM64 Bionic. Two ways: load ARM64 Bionic into the translated world and forward syscalls, or **thunk libc/libm/liblog/libdl/libEGL/libvulkan to the host x86 versions**. Thunk is faster and is what removes the Vulkan socket.

- Generate thunks from headers (extend `alr/bridges/graphics/vk/generate.py`): marshal args per AAPCS64 -> SysV, convert only structs whose layout differs; Vulkan structs are identical on both ABIs, so most calls are pass-through, and `pNext` chains need only a walk, not copies.
- Struct-layout audit for libc: `stat`, `sigaction`, `jmp_buf`, `pthread_*`, `va_list`, `long double`. Anything not covered falls back to loading real ARM64 Bionic for that library.
- Keep the existing packet bridge as fallback until thunked Vulkan passes the same tests; retain it for Phase 0 comparisons.
- Android loader namespaces: translated libs must resolve through the same linker namespaces as native ones.

## 4. Phase 3 · translator core (8-12 weeks)

Rust crate `alr-dbt`, no LLVM (compile latency), small custom x86-64 emitter.

1. **Decoder** for A64: base ISA, then ARMv8.2 (LSE atomics, fp16, dotprod, crypto where apps probe them). Table-driven; each instruction class gets a decode test generated from the Arm ARM pseudocode where practical.
2. **IR**: small typed three-address IR per basic block, lazy NZCV flags, flag elimination within a block.
3. **Backend**: map hot guest GPRs to host registers, keep the rest in a context struct; linear-scan per block; direct block chaining; inline indirect-branch hash cache (this is what `max` is slow at today); return-address predictor stack.
4. **Memory**: identity-mapped, so `ldr x0,[x1]` is a plain `mov`; faults become SIGSEGV that we translate to guest signals. No software TLB.
5. **Memory ordering**: x86 TSO is stronger than ARM, so loads/stores map directly. `DMB`/`DSB` -> `mfence` where store-load ordering matters; `LDAR/STLR` correct but verify store-load; exclusives (`LDXR/STXR`) via `cmpxchg` loops with the known ABA caveats documented; LSE maps to `lock` ops.
6. **FP/NEON**: SSE2/AVX2 mapping, per-instruction semantic tests. ARM rules differ from x86 (default NaN, FPCR rounding, flush-to-zero, FMA fusing, sticky FPSR). Fast path where identical, helper call where not.
7. **Code coherency**: Android JIT/self-modifying code is rare for native libs but exists (some engines, `mprotect`+`__clear_cache`). Track `IC IVAU`/`__clear_cache` and write-protect-or-invalidate translated pages.

## 5. Phase 4 · process semantics (4-6 weeks)

- Signals: guest handlers run translated; convert host `ucontext` <-> guest `ucontext`. Needed for crash reporters and some engines' use of SIGSEGV.
- Threads/TLS: `TPIDR_EL0` is a context field; `clone`/`pthread_create` thunk starts a new translated context.
- `fork/exec` of ARM children (rare in apps): re-enter through the bridge or refuse with a clear error. State which in docs.
- Syscalls from translated code that bypass libc (some anti-cheat/engines): ARM64 syscall number -> x86-64 table, struct fixups.

## 6. Phase 5 · validation (continuous, starts in Phase 1)

- **Differential testing** against the current qemu-aarch64: random instruction streams per opcode class with random register/memory state, compare all registers, flags and memory after each block. This is the main bug-finding tool; build it before the JIT.
- Interpreter vs JIT lock-step mode in CI.
- Real workloads: CoreMark/Dhrystone first, then NDK sample apps, then Torch. Checksums must match qemu bit-for-bit on integer and FP-strict tests.
- Sanitizer runs on the translator itself (ASan, Miri where feasible).
- No default switch until it beats qemu on the paired benchmark with zero correctness regressions across the corpus.

## 7. Phase 6 · performance work (ongoing)

Order by profile, not guesses: trace formation/superblocks, better register allocation, flag elimination, addressing-mode folding, SIMD lowering, translation cache persistence (keyed by library hash + translator version, same cache-safety rules as NEXT.md item 9), compile threads.

Targets (to be confirmed in Phase 0): integer/ART-heavy work within 1.5x of native x86 for translated code, and ART itself at native speed because it is no longer translated. Torch target stays 60 FPS at p99 under 33 ms.

## 8. Rollout and fallback

- `ALR_DBT=native-bridge|qemu`. qemu remains default until Phase 5 gate passes, then flips; qemu stays as fallback indefinitely (full ARM process emulation is still needed for ARM-only helper binaries and exec of ARM executables).
- Per-app downgrade: if the bridge hits an unimplemented instruction or thunk, log the exact opcode/symbol and fall back to the qemu path for that app, so unsupported cases are visible and not silent crashes.
- Security: the translator runs in the app's process, so it is not a boundary; isolation stays namespace-based as today. Thunked Vulkan inherits the same trusted-APK warning until a validating layer exists.

## 9. Risks, honestly

- A correct, fast AArch64 translator is a multi-month effort even in Rust; FP/NEON corner cases and atomics are where subtle bugs live. Differential testing is non-negotiable.
- Identity mapping assumes guest and host share a 48-bit VA; Android's tagged pointers (MTE/TBI top-byte) need handling in loads/stores.
- Bionic/ART x86-64 vs ARM64 differences may expose app behaviors that only worked on ARM builds (ABI detection, `ro.product.cpu.abilist`); the compatibility corpus must include these.
- If Phase 0 shows Torch is almost all Java/ART time, the cheapest big win is just running x86-64 ART with no translator for the ART part, and the translator can wait.

## 10. Immediate next steps

1. Phase 0 profile of Torch under qemu (split ART vs native `.so`).
2. Check availability/licensing of libndk_translation/AOSP binary_translation/Houdini.
3. Spike: x86-64 ART + stub NativeBridge loading an ARM-only APK.
4. Build the differential-testing harness against qemu-aarch64 before writing any JIT.
