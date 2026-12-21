# fpu work package — report

Owner: fpu. Owned files: `src/fpu.rs`, `Cargo.toml` (added `tachyon-fp` dep),
`tests/diff_fp.rs`, `REPORT-fpu.md`. No other file was modified.

Status: COMPLETE — all scalar-FP `Insn` variants owned by this package are
implemented, and all tests pass in `--release`.

## Implemented (`src/fpu.rs::exec`)

Every variant listed in the task is executed (none are left returning
`Ok(false)`):

- `FpUnary` — `fmov` (reg-reg), `fabs`, `fneg`, `fsqrt`,
  `frintn/p/m/z/a/x/i` (H/S/D)
- `FpBinary` — `fmul`, `fdiv`, `fadd`, `fsub`, `fmax`, `fmin`, `fmaxnm`,
  `fminnm`, `fnmul` (H/S/D). `fnmul` is computed as `fneg(fmul(a,b))`
  (single rounding on the product, then sign flip).
- `FpFma` — `fmadd`, `fmsub`, `fnmadd`, `fnmsub` (H/S/D), with ARM's operand
  sign conventions and single-rounding fused semantics.
- `FpCompare` — `fcmp`/`fcmpe`, register and `#0.0` forms (H/S/D)
- `FpCompareCond` — `fccmp`/`fccmpe`, condition true compares and condition
  false writes the imm4 NZCV (H/S/D)
- `FpSelect` — `fcsel` (H/S/D)
- `FpMovImm` — `fmov <Fd>, #imm8` using VFPExpandImm expansion for H/S/D
- `FpMovGpr` — `fmov` FP<->GP in both directions (H/S/D)
- `FpFromInt` — `scvtf`/`ucvtf` (32/64-bit signed/unsigned), H/S/D
- `FpToInt` — `fcvtns/nu/ps/pu/ms/mu/zs/zu/as/au`, 32/64-bit signed/unsigned,
  H/S/D
- `FpCvt` — all six precision conversions (H<->S, H<->D, S<->D)

Details:

- All arithmetic, compares, float-precision conversions, FRINT and
  non-fixed-point int<->float conversions call `tachyon-fp` helpers, so NaN
  propagation (incl. default-NaN `FPCR.DN`), rounding mode (`FPCR.RMode`),
  flush-to-zero (`FPCR.FZ`/`FZ16`), overflow/underflow behaviour and the
  cumulative IOC/DZC/OFC/UFC/IXC/IDC flags match the fp crate (which is
  validated against the qemu oracle).
- Writes to scalar FP destinations zero the upper bits of `cpu.v[n]` (`put()`).
  Reads truncate to the precision width. Half-precision operations use the low
  16 bits of each vector register.
- GP writes use `Cpu::wx` (W writes zero-extend, XZR for reg 31); GP reads use
  `Cpu::rx` (XZR for reg 31).
- `cpu.fpsr |= flags` for every operation that can raise flags; `cpu.nzcv` is
  replaced with `(nibble & 0xf) << 28` for FCMP/FCMPE/FCCMP/FCCMPE.
- Fixed-point (`frac_bits > 0`) `scvtf/ucvtf` and `fcvtzs/fcvtzu` are
  implemented directly in `fpu.rs` (`scaled_from_int_ft` / `scaled_to_int_ft`):
  `tachyon-fp` does not expose fixed-point helpers, so a small clone of its
  internal soft-float rounding core (`round_pack`, `extract_round`,
  `should_inc`, `unpack`) is used. It reproduces the fp crate's rounding,
  saturation, input/result flush and flag rules (including tiny-before-rounding
  underflow, negative-unsigned IOC, saturation IOC).

## Tests (`tests/diff_fp.rs`)

Run with:
```
export CARGO_TARGET_DIR=/tmp/tw-target-fpu
cargo test --offline --release --test diff_fp
```

All 11 tests pass (0 failures, ~25 s). Full `cargo test --offline --release`
in `tachyon/core` also passes (existing `asm_smoke`, `diff`, `machine` tests
included).

1. `fp_scalar_matches_qemu`: 3000 random `Category::FpScalar` streams (8
   instructions each) from `tachyon-difftest`, interpreter vs qemu, complete
   architectural state (x/sp/nzcv/fpcr/fpsr/v/mem) compared. Zero mismatches.
   (The difftest generator only produces single/double precision, no half.)
2. Directed `check_asm` tests using llvm-mc assembly text, one per op class
   (`arithmetic_add_sub_mul_div`, `sqrt_abs_neg_frint`, `min_max`, `fma`,
   `compare`, `fccmp_fcsel`, `fmov`, `int_to_fp`, `fp_to_int`,
   `fcvt_precision`). For every assembly line they sweep:
   - all four FPCR rounding modes RN/RP/RM/RZ;
   - flush-to-zero and default-NaN combinations (`FZ`/`DN` for S/D;
     `FZ16`/`DN` for H; we also keep the FZ bit set for half so both bits are
     exercised);
   - two operand draws per configuration from precision-specific special-value
     lists: ±0, ±1, ±0.5, min/max subnormal, min normal, max finite, ±inf,
     qNaN, sNaN, negative NaNs, all-ones patterns, and large magnitudes.
   - random garbage in the upper bits of the vector registers and special
     integer values (INT_MIN/MAX, UINT_MAX, etc.) in x0..x3, so scalar-write
     zeroing and int<->FP edge cases are checked.
   - The directed tests also include fixed-point forms (`scvtf/ucvtf ... #fbits`
     and `fcvtzs/fcvtzu ... #fbits`) including extreme scales (`#1`, `#32`,
     `#63`, `#64`), and `fcvtas/fcvtau` on half/single/double.

## Known gaps / honest caveats

- **FPCR.AHP (alternative half-precision, bit 26)** is not modelled (same
  caveat as `tachyon-fp`). All tests use AHP=0.
- **FPCR exception trap enables** (IOE/DZE/OFE/UFE/IXE/IDE) are not modelled:
  helpers only return cumulative FPSR flags; trapping is left to the caller.
  Tests keep trap enables clear so no guest trap occurs.
- The fixed-point rounding clone in `fpu.rs` is a copy of the fp crate's
  internal logic; it is covered by the directed tests above (all rounding
  modes, FZ/DN, extremes, saturation) but has no separate exhaustive vector
  suite like `tachyon-fp`'s own tests.
- `Category::FpScalar` does not generate half-precision instructions; f16
  coverage relies on the directed tests only.
- Performance is not optimized: each instruction dispatches through a type/op
  match to a scalar helper; no fast paths used.
