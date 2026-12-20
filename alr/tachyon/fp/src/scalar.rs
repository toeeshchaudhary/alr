//! Scalar floating-point arithmetic helpers (f16/f32/f64).

use crate::soft::*;
use crate::{FpResult, Fpcr};

#[inline]
fn flushed_bits<F: Format>(u: &Unpacked, orig: u64) -> u64 {
    if u.class == Class::Zero {
        zero_bits::<F>(u.sign)
    } else {
        orig
    }
}

/// Compare two non-NaN unpacked values. Returns -1, 0, +1.
#[inline]
pub(crate) fn cmp_unpacked<F: Format>(a: &Unpacked, b: &Unpacked) -> i8 {
    let az = a.class == Class::Zero;
    let bz = b.class == Class::Zero;
    if az && bz {
        return 0;
    }
    if az {
        return if b.sign { 1 } else { -1 };
    }
    if bz {
        return if a.sign { -1 } else { 1 };
    }
    if a.sign != b.sign {
        return if a.sign { -1 } else { 1 };
    }
    let mag: i8 = if a.class == Class::Inf && b.class == Class::Inf {
        0
    } else if a.class == Class::Inf {
        1
    } else if b.class == Class::Inf {
        -1
    } else if a.exp != b.exp {
        if a.exp > b.exp { 1 } else { -1 }
    } else if a.sig != b.sig {
        if a.sig > b.sig { 1 } else { -1 }
    } else {
        0
    };
    if a.sign { -mag } else { mag }
}

pub(crate) fn fadd_impl<F: Format>(a: u64, b: u64, fpcr: Fpcr, subtract: bool) -> (u64, u32) {
    let (ua, fa) = unpack::<F>(a, fpcr, true);
    let (ub, fb) = unpack::<F>(b, fpcr, true);
    let flags = fa | fb;
    if is_nan::<F>(a) || is_nan::<F>(b) {
        let r = process_nan2::<F>(a, b, fpcr);
        return (r.value, flags | r.flags);
    }
    let sign_a = ua.sign;
    let sign_b = ub.sign ^ subtract;
    if ua.class == Class::Inf || ub.class == Class::Inf {
        if ua.class == Class::Inf && ub.class == Class::Inf {
            if sign_a != sign_b {
                return (default_nan::<F>(), flags | IOC);
            }
            return (inf_bits::<F>(sign_a), flags);
        }
        let s = if ua.class == Class::Inf { sign_a } else { sign_b };
        return (inf_bits::<F>(s), flags);
    }
    let sig_a = if ua.class == Class::Finite { sig_to_top126::<F>(ua.sig) } else { 0 };
    let lsb_a = if ua.class == Class::Finite { ua.exp - 126 } else { 0 };
    let sig_b = if ub.class == Class::Finite { sig_to_top126::<F>(ub.sig) } else { 0 };
    let lsb_b = if ub.class == Class::Finite { ub.exp - 126 } else { 0 };
    let ar = add_aligned(sig_a, lsb_a, sign_a, sig_b, lsb_b, sign_b, fpcr.rmode());
    if ar.sig == 0 {
        return (zero_bits::<F>(ar.sign), flags);
    }
    let ro = round_pack::<F>(ar.sign, ar.sig, ar.lsb, ar.sticky, fpcr.rmode(), result_flush::<F>(fpcr));
    (ro.bits, flags | ro.flags)
}

