# What CPU does translated code think it is running on?

ARM64 libraries probe the CPU three ways. Tachyon answers all three with the same, deliberately
conservative, ARM64 view, because anything it advertises it must also execute correctly.

| probe | answer | where |
|---|---|---|
| `getauxval(AT_HWCAP / AT_HWCAP2 / AT_PLATFORM)` | `0x1011fb` / `0` / `"aarch64"` | `nb/src/overrides_abi.rs` (`abi_getauxval`). Without the override the guest saw the *host's* x86 CPUID bits (`0x178bfbff`) read as ARM features. |
| `mrs x, ctr_el0 / midr_el1 / mpidr_el1 / id_aa64pfr0_el1 / id_aa64isar0_el1 / ...` | Cortex-A76-like values consistent with the hwcap | `core/src/interp.rs` (`read_sysreg`); the JIT falls back to the interpreter for `mrs` |
| `dc cvau/cvac/civac`, `ic ivau`, `dsb`, `isb` (what `__clear_cache` runs after writing code) | no-ops / code-cache invalidation | `core/src/interp.rs`, `core/src/jit.rs` |

Advertised hwcap bits: FP, ASIMD, AES, PMULL, SHA1, SHA2, CRC32, ATOMICS (LSE), ASIMDRDM, ASIMDDP, all
differential-tested against qemu-aarch64 (`core/tests/diff_*.rs`, `jit_*.rs`).

Deliberately **not** advertised, even though some instructions may decode: FPHP/ASIMDHP (half-precision
arithmetic), SHA3/SHA512/SM3/SM4, SVE/SVE2, BF16, I8MM, MTE/PAC, the CPUID (mrs emulation) cap. Add a bit
only together with the instructions and a qemu differential test.

Not covered: `/proc/cpuinfo` and `/sys/devices/system/cpu/*/regs/identification/*` still show the host.
Libraries that parse them (cpu_features, XNNPACK/cpuinfo) fall back to scalar code, which is safe.
