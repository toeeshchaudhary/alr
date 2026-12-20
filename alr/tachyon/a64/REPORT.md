# tachyon-a64 — A64 decoder (TACHYON)

Crate: `/home/toeesh/documents/droidcompat/alr/tachyon/a64` (`tachyon-a64`).
`std`-only in tests, `no_std` + `alloc` in normal builds
(`#![cfg_attr(not(test), no_std)]`), no external crates, `#![forbid(unsafe_code)]`,
no heap allocation in the decode path. `Cargo.toml` has no dependencies;
builds/tests run with `cargo --offline`.

## Public API summary

```rust
pub fn decode(word: u32) -> Insn;                  // never panics
pub fn decode_logical_imm(n: bool, imms: u8, immr: u8, sf: bool) -> Option<u64>;
pub fn logical_imm_raw(word: u32) -> (bool, u8, u8); // (N, immr, imms)

pub enum Insn { /* ~115 variants, all Copy, no heap */ }
impl core::fmt::Display for Insn     // debug disassembly
```

`Insn` is `Copy + PartialEq + Eq + Debug + Hash`, **16 bytes**
(`size_of::<Insn>() == 16`, `size_of::<Option<Insn>>() == 16`).

Supporting public operand types (all `Copy`, documented in `src/lib.rs`):

- Registers: `pub type Reg = u8`, `REG31`, `LR`. Register 31 is stored raw;
  the variant docs say whether it means `SP` or `ZR`.
- `Cond`, `ShiftKind`, `ExtendKind`, `LogicalOp`, `SelectOp`, `Dp2Op`,
  `Dp1Op`, `MoveWideOp`, `BitfieldOp`, `RegBranchKind`
- `MemSize` (`B/H/W/X/Q`), `MemKind` (`Store/Load/LoadS32/LoadS64/Prefetch`),
  `AddrMode` (`Offset/PreIndex/PostIndex/Unscaled/NonTemporal/Unprivileged`)
- `AtomicOp`, `BarrierKind`, `ExceptionKind`, `SysReg` (16-bit packed
  `op0:op1:CRn:CRm:op2`, with constants `NZCV`, `FPCR`, `FPSR`, `TPIDR_EL0`,
  `TPIDRRO_EL0`, `TPIDR_EL1`, `SP_EL0`, `CNTVCT_EL0`, `CNTFRQ_EL0`,
  `MIDR_EL1`, `CTR_EL0`, `DCZID_EL0` and accessors/`name()`)
- Scalar FP: `FpType` (`S/D/H`), `FpRound` (`N/P/M/Z/A`), `FpUnaryOp`,
  `FpBinaryOp`, `FpFmaOp`
- SIMD: `Arrangement`, `ElemSize`, `SimdThreeOp`, `SimdThreeFpOp`,
  `SimdThreeDiffOp`, `SimdTwoOp`, `SimdFpTwoOp`, `SimdFpCvtOp`,
  `SimdShiftOp`, `SimdAcrossOp`, `SimdAcrossFpOp`, `SimdScalarPairOp`,
  `SimdCopyOp`, `SimdPermuteOp`, `SimdByElementOp`, `CryptoOp`
- Crypto: `AesOp`, `ShaOp` (SHA1/SHA256), `CryptoOp` (SHA512/SHA3/SM3/SM4)

Follow-up additions to the public enum (all additive except one new field):

- `Insn::Udf { imm: u16 }` — `UDF #imm16` in the `0x0000` group.
- `Insn::SimdScalarDup { elem, index, rn, rd }` — scalar `DUP (element)` /
  scalar `MOV <Vd>, Vn.<T>[idx]`.
- `Insn::SimdFmovHigh { to_gpr, rn, rd }` — `FMOV Vd.D[1], Xn` /
  `FMOV Xd, Vn.D[1]`.
- `Insn::SimdFpConvert` gained a `scalar: bool` field (scalar `FCVTXN`).

Every `Insn` variant has a doc comment with its operand/field semantics and
the raw encoding layout where useful. Aliases decode to their underlying
instruction (e.g. `MOV` → `LogicalShifted`/`MoveWide`, `MUL` → `Madd` with
`ra=31`, `LSL` → `Ubfm`, `CMP` → `AddSubImm`/`AddSubShifted` with
`set_flags=true`). `Display` prints canonical forms for most of these.