pub(crate) fn fmul_impl<F: Format>(a: u64, b: u64, fpcr: Fpcr) -> (u64, u32) {
    let (ua, fa) = unpack::<F>(a, fpcr, true);
    let (ub, fb) = unpack::<F>(b, fpcr, true);
    let flags = fa | fb;
    if is_nan::<F>(a) || is_nan::<F>(b) {
        let r = process_nan2::<F>(a, b, fpcr);
        return (r.value, flags | r.flags);
    }
    let sign = ua.sign ^ ub.sign;
    let a_inf = ua.class == Class::Inf;
    let b_inf = ub.class == Class::Inf;
    let a_zero = ua.class == Class::Zero;
    let b_zero = ub.class == Class::Zero;
    if (a_inf && b_zero) || (a_zero && b_inf) {
        return (default_nan::<F>(), flags | IOC);
    }
    if a_inf || b_inf {
        return (inf_bits::<F>(sign), flags);
    }
    if a_zero || b_zero {
        return (zero_bits::<F>(sign), flags);
    }
    let p = (ua.sig as u128) * (ub.sig as u128);
    let lsb_exp = ua.exp + ub.exp - 2 * (F::FRAC_BITS as i32);
    let ro = round_pack::<F>(sign, p, lsb_exp, false, fpcr.rmode(), result_flush::<F>(fpcr));
    (ro.bits, flags | ro.flags)
}

pub(crate) fn fdiv_impl<F: Format>(a: u64, b: u64, fpcr: Fpcr) -> (u64, u32) {
    let (ua, fa) = unpack::<F>(a, fpcr, true);
    let (ub, fb) = unpack::<F>(b, fpcr, true);
    let flags = fa | fb;
    if is_nan::<F>(a) || is_nan::<F>(b) {
        let r = process_nan2::<F>(a, b, fpcr);
        return (r.value, flags | r.flags);
    }
    let sign = ua.sign ^ ub.sign;
    let a_inf = ua.class == Class::Inf;
    let b_inf = ub.class == Class::Inf;
    let a_zero = ua.class == Class::Zero;
    let b_zero = ub.class == Class::Zero;
    if (a_inf && b_inf) || (a_zero && b_zero) {
        return (default_nan::<F>(), flags | IOC);
    }
    if b_zero {
        if a_inf {
            return (inf_bits::<F>(sign), flags);
        }
        return (inf_bits::<F>(sign), flags | DZC);
    }
    if a_inf {
        return (inf_bits::<F>(sign), flags);
    }
    if b_inf || a_zero {
        return (zero_bits::<F>(sign), flags);
    }
    // finite / finite
    let shift = 128 - (F::FRAC_BITS as i32 + 1);
    let num = (ua.sig as u128) << (shift as u32);
    let den = ub.sig as u128;
    let q = num / den;
    let rem = num % den;
    let lsb_exp = ua.exp - ub.exp - shift;
    let ro = round_pack::<F>(sign, q, lsb_exp, rem != 0, fpcr.rmode(), result_flush::<F>(fpcr));
    (ro.bits, flags | ro.flags)
}

pub(crate) fn fsqrt_impl<F: Format>(a: u64, fpcr: Fpcr) -> (u64, u32) {
    let (ua, fa) = unpack::<F>(a, fpcr, true);
    let flags = fa;
    if is_nan::<F>(a) {
        let r = process_nan1::<F>(a, fpcr);
        return (r.value, flags | r.flags);
    }
    if ua.class == Class::Zero {
        // sqrt(-0) = -0, sqrt(+0) = +0
        return (zero_bits::<F>(ua.sign), flags);
    }
    if ua.class == Class::Inf {
        if ua.sign {
            return (default_nan::<F>(), flags | IOC);
        }
        return (inf_bits::<F>(false), flags);
    }
    if ua.sign {
        return (default_nan::<F>(), flags | IOC);
    }
    // Positive finite.
    let frac_bits = F::FRAC_BITS as i32;
    let expv = ua.exp - frac_bits;
    let parity = (expv & 1) as u32;
    let r_val = (ua.sig as u128) << parity;
    let k = (expv - parity as i32) / 2;
    let t = 128 - r_val.leading_zeros() as i32;
    let top_bits = (t + 1) / 2;
    let p = F::FRAC_BITS as i32 + 1;
    let shift = p + 3 - top_bits;
    debug_assert!(shift >= 0);
    let rad = r_val << (2 * shift as u32);
    let q = isqrt_u128(rad);
    let rem = rad - q * q;
    let lsb_exp = k - shift;
    let ro = round_pack::<F>(false, q, lsb_exp, rem != 0, fpcr.rmode(), result_flush::<F>(fpcr));
    (ro.bits, flags | ro.flags)
}

