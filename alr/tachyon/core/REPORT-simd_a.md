# simd_a — Advanced SIMD (NEON) arithmetic groups

Owner: simd_a.  Owned files changed:
`tachyon/core/src/simd_a.rs`, `tachyon/core/Cargo.toml`
(added `tachyon-fp = { path = "../fp" }`), `tachyon/core/tests/diff_simd_a.rs`,
`tachyon/core/REPORT-simd_a.md`.

## What is implemented

All decoded operations of the following `Insn` variants are handled in
`simd_a::exec()`:

- `SimdThreeSame` — all integer three-same ops: add/sub, mul/mla/mls, bitwise
  and/bit/bif/bic/orr/orn/eor/bsl, cmpeq/cmgt/cmge/cmhi/cmhs/cmtst, shl/ushl/
  srshl/urshl, sqshl/uqshl/sqrshl/uqrshl, max/min, abd/aba, shadd/uhadd/
  shsub/uhsub/srhadd/urhadd, sqadd/uqadd/sqsub/uqsub, pairwise max/min/add
  (`smaxp/umaxp/sminp/uminp/addp`), `pmul`, `sqdmulh/sqrdmulh`,
  `sqrdmlah/sqrdmlsh`; scalar AdvSIMD forms included.
- `SimdThreeSameFp` — fadd/fsub/fmul/fdiv/fmla/fmls/fmax/fmin/fmaxnm/fminnm/
  faddp/fabd/fmaxp/fminp/fmaxnmp/fminnmp/fcmeq/fcmge/fcmgt/facge/facgt/
  frecps/frsqrts/fmulx, scalar D/S/H forms where encodable, plus the FP16
  `sqrdmlah/sqrdmlsh` slot.
- `SimdTwoReg` — rev64/rev32/rev16/rbit/cnt/mvn, clz/cls, abs/neg, sqabs/sqneg,
  suqadd/usqadd, compare-to-zero, saddlp/uaddlp/sadalp/uadalp,
  xtn/sqxtn/uqxtn/sqxtun (normal and `2` forms), shll; scalar forms included.
- `SimdFpTwoReg` — fabs/fneg/fsqrt/frecpe/frsqrte/urecpe/ursqrte, frintn/p/m/
  z/a/x/i, fcvtns/nu/ps/pu/ms/mu/zs/zu/as/au, scvtf/ucvtf, compare-to-zero,
  frecpx (scalar and vector).
- `SimdFpConvert` — fcvtn/fcvtn2, fcvtl/fcvtl2, fcvtxn/fcvtxn2 (round-to-odd)
  and scalar fcvtxn.
- `SimdThreeDiff` — saddl/uaddl/ssubl/usubl, saddw/uaddw/ssubw/usubw,
  addhn/raddhn/subhn/rsubhn, sabal/uabal/sabdl/uabdl, smlal/umlal/smlsl/umlsl,
  smull/umull, sqdmlal/sqdmlsl/sqdmull (QC saturation).
- `SimdShiftImm` and `SimdScalarShiftImm` — sshr/ushr/ssra/usra/srshr/urshr/
  srsra/ursra/sri/shl/sli, sqshl/uqshl/sqshlu, shrn/rshrn/sqshrn/sqrshrn/
  uqshrn/uqrshrn/sqshrun/sqrshrun, sshll/ushll, and fixed-point scvtf/ucvtf/
  fcvtzs/fcvtzu with `#fbits`.
- `SimdAcross` / `SimdAcrossFp` — addv, smaxv/umaxv/sminv/uminv, saddlv/
  uaddlv, fmaxv/fminv/fmaxnmv/fminnmv.
- `SimdScalarAddp` — `addp d0, v1.2d`.
- `SimdScalarPair` — faddp/fmaxp/fminp/fmaxnmp/fminnmp for H/S/D.
- `SimdByElement` — all FP by-element ops (fmla/fmls/fmul/fmulx scalar and
  vector), integer mla/mls/mul, long smlal/umlal/smlsl/umlsl/smull/umull,
  saturating doubling sqdmlal/sqdmlsl/sqdmull, sqdmulh/sqrdmulh/sqrdmlah/
  sqrdmlsh (scalar and vector), sdot/udot by element.
