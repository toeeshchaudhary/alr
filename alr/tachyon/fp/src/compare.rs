//! Floating-point compare helpers (FCMP, FCMPE, FCCMP, FCCMPE).

use crate::soft::*;
use crate::scalar::cmp_unpacked;
use crate::{FpResult, Fpcr};

/// ARM NZCV nibble encoding returned by the compare helpers:
/// bit3 = N, bit2 = Z, bit1 = C, bit0 = V.
/// The translator places it into PSTATE with `(nzcv as u32) << 28`.
pub const NZCV_EQUAL: u8 = 0b0110; // Z=1 C=1
pub const NZCV_LESS: u8 = 0b1000; // N=1
pub const NZCV_GREATER: u8 = 0b0010; // C=1
pub const NZCV_UNORDERED: u8 = 0b0011; // C=1 V=1

pub(crate) fn fcmp_impl<F: Format>(
    a: u64,
    b: u64,
    signal_all_nan: bool,
    fpcr: Fpcr,
) -> (u8, u32) {
    let (ua, fa) = unpack::<F>(a, fpcr, true);
    let (ub, fb) = unpack::<F>(b, fpcr, true);
    let mut flags = fa | fb;
    if is_nan::<F>(a) || is_nan::<F>(b) {
        if signal_all_nan {
            flags |= IOC;
        } else if is_snan::<F>(a) || is_snan::<F>(b) {
            flags |= IOC;
        }
        return (NZCV_UNORDERED, flags);
    }
    let c = cmp_unpacked::<F>(&ua, &ub);
    let nz = if c == 0 {
        NZCV_EQUAL
    } else if c < 0 {
        NZCV_LESS
    } else {
        NZCV_GREATER
    };
    (nz, flags)
}

macro_rules! cmp_api {
    ($T:ty, $F:ty, $fcmp:ident, $fcmpe:ident, $fcmp0:ident, $fcmpe0:ident, $fccmp:ident, $fccmpe:ident) => {
        #[inline]
        pub fn $fcmp(a: $T, b: $T, fpcr: Fpcr) -> FpResult<u8> {
            let (nz, f) = fcmp_impl::<$F>(a as u64, b as u64, false, fpcr);
            FpResult::new(nz, f)
        }
        #[inline]
        pub fn $fcmpe(a: $T, b: $T, fpcr: Fpcr) -> FpResult<u8> {
            let (nz, f) = fcmp_impl::<$F>(a as u64, b as u64, true, fpcr);
            FpResult::new(nz, f)
        }
        #[inline]
        pub fn $fcmp0(a: $T, fpcr: Fpcr) -> FpResult<u8> {
            let (nz, f) = fcmp_impl::<$F>(a as u64, 0, false, fpcr);
            FpResult::new(nz, f)
        }
        #[inline]
        pub fn $fcmpe0(a: $T, fpcr: Fpcr) -> FpResult<u8> {
            let (nz, f) = fcmp_impl::<$F>(a as u64, 0, true, fpcr);
            FpResult::new(nz, f)
        }
        #[inline]
        pub fn $fccmp(a: $T, b: $T, cond: bool, else_nzcv: u8, fpcr: Fpcr) -> FpResult<u8> {
            if cond {
                let (nz, f) = fcmp_impl::<$F>(a as u64, b as u64, false, fpcr);
                FpResult::new(nz & 0b1111, f)
            } else {
                FpResult::new(else_nzcv & 0b1111, 0)
            }
        }
        #[inline]
        pub fn $fccmpe(a: $T, b: $T, cond: bool, else_nzcv: u8, fpcr: Fpcr) -> FpResult<u8> {
            if cond {
                let (nz, f) = fcmp_impl::<$F>(a as u64, b as u64, true, fpcr);
                FpResult::new(nz & 0b1111, f)
            } else {
                FpResult::new(else_nzcv & 0b1111, 0)
            }
        }
    };
}
use crate::soft::{F16, F32, F64};

cmp_api!(u16, F16, fcmp_f16, fcmpe_f16, fcmp_zero_f16, fcmpe_zero_f16, fccmp_f16, fccmpe_f16);
cmp_api!(u32, F32, fcmp_f32, fcmpe_f32, fcmp_zero_f32, fcmpe_zero_f32, fccmp_f32, fccmpe_f32);
cmp_api!(u64, F64, fcmp_f64, fcmpe_f64, fcmp_zero_f64, fcmpe_zero_f64, fccmp_f64, fccmpe_f64);