/// Shared fused multiply-add core.  The effective operation is
/// `(-1 if flip_a)^a * b + (-1 if flip_c)^c` with a single rounding.
pub(crate) fn ffma_impl<F: Format>(
    a: u64,
    b: u64,
    c: u64,
    fpcr: Fpcr,
    flip_a: bool,
    flip_c: bool,
) -> (u64, u32) {
    let ae = if flip_a { flip_sign::<F>(a) } else { a };
    let ce = if flip_c { flip_sign::<F>(c) } else { c };
    let (ua, fa) = unpack::<F>(ae, fpcr, true);
    let (ub, fb) = unpack::<F>(b, fpcr, true);
    let (uc, fc) = unpack::<F>(ce, fpcr, true);
    let flags = fa | fb | fc;

    // SNaN is handled before 0*inf invalid and QNaN (matches QEMU/Arm).
    if is_snan::<F>(ae) || is_snan::<F>(b) || is_snan::<F>(ce) {
        let r = process_nan3::<F>([ce, ae, b], fpcr);
        return (r.value, flags | r.flags);
    }
    if (ua.class == Class::Inf && ub.class == Class::Zero)
        || (ua.class == Class::Zero && ub.class == Class::Inf)
    {
        return (default_nan::<F>(), flags | IOC);
    }
    if is_qnan::<F>(ae) || is_qnan::<F>(b) || is_qnan::<F>(ce) {
        let r = process_nan3::<F>([ce, ae, b], fpcr);
        return (r.value, flags | r.flags);
    }

    let prod_sign = ua.sign ^ ub.sign;
    let a_inf = ua.class == Class::Inf;
    let b_inf = ub.class == Class::Inf;
    let prod_inf = a_inf || b_inf;

    if uc.class == Class::Inf {
        if prod_inf {
            if prod_sign != uc.sign {
                return (default_nan::<F>(), flags | IOC);
            }
            return (inf_bits::<F>(uc.sign), flags);
        }
        return (inf_bits::<F>(uc.sign), flags);
    }
    if prod_inf {
        return (inf_bits::<F>(prod_sign), flags);
    }

    let frac_bits = F::FRAC_BITS as i32;
    let (sig_p, lsb_p) = if ua.class == Class::Finite && ub.class == Class::Finite {
        let p = (ua.sig as u128) * (ub.sig as u128);
        let msb = 127 - p.leading_zeros() as i32;
        let shift = 126 - msb;
        let sig = p << (shift as u32);
        let lsb = ua.exp + ub.exp - 2 * frac_bits - shift;
        (sig, lsb)
    } else {
        (0u128, 0i32)
    };
    let (sig_c, lsb_c) = if uc.class == Class::Finite {
        (sig_to_top126::<F>(uc.sig), uc.exp - 126)
    } else {
        (0u128, 0i32)
    };
    let ar = add_aligned(sig_p, lsb_p, prod_sign, sig_c, lsb_c, uc.sign, fpcr.rmode());
    if ar.sig == 0 {
        return (zero_bits::<F>(ar.sign), flags);
    }
    let ro = round_pack::<F>(
        ar.sign,
        ar.sig,
        ar.lsb,
        ar.sticky,
        fpcr.rmode(),
        result_flush::<F>(fpcr),
    );
    (ro.bits, flags | ro.flags)
}

