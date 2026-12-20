# tachyon-fp — report

ARMv8 floating-point and differing-NEON semantics, implemented as `std`-only,
allocation-free Rust helpers for the Tachyon translator.  There are no external
dependencies; `cargo build --offline` and `cargo test --offline` work in this
crate alone.

## Public API

All scalar helpers take/return **raw bit patterns** (not Rust `f32`/`f64`
values), a `Fpcr`, and return `FpResult<T> { value, flags }` where `flags` is
the set of cumulative FPSR bits to OR into the architectural FPSR.

### Core types (`src/lib.rs`)

- `Fpcr(u32)` — raw FPCR word with `from_bits`, `bits`, `rmode`, `fz`, `dn`,
  `ahp`, `fz16`, `new(rmode, fz, dn, ahp, fz16)`, `with_*` builders, and
  `Fpcr::DEFAULT` (RN, no flush, IEEE NaN, AHP=0).
- `Fpsr(u32)` — FPSR accumulation helper with constants `IOC`, `DZC`, `OFC`,
  `UFC`, `IXC`, `IDC`, `QC`; `apply(FpResult<T>)` returns the value and ORs the
  flags.
- `FpResult<T>` — `#[repr(C)] { value: T, flags: u32 }`.
- `RMode` — `RN`, `RP`, `RM`, `RZ`, and `RA` (ties away, used by
  FCVTAS/AU and FRINTA; not an FPCR encoding).

### Scalar arithmetic (`src/scalar.rs`, `src/soft.rs`)

For each suffix `f16` (`u16`), `f32` (`u32`), `f64` (`u64`):

`fadd_*`, `fsub_*`, `fmul_*`, `fdiv_*`, `fsqrt_*`,
`fmadd_*`, `fmsub_*`, `fnmadd_*`, `fnmsub_*`,
`fmax_*`, `fmin_*`, `fmaxnm_*`, `fminnm_*`,
`fabs_*`, `fneg_*`.

Semantics implemented against the Arm ARM:
- exact IEEE rounding for all four FPCR.RMode settings;
- default-NaN (`FPCR.DN`) and `FPCR.FZ` / `FPCR.FZ16` flush-to-zero;
- NaN propagation: first SNaN in architectural order is quieted with IOC,
  otherwise first QNaN; FMA family uses priority addend > op1 > op2 and checks
  SNaN before `0*inf` invalid (so `0*inf + QNaN` returns default NaN + IOC,
  while SNaN takes precedence);
- FMA variants use ARM's operand sign flips: `FMADD = a*b+c`,
  `FMSUB = (-a)*b+c`, `FNMADD = (-a)*b+(-c)`, `FNMSUB = a*b+(-c)`;
- FMIN/FMAX propagate any NaN; FMINNM/FMAXNM ignore a single QNaN, but SNaN
  still propagates quieted and sets IOC; signed-zero ordering is ARM's
  (`FMAX(+0,-0)=+0`, `FMIN(+0,-0)=-0`);
- exact-zero sign rules (RM gives −0 for cancellation, otherwise +0, except
  same-sign zeros);
- cumulative flags IOC/DZC/OFC/UFC/IXC/IDC on every operation (including
  input-denormal IDC when an FZ-flushed input is encountered, even if another
  operand is NaN);
- overflow result selection by rounding mode (RN/RP → ±inf, RM/RZ → ±max
  finite as appropriate);
- underflow uses Arm's before-rounding tiny detection (tiny + inexact sets
  UFC|IXC; an FZ-flushed result sets UFC only, matching the oracle).

### Compare (`src/compare.rs`)

For each suffix `f16/f32/f64`:

`fcmp_*`, `fcmpe_*`, `fcmp_zero_*`, `fcmpe_zero_*`,
`fccmp_*(a,b,cond,else_nzcv,fpcr)`, `fccmpe_*`.

Return value is the ARM NZCV nibble (`bit3=N, bit2=Z, bit1=C, bit0=V`), or use
the exported constants `NZCV_EQUAL=0b0110`, `NZCV_LESS=0b1000`,
`NZCV_GREATER=0b0010`, `NZCV_UNORDERED=0b0011`.  FCMP raises IOC only for
SNaN; FCMPE raises IOC for any NaN.  FCCMP/E leave flags untouched when the
condition is false.

### Conversions (`src/convert.rs`)

- Float widths: `fcvt_f16_to_f32`, `fcvt_f32_to_f16`, `fcvt_f16_to_f64`,
  `fcvt_f64_to_f16`, `fcvt_f32_to_f64`, `fcvt_f64_to_f32`.
- Float → int (rounding mode passed explicitly; ARM fixed-mode instructions
  use the corresponding `RMode`):
  `fcvt_f16_to_i32_s`, `fcvt_f16_to_u32`, `fcvt_f16_to_i64_s`,
  `fcvt_f16_to_u64`, and the same four for `f32` and `f64`.
  Saturation, NaN→0+IOC, infinities, fractional inexactness, and unsigned
  negative-result IOC behavior match the oracle.