`Display` is intended for debugging/tests; it allocates small `String`s for
some memory operand tails (`alloc::string::String`). The decoder itself
performs no allocation.

## What is implemented

All of the following is decoded with operand fields (not just mnemonics).

### Base integer ISA
- Data processing immediate:
  - `ADD/ADDS/SUB/SUBS` (immediate, SP/shift-12 forms; reserved `sh=1x`
    rejected), `AND/ORR/EOR/ANDS` (immediate, Arm `DecodeBitMasks` via
    `decode_logical_imm`, reserved encodings rejected)
  - `MOVN/MOVZ/MOVK` (move wide; `opc=01` and `sf=0 hw>=2` rejected)
  - `SBFM/BFM/UBFM` (`N!=sf`, `opc=11`, and `sf=0 immr/imms>=32` rejected)
    and `EXTR`
  - `ADR`/`ADRP`
- Data processing register:
  - Logical shifted (`AND/BIC/ORR/ORN/EOR/EON/ANDS/BICS`)
  - `ADD/ADDS/SUB/SUBS` shifted (ROR rejected; 32-bit imm6>=32 rejected) and
    extended (`opt!=0`, `imm3>4` rejected)
  - `ADC/ADCS/SBC/SBCS`, `CCMP/CCMN` (register/immediate; fixed bit29=1),
    `CSEL/CSINC/CSINV/CSNEG`
  - `UDIV/SDIV`, `LSLV/LSRV/ASRV/RORV`, all 8 `CRC32*` (with the required
    `sf` pairing: B/H/W/CB/CH/CW sf=0, X/CX sf=1)
  - `RBIT/REV16/REV32/REV64/CLZ/CLS` (REV64 opcode 3 requires sf=1)
  - `MADD/MSUB` (`u=0` required), `SMADDL/UMADDL/SMSUBL/UMSUBL`,
    `SMULH/UMULH` (Ra/bit15 fixed `011111`)
- Branches/PC: `B`, `BL`, `B.cond`, `CBZ/CBNZ`, `TBZ/TBNZ`, `BR/BLR/RET`,
  `ERET`
- Loads/stores (integer): all single-register forms, `PRFM`/`PRFUM`
  (unscaled/offset only; pre/post/unprivileged rejected), pairs
  (`LDP/STP/LDNP/STNP/LDPSW`; LDPSW rejects non-temporal mode), exclusives
  with SBO validation (`LDXR/LDAXR/STXR/STLXR` Rt2=31 and Rs=31 on loads;
  pairs; RCpc), acquire/release (`LDAR/STLR/LDLAR/STLLR` Rs=Rt2=31), LSE
  atomics `LDADD/LDCLR/LDEOR/LDSET/LDSMAX/LDSMIN/LDUMAX/LDUMIN/SWP`,
  `CAS/CASA/CASL/CASAL`, `CASP*` (Rt2=31, pair regs even), `LDAPR*`
- System: `MRS`/`MSR (register)`, `MSR (immediate)` PSTATE, `SYS`, barriers
  (`DMB/DSB/ISB/CLREX/SB`; unmatched 0xD5033 encodings fall through to
  system-register decode), `SVC/HVC/SMC/BRK/HLT`, hints/HINT space
- Exceptions including `UDF` in the `0x0000` group

### Scalar floating point
- FP 1/2/3-source, `FMOV` immediate, `FMOV` general (including high-half
  `Vd.D[1]` transfers), `FCMP/FCMPE` (low bits fixed, zero-compare Rm=0),
  `FCCMP/FCCMPE`, `FCSEL`
- Integer ↔ FP conversions, fixed-point forms (32-bit operand scale >= 32),
  precision conversions, FP16 scalar forms
- Scalar-FP top-bit/sf constraints applied (`S` requires sf=0, `D` requires
  sf=1 for 32/64-bit transfers; H allows either)

### Advanced SIMD (NEON)
- Vector 3-same integer/FP/FP16 (size restrictions: D only in Q=1 for the
  ops that encode D, `SQDMULH/SQRDMULH` H/S only, `PMUL` B only, FP D Q=1);
  vector 3-different (D sources rejected, `SQDML*` H/S only, PMULL 8-bit/64-bit)
