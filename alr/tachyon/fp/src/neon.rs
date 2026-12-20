//! Advanced SIMD (NEON) helpers whose semantics differ from plain x86 SSE.
//!
//! Lane helpers return `FpResult<T>` with `flags == Fpsr::QC` when saturation
//! occurred.  TBL/TBX and polynomial-multiply helpers are plain functions and
//! never raise flags.

use crate::soft::QC;
use crate::{FpResult, Fpsr};

// ---------------------------------------------------------------------------
// Saturating add / sub
// ---------------------------------------------------------------------------

macro_rules! sat_add_signed {
    ($name:ident, $T:ty, $W:ty) => {
        #[inline]
        pub fn $name(a: $T, b: $T) -> FpResult<$T> {
            let s = (a as $W) + (b as $W);
            let min = <$T>::MIN as $W;
            let max = <$T>::MAX as $W;
            if s > max {
                FpResult::new(<$T>::MAX, QC)
            } else if s < min {
                FpResult::new(<$T>::MIN, QC)
            } else {
                FpResult::new(s as $T, 0)
            }
        }
    };
}
macro_rules! sat_add_unsigned {
    ($name:ident, $T:ty, $W:ty) => {
        #[inline]
        pub fn $name(a: $T, b: $T) -> FpResult<$T> {
            let s = (a as $W) + (b as $W);
            if s > <$T>::MAX as $W {
                FpResult::new(<$T>::MAX, QC)
            } else {
                FpResult::new(s as $T, 0)
            }
        }
    };
}
macro_rules! sat_sub_signed {
    ($name:ident, $T:ty, $W:ty) => {
        #[inline]
        pub fn $name(a: $T, b: $T) -> FpResult<$T> {
            let s = (a as $W) - (b as $W);
            let min = <$T>::MIN as $W;
            let max = <$T>::MAX as $W;
            if s > max {
                FpResult::new(<$T>::MAX, QC)
            } else if s < min {
                FpResult::new(<$T>::MIN, QC)
            } else {
                FpResult::new(s as $T, 0)
            }
        }
    };
}
macro_rules! sat_sub_unsigned {
    ($name:ident, $T:ty, $W:ty) => {
        #[inline]
        pub fn $name(a: $T, b: $T) -> FpResult<$T> {
            if a >= b {
                FpResult::new(a - b, 0)
            } else {
                FpResult::new(0, QC)
            }
        }
    };
}

sat_add_signed!(sqadd_s8, i8, i16);
sat_add_signed!(sqadd_s16, i16, i32);
sat_add_signed!(sqadd_s32, i32, i64);
sat_add_signed!(sqadd_s64, i64, i128);
sat_add_unsigned!(uqadd_u8, u8, u16);
sat_add_unsigned!(uqadd_u16, u16, u32);
sat_add_unsigned!(uqadd_u32, u32, u64);
sat_add_unsigned!(uqadd_u64, u64, u128);
sat_sub_signed!(sqsub_s8, i8, i16);
sat_sub_signed!(sqsub_s16, i16, i32);
sat_sub_signed!(sqsub_s32, i32, i64);
sat_sub_signed!(sqsub_s64, i64, i128);
sat_sub_unsigned!(uqsub_u8, u8, u16);
sat_sub_unsigned!(uqsub_u16, u16, u32);
sat_sub_unsigned!(uqsub_u32, u32, u64);
sat_sub_unsigned!(uqsub_u64, u64, u128);

// SQNEG / SQABS.
macro_rules! sq_unary {
    ($neg:ident, $abs:ident, $T:ty, $W:ty) => {
        #[inline]
        pub fn $neg(a: $T) -> FpResult<$T> {
            let v = -(a as $W);
            let max = <$T>::MAX as $W;
            if v > max {
                FpResult::new(<$T>::MAX, QC)
            } else {
                FpResult::new(v as $T, 0)
            }
        }
        #[inline]
        pub fn $abs(a: $T) -> FpResult<$T> {
            let v = (a as $W).abs();
            let max = <$T>::MAX as $W;
            if v > max {
                FpResult::new(<$T>::MAX, QC)
            } else {
                FpResult::new(v as $T, 0)
            }
        }
    };
}
sq_unary!(sqneg_s8, sqabs_s8, i8, i16);
sq_unary!(sqneg_s16, sqabs_s16, i16, i32);
sq_unary!(sqneg_s32, sqabs_s32, i32, i64);
sq_unary!(sqneg_s64, sqabs_s64, i64, i128);

// ---------------------------------------------------------------------------
// Saturating narrowing: SQXTN (signed->signed), UQXTN (unsigned->unsigned),
// SQXTUN (signed->unsigned)
// ---------------------------------------------------------------------------

