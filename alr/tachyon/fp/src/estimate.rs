//! Estimate instructions: FRECPE, FRSQRTE, FRECPS, FRSQRTS.
//!
//! The ARM reciprocal estimate is not an algebraic approximation: the Arm ARM
//! specifies exact table-based 8-bit significands with deterministic exponent
//! adjustment.  The three tables below were extracted from the Arm ARM
//! pseudocode tables and validated exhaustively for f16 and against the qemu
//! oracle for f32/f64.

use crate::soft::*;
use crate::{FpResult, Fpcr};

include!("est_tables.rs");

#[inline]
fn pack_estimate<F: Format>(
    sign: bool,
    t: u8,
    ep: i32,
    fpcr: Fpcr,
) -> (u64, u32) {
    let frac_bits = F::FRAC_BITS as i32;
    let sm = if sign { sign_mask::<F>() } else { 0 };
    let maxef = max_exp_field::<F>() as i32;
    if ep > maxef {
        // Standard overflow selection uses FPCR.RMode.
        let inf = match fpcr.rmode() {
            RMode::RN => true,
            RMode::RZ => false,
            RMode::RP => !sign,
            RMode::RM => sign,
            RMode::RA => true,
        };
        let bits = if inf { inf_bits::<F>(sign) } else { max_finite_bits::<F>(sign) };
        return (bits, OFC | IXC);
    }
    if ep >= 1 {
        let frac = (t as u64) << (F::FRAC_BITS - 8);
        let bits = sm | ((ep as u64) << F::FRAC_BITS) | frac;
        return (bits, 0);
    }
    // Subnormal result (ep is -1 or 0 for valid finite inputs).
    if result_flush::<F>(fpcr) {
        return (sm, UFC);
    }
    let shift = ep - 1 + frac_bits - 8;
    debug_assert!(shift >= 0 && shift < 64);
    let frac = (256u64 + t as u64) << (shift as u32);
    debug_assert!(frac < (1u64 << F::FRAC_BITS));
    (sm | frac, 0)
}

pub(crate) fn frecpe_impl<F: Format>(bits: u64, fpcr: Fpcr) -> (u64, u32) {
    let (u, fu) = unpack::<F>(bits, fpcr, true);
    let mut flags = fu;
    if is_nan::<F>(bits) {
        let r = process_nan1::<F>(bits, fpcr);
        return (r.value, flags | r.flags);
    }
    let sign = u.sign;
    match u.class {
        Class::Inf => return (zero_bits::<F>(sign), flags),
        Class::Zero => return (inf_bits::<F>(sign), flags | DZC),
        Class::Finite => {}
        _ => unreachable!(),
    }
    let frac_field = u.sig - (1u64 << F::FRAC_BITS);
    let idx = (frac_field >> (F::FRAC_BITS - 8)) as usize;
    let t = TREC[idx];
    let e_eff = u.exp + F::BIAS;
    let ep = 2 * F::BIAS - 1 - e_eff;
    let (out, f) = pack_estimate::<F>(sign, t, ep, fpcr);
    flags |= f;
    (out, flags)
}

pub(crate) fn frsqrte_impl<F: Format>(bits: u64, fpcr: Fpcr) -> (u64, u32) {
    let (u, fu) = unpack::<F>(bits, fpcr, true);
    let mut flags = fu;
    if is_nan::<F>(bits) {
        let r = process_nan1::<F>(bits, fpcr);
        return (r.value, flags | r.flags);
    }
    let sign = u.sign;
    match u.class {
        Class::Inf => {
            if sign {
                return (default_nan::<F>(), flags | IOC);
            }
            return (zero_bits::<F>(false), flags);
        }
        Class::Zero => return (inf_bits::<F>(sign), flags | DZC),
        Class::Finite => {}
        _ => unreachable!(),
    }
    if sign {
        return (default_nan::<F>(), flags | IOC);
    }
    let frac_field = u.sig - (1u64 << F::FRAC_BITS);
    let idx = (frac_field >> (F::FRAC_BITS - 7)) as usize;
    let e_in = u.exp; // unbiased exponent
    let tab = if (e_in & 1) == 0 { &TA } else { &TB };
    let t = tab[idx];
    let ep = F::BIAS - ((e_in + 2) >> 1);
    // FRSQRTE never overflows/underflows for normal IEEE formats, but reuse
    // the same robust packer.
    let (out, f) = pack_estimate::<F>(false, t, ep, fpcr);
    flags |= f;
    (out, flags)
}