- Vector 2-register misc + FP + FP16 (`CLZ/CLS/SADDLP/XTN/SHLL/...` D
  restrictions, vector FRECPX/URECPE/URSQRTE HP restrictions)
- Across-lanes reductions (32-bit reductions require Q=1; FP reductions H
  U=0 and S U=1/Q=1; `FMAXNMV/FMINNMV/FMAXV/FMINV` H and S)
- Shift by immediate + modified immediate (scalar/vector allowed element
  sizes and scalar opcode subsets; cmode/o2/op validation; reserved forms
  rejected)
- Copy (`DUP` element/general, `INS` general/element, `UMOV/SMOV`) with
  Q/lane-range/imm4-reserved-bit checks, plus scalar `DUP (element)`
- `EXT` (size/Q/imm4 rules), `TBL/TBX` (fixed bits), `UZP/ZIP/TRN`
  (D requires Q=1), modified immediates
- By-element ops (correct Vm/index packing: H uses 4-bit Vm + M index bit;
  S/D/dot use 5-bit Vm; D only FP-by-element and Q=1 + L=0; index/imm4
  constraints), `SDOT/UDOT`
- SIMD load/store multiple/single structures (`LD1..LD4`/`ST1..ST4`,
  lane loads/stores, `LD1R..LD4R`; bit31, bit21, Rm-when-no-post, 1D
  arrangement, store-replicate and replicate S-bit reserved encodings
  rejected)
- FP/SIMD `LDR/STR` and pairs (`S/D/Q`); FP unprivileged forms rejected
- Crypto/CRC: AES, SHA1/SHA256, PMULL, SHA512/SHA3 (EOR3/RAX1/XAR/BCAX),
  SM3/SM4, dot-product, CRC32 (SM3TT bit14=0, SHA512SU0/SM4E Rm=0)

## Differential validation against LLVM (`llvm_crosscheck.py`)

Tool: `python3 tools/llvm_crosscheck.py [N] [seed]` from the crate directory.
It compares `decode` (via `examples/dump.rs`) against `llvm-mc`.
- MISSING is judged against the target feature set:
  `+v8.2a,+aes,+sha2,+crc,+lse,+rdm,+fp16,+fullfp16,+dotprod,+neon,+fp-armv8`.
- OVER-ACCEPT is judged against LLVM `+all`; a word that is valid under the
  v8.2 feature set is not counted as over-accept even if `+all` reinterprets
  it as a newer alias with a "potentially undefined" warning (e.g. some MSR
  immediate/register CRm fields that `+all` canonicalises to CFINV/XAFLAG/
  AXFLAG). Truly reserved/non-canonical encodings (e.g. SMULH nonzero Ra,
  LDXR SBO, FCMP fixed bits) are still rejected and are not in v8.2 LLVM's
  canonical map either.
- The known-acceptable missing set (`mrrs`, `msrr`, `sysp`, `dcps1/2/3`) is
  printed in an `allowlist` section and does not fail the tool; any other
  missing or over-accept still exits non-zero.

### Before / after

Before this follow-up, tool run on 200,000 words (seed 1):

```
words 199997 llvm-valid 61638 missing 115 over-accept 15682
missing: mrrs 54, msrr 35, sysp 8, dcps2 6, dcps3 3, dcps1 1 (110 allowlisted);
         fmulx 5, udf 2, mov 1 (5 genuine missing)
```

After the follow-up, final decoder on each of seeds 1–5, 2,000,000 words each
(~9.997M unique words per the tool’s dedup, 10M generated per 5 seeds):

```
seed 1: words 1999548 llvm-valid 615892 missing 0 over-accept 0 allowlist 1077
seed 2: words 1999570 llvm-valid 615140 missing 0 over-accept 0 allowlist 1052
seed 3: words 1999516 llvm-valid 614806 missing 0 over-accept 0 allowlist 1042
seed 4: words 1999500 llvm-valid 614674 missing 0 over-accept 0 allowlist 1082
seed 5: words 1999512 llvm-valid 616302 missing 0 over-accept 0 allowlist 1075
```