macro_rules! narrow_signed {
    ($name:ident, $S:ty, $D:ty) => {
        #[inline]
        pub fn $name(a: $S) -> FpResult<$D> {
            let min = <$D>::MIN as $S;
            let max = <$D>::MAX as $S;
            if a > max {
                FpResult::new(<$D>::MAX, QC)
            } else if a < min {
                FpResult::new(<$D>::MIN, QC)
            } else {
                FpResult::new(a as $D, 0)
            }
        }
    };
}
macro_rules! narrow_unsigned {
    ($name:ident, $S:ty, $D:ty) => {
        #[inline]
        pub fn $name(a: $S) -> FpResult<$D> {
            if a > <$D>::MAX as $S {
                FpResult::new(<$D>::MAX, QC)
            } else {
                FpResult::new(a as $D, 0)
            }
        }
    };
}
macro_rules! narrow_signed_to_unsigned {
    ($name:ident, $S:ty, $D:ty) => {
        #[inline]
        pub fn $name(a: $S) -> FpResult<$D> {
            if a < 0 {
                FpResult::new(0, QC)
            } else if a > <$D>::MAX as $S {
                FpResult::new(<$D>::MAX, QC)
            } else {
                FpResult::new(a as $D, 0)
            }
        }
    };
}

narrow_signed!(sqxtn_s16_to_s8, i16, i8);
narrow_signed!(sqxtn_s32_to_s16, i32, i16);
narrow_signed!(sqxtn_s64_to_s32, i64, i32);
narrow_unsigned!(uqxtn_u16_to_u8, u16, u8);
narrow_unsigned!(uqxtn_u32_to_u16, u32, u16);
narrow_unsigned!(uqxtn_u64_to_u32, u64, u32);
narrow_signed_to_unsigned!(sqxtun_s16_to_u8, i16, u8);
narrow_signed_to_unsigned!(sqxtun_s32_to_u16, i32, u16);
narrow_signed_to_unsigned!(sqxtun_s64_to_u32, i64, u32);

// ---------------------------------------------------------------------------
// Saturating doubling multiply high: SQDMULH / SQRDMULH
// ---------------------------------------------------------------------------

macro_rules! dmulh {
    ($sq:ident, $sqr:ident, $T:ty, $W:ty, $N:expr) => {
        /// Signed saturating doubling multiply returning high half.
        /// `result = sat((2 * a * b) >> N)` (arithmetic shift).
        #[inline]
        pub fn $sq(a: $T, b: $T) -> FpResult<$T> {
            let p: i128 = 2 * (a as i128) * (b as i128);
            let r = p >> $N;
            let min = <$T>::MIN as i128;
            let max = <$T>::MAX as i128;
            if r > max {
                FpResult::new(<$T>::MAX, QC)
            } else if r < min {
                FpResult::new(<$T>::MIN, QC)
            } else {
                FpResult::new(r as $T, 0)
            }
        }
        /// Signed saturating *rounding* doubling multiply returning high half.
        /// `result = sat((2 * a * b + 2^(N-1)) >> N)` (arithmetic shift).
        #[inline]
        pub fn $sqr(a: $T, b: $T) -> FpResult<$T> {
            let p: i128 = 2 * (a as i128) * (b as i128) + (1i128 << ($N - 1));
            let r = p >> $N;
            let min = <$T>::MIN as i128;
            let max = <$T>::MAX as i128;
            if r > max {
                FpResult::new(<$T>::MAX, QC)
            } else if r < min {
                FpResult::new(<$T>::MIN, QC)
            } else {
                FpResult::new(r as $T, 0)
            }
        }
    };
}
dmulh!(sqdmulh_s16, sqrdmulh_s16, i16, i32, 16);
dmulh!(sqdmulh_s32, sqrdmulh_s32, i32, i64, 32);