/// FP max/min.  `is_max`, `numeric` (FMAXNM/FMINNM).
pub(crate) fn fminmax_impl<F: Format>(
    a: u64,
    b: u64,
    fpcr: Fpcr,
    is_max: bool,
    numeric: bool,
) -> (u64, u32) {
    let (ua, fa) = unpack::<F>(a, fpcr, true);
    let (ub, fb) = unpack::<F>(b, fpcr, true);
    let flags = fa | fb;
    let a_nan = is_nan::<F>(a);
    let b_nan = is_nan::<F>(b);
    if a_nan || b_nan {
        if numeric && !is_snan::<F>(a) && !is_snan::<F>(b) && (a_nan ^ b_nan) {
            // FMAXNM/FMINNM ignore a single quiet NaN.
            let bits = if a_nan {
                flushed_bits::<F>(&ub, b)
            } else {
                flushed_bits::<F>(&ua, a)
            };
            return (bits, flags);
        }
        let r = process_nan2::<F>(a, b, fpcr);
        return (r.value, flags | r.flags);
    }
    if ua.class == Class::Zero && ub.class == Class::Zero {
        let s = if is_max {
            ua.sign && ub.sign
        } else {
            ua.sign || ub.sign
        };
        return (zero_bits::<F>(s), flags);
    }
    let ord = cmp_unpacked::<F>(&ua, &ub);
    let take_a = if is_max { ord >= 0 } else { ord <= 0 };
    let bits = if take_a {
        flushed_bits::<F>(&ua, a)
    } else {
        flushed_bits::<F>(&ub, b)
    };
    (bits, flags)
}

macro_rules! def_fmt_ops {
    ($T:ty, $F:ty, $mod:ident, $f16:expr) => {
        pub mod $mod {
            use super::*;
            pub type Bits = $T;
            const _: () = {
                // Ensure the bit width matches the format at compile time.
                assert!(<$F as Format>::BITS == (core::mem::size_of::<$T>() as u32) * 8);
            };
            #[inline]
            pub fn add(a: Bits, b: Bits, fpcr: Fpcr) -> FpResult<Bits> {
                let (v, f) = fadd_impl::<$F>(a as u64, b as u64, fpcr, false);
                FpResult::new(v as Bits, f)
            }
            #[inline]
            pub fn sub(a: Bits, b: Bits, fpcr: Fpcr) -> FpResult<Bits> {
                let (v, f) = fadd_impl::<$F>(a as u64, b as u64, fpcr, true);
                FpResult::new(v as Bits, f)
            }
            #[inline]
            pub fn mul(a: Bits, b: Bits, fpcr: Fpcr) -> FpResult<Bits> {
                let (v, f) = fmul_impl::<$F>(a as u64, b as u64, fpcr);
                FpResult::new(v as Bits, f)
            }
            #[inline]
            pub fn div(a: Bits, b: Bits, fpcr: Fpcr) -> FpResult<Bits> {
                let (v, f) = fdiv_impl::<$F>(a as u64, b as u64, fpcr);
                FpResult::new(v as Bits, f)
            }
            #[inline]
            pub fn sqrt(a: Bits, fpcr: Fpcr) -> FpResult<Bits> {
                let (v, f) = fsqrt_impl::<$F>(a as u64, fpcr);
                FpResult::new(v as Bits, f)
            }
            #[inline]
            pub fn fmadd(a: Bits, b: Bits, c: Bits, fpcr: Fpcr) -> FpResult<Bits> {
                let (v, f) = ffma_impl::<$F>(a as u64, b as u64, c as u64, fpcr, false, false);
                FpResult::new(v as Bits, f)
            }
            #[inline]
            pub fn fmsub(a: Bits, b: Bits, c: Bits, fpcr: Fpcr) -> FpResult<Bits> {
                let (v, f) = ffma_impl::<$F>(a as u64, b as u64, c as u64, fpcr, true, false);
                FpResult::new(v as Bits, f)
            }
            #[inline]
            pub fn fnmadd(a: Bits, b: Bits, c: Bits, fpcr: Fpcr) -> FpResult<Bits> {
                let (v, f) = ffma_impl::<$F>(a as u64, b as u64, c as u64, fpcr, true, true);
                FpResult::new(v as Bits, f)
            }
            #[inline]
            pub fn fnmsub(a: Bits, b: Bits, c: Bits, fpcr: Fpcr) -> FpResult<Bits> {
                let (v, f) = ffma_impl::<$F>(a as u64, b as u64, c as u64, fpcr, false, true);
                FpResult::new(v as Bits, f)
            }
            #[inline]
            pub fn max(a: Bits, b: Bits, fpcr: Fpcr) -> FpResult<Bits> {
                let (v, f) = fminmax_impl::<$F>(a as u64, b as u64, fpcr, true, false);
                FpResult::new(v as Bits, f)
            }
            #[inline]
            pub fn min(a: Bits, b: Bits, fpcr: Fpcr) -> FpResult<Bits> {
                let (v, f) = fminmax_impl::<$F>(a as u64, b as u64, fpcr, false, false);
                FpResult::new(v as Bits, f)
            }
            #[inline]
            pub fn maxnm(a: Bits, b: Bits, fpcr: Fpcr) -> FpResult<Bits> {
                let (v, f) = fminmax_impl::<$F>(a as u64, b as u64, fpcr, true, true);
                FpResult::new(v as Bits, f)
            }
            #[inline]
            pub fn minnm(a: Bits, b: Bits, fpcr: Fpcr) -> FpResult<Bits> {
                let (v, f) = fminmax_impl::<$F>(a as u64, b as u64, fpcr, false, true);
                FpResult::new(v as Bits, f)
            }
        }
    };
}