- `SimdDot` — sdot/udot 2S/4S.
- `SimdPmull` — pmull/pmull2 8-bit and 64-bit polynomial multiply.

No operation in these variants is left returning `Ok(false)`; every
sub-operation of the decoded variants above is implemented.

## Implementation notes

- Floating-point lane semantics call `tachyon-fp` scalar helpers with the
  guest `FPCR` (`RMode`, `FZ`, `FZ16`, `DN`), and all returned exception bits
  are ORed into `FPSR`.  Integer saturating operations set `FPSR.QC`.
- NEON FP comparisons differ from scalar FP comparisons: `FCMEQ` raises IOC
  only for SNaN, while `FCMGE/FCMGT/FACGE/FACGT` and compare-to-zero forms
  raise IOC for any NaN (verified against qemu).
- `FMULX` follows ARM: normal multiply except `±0 * ±inf` yields `±2.0`;
  NaN propagation matches a normal multiply.
- Scalar AdvSIMD instructions zero all bits above the scalar element in the
  destination vector register (verified against qemu).
- Vector register-shift amounts (`SSHL/USHL/SRSHL/URSHL/SQSHL/UQSHL/SQRSHL/
  UQRSHL`) use the low 8 bits of each shift lane as a signed value.
- `URECPE`/`URSQRTE` use the ARM estimate tables (copied locally as `TREC`,
  `TA`, `TB` because `tachyon-fp`'s tables are crate-private).  Verified
  exhaustively against qemu for all 256/128 table entries and on random words.
- `FRECPX` implements the architectural exponent-flip formula including
  zero/subnormal/infinity cases and IDC on FZ-flushed S/D subnormals.
- Fixed-point `SCVTF/UCVTF/FCVTZS/FCVTZU` with immediate `#fbits` are
  implemented with local raw-format rounding helpers matching ARM saturation,
  FZ/DN, rounding-mode overflow selection and tiny/inexact flags; they were
  tested across H/S/D with edge shifts (including `#fbits = element width`).
- No `unsafe` was added.

## Tests

`cargo test --offline --release --test diff_simd_a` (must be run with qemu
available; in this sandbox `TACHYON_QEMU` pointed to a static qemu-aarch64
outside the forbidden cache paths).

Result: **20 tests passed, 0 failed, 0 mismatches** against qemu.

Coverage:
- Every instruction/operation listed above, across all legal arrangements
  (8b/16b/4h/8h/2s/4s/2d, scalar B/H/S/D) via `check_asm` with randomized
  full CPU states (random `FPCR` modes/FZ/DN and biased NaN/inf/denormal
  vector lanes).
- Additional stress tests with higher case counts for FP/fixed conversions,
  by-element operations, `URECPE/URSQRTE` random words and fixed-point edge
  shifts.
- A custom `FPCR` test exercising `FZ16` (bit 19) and `DN` explicitly.
- `neon_streams_filtered`: 250 random streams from
  `tachyon_difftest::gen::Category::Neon` (length 10), filtered to the
  instruction variants owned by this module (1609 instructions total),
  compared against qemu: 0 mismatches.  The unfiltered `Category::Neon`
  generator also emits `MOVI`, `DUP`, `EXT`, `ZIP/UZP/TRN`, which belong to
  `simd_b` (still a stub in this isolated working copy), hence the filter.

## Honest gaps / caveats

- Unfiltered `Category::Neon` streams were not run end-to-end here because
  non-owned `SimdModifiedImm`/`SimdCopy`/`SimdExt`/`SimdPermute` decode to
  `simd_a`'s sibling module `simd_b`, which is unimplemented in this
  working copy.  The filtered stream test covers all instructions from this
  work package and matched qemu in every case.
- `tachyon-fp`'s internal tables are crate-private, so the ARM estimate
  tables are duplicated locally in `simd_a.rs`; they are verified against
  qemu by the tests.
- `SimdFpConvert`/fixed-point flag behavior was exercised with randomized
  qemu differential tests, including FZ/DN/FZ16 and all rounding modes; no
  mismatches remain in the tested space.
