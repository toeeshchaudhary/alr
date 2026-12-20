//! Fast-path predicates telling the translator when a plain x86 SSE
//! instruction produces bit-identical results to ARM semantics.
//!
//! All predicates here test **result value equality only**.  They do not
//! promise that the x86 instruction leaves the architectural FPSR cumulative
//! flags untouched: an SSE add of finite values can be inexact and ARM would
//! set IXC.  The translator may skip the helper when FPSR flags are dead or
//! when it tracks them separately; if the guest can observe FPSR, the helper
//! is still needed to accumulate exception flags.  Conditions used:
//! - FPCR.RMode must be round-to-nearest-even (x86 SSE default MXCSR)
//! - FPCR.FZ must be 0 (x86 SSE default does not flush denormals)
//! - no NaN operand (ARM and x86 NaN propagation / default NaN differ)
//! - the operation must not produce an invalid (NaN) result (ARM's invalid
//!   result is +canonical NaN; x86's is the negative "indefinite" NaN)
//! - for min/max, not both signed zeros (SSE's result depends on operand order)
//!
//! FMA predicates assume the translator emits a truly fused x86 FMA
//! instruction (`vfmadd*`), not a separate multiply and add.

use crate::soft::*;
use crate::Fpcr;

#[inline]
fn base_ok(fpcr: Fpcr) -> bool {
    fpcr.rmode() == RMode::RN && !fpcr.fz()
}

#[inline]
fn is_zero_bits<F: Format>(x: u64) -> bool {
    (x & !sign_mask::<F>()) == 0
}
#[inline]
fn is_inf_bits<F: Format>(x: u64) -> bool {
    (x & !sign_mask::<F>()) == (exp_field_mask::<F>() << F::FRAC_BITS)
}
#[inline]
fn sign_of<F: Format>(x: u64) -> bool {
    (x & sign_mask::<F>()) != 0
}

pub(crate) fn sse_same_add_impl<F: Format>(a: u64, b: u64, fpcr: Fpcr) -> bool {
    if !base_ok(fpcr) || is_nan::<F>(a) || is_nan::<F>(b) {
        return false;
    }
    if is_inf_bits::<F>(a) && is_inf_bits::<F>(b) && sign_of::<F>(a) != sign_of::<F>(b) {
        return false; // inf + (-inf) invalid
    }
    true
}
pub(crate) fn sse_same_sub_impl<F: Format>(a: u64, b: u64, fpcr: Fpcr) -> bool {
    if !base_ok(fpcr) || is_nan::<F>(a) || is_nan::<F>(b) {
        return false;
    }
    if is_inf_bits::<F>(a) && is_inf_bits::<F>(b) && sign_of::<F>(a) == sign_of::<F>(b) {
        return false; // inf - inf invalid
    }
    true
}
pub(crate) fn sse_same_mul_impl<F: Format>(a: u64, b: u64, fpcr: Fpcr) -> bool {
    if !base_ok(fpcr) || is_nan::<F>(a) || is_nan::<F>(b) {
        return false;
    }
    let ai = is_inf_bits::<F>(a);
    let bi = is_inf_bits::<F>(b);
    let az = is_zero_bits::<F>(a);
    let bz = is_zero_bits::<F>(b);
    if (ai && bz) || (az && bi) {
        return false;
    }
    true
}
pub(crate) fn sse_same_div_impl<F: Format>(a: u64, b: u64, fpcr: Fpcr) -> bool {
    if !base_ok(fpcr) || is_nan::<F>(a) || is_nan::<F>(b) {
        return false;
    }
    let ai = is_inf_bits::<F>(a);
    let bi = is_inf_bits::<F>(b);
    let az = is_zero_bits::<F>(a);
    let bz = is_zero_bits::<F>(b);
    if (az && bz) || (ai && bi) {
        return false;
    }
    true
}
pub(crate) fn sse_same_sqrt_impl<F: Format>(a: u64, fpcr: Fpcr) -> bool {
    if !base_ok(fpcr) || is_nan::<F>(a) {
        return false;
    }
    if sign_of::<F>(a) && !is_zero_bits::<F>(a) {
        return false; // sqrt(negative non-zero) invalid
    }
    true
}
pub(crate) fn sse_same_fma_impl<F: Format>(a: u64, b: u64, c: u64, fpcr: Fpcr) -> bool {
    if !base_ok(fpcr)
        || is_nan::<F>(a)
        || is_nan::<F>(b)
        || is_nan::<F>(c)
    {
        return false;
    }
    let ai = is_inf_bits::<F>(a);
    let bi = is_inf_bits::<F>(b);
    let az = is_zero_bits::<F>(a);
    let bz = is_zero_bits::<F>(b);
    if (ai && bz) || (az && bi) {
        return false;
    }
    let prod_inf = ai || bi;
    if prod_inf && is_inf_bits::<F>(c) {
        let ps = sign_of::<F>(a) ^ sign_of::<F>(b);
        if ps != sign_of::<F>(c) {
            return false; // inf - inf invalid
        }
    }
    true
}
pub(crate) fn sse_same_minmax_impl<F: Format>(a: u64, b: u64, fpcr: Fpcr) -> bool {
    if !base_ok(fpcr) || is_nan::<F>(a) || is_nan::<F>(b) {
        return false;
    }
    if is_zero_bits::<F>(a) && is_zero_bits::<F>(b) && sign_of::<F>(a) != sign_of::<F>(b) {
        return false;
    }
    true
}
pub(crate) fn sse_same_cmp_impl<F: Format>(a: u64, b: u64, fpcr: Fpcr) -> bool {
    !is_nan::<F>(a) && !is_nan::<F>(b) && !fpcr.fz()
}
pub(crate) fn sse_same_rint_impl<F: Format>(a: u64, fpcr: Fpcr) -> bool {
    !is_nan::<F>(a) && !fpcr.fz()
}
pub(crate) fn sse_same_widen_impl<S: Format, D: Format>(
    a: u64,
    fpcr: Fpcr,
) -> bool {
    !is_nan::<S>(a) && !fpcr.fz()
}
pub(crate) fn sse_same_narrow_impl<D: Format>(a: u64, fpcr: Fpcr) -> bool {
    fpcr.rmode() == RMode::RN && !fpcr.fz() && !is_nan::<D>(a)
}

