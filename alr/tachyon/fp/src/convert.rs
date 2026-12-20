//! Conversions: float<->float, float<->int, and FRINT (round to integral).

use crate::soft::*;
use crate::{FpResult, Fpcr};

// ---------------------------------------------------------------------------
// float <-> float (FCVT)
// ---------------------------------------------------------------------------

pub(crate) fn convert_impl<S: Format, D: Format>(bits: u64, fpcr: Fpcr) -> (u64, u32) {
    let sign = (bits & sign_mask::<S>()) != 0;
    if is_nan::<S>(bits) {
        let snan = is_snan::<S>(bits);
        let mut flags = if snan { IOC } else { 0 };
        if fpcr.dn() {
            return (default_nan::<D>(), flags);
        }
        let sf = bits & frac_mask::<S>();
        let df = if S::FRAC_BITS >= D::FRAC_BITS {
            sf >> (S::FRAC_BITS - D::FRAC_BITS)
        } else {
            sf << (D::FRAC_BITS - S::FRAC_BITS)
        };
        let df = if snan { df | (1u64 << (D::FRAC_BITS - 1)) } else { df };
        let out = (if sign { sign_mask::<D>() } else { 0 })
            | (exp_field_mask::<D>() << D::FRAC_BITS)
            | df;
        flags |= 0;
        return (out, flags);
    }
    // Half-precision conversions do not apply flush in our Arm/QEMU oracle
    // behaviour; single/double sources apply FPCR.FZ.
    let allow_flush = !S::IS_HALF;
    let (us, fu) = unpack::<S>(bits, fpcr, allow_flush);
    let mut flags = fu;
    if us.class == Class::Zero {
        return (zero_bits::<D>(us.sign), flags);
    }
    if us.class == Class::Inf {
        return (inf_bits::<D>(us.sign), flags);
    }
    let fz_dest = !D::IS_HALF && fpcr.fz();
    let lsb_exp = us.exp - S::FRAC_BITS as i32;
    let ro = round_pack::<D>(
        us.sign,
        us.sig as u128,
        lsb_exp,
        false,
        fpcr.rmode(),
        fz_dest,
    );
    flags |= ro.flags;
    (ro.bits, flags)
}

macro_rules! cvt_float {
    ($srcT:ty, $dstT:ty, $S:ty, $D:ty, $name:ident) => {
        #[inline]
        pub fn $name(a: $srcT, fpcr: Fpcr) -> FpResult<$dstT> {
            let (v, f) = convert_impl::<$S, $D>(a as u64, fpcr);
            FpResult::new(v as $dstT, f)
        }
    };
}

use crate::soft::{F16, F32, F64};

cvt_float!(u32, u16, F32, F16, fcvt_f32_to_f16);
cvt_float!(u16, u32, F16, F32, fcvt_f16_to_f32);
cvt_float!(u64, u16, F64, F16, fcvt_f64_to_f16);
cvt_float!(u16, u64, F16, F64, fcvt_f16_to_f64);
cvt_float!(u64, u32, F64, F32, fcvt_f64_to_f32);
cvt_float!(u32, u64, F32, F64, fcvt_f32_to_f64);

// ---------------------------------------------------------------------------
// float -> int (FCVT[NPMZ][SU] / FCVTAS / FCVTAU)
// ---------------------------------------------------------------------------

/// `rmode` is the instruction's fixed rounding mode (RMode::RA for FCVTAS/U).
/// `dst_bits` is 32 or 64.  Returns sign-extended-to-64 bits for signed
/// results and zero-extended bits for unsigned results.
pub(crate) fn to_int_impl<F: Format>(
    bits: u64,
    rmode: RMode,
    signed: bool,
    dst_bits: u32,
    fpcr: Fpcr,
) -> (u64, u32) {
    let (u, fu) = unpack::<F>(bits, fpcr, true);
    let mut flags = fu;
    if is_nan::<F>(bits) {
        return (0, flags | IOC);
    }
    let frac_bits = F::FRAC_BITS as i32;
    let sat_max: u64 = if signed {
        if dst_bits == 32 { 0x7FFF_FFFF } else { 0x7FFF_FFFF_FFFF_FFFF }
    } else if dst_bits == 32 {
        0xFFFF_FFFF
    } else {
        0xFFFF_FFFF_FFFF_FFFF
    };
    let sat_min: u64 = if dst_bits == 32 { 0xFFFF_FFFF_8000_0000 } else { 0x8000_0000_0000_0000 };
    if u.class == Class::Inf {
        let val = if signed {
            if u.sign { sat_min } else { sat_max }
        } else if u.sign {
            0
        } else {
            sat_max
        };
        return (val, flags | IOC);
    }
    if u.class == Class::Zero {
        return (0, flags);
    }
    // Finite value = sig * 2^(exp - frac_bits).
    let f = frac_bits - u.exp; // number of fractional bits if > 0
    let sign = u.sign;
    let mut inexact = false;
    let mag: u128;
    if f > 0 {
        let (kept, guard, sticky) = extract_round(u.sig as u128, false, f);
        let mut k = kept;
        inexact = guard || sticky;
        if should_inc(rmode, sign, guard, sticky, (k & 1) != 0) {
            k += 1;
        }
        mag = k;
    } else {
        let sh = -f;
        let sbits = 64 - u.sig.leading_zeros() as i32;
        if sh >= 128 || sbits + sh > 127 {
            // Far beyond every target range: saturate.
            let val = if signed {
                if sign { sat_min } else { sat_max }
            } else if sign {
                0
            } else {
                sat_max
            };
            return (val, flags | IOC);
        }
        mag = (u.sig as u128) << (sh as u32);
    }
    if signed {
        if sign && mag > 0 {
            let lim: u128 = 1u128 << (dst_bits - 1);
            if mag > lim {
                return (sat_min, flags | IOC);
            }
            let v = (mag as i128).wrapping_neg() as i64 as u64;
            if inexact {
                flags |= IXC;
            }
            (v, flags)
        } else {
            let lim: u128 = (1u128 << (dst_bits - 1)) - 1;
            if mag > lim {
                return (sat_max, flags | IOC);
            }
            if inexact {
                flags |= IXC;
            }
            (mag as u64, flags)
        }
    } else {
        if mag == 0 {
            if inexact {
                flags |= IXC;
            }
            return (0, flags);
        }
        let lim: u128 = if dst_bits == 32 { 0xFFFF_FFFFu128 } else { u64::MAX as u128 };
        if sign {
            return (0, flags | IOC);
        }
        if mag > lim {
            return (sat_max, flags | IOC);
        }
        if inexact {
            flags |= IXC;
        }
        (mag as u64, flags)
    }
}