- Int → float (uses FPCR.RMode):
  `scvtf_i32_f16`, `ucvtf_u32_f16`, `scvtf_i64_f16`, `ucvtf_u64_f16`, and
  the same four for `f32`/`f64`.
- FRINT: `frintn_*`, `frintp_*`, `frintm_*`, `frintz_*`, `frinta_*`,
  `frintx_*` (sets IXC when inexact), `frinti_*` (no IXC).  NaN handling sets
  IOC for SNaN, preserves QNaN payload, DN gives default NaN.
- Float NaN payload conversion is MSB-aligned with truncation/zero-extension
  into the destination fraction (e.g. `f32 0x7fe00000 -> f16 0x7f00`).

### Estimates and steps (`src/estimate.rs`)

`frecpe_*`, `frsqrte_*`, `frecps_*`, `frsqrts_*` for `f16/f32/f64`.

FRECPE/FRSQRTE use the exact Arm table semantics (the 256-entry reciprocal
table and the two 128-entry rsqrt tables), including exponent parity selection,
subnormal output handling, overflow rounding-mode selection, signed-zero/inf
special cases, DZC on zero inputs, FRECPE result flush with FZ/FZ16, and NaN
processing including DN.

FRECPS/FRSQRTS implement the fused step operations:
- FRECPS = fused `2 - a*b`; FRSQRTS = fused `(3 - a*b)/2` with one rounding
  (the /2 is applied before the single `round_pack`, avoiding double rounding);
- zero/infinity special cases avoid `0*inf` invalid (result 2.0 / 1.5 or signed
  infinity), NaN propagation negates operand `a` before processing, and SNaN /
  DN / FZ behavior follows the oracle.

### Fast-path predicates (`src/fastpath.rs`)

For `f32` and `f64`:
`sse_same_add_*`, `sse_same_sub_*`, `sse_same_mul_*`, `sse_same_div_*`,
`sse_same_sqrt_*`, `sse_same_fma_*`, `sse_same_fmin_*`, `sse_same_fmax_*`,
`sse_same_fminnm_*`, `sse_same_fmaxnm_*`, `sse_same_fcmp_*`,
`sse_same_frint_*`, plus `sse_same_widen_f32_to_f64` and
`sse_same_narrow_f64_to_f32`.  These return true only when the plain default
x86 SSE result value is guaranteed bit-identical (RN, FZ off, no NaN, no
invalid-result case; min/max also excludes differing signed zeros).  For f16
all arithmetic predicates return false (plain SSE has no f16 arithmetic).

**Caveat:** predicates cover result values only.  They do not imply the x86
instruction raised no exception flags.  The translator should still update
FPSR (or use the helper) when guest FPSR is observable.  FMA predicates assume a
truly fused x86 FMA instruction (`vfmadd*`), not a separate mul+add.

### NEON helpers (`src/neon.rs`)

Saturating arithmetic returning `FpResult` with `Fpsr::QC` on saturation:
- `sqadd_s8/16/32/64`, `uqadd_u8/16/32/64`,
  `sqsub_s8/16/32/64`, `uqsub_u8/16/32/64`;
- `sqneg_s8/16/32/64`, `sqabs_s8/16/32/64`;
- narrowing: `sqxtn_s16_to_s8`, `sqxtn_s32_to_s16`, `sqxtn_s64_to_s32`,
  `uqxtn_u16_to_u8`, `uqxtn_u32_to_u16`, `uqxtn_u64_to_u32`,
  `sqxtun_s16_to_u8`, `sqxtun_s32_to_u16`, `sqxtun_s64_to_u32`;
- doubling multiply: `sqdmulh_s16/s32`, `sqrdmulh_s16/s32`,
  `sqrdmlah_s16/s32`, `sqrdmlsh_s16/s32` (SQRDMLSH rounds the negated product,
  matching ARM tie behavior).

TBL/TBX: `tbl_byte`, `tbx_byte`, slice forms `tbl`/`tbx`, fixed forms
`tbl16`/`tbx16`.  Table length is the slice length (16/32/48/64 bytes);
out-of-range indices give 0 for TBL and leave the destination byte for TBX.

Polynomial: `pmul_u8` (low 8 bits), `pmull_u8` (8×8→16), `pmull_u64` (64×64→128).

## Tests and results

All tests pass in debug and release:

```
cargo test --offline
cargo test --offline --release
```

Test coverage:

- `tests/api_unit.rs` (10 tests): FPCR/FPSR layout, NaN priority/default NaN,
  FMA true fusion, rounding modes/overflow, conversion saturation, estimate
  constants, TBL/TBX, polynomial multiply, SQRDMULH/SQRDMLSH, FCCMP, FRINT,
  signed-zero min/max, plus exhaustive 8-bit signed/unsigned saturating
  add/sub over all 65,536 operand pairs and exhaustive 8-bit SQNEG/SQABS.
