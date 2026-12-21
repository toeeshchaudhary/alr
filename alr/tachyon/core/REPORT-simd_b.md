# simd_b report — Advanced SIMD data-movement, memory and crypto

Status: **complete**. All instructions in the owned `simd_b` groups are
implemented and match qemu-aarch64 bit-for-bit in the differential tests.

Owned files (only these were modified):
- `core/src/simd_b.rs`
- `core/tests/diff_simd_b.rs`
- `core/REPORT-simd_b.md`

## Implemented in `core/src/simd_b.rs`

### Data movement
- `SimdCopy`: `DUP` (general + element), `INS` (general + element), `UMOV`,
  `SMOV` (B/H 32-bit and B/H/S 64-bit sign-extending forms).
- `SimdExt`: `EXT` (8B and 16B, all immediates).
- `SimdTable`: `TBL` / `TBX` (1..4 table registers, table register list wraps
  mod 32, out-of-range lanes zero / preserved for TBX).
- `SimdPermute`: `UZP1/2`, `ZIP1/2`, `TRN1/2` for all element sizes and Q.
- `SimdModifiedImm`: `MOVI`/`MVNI` (all cmode forms incl. 8/16/32/64-bit,
  LSL #0/8/16/24 and MSL #8/#16), `ORR`/`BIC` vector immediate (32-bit and
  16-bit forms), `FMOV` vector immediate for FP16/FP32/FP64 (correct
  `VFPExpandImm` bit expansion).
- `SimdFmovHigh`: `FMOV Vd.D[1], Xn` and `FMOV Xd, Vn.D[1]`.
- `SimdScalarDup`: scalar `MOV`/`DUP` from an element (upper bits zeroed).

### Memory
- `SimdLoadStoreMultiple`: `LD1-LD4` / `ST1-ST4` multiple structures:
  consecutive (LD1, 1..4 registers) and interleaved (LD2/3/4) element
  ordering, all sizes B/H/S/D, Q-width (upper half zeroed on Q=0 loads),
  post-index immediate (`Rm=31`, `nregs * width` bytes) and register offset,
  base 31 = SP, vector register lists wrap mod 32.
- `SimdLoadStoreSingle`: single-lane `LD1-4` / `ST1-4` (element-only write,
  other bits preserved), replicate `LD1R-LD4R` (all lanes filled, upper half
  zeroed for Q=0), all element sizes/lane indices, post-index immediate
  (`nregs * esize`) and register offset, base 31 = SP.

### Crypto
- `Aes`: `AESE`, `AESD`, `AESMC`, `AESIMC`. Verified against qemu: ARM's
  AESE/AESD XOR the round key first, then (Inverse)SubBytes and
  (Inverse)ShiftRows; AESMC/AESIMC operate on Vn and write Vd (all 256 S-box
  entries explicitly exercised for AESE/AESD).
- `Sha`: `SHA1C/P/M`, `SHA1SU0/1`, `SHA1H`, `SHA256H/H2`, `SHA256SU0/1`.
  SHA1C/P/M perform four Ch/Parity/Maj rounds with no baked-in constants
  (constants are folded into the message schedule by software), matching
  qemu exactly.
- `SimdCrypto` (ARMv8.2 FEAT_SHA512/SHA3/SM3/SM4 — all 17 ops):
  - `EOR3`, `BCAX`, `XAR` (rotate right by imm within each 64-bit lane),
    `RAX1` (`Vn ^ ROL64(Vm, 1)` per 64-bit lane).
  - `SHA512H`, `SHA512H2`, `SHA512SU0`, `SHA512SU1`.
  - `SM3SS1` (result in S[3], other lanes zero), `SM3TT1A/1B`,
    `SM3TT2A/2B`, `SM3PARTW1/2`.
  - `SM4E`, `SM4EKEY` with the standard SM4 S-box (all 256 S-box entries
    explicitly exercised via SM4EKEY round 0).

## Tests (`core/tests/diff_simd_b.rs`)
All tests compare the complete architectural state (GPRs, SP, V regs, full
scratch page memory) against real qemu-aarch64 on random states.

- `simd_copy_matches_qemu`, `simd_ext_matches_qemu`, `simd_table_matches_qemu`,
  `simd_permute_matches_qemu`, `simd_fmov_high_and_scalar_dup_match_qemu`:
  every instruction form/arrangement.
- `simd_modified_imm_matches_qemu`: assembly forms plus raw-word coverage of
  every `(cmode, op, o2, q)` combination (valid encodings) with multiple imm8.
- `simd_ldst_multiple_matches_qemu` / `simd_ldst_single_matches_qemu`:
  assembly forms incl. unaligned random base addresses, post-index
  immediate/register writeback, wrapped register lists, register post-index
  arbitrary 64-bit offsets.
- `simd_ldst_raw_random_matches_qemu`: 140 random raw `SimdLoadStoreMultiple`
  + 140 random raw `SimdLoadStoreSingle` encodings (random rn/rt/rm, nregs,
  size, q, load/store, post-index, index), 3 random states each.
- `simd_ldst_sp_base_matches_qemu`: SP-base load/store and post-index forms.
  Note: the qemu harness itself pushes x0/x1 at `[SP-16, SP)` after executing
  the test words; that 16-byte window is masked before comparing, and stores
  overlapping it are verified with a follow-up load into a vector register.
- `aes_matches_qemu` + `aes_sbox_full_coverage_matches_qemu` (all 256 S-box
  bytes for both AESE and AESD).
- `sha1_sha256_matches_qemu`: all `Sha` variants.
- `simd_crypto_v82_matches_qemu`: all `SimdCrypto` variants and all XAR imm
  edges (0, 1, 7, 15, 31, 32, 33, 63) against `-cpu max` qemu, because the
  default difftest CPU model (`cortex-a76`) reports SHA3/SHA512/SM3/SM4 as
  illegal instructions.
- `sm4_sbox_full_coverage_matches_qemu` (all 256 S-box bytes).
- `difftest_neon_generator_subset_matches_qemu`: uses the difftest
  `Category::Neon` generator and filters to the instructions this module owns
  (SimdModifiedImm, SimdCopy DupGeneral, SimdExt, SimdPermute); the generator
  also emits instructions belonging to the stubbed `simd_a`/`fpu` modules in
  this work copy, so the full unfiltered `Category::Neon` stream cannot run
  here. `Category::FpScalar` does not cover any `simd_b` instruction.
- Six `#[ignore]` probe tests remain for debugging (qemu output dumps).

## Unimplemented / caveats
- Nothing in the assigned `simd_b` groups is left unimplemented; `exec()`
  handles every variant listed in the task and returns `Ok(false)` only for
  variants outside this module.
- The `diff.rs` category tests were not part of this work package; only
  `asm_smoke`, `machine`, and `diff_simd_b` were run (`--offline --release`),
  all passing.

## Build/test commands
```
cd tachyon/core
export CARGO_TARGET_DIR=/tmp/tw-target-simd_b
cargo test --offline --release --test diff_simd_b -- --test-threads=1
cargo test --offline --release --test asm_smoke --test machine -- --test-threads=1
```