macro_rules! to_int_api {
    ($srcT:ty, $F:ty, $w:ident, $i32name:ident, $u32name:ident, $i64name:ident, $u64name:ident) => {
        #[inline]
        pub fn $i32name(a: $srcT, rmode: RMode, fpcr: Fpcr) -> FpResult<i32> {
            let (v, f) = to_int_impl::<$F>(a as u64, rmode, true, 32, fpcr);
            FpResult::new(v as u32 as i32, f)
        }
        #[inline]
        pub fn $u32name(a: $srcT, rmode: RMode, fpcr: Fpcr) -> FpResult<u32> {
            let (v, f) = to_int_impl::<$F>(a as u64, rmode, false, 32, fpcr);
            FpResult::new(v as u32, f)
        }
        #[inline]
        pub fn $i64name(a: $srcT, rmode: RMode, fpcr: Fpcr) -> FpResult<i64> {
            let (v, f) = to_int_impl::<$F>(a as u64, rmode, true, 64, fpcr);
            FpResult::new(v as i64, f)
        }
        #[inline]
        pub fn $u64name(a: $srcT, rmode: RMode, fpcr: Fpcr) -> FpResult<u64> {
            let (v, f) = to_int_impl::<$F>(a as u64, rmode, false, 64, fpcr);
            FpResult::new(v, f)
        }
    };
}

to_int_api!(u16, F16, f16, fcvt_f16_to_i32_s, fcvt_f16_to_u32, fcvt_f16_to_i64_s, fcvt_f16_to_u64);
to_int_api!(u32, F32, f32, fcvt_f32_to_i32_s, fcvt_f32_to_u32, fcvt_f32_to_i64_s, fcvt_f32_to_u64);
to_int_api!(u64, F64, f64, fcvt_f64_to_i32_s, fcvt_f64_to_u32, fcvt_f64_to_i64_s, fcvt_f64_to_u64);

// ---------------------------------------------------------------------------
// int -> float (SCVTF / UCVTF)
// ---------------------------------------------------------------------------

pub(crate) fn from_int_impl<D: Format>(
    value: u64,
    signed: bool,
    src_bits: u32,
    fpcr: Fpcr,
) -> (u64, u32) {
    let (sign, mag): (bool, u128) = if signed {
        let v = if src_bits == 32 { value as u32 as i32 as i64 } else { value as i64 };
        if v < 0 {
            (true, (v as i128).wrapping_neg() as u128)
        } else {
            (false, v as u128)
        }
    } else {
        let v = if src_bits == 32 { (value as u32) as u128 } else { value as u128 };
        (false, v)
    };
    if mag == 0 {
        return (zero_bits::<D>(false), 0);
    }
    let ro = round_pack::<D>(sign, mag, 0, false, fpcr.rmode(), false);
    (ro.bits, ro.flags)
}