// SQRDMLAH / SQRDMLSH: rounding doubling multiply accumulate/subtract.
macro_rules! dmulh_acc {
    ($ah:ident, $sh:ident, $T:ty, $N:expr) => {
        #[inline]
        pub fn $ah(acc: $T, a: $T, b: $T) -> FpResult<$T> {
            let p: i128 = 2 * (a as i128) * (b as i128) + (1i128 << ($N - 1));
            let prod = p >> $N;
            let s = acc as i128 + prod;
            let min = <$T>::MIN as i128;
            let max = <$T>::MAX as i128;
            if s > max {
                FpResult::new(<$T>::MAX, QC)
            } else if s < min {
                FpResult::new(<$T>::MIN, QC)
            } else {
                FpResult::new(s as $T, 0)
            }
        }
        #[inline]
        pub fn $sh(acc: $T, a: $T, b: $T) -> FpResult<$T> {
            // SQRDMLSH rounds 2*(-a)*b (rounding a negated product is not the
            // same as negating a rounded positive product at exact ties).
            let p: i128 = 2 * (-(a as i128)) * (b as i128) + (1i128 << ($N - 1));
            let prod = p >> $N;
            let s = acc as i128 + prod;
            let min = <$T>::MIN as i128;
            let max = <$T>::MAX as i128;
            if s > max {
                FpResult::new(<$T>::MAX, QC)
            } else if s < min {
                FpResult::new(<$T>::MIN, QC)
            } else {
                FpResult::new(s as $T, 0)
            }
        }
    };
}
dmulh_acc!(sqrdmlah_s16, sqrdmlsh_s16, i16, 16);
dmulh_acc!(sqrdmlah_s32, sqrdmlsh_s32, i32, 32);

// ---------------------------------------------------------------------------
// TBL / TBX
// ---------------------------------------------------------------------------

/// Single-byte TBL lookup: out-of-range indices produce 0.
#[inline]
pub fn tbl_byte(table: &[u8], idx: u8) -> u8 {
    let i = idx as usize;
    if i < table.len() {
        table[i]
    } else {
        0
    }
}

/// Single-byte TBX lookup: out-of-range indices leave `dest` unchanged.
#[inline]
pub fn tbx_byte(table: &[u8], idx: u8, dest: u8) -> u8 {
    let i = idx as usize;
    if i < table.len() {
        table[i]
    } else {
        dest
    }
}

/// Vector TBL: `out[i] = table[indices[i]]` or 0 for out-of-range index.
/// Operates over `min(indices.len(), out.len())` bytes; no allocation.
#[inline]
pub fn tbl(table: &[u8], indices: &[u8], out: &mut [u8]) {
    let n = indices.len().min(out.len());
    for i in 0..n {
        out[i] = tbl_byte(table, indices[i]);
    }
}

/// Vector TBX: like TBL, but out-of-range indices keep the existing `out[i]`.
#[inline]
pub fn tbx(table: &[u8], indices: &[u8], out: &mut [u8]) {
    let n = indices.len().min(out.len());
    for i in 0..n {
        out[i] = tbx_byte(table, indices[i], out[i]);
    }
}

/// Fixed 16-byte TBL returning a new vector.
#[inline]
pub fn tbl16(table: &[u8], indices: &[u8; 16]) -> [u8; 16] {
    let mut out = [0u8; 16];
    tbl(table, indices, &mut out);
    out
}

/// Fixed 16-byte TBX returning a new vector.
#[inline]
pub fn tbx16(table: &[u8], indices: &[u8; 16], dest: &[u8; 16]) -> [u8; 16] {
    let mut out = *dest;
    tbx(table, indices, &mut out);
    out
}

// ---------------------------------------------------------------------------
// Polynomial (carry-less) multiply
// ---------------------------------------------------------------------------

/// PMUL: 8-bit polynomial multiply, truncated to the low 8 bits.
#[inline]
pub fn pmul_u8(a: u8, b: u8) -> u8 {
    let mut x = a as u32;
    let mut y = b as u32;
    let mut r = 0u32;
    while y != 0 {
        if (y & 1) != 0 {
            r ^= x;
        }
        x <<= 1;
        y >>= 1;
    }
    r as u8
}

/// PMULL 8-bit: carry-less 8x8 -> 16 product.
#[inline]
pub fn pmull_u8(a: u8, b: u8) -> u16 {
    let mut x = a as u32;
    let mut y = b as u32;
    let mut r = 0u32;
    while y != 0 {
        if (y & 1) != 0 {
            r ^= x;
        }
        x <<= 1;
        y >>= 1;
    }
    r as u16
}

/// PMULL 64-bit: carry-less 64x64 -> 128 product (FEAT_PMULL).
#[inline]
pub fn pmull_u64(a: u64, b: u64) -> u128 {
    let mut x = a as u128;
    let mut y = b;
    let mut r = 0u128;
    while y != 0 {
        if (y & 1) != 0 {
            r ^= x;
        }
        x <<= 1;
        y >>= 1;
    }
    r
}

/// Helper to accumulate QC into an Fpsr-like accumulator.
#[inline]
pub const fn qc_bit(saturated: bool) -> u32 {
    if saturated { Fpsr::QC } else { 0 }
}

// Suppress unused import on builds where Fpsr constants are only used above.
const _: u32 = Fpsr::QC;