macro_rules! fast_api {
    ($T:ty, $F:ty, $add:ident, $sub:ident, $mul:ident, $div:ident, $sqrt:ident, $fma:ident, $min:ident, $max:ident, $minnm:ident, $maxnm:ident, $cmp:ident, $rint:ident) => {
        #[inline]
        pub fn $add(a: $T, b: $T, fpcr: Fpcr) -> bool { sse_same_add_impl::<$F>(a as u64, b as u64, fpcr) }
        #[inline]
        pub fn $sub(a: $T, b: $T, fpcr: Fpcr) -> bool { sse_same_sub_impl::<$F>(a as u64, b as u64, fpcr) }
        #[inline]
        pub fn $mul(a: $T, b: $T, fpcr: Fpcr) -> bool { sse_same_mul_impl::<$F>(a as u64, b as u64, fpcr) }
        #[inline]
        pub fn $div(a: $T, b: $T, fpcr: Fpcr) -> bool { sse_same_div_impl::<$F>(a as u64, b as u64, fpcr) }
        #[inline]
        pub fn $sqrt(a: $T, fpcr: Fpcr) -> bool { sse_same_sqrt_impl::<$F>(a as u64, fpcr) }
        #[inline]
        pub fn $fma(a: $T, b: $T, c: $T, fpcr: Fpcr) -> bool { sse_same_fma_impl::<$F>(a as u64, b as u64, c as u64, fpcr) }
        #[inline]
        pub fn $min(a: $T, b: $T, fpcr: Fpcr) -> bool { sse_same_minmax_impl::<$F>(a as u64, b as u64, fpcr) }
        #[inline]
        pub fn $max(a: $T, b: $T, fpcr: Fpcr) -> bool { sse_same_minmax_impl::<$F>(a as u64, b as u64, fpcr) }
        #[inline]
        pub fn $minnm(a: $T, b: $T, fpcr: Fpcr) -> bool { sse_same_minmax_impl::<$F>(a as u64, b as u64, fpcr) }
        #[inline]
        pub fn $maxnm(a: $T, b: $T, fpcr: Fpcr) -> bool { sse_same_minmax_impl::<$F>(a as u64, b as u64, fpcr) }
        #[inline]
        pub fn $cmp(a: $T, b: $T, fpcr: Fpcr) -> bool { sse_same_cmp_impl::<$F>(a as u64, b as u64, fpcr) }
        #[inline]
        pub fn $rint(a: $T, fpcr: Fpcr) -> bool { sse_same_rint_impl::<$F>(a as u64, fpcr) }
    };
}
use crate::soft::{F32, F64};
fast_api!(u32, F32, sse_same_add_f32, sse_same_sub_f32, sse_same_mul_f32, sse_same_div_f32, sse_same_sqrt_f32, sse_same_fma_f32, sse_same_fmin_f32, sse_same_fmax_f32, sse_same_fminnm_f32, sse_same_fmaxnm_f32, sse_same_fcmp_f32, sse_same_frint_f32);
fast_api!(u64, F64, sse_same_add_f64, sse_same_sub_f64, sse_same_mul_f64, sse_same_div_f64, sse_same_sqrt_f64, sse_same_fma_f64, sse_same_fmin_f64, sse_same_fmax_f64, sse_same_fminnm_f64, sse_same_fmaxnm_f64, sse_same_fcmp_f64, sse_same_frint_f64);

// Plain SSE has no scalar f16 arithmetic: the translator must always use the
// helper for f16 (unless an extension such as F16C/AVX512-FP16 is used and
// checked separately).
macro_rules! fast_f16_false {
    ($name:ident) => {
        #[inline]
        pub fn $name(_a: u16, _b: u16, _fpcr: Fpcr) -> bool { false }
    };
}
fast_f16_false!(sse_same_add_f16);
fast_f16_false!(sse_same_sub_f16);
fast_f16_false!(sse_same_mul_f16);
fast_f16_false!(sse_same_div_f16);
fast_f16_false!(sse_same_fmin_f16);
fast_f16_false!(sse_same_fmax_f16);
fast_f16_false!(sse_same_fminnm_f16);
fast_f16_false!(sse_same_fmaxnm_f16);
fast_f16_false!(sse_same_fcmp_f16);
#[inline]
pub fn sse_same_sqrt_f16(_a: u16, _fpcr: Fpcr) -> bool { false }
#[inline]
pub fn sse_same_fma_f16(_a: u16, _b: u16, _c: u16, _fpcr: Fpcr) -> bool { false }
#[inline]
pub fn sse_same_frint_f16(_a: u16, _fpcr: Fpcr) -> bool { false }

/// f32 -> f64 widening (exact when no NaN and FZ off).
#[inline]
pub fn sse_same_widen_f32_to_f64(a: u32, fpcr: Fpcr) -> bool {
    sse_same_widen_impl::<F32, F64>(a as u64, fpcr)
}
/// f64 -> f32 narrowing: RN, FZ off, no NaN.
#[inline]
pub fn sse_same_narrow_f64_to_f32(a: u64, fpcr: Fpcr) -> bool {
    sse_same_narrow_impl::<F64>(a, fpcr)
}