// Each module exposes short names; the crate root re-exports flat names
// fadd_f16/fadd_f32/fadd_f64 etc. via the wrappers below.
def_fmt_ops!(u16, F16, ops16, true);
def_fmt_ops!(u32, F32, ops32, false);
def_fmt_ops!(u64, F64, ops64, false);

pub use ops16::{add as fadd_f16, div as fdiv_f16, fmadd as fmadd_f16, max as fmax_f16, maxnm as fmaxnm_f16, min as fmin_f16, minnm as fminnm_f16, fmsub as fmsub_f16, mul as fmul_f16, fnmadd as fnmadd_f16, fnmsub as fnmsub_f16, sqrt as fsqrt_f16, sub as fsub_f16};
pub use ops32::{add as fadd_f32, div as fdiv_f32, fmadd as fmadd_f32, max as fmax_f32, maxnm as fmaxnm_f32, min as fmin_f32, minnm as fminnm_f32, fmsub as fmsub_f32, mul as fmul_f32, fnmadd as fnmadd_f32, fnmsub as fnmsub_f32, sqrt as fsqrt_f32, sub as fsub_f32};
pub use ops64::{add as fadd_f64, div as fdiv_f64, fmadd as fmadd_f64, max as fmax_f64, maxnm as fmaxnm_f64, min as fmin_f64, minnm as fminnm_f64, fmsub as fmsub_f64, mul as fmul_f64, fnmadd as fnmadd_f64, fnmsub as fnmsub_f64, sqrt as fsqrt_f64, sub as fsub_f64};

/// FABS (bitwise clear of sign bit; no exceptions).
#[inline]
pub fn fabs_f16(a: u16) -> u16 { a & 0x7FFF }
#[inline]
pub fn fabs_f32(a: u32) -> u32 { a & 0x7FFF_FFFF }
#[inline]
pub fn fabs_f64(a: u64) -> u64 { a & 0x7FFF_FFFF_FFFF_FFFF }

/// FNEG (bitwise sign flip; no exceptions even for SNaN).
#[inline]
pub fn fneg_f16(a: u16) -> u16 { a ^ 0x8000 }
#[inline]
pub fn fneg_f32(a: u32) -> u32 { a ^ 0x8000_0000 }
#[inline]
pub fn fneg_f64(a: u64) -> u64 { a ^ 0x8000_0000_0000_0000 }