fn fused_step_impl<F: Format>(a: u64, b: u64, fpcr: Fpcr, is_rsqrt: bool) -> (u64, u32) {
    let ae = flip_sign::<F>(a);
    let (ua, fa) = unpack::<F>(ae, fpcr, true);
    let (ub, fb) = unpack::<F>(b, fpcr, true);
    let mut flags = fa | fb;
    if is_nan::<F>(ae) || is_nan::<F>(b) {
        let r = process_nan2::<F>(ae, b, fpcr);
        return (r.value, flags | r.flags);
    }
    let const_bits = if is_rsqrt {
        // 1.5 for the zero special case of FRSQRTS.
        ((F::BIAS as u64) << F::FRAC_BITS) | (1u64 << (F::FRAC_BITS - 1))
    } else {
        // 2.0
        (F::BIAS as u64 + 1) << F::FRAC_BITS
    };
    let a_zero = ua.class == Class::Zero;
    let b_zero = ub.class == Class::Zero;
    if a_zero || b_zero {
        return (const_bits, flags);
    }
    let prod_sign = ua.sign ^ ub.sign; // ua already has the flipped sign of -a
    if ua.class == Class::Inf || ub.class == Class::Inf {
        return (inf_bits::<F>(prod_sign), flags);
    }
    // Finite non-zero operands.
    let frac_bits = F::FRAC_BITS as i32;
    let p = (ua.sig as u128) * (ub.sig as u128);
    let msb = 127 - p.leading_zeros() as i32;
    let shift = 126 - msb;
    let sig_p = p << (shift as u32);
    let lsb_p = ua.exp + ub.exp - 2 * frac_bits - shift;
    // Addend constant 2.0 or 3.0 (positive).
    let add_bits = if is_rsqrt {
        ((F::BIAS as u64 + 1) << F::FRAC_BITS) | (1u64 << (F::FRAC_BITS - 1))
    } else {
        (F::BIAS as u64 + 1) << F::FRAC_BITS
    };
    let (uc, _fc) = unpack::<F>(add_bits, fpcr, false);
    let sig_c = sig_to_top126::<F>(uc.sig);
    let lsb_c = uc.exp - 126;
    let ar = add_aligned(sig_p, lsb_p, prod_sign, sig_c, lsb_c, false, fpcr.rmode());
    if ar.sig == 0 {
        return (zero_bits::<F>(ar.sign), flags);
    }
    let lsb_final = ar.lsb - if is_rsqrt { 1 } else { 0 };
    let ro = round_pack::<F>(
        ar.sign,
        ar.sig,
        lsb_final,
        ar.sticky,
        fpcr.rmode(),
        result_flush::<F>(fpcr),
    );
    flags |= ro.flags;
    (ro.bits, flags)
}

macro_rules! est_api {
    ($T:ty, $F:ty, $recpe:ident, $rsqrte:ident, $recps:ident, $rsqrts:ident) => {
        #[inline]
        pub fn $recpe(a: $T, fpcr: Fpcr) -> FpResult<$T> {
            let (v, f) = frecpe_impl::<$F>(a as u64, fpcr);
            FpResult::new(v as $T, f)
        }
        #[inline]
        pub fn $rsqrte(a: $T, fpcr: Fpcr) -> FpResult<$T> {
            let (v, f) = frsqrte_impl::<$F>(a as u64, fpcr);
            FpResult::new(v as $T, f)
        }
        #[inline]
        pub fn $recps(a: $T, b: $T, fpcr: Fpcr) -> FpResult<$T> {
            let (v, f) = fused_step_impl::<$F>(a as u64, b as u64, fpcr, false);
            FpResult::new(v as $T, f)
        }
        #[inline]
        pub fn $rsqrts(a: $T, b: $T, fpcr: Fpcr) -> FpResult<$T> {
            let (v, f) = fused_step_impl::<$F>(a as u64, b as u64, fpcr, true);
            FpResult::new(v as $T, f)
        }
    };
}
use crate::soft::{F16, F32, F64};
est_api!(u16, F16, frecpe_f16, frsqrte_f16, frecps_f16, frsqrts_f16);
est_api!(u32, F32, frecpe_f32, frsqrte_f32, frecps_f32, frsqrts_f32);
est_api!(u64, F64, frecpe_f64, frsqrte_f64, frecps_f64, frsqrts_f64);