All allowlisted missing entries are `mrrs/msrr/sysp/dcps1/2/3` only.
The final acceptance rules were also exercised on seeds 16–25 (10 further
2,000,000-word runs, all `missing 0 over-accept 0`; together with seeds 1–5
this is ~30,000,000 words at final behaviour). During development, runs on
seeds 6–15 exposed and fixed a few rarer classes: scalar/vector NEON size
restrictions, `REV64` sf=0, `FMOV Vd.D[1]`/scalar `DUP`, `CLZ/SHLL/URECPE/
FRECPX` D/H restrictions, and MSR-immediate/barrier fall-through.

Targeted exhaustive/small-space enumerations against LLVM were also used to
derive the rules for: copy class, by-element class, shift/modified-immediate
classes, vector 3-same/3-diff/across, scalar NEON subspaces, SIMD load/store
multiple/single structures, crypto-extension space, and the scalar FP
constraint spaces.

## Tests and results

Command:

```sh
export CARGO_TARGET_DIR=/tmp/tachyon-target-a64
cargo test --offline
cargo build --offline
```

**Result: 30 unit tests pass, 1 doctest passes, 0 failures, 0 warnings.**

Test file `tests/decoder.rs` contains the original 25 tests plus 5 follow-up
regression test groups covering every fixed class with concrete words taken
from tool output:

- `followup_integer_reserved_fields`
- `followup_system_memory_atomics`
- `followup_scalar_fp_constraints`
- `followup_simd_overaccept_classes`
- `followup_missing_v82_instructions`

Existing tests were kept except two expectations that had encoded old
over-permissive behaviour: the LDXR non-canonical Rs/Rt2 test now expects
`Undefined` (SBO is architecturally 11111) and the `0x0000_0000` test now
expects `Insn::Udf { imm: 0 }` instead of `Undefined` (UDF is a defined
instruction in LLVM/v8.2).

## Known gaps / deliberately unfinished

- **Intentionally Undefined (allowlisted missing):** `MRRS`, `MSRR`, `SYSP`,
  `DCPS1/2/3` (128-bit system-register transfers / debug change-PSTATE).
- **Armv8.3+/Armv9/SVE/SME/PAC/MTE** are not implemented (decode as
  `Insn::Undefined`). This includes newer FP8/`FRINT32/64`/`F1CVTL`, LRCPC2
  `STL1/LDAP1`, etc.; v8.2 is the supported target.
- **Optional extensions outside the crosscheck feature set:** FEAT_FHM
  (`FMLAL/FMLSL` vector forms), BF16, I8MM, and some newer cryptographic/
  SIMD aliases are not decoded. `UDF` is now defined; `DCPS`/`MRRS`/`MSRR`/
  `SYSP` are intentionally not.
- **Tool over-accept nuance:** as described above, a word that v8.2 LLVM
  accepts but `+all` reinterprets with a constrained-unpredictable warning
  (MSR CRm aliases for CFINV/XAFLAG/AXFLAG) is kept defined by the decoder.
  The tool’s over-accept test requires absence from both the v8.2 map and
  `+all` canonical map.
- **`Display`** remains a debug disassembler, not a strict assembler printer:
  FP immediates and PC-relative operands are raw/relative; some aliases are
  printed canonically; scalar `DUP (element)` prints as `mov <scalar>,
  Vn.<T>[i]`; scalar `FCVTXN` now prints scalar registers.

## Files

- `src/lib.rs` — `Insn` + all operand enums + public re-exports + `decode()`;
  `Udf`, `SimdScalarDup`, `SimdFmovHigh` additions; `no_std` attribute.
- `src/bitmask.rs` — logical immediate bitmask decoder.
- `src/int.rs` — integer DP, branches, exceptions, system registers/barriers/hints.
- `src/mem.rs` — integer/FP loads, pairs, exclusives, LSE atomics.
- `src/fp.rs` — scalar FP and scalar/op0-1111 routing; FMOV high; fixed-point constraints.
- `src/simd.rs` — NEON, by-element, crypto, SIMD load/store structures.
- `src/disasm.rs` — debug `Display` (uses `alloc::string::String`).
- `tests/decoder.rs` — 30 unit tests (25 original + 5 follow-up regression groups).
- `examples/dump.rs` — dump helper used by `tools/llvm_crosscheck.py`.
- `tools/llvm_crosscheck.py` — differential checker with allowlist section.
