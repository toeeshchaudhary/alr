# simd_b report — Advanced SIMD data-movement, memory and crypto

Status: work in progress.

Owned files:
- `core/src/simd_b.rs`
- `core/tests/diff_simd_b.rs`
- `core/REPORT-simd_b.md`

## Plan
1. Data movement: `SimdCopy` (dup/ins/umov/smov), `SimdExt`, `SimdTable` (tbl/tbx),
   `SimdPermute` (uzp/zip/trn), `SimdModifiedImm`, `SimdFmovHigh`, `SimdScalarDup`.
2. Memory: `SimdLoadStoreMultiple` (LD1-LD4/ST1-ST4), `SimdLoadStoreSingle`
   (LD1-4 lane, LD1R-LD4R, post-index).
3. Crypto: `Aes`, `Sha` (SHA1/SHA256), `SimdCrypto` (SHA512/SHA3/SM3/SM4).

## Progress
- [ ] harness probe set up
- [ ] data movement implemented + tested
- [ ] loads/stores implemented + tested
- [ ] AES implemented + tested
- [ ] SHA1/SHA256 implemented + tested
- [ ] SimdCrypto (v8.2) implemented + tested

## Notes
(Will record any unimplemented/untested items here.)