// Generate all 12 int->float conversions explicitly.
macro_rules! from_int_all {
    ($dstT:ty, $F:ty, $sc32:ident, $uc32:ident, $sc64:ident, $uc64:ident) => {
        #[inline]
        pub fn $sc32(a: i32, fpcr: Fpcr) -> FpResult<$dstT> {
            let (v, f) = from_int_impl::<$F>(a as u32 as u64, true, 32, fpcr);
            FpResult::new(v as $dstT, f)
        }
        #[inline]
        pub fn $uc32(a: u32, fpcr: Fpcr) -> FpResult<$dstT> {
            let (v, f) = from_int_impl::<$F>(a as u64, false, 32, fpcr);
            FpResult::new(v as $dstT, f)
        }
        #[inline]
        pub fn $sc64(a: i64, fpcr: Fpcr) -> FpResult<$dstT> {
            let (v, f) = from_int_impl::<$F>(a as u64, true, 64, fpcr);
            FpResult::new(v as $dstT, f)
        }
        #[inline]
        pub fn $uc64(a: u64, fpcr: Fpcr) -> FpResult<$dstT> {
            let (v, f) = from_int_impl::<$F>(a, false, 64, fpcr);
            FpResult::new(v as $dstT, f)
        }
    };
}
from_int_all!(u16, F16, scvtf_i32_f16, ucvtf_u32_f16, scvtf_i64_f16, ucvtf_u64_f16);
from_int_all!(u32, F32, scvtf_i32_f32, ucvtf_u32_f32, scvtf_i64_f32, ucvtf_u64_f32);
from_int_all!(u64, F64, scvtf_i32_f64, ucvtf_u32_f64, scvtf_i64_f64, ucvtf_u64_f64);

// ---------------------------------------------------------------------------
// FRINT family
// ---------------------------------------------------------------------------

pub(crate) fn round_int_impl<F: Format>(
    bits: u64,
    mode: RMode,
    exact: bool,
    fpcr: Fpcr,
) -> (u64, u32) {
    let (u, fu) = unpack::<F>(bits, fpcr, true);
    let flags = fu;
    if is_nan::<F>(bits) {
        let r = process_nan1::<F>(bits, fpcr);
        return (r.value, flags | r.flags);
    }
    if u.class == Class::Inf {
        return (bits, flags);
    }
    if u.class == Class::Zero {
        return (zero_bits::<F>(u.sign), flags);
    }
    let frac_bits = F::FRAC_BITS as i32;
    if u.exp >= frac_bits {
        // Already an integral value.
        return (bits, flags);
    }
    let f = frac_bits - u.exp;
    let (kept, guard, sticky) = extract_round(u.sig as u128, false, f);
    let inexact = guard || sticky;
    let mut k = kept;
    if should_inc(mode, u.sign, guard, sticky, (k & 1) != 0) {
        k += 1;
    }
    let mut out_flags = flags;
    if exact && inexact {
        out_flags |= IXC;
    }
    if k == 0 {
        return (zero_bits::<F>(u.sign), out_flags);
    }
    let ro = round_pack::<F>(u.sign, k, 0, false, RMode::RN, false);
    (ro.bits, out_flags)
}

macro_rules! frint_api {
    ($T:ty, $F:ty, $n:ident, $p:ident, $m:ident, $z:ident, $a:ident, $x:ident, $i:ident) => {
        #[inline]
        pub fn $n(val: $T, fpcr: Fpcr) -> FpResult<$T> {
            let (v, f) = round_int_impl::<$F>(val as u64, RMode::RN, false, fpcr);
            FpResult::new(v as $T, f)
        }
        #[inline]
        pub fn $p(val: $T, fpcr: Fpcr) -> FpResult<$T> {
            let (v, f) = round_int_impl::<$F>(val as u64, RMode::RP, false, fpcr);
            FpResult::new(v as $T, f)
        }
        #[inline]
        pub fn $m(val: $T, fpcr: Fpcr) -> FpResult<$T> {
            let (v, f) = round_int_impl::<$F>(val as u64, RMode::RM, false, fpcr);
            FpResult::new(v as $T, f)
        }
        #[inline]
        pub fn $z(val: $T, fpcr: Fpcr) -> FpResult<$T> {
            let (v, f) = round_int_impl::<$F>(val as u64, RMode::RZ, false, fpcr);
            FpResult::new(v as $T, f)
        }
        #[inline]
        pub fn $a(val: $T, fpcr: Fpcr) -> FpResult<$T> {
            let (v, f) = round_int_impl::<$F>(val as u64, RMode::RA, false, fpcr);
            FpResult::new(v as $T, f)
        }
        #[inline]
        pub fn $x(val: $T, fpcr: Fpcr) -> FpResult<$T> {
            let (v, f) = round_int_impl::<$F>(val as u64, fpcr.rmode(), true, fpcr);
            FpResult::new(v as $T, f)
        }
        #[inline]
        pub fn $i(val: $T, fpcr: Fpcr) -> FpResult<$T> {
            let (v, f) = round_int_impl::<$F>(val as u64, fpcr.rmode(), false, fpcr);
            FpResult::new(v as $T, f)
        }
    };
}
frint_api!(u16, F16, frintn_f16, frintp_f16, frintm_f16, frintz_f16, frinta_f16, frintx_f16, frinti_f16);
frint_api!(u32, F32, frintn_f32, frintp_f32, frintm_f32, frintz_f32, frinta_f32, frintx_f32, frinti_f32);
frint_api!(u64, F64, frintn_f64, frintp_f64, frintm_f64, frintz_f64, frinta_f64, frintx_f64, frinti_f64);