- `tests/vectors.rs`: **83,214** scalar oracle vectors (`scalar.vec`) and
  **76,768** targeted stress vectors (`stress.vec`), all compared against the
  static `qemu-aarch64` 11.1.4 oracle (result bits, FPSR flags, NZCV nibble).
  Covers f16/f32/f64 arithmetic, FMA variants, min/max/nm, compares, all
  FRINT modes, all float-width conversions, float↔int conversions in all
  rounding/signedness/width combinations, int→float, estimates/steps, random
  and correlated-exponent operands, overflow/underflow boundaries, rounding
  ties, NaN/SNaN/inf/zero payloads, all FPCR rounding modes, DN, FZ, FZ16.
- `tests/f16_exhaustive.rs`: **50 binary files × 65,536 = 3,276,800 values**
  exhaustively checked against qemu for all f16 bit patterns:
  - unary exhaustive with fpcr=0: fsqrt, frintn/p/m/z/a/x/i, frecpe, frsqrte,
    fcmp_zero, fcmpe_zero;
  - binary sweeps over every f16 `a` with b=1.0 (and FMA c=2.0): add, sub,
    mul, div, max/min/nm, fcmp/fcmpe, frecps/frsqrts, fmadd/fmsub/fnmadd/fnmsub;
  - FZ16 exhaustive for add/mul/sqrt; b=NaN/DN exhaustive for add/max/maxnm;
  - exhaustive f16→f32/f64 and f16→int (i32/u32 selected modes, i64/u64).
- `tests/neon_vectors.rs`: **18,900** vector-oracle cases over random and edge
  data for saturating add/sub/neg/abs at 8/16/32/64 bits, narrowing ops,
  SQDMULH/SQRDMULH, SQRDMLAH/SQRDMLSH, TBL/TBX with 1–4 table registers,
  PMUL, PMULL 8×8 and 64×64, comparing full 128-bit result and QC flag.
- `tests/fastpath.rs`: soundness fuzzing of all SSE predicates (200k random
  f32 and 200k random f64 iterations, 100k compare/rint iterations); every
  accepted predicate case is compared against host native IEEE ops / SSE
  min-max semantics; unsafe cases are asserted rejected.

The vectors were generated against the static qemu-aarch64 11.1.4 in
`~/.cache/alr/qemu` using an AArch64 raw-instruction oracle (`tools/oracle.c`,
`tools/oracle_vec.c`).  Vector files are checked in, so running tests does not
need qemu.  To regenerate, rebuild the oracle binaries into `scratch/oracle`
and `scratch/oracle_vec` with `~/.cache/alr/qemu/cross/arm64-clang` and run the
scripts under `tools/`.

## Known gaps / honest caveats

- **FPCR.AHP (alternative half-precision, bit 26)** is parsed/preserved in
  `Fpcr` but its alternative half format semantics are **not implemented**;
  half-precision operations behave as AHP=0.  (Vectors all use AHP=0.)
- **FPCR exception trap enables** (IOE/DZE/OFE/UFE/IXE/IDE) are not modelled;
  helpers only return the cumulative FPSR flags.  Trapping is left to the
  translator.
- **Armv8.5 FRINT32X/Z, FRINT64X/Z** and BFCVT (bfloat16) are not implemented.
- Half-precision conversion/flush behavior was matched to the qemu 11.1.4
  oracle: f16 arithmetic uses FZ16 without raising IDC on input flush; f16
  FCVT conversions (f16↔f32/f64/f16↔int) do not flush half operands/results
  (f32/f64 conversions use FZ and set IDC).  f16→int conversions use FZ16
  without IDC.
- NEON coverage is the requested/differing subset above plus a few close
  relatives (SQNEG/SQABS/SQDMULH/SQRDMLAH/SQRDMLSH/SQXTN/SQXTUN).  Saturating
  shifts (`SQSHL/UQSHL/SQRSHL/UQRSHL`), long accumulate variants
  (`SQDMLAL/SQDMLSL`), `SQDMULL`, etc. are not provided; the translator can add
  them or fall back.
- Rare Armv8.2 FP16 `FPCR.AHP` interactions, NaN payload behavior beyond
  tested cases, and f16 `FRECPE` overflow with all negative-sign/rounding-mode
  combinations are exercised by vectors but not formally proven.
- Fast-path predicates do **not** certify FPSR flag cleanliness (see above).
- No hardware-specific SIMD intrinsics are used, so the crate has no runtime
  CPU feature dependency and no dynamic dispatch; the trade-off is that f16
  vector arithmetic is lane-wise helpers rather than host vector instructions.
