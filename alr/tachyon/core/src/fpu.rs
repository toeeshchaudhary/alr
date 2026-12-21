//! Interpreter semantics for the `fpu` instruction group: the scalar
//! floating-point data-processing instructions (half, single and double
//! precision).
//!
//! All arithmetic is delegated to the `tachyon-fp` crate so that NaN
//! propagation, rounding modes (FPCR.RMode), flush-to-zero, default-NaN and
//! cumulative FPSR flags match AArch64 exactly.  Scalar FP destinations are
//! written with the upper bits of the 128-bit vector register zeroed.

use crate::cpu::Cpu;
use crate::interp::{cond_holds, Fault};
use tachyon_a64::{FpBinaryOp, FpFmaOp, FpRound, FpType, FpUnaryOp, Insn};
use tachyon_fp::*;

// ---------------------------------------------------------------------------
// Register access helpers
// ---------------------------------------------------------------------------

/// Read the scalar value of `cpu.v[r]` for precision `ft`, truncated to its
/// width and zero-extended into a `u64`.
#[inline]
fn get(cpu: &Cpu, r: u8, ft: FpType) -> u64 {
    let v = cpu.v[r as usize] as u64;
    match ft {
        FpType::H => v & 0xFFFF,
        FpType::S => v & 0xFFFF_FFFF,
        FpType::D => v,
    }
}

/// Write the low bits of `val` to `cpu.v[r]` for precision `ft`, zeroing the
/// rest of the 128-bit register (architectural scalar-FP write behaviour).
#[inline]
fn put(cpu: &mut Cpu, r: u8, ft: FpType, val: u64) {
    cpu.v[r as usize] = match ft {
        FpType::H => (val & 0xFFFF) as u128,
        FpType::S => (val & 0xFFFF_FFFF) as u128,
        FpType::D => val as u128,
    };
}

#[inline]
fn fpcr_of(cpu: &Cpu) -> Fpcr {
    Fpcr::from_bits(cpu.fpcr as u32)
}

#[inline]
fn add_flags(cpu: &mut Cpu, flags: u32) {
    cpu.fpsr |= flags as u64;
}

/// Extract `(value, flags)` from an `FpResult<T>` whose value converts to u64.
#[inline]
fn res<T: Into<u64>>(r: FpResult<T>) -> (u64, u32) {
    (r.value.into(), r.flags)
}

/// Extract `(value, flags)` from a signed 32-bit conversion: the destination is
/// a W register, so the result is written zero-extended into 64 bits.
#[inline]
fn res_i32(r: FpResult<i32>) -> (u64, u32) {
    ((r.value as u32) as u64, r.flags)
}

/// Extract `(value, flags)` from a signed 64-bit conversion.
#[inline]
fn res_i64(r: FpResult<i64>) -> (u64, u32) {
    (r.value as u64, r.flags)
}

// ---------------------------------------------------------------------------
// Per-operation semantics
// ---------------------------------------------------------------------------

fn exec_unary(ft: FpType, op: FpUnaryOp, a: u64, fpcr: Fpcr) -> (u64, u32) {
    match op {
        FpUnaryOp::Fmov => return (a, 0),
        FpUnaryOp::Fabs => {
            return (
                match ft {
                    FpType::H => fabs_f16(a as u16) as u64,
                    FpType::S => fabs_f32(a as u32) as u64,
                    FpType::D => fabs_f64(a),
                },
                0,
            )
        }
        FpUnaryOp::Fneg => {
            return (
                match ft {
                    FpType::H => fneg_f16(a as u16) as u64,
                    FpType::S => fneg_f32(a as u32) as u64,
                    FpType::D => fneg_f64(a),
                },
                0,
            )
        }
        FpUnaryOp::Fsqrt => {
            return match ft {
                FpType::H => res(fsqrt_f16(a as u16, fpcr)),
                FpType::S => res(fsqrt_f32(a as u32, fpcr)),
                FpType::D => res(fsqrt_f64(a, fpcr)),
            }
        }
        _ => {}
    }
    match (ft, op) {
        (FpType::H, FpUnaryOp::Frintn) => res(frintn_f16(a as u16, fpcr)),
        (FpType::H, FpUnaryOp::Frintp) => res(frintp_f16(a as u16, fpcr)),
        (FpType::H, FpUnaryOp::Frintm) => res(frintm_f16(a as u16, fpcr)),
        (FpType::H, FpUnaryOp::Frintz) => res(frintz_f16(a as u16, fpcr)),
        (FpType::H, FpUnaryOp::Frinta) => res(frinta_f16(a as u16, fpcr)),
        (FpType::H, FpUnaryOp::Frintx) => res(frintx_f16(a as u16, fpcr)),
        (FpType::H, FpUnaryOp::Frinti) => res(frinti_f16(a as u16, fpcr)),
        (FpType::S, FpUnaryOp::Frintn) => res(frintn_f32(a as u32, fpcr)),
        (FpType::S, FpUnaryOp::Frintp) => res(frintp_f32(a as u32, fpcr)),
        (FpType::S, FpUnaryOp::Frintm) => res(frintm_f32(a as u32, fpcr)),
        (FpType::S, FpUnaryOp::Frintz) => res(frintz_f32(a as u32, fpcr)),
        (FpType::S, FpUnaryOp::Frinta) => res(frinta_f32(a as u32, fpcr)),
        (FpType::S, FpUnaryOp::Frintx) => res(frintx_f32(a as u32, fpcr)),
        (FpType::S, FpUnaryOp::Frinti) => res(frinti_f32(a as u32, fpcr)),
        (FpType::D, FpUnaryOp::Frintn) => res(frintn_f64(a, fpcr)),
        (FpType::D, FpUnaryOp::Frintp) => res(frintp_f64(a, fpcr)),
        (FpType::D, FpUnaryOp::Frintm) => res(frintm_f64(a, fpcr)),
        (FpType::D, FpUnaryOp::Frintz) => res(frintz_f64(a, fpcr)),
        (FpType::D, FpUnaryOp::Frinta) => res(frinta_f64(a, fpcr)),
        (FpType::D, FpUnaryOp::Frintx) => res(frintx_f64(a, fpcr)),
        (FpType::D, FpUnaryOp::Frinti) => res(frinti_f64(a, fpcr)),
        _ => unreachable!("unhandled unary FP op {op:?} for {ft:?}"),
    }
}

fn exec_binary(ft: FpType, op: FpBinaryOp, a: u64, b: u64, fpcr: Fpcr) -> (u64, u32) {
    // FNMUL is multiply followed by result negation (single rounding).
    if op == FpBinaryOp::Fnmul {
        let (v, f) = exec_binary(ft, FpBinaryOp::Fmul, a, b, fpcr);
        let neg = match ft {
            FpType::H => fneg_f16(v as u16) as u64,
            FpType::S => fneg_f32(v as u32) as u64,
            FpType::D => fneg_f64(v),
        };
        return (neg, f);
    }
    match (ft, op) {
        (FpType::H, FpBinaryOp::Fmul) => res(fmul_f16(a as u16, b as u16, fpcr)),
        (FpType::H, FpBinaryOp::Fdiv) => res(fdiv_f16(a as u16, b as u16, fpcr)),
        (FpType::H, FpBinaryOp::Fadd) => res(fadd_f16(a as u16, b as u16, fpcr)),
        (FpType::H, FpBinaryOp::Fsub) => res(fsub_f16(a as u16, b as u16, fpcr)),
        (FpType::H, FpBinaryOp::Fmax) => res(fmax_f16(a as u16, b as u16, fpcr)),
        (FpType::H, FpBinaryOp::Fmin) => res(fmin_f16(a as u16, b as u16, fpcr)),
        (FpType::H, FpBinaryOp::Fmaxnm) => res(fmaxnm_f16(a as u16, b as u16, fpcr)),
        (FpType::H, FpBinaryOp::Fminnm) => res(fminnm_f16(a as u16, b as u16, fpcr)),
        (FpType::S, FpBinaryOp::Fmul) => res(fmul_f32(a as u32, b as u32, fpcr)),
        (FpType::S, FpBinaryOp::Fdiv) => res(fdiv_f32(a as u32, b as u32, fpcr)),
        (FpType::S, FpBinaryOp::Fadd) => res(fadd_f32(a as u32, b as u32, fpcr)),
        (FpType::S, FpBinaryOp::Fsub) => res(fsub_f32(a as u32, b as u32, fpcr)),
        (FpType::S, FpBinaryOp::Fmax) => res(fmax_f32(a as u32, b as u32, fpcr)),
        (FpType::S, FpBinaryOp::Fmin) => res(fmin_f32(a as u32, b as u32, fpcr)),
        (FpType::S, FpBinaryOp::Fmaxnm) => res(fmaxnm_f32(a as u32, b as u32, fpcr)),
        (FpType::S, FpBinaryOp::Fminnm) => res(fminnm_f32(a as u32, b as u32, fpcr)),
        (FpType::D, FpBinaryOp::Fmul) => res(fmul_f64(a, b, fpcr)),
        (FpType::D, FpBinaryOp::Fdiv) => res(fdiv_f64(a, b, fpcr)),
        (FpType::D, FpBinaryOp::Fadd) => res(fadd_f64(a, b, fpcr)),
        (FpType::D, FpBinaryOp::Fsub) => res(fsub_f64(a, b, fpcr)),
        (FpType::D, FpBinaryOp::Fmax) => res(fmax_f64(a, b, fpcr)),
        (FpType::D, FpBinaryOp::Fmin) => res(fmin_f64(a, b, fpcr)),
        (FpType::D, FpBinaryOp::Fmaxnm) => res(fmaxnm_f64(a, b, fpcr)),
        (FpType::D, FpBinaryOp::Fminnm) => res(fminnm_f64(a, b, fpcr)),
        _ => unreachable!("unhandled binary FP op {op:?} for {ft:?}"),
    }
}

fn exec_fma(ft: FpType, op: FpFmaOp, a: u64, b: u64, c: u64, fpcr: Fpcr) -> (u64, u32) {
    match (ft, op) {
        (FpType::H, FpFmaOp::Fmadd) => res(fmadd_f16(a as u16, b as u16, c as u16, fpcr)),
        (FpType::H, FpFmaOp::Fmsub) => res(fmsub_f16(a as u16, b as u16, c as u16, fpcr)),
        (FpType::H, FpFmaOp::Fnmadd) => res(fnmadd_f16(a as u16, b as u16, c as u16, fpcr)),
        (FpType::H, FpFmaOp::Fnmsub) => res(fnmsub_f16(a as u16, b as u16, c as u16, fpcr)),
        (FpType::S, FpFmaOp::Fmadd) => res(fmadd_f32(a as u32, b as u32, c as u32, fpcr)),
        (FpType::S, FpFmaOp::Fmsub) => res(fmsub_f32(a as u32, b as u32, c as u32, fpcr)),
        (FpType::S, FpFmaOp::Fnmadd) => res(fnmadd_f32(a as u32, b as u32, c as u32, fpcr)),
        (FpType::S, FpFmaOp::Fnmsub) => res(fnmsub_f32(a as u32, b as u32, c as u32, fpcr)),
        (FpType::D, FpFmaOp::Fmadd) => res(fmadd_f64(a, b, c, fpcr)),
        (FpType::D, FpFmaOp::Fmsub) => res(fmsub_f64(a, b, c, fpcr)),
        (FpType::D, FpFmaOp::Fnmadd) => res(fnmadd_f64(a, b, c, fpcr)),
        (FpType::D, FpFmaOp::Fnmsub) => res(fnmsub_f64(a, b, c, fpcr)),
    }
}

fn exec_compare(ft: FpType, signal: bool, with_zero: bool, a: u64, b: u64, fpcr: Fpcr) -> (u64, u32) {
    match (ft, signal, with_zero) {
        (FpType::H, false, false) => res(fcmp_f16(a as u16, b as u16, fpcr)),
        (FpType::H, true, false) => res(fcmpe_f16(a as u16, b as u16, fpcr)),
        (FpType::H, false, true) => res(fcmp_zero_f16(a as u16, fpcr)),
        (FpType::H, true, true) => res(fcmpe_zero_f16(a as u16, fpcr)),
        (FpType::S, false, false) => res(fcmp_f32(a as u32, b as u32, fpcr)),
        (FpType::S, true, false) => res(fcmpe_f32(a as u32, b as u32, fpcr)),
        (FpType::S, false, true) => res(fcmp_zero_f32(a as u32, fpcr)),
        (FpType::S, true, true) => res(fcmpe_zero_f32(a as u32, fpcr)),
        (FpType::D, false, false) => res(fcmp_f64(a, b, fpcr)),
        (FpType::D, true, false) => res(fcmpe_f64(a, b, fpcr)),
        (FpType::D, false, true) => res(fcmp_zero_f64(a, fpcr)),
        (FpType::D, true, true) => res(fcmpe_zero_f64(a, fpcr)),
    }
}

fn exec_compare_cond(
    ft: FpType,
    signal: bool,
    cond: bool,
    a: u64,
    b: u64,
    nzcv: u8,
    fpcr: Fpcr,
) -> (u64, u32) {
    match (ft, signal) {
        (FpType::H, false) => res(fccmp_f16(a as u16, b as u16, cond, nzcv, fpcr)),
        (FpType::H, true) => res(fccmpe_f16(a as u16, b as u16, cond, nzcv, fpcr)),
        (FpType::S, false) => res(fccmp_f32(a as u32, b as u32, cond, nzcv, fpcr)),
        (FpType::S, true) => res(fccmpe_f32(a as u32, b as u32, cond, nzcv, fpcr)),
        (FpType::D, false) => res(fccmp_f64(a, b, cond, nzcv, fpcr)),
        (FpType::D, true) => res(fccmpe_f64(a, b, cond, nzcv, fpcr)),
    }
}

/// `FMOV <Fd>, #imm8`: expand the 8-bit VFP immediate for the requested
/// precision (Arm ARM VFPExpandImm).
pub(crate) fn expand_imm(ft: FpType, imm8: u8) -> u64 {
    let sign = ((imm8 >> 7) & 1) as u64;
    let b6 = ((imm8 >> 6) & 1) as u64;
    let b54 = ((imm8 >> 4) & 3) as u64;
    let frac4 = (imm8 & 0xF) as u64;
    match ft {
        FpType::H => {
            let exp = ((1 - b6) << 4) | ((b6 * 0b11) << 2) | b54;
            (sign << 15) | (exp << 10) | (frac4 << 6)
        }
        FpType::S => {
            let exp = ((1 - b6) << 7) | ((b6 * 0x1F) << 2) | b54;
            (sign << 31) | (exp << 23) | (frac4 << 19)
        }
        FpType::D => {
            let exp = ((1 - b6) << 10) | ((b6 * 0xFF) << 2) | b54;
            (sign << 63) | (exp << 52) | (frac4 << 48)
        }
    }
}

// ---------------------------------------------------------------------------
// Integer <-> FP conversions (including fixed-point forms)
// ---------------------------------------------------------------------------

fn from_int(ft: FpType, unsigned: bool, int64: bool, x: u64, fpcr: Fpcr) -> (u64, u32) {
    match (ft, unsigned, int64) {
        (FpType::H, false, false) => res(scvtf_i32_f16(x as u32 as i32, fpcr)),
        (FpType::H, true, false) => res(ucvtf_u32_f16(x as u32, fpcr)),
        (FpType::H, false, true) => res(scvtf_i64_f16(x as i64, fpcr)),
        (FpType::H, true, true) => res(ucvtf_u64_f16(x, fpcr)),
        (FpType::S, false, false) => res(scvtf_i32_f32(x as u32 as i32, fpcr)),
        (FpType::S, true, false) => res(ucvtf_u32_f32(x as u32, fpcr)),
        (FpType::S, false, true) => res(scvtf_i64_f32(x as i64, fpcr)),
        (FpType::S, true, true) => res(ucvtf_u64_f32(x, fpcr)),
        (FpType::D, false, false) => res(scvtf_i32_f64(x as u32 as i32, fpcr)),
        (FpType::D, true, false) => res(ucvtf_u32_f64(x as u32, fpcr)),
        (FpType::D, false, true) => res(scvtf_i64_f64(x as i64, fpcr)),
        (FpType::D, true, true) => res(ucvtf_u64_f64(x, fpcr)),
    }
}

fn to_int(
    ft: FpType,
    unsigned: bool,
    int64: bool,
    rmode: FpRound,
    a: u64,
    fpcr: Fpcr,
) -> (u64, u32) {
    let rm = match rmode {
        FpRound::N => RMode::RN,
        FpRound::P => RMode::RP,
        FpRound::M => RMode::RM,
        FpRound::Z => RMode::RZ,
        FpRound::A => RMode::RA,
    };
    match (ft, unsigned, int64) {
        (FpType::H, false, false) => res_i32(fcvt_f16_to_i32_s(a as u16, rm, fpcr)),
        (FpType::H, true, false) => res(fcvt_f16_to_u32(a as u16, rm, fpcr)),
        (FpType::H, false, true) => res_i64(fcvt_f16_to_i64_s(a as u16, rm, fpcr)),
        (FpType::H, true, true) => res(fcvt_f16_to_u64(a as u16, rm, fpcr)),
        (FpType::S, false, false) => res_i32(fcvt_f32_to_i32_s(a as u32, rm, fpcr)),
        (FpType::S, true, false) => res(fcvt_f32_to_u32(a as u32, rm, fpcr)),
        (FpType::S, false, true) => res_i64(fcvt_f32_to_i64_s(a as u32, rm, fpcr)),
        (FpType::S, true, true) => res(fcvt_f32_to_u64(a as u32, rm, fpcr)),
        (FpType::D, false, false) => res_i32(fcvt_f64_to_i32_s(a, rm, fpcr)),
        (FpType::D, true, false) => res(fcvt_f64_to_u32(a, rm, fpcr)),
        (FpType::D, false, true) => res_i64(fcvt_f64_to_i64_s(a, rm, fpcr)),
        (FpType::D, true, true) => res(fcvt_f64_to_u64(a, rm, fpcr)),
    }
}

fn exec_cvt(src: FpType, dst: FpType, a: u64, fpcr: Fpcr) -> (u64, u32) {
    match (src, dst) {
        (FpType::S, FpType::D) => res(fcvt_f32_to_f64(a as u32, fpcr)),
        (FpType::S, FpType::H) => res(fcvt_f32_to_f16(a as u32, fpcr)),
        (FpType::D, FpType::S) => res(fcvt_f64_to_f32(a, fpcr)),
        (FpType::D, FpType::H) => res(fcvt_f64_to_f16(a, fpcr)),
        (FpType::H, FpType::S) => res(fcvt_f16_to_f32(a as u16, fpcr)),
        (FpType::H, FpType::D) => res(fcvt_f16_to_f64(a as u16, fpcr)),
        (t, d) if t == d => (a, 0),
        _ => unreachable!("invalid FCVT {src:?} -> {dst:?}"),
    }
}

// ---------------------------------------------------------------------------
// Fixed-point conversion support
//
// `tachyon-fp` covers the integer (non-fixed-point) conversions.  The
// fixed-point forms (fbits > 0) compute `int * 2^-fbits` or `float * 2^fbits`
// with the same rounding, saturation and flag rules; the small soft-float core
// below mirrors the fp crate's internal rounding so the behaviour is identical.
// ---------------------------------------------------------------------------

const IOC: u32 = Fpsr::IOC;
const OFC: u32 = Fpsr::OFC;
const UFC: u32 = Fpsr::UFC;
const IXC: u32 = Fpsr::IXC;
const IDC: u32 = Fpsr::IDC;

trait Fm: Copy {
    const BITS: u32;
    const FRAC_BITS: u32;
    const BIAS: i32;
    const IS_HALF: bool;
}
#[derive(Copy, Clone)]
struct FH;
#[derive(Copy, Clone)]
struct FS;
#[derive(Copy, Clone)]
struct FD;
impl Fm for FH {
    const BITS: u32 = 16;
    const FRAC_BITS: u32 = 10;
    const BIAS: i32 = 15;
    const IS_HALF: bool = true;
}
impl Fm for FS {
    const BITS: u32 = 32;
    const FRAC_BITS: u32 = 23;
    const BIAS: i32 = 127;
    const IS_HALF: bool = false;
}
impl Fm for FD {
    const BITS: u32 = 64;
    const FRAC_BITS: u32 = 52;
    const BIAS: i32 = 1023;
    const IS_HALF: bool = false;
}

#[inline]
const fn sign_mask<F: Fm>() -> u64 {
    1u64 << (F::BITS - 1)
}
#[inline]
const fn frac_mask<F: Fm>() -> u64 {
    (1u64 << F::FRAC_BITS) - 1
}
#[inline]
const fn exp_field_mask<F: Fm>() -> u64 {
    (1u64 << (F::BITS - F::FRAC_BITS - 1)) - 1
}
#[inline]
const fn zero_bits<F: Fm>(sign: bool) -> u64 {
    if sign { sign_mask::<F>() } else { 0 }
}
#[inline]
const fn inf_bits<F: Fm>(sign: bool) -> u64 {
    (if sign { sign_mask::<F>() } else { 0 }) | (exp_field_mask::<F>() << F::FRAC_BITS)
}
#[inline]
const fn max_finite_bits<F: Fm>(sign: bool) -> u64 {
    let m = ((exp_field_mask::<F>() - 1) << F::FRAC_BITS) | frac_mask::<F>();
    if sign { sign_mask::<F>() | m } else { m }
}
#[inline]
const fn is_nan<F: Fm>(bits: u64) -> bool {
    ((bits >> F::FRAC_BITS) & exp_field_mask::<F>()) == exp_field_mask::<F>()
        && (bits & frac_mask::<F>()) != 0
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Cls {
    Zero,
    Finite,
    Inf,
    NaN,
}

struct Unpacked {
    sign: bool,
    class: Cls,
    exp: i32,
    sig: u64,
}

#[inline]
fn flush_enabled<F: Fm>(fpcr: Fpcr) -> bool {
    if F::IS_HALF { fpcr.fz16() } else { fpcr.fz() }
}

fn unpack<F: Fm>(bits: u64, fpcr: Fpcr, allow_flush: bool) -> (Unpacked, u32) {
    let sign = (bits & sign_mask::<F>()) != 0;
    let exp_field = ((bits >> F::FRAC_BITS) & exp_field_mask::<F>()) as u32;
    let frac = bits & frac_mask::<F>();
    if exp_field == exp_field_mask::<F>() as u32 {
        if frac == 0 {
            return (Unpacked { sign, class: Cls::Inf, exp: 0, sig: 0 }, 0);
        }
        return (Unpacked { sign, class: Cls::NaN, exp: 0, sig: 0 }, 0);
    }
    if exp_field == 0 {
        if frac == 0 {
            return (Unpacked { sign, class: Cls::Zero, exp: 0, sig: 0 }, 0);
        }
        if allow_flush && flush_enabled::<F>(fpcr) {
            let flags = if F::IS_HALF { 0 } else { IDC };
            return (Unpacked { sign, class: Cls::Zero, exp: 0, sig: 0 }, flags);
        }
        let k = 63 - frac.leading_zeros() as i32;
        let shift = F::FRAC_BITS as i32 - k;
        let sig = frac << shift;
        let exp = 1 - F::BIAS - shift;
        return (Unpacked { sign, class: Cls::Finite, exp, sig }, 0);
    }
    let sig = (1u64 << F::FRAC_BITS) | frac;
    let exp = exp_field as i32 - F::BIAS;
    (Unpacked { sign, class: Cls::Finite, exp, sig }, 0)
}

#[inline]
fn extract_round(sig: u128, sticky: bool, k: i32) -> (u128, bool, bool) {
    if k <= 0 {
        let kept = if k == 0 { sig } else { sig << ((-k) as u32) };
        (kept, false, sticky)
    } else if k <= 127 {
        let ku = k as u32;
        let kept = sig >> ku;
        let guard = ((sig >> (ku - 1)) & 1) != 0;
        let mask = if ku == 1 { 0 } else { (1u128 << (ku - 1)) - 1 };
        let tail = (sig & mask) != 0;
        (kept, guard, sticky || tail)
    } else if k == 128 {
        let guard = ((sig >> 127) & 1) != 0;
        let mask = (1u128 << 127) - 1;
        (0, guard, sticky || (sig & mask) != 0)
    } else {
        (0, false, sticky || sig != 0)
    }
}

#[inline]
fn should_inc(rmode: RMode, sign: bool, guard: bool, sticky: bool, lsb: bool) -> bool {
    match rmode {
        RMode::RN => guard && (sticky || lsb),
        RMode::RP => !sign && (guard || sticky),
        RMode::RM => sign && (guard || sticky),
        RMode::RZ => false,
        RMode::RA => guard,
    }
}

/// Round `sig * 2^lsb_exp` into format `F`, returning `(bits, flags)`.
fn round_pack<F: Fm>(
    sign: bool,
    sig: u128,
    lsb_exp: i32,
    rmode: RMode,
    fz_result: bool,
) -> (u64, u32) {
    let frac_bits = F::FRAC_BITS as i32;
    let msb = 127 - sig.leading_zeros() as i32;
    let exp = lsb_exp + msb;
    let emin = 1 - F::BIAS;
    let emax = F::BIAS;
    let sm = if sign { sign_mask::<F>() } else { 0 };

    if exp < emin {
        if fz_result {
            return (sm, UFC);
        }
        let target_lsb = emin - frac_bits;
        let k = target_lsb - lsb_exp;
        let (kept128, guard, sticky_all) = extract_round(sig, false, k);
        let mut kept = kept128 as u64;
        let inexact = guard || sticky_all;
        if should_inc(rmode, sign, guard, sticky_all, (kept & 1) != 0) {
            kept = kept.wrapping_add(1);
        }
        let flags = if inexact { UFC | IXC } else { 0 };
        let bits = if kept == (1u64 << F::FRAC_BITS) {
            sm | (1u64 << F::FRAC_BITS)
        } else {
            sm | kept
        };
        return (bits, flags);
    }

    let k = msb - frac_bits;
    let (kept128, guard, sticky_all) = extract_round(sig, false, k);
    let mut kept = kept128 as u64;
    let inexact = guard || sticky_all;
    let mut e = exp;
    if should_inc(rmode, sign, guard, sticky_all, (kept & 1) != 0) {
        kept = kept.wrapping_add(1);
        if kept == (1u64 << (F::FRAC_BITS + 1)) {
            kept >>= 1;
            e += 1;
        }
    }
    if e > emax {
        let inf = match rmode {
            RMode::RN => true,
            RMode::RZ => false,
            RMode::RP => !sign,
            RMode::RM => sign,
            RMode::RA => true,
        };
        let bits = if inf { inf_bits::<F>(sign) } else { max_finite_bits::<F>(sign) };
        return (bits, OFC | IXC);
    }
    let flags = if inexact { IXC } else { 0 };
    let exp_field = (e + F::BIAS) as u64;
    let frac = kept & frac_mask::<F>();
    let bits = sm | (exp_field << F::FRAC_BITS) | frac;
    (bits, flags)
}

/// Fixed-point integer → FP: `value * 2^(-fbits)`.
fn scaled_from_int<F: Fm>(
    value: u64,
    signed: bool,
    src_bits: u32,
    fbits: i32,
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
        return (zero_bits::<F>(false), 0);
    }
    round_pack::<F>(sign, mag, -fbits, fpcr.rmode(), flush_enabled::<F>(fpcr))
}

/// Fixed-point FP → integer: `float * 2^fbits` with the instruction's rounding
/// mode, saturation and flags.
fn scaled_to_int<F: Fm>(
    bits: u64,
    rmode: RMode,
    signed: bool,
    dst_bits: u32,
    fbits: i32,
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
    if u.class == Cls::Inf {
        let val = if signed {
            if u.sign { sat_min } else { sat_max }
        } else if u.sign {
            0
        } else {
            sat_max
        };
        return (val, flags | IOC);
    }
    if u.class == Cls::Zero {
        return (0, flags);
    }
    let f = frac_bits - u.exp - fbits;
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

fn scaled_from_int_ft(
    ft: FpType,
    unsigned: bool,
    int64: bool,
    fbits: i32,
    x: u64,
    fpcr: Fpcr,
) -> (u64, u32) {
    let src_bits = if int64 { 64 } else { 32 };
    match ft {
        FpType::H => scaled_from_int::<FH>(x, !unsigned, src_bits, fbits, fpcr),
        FpType::S => scaled_from_int::<FS>(x, !unsigned, src_bits, fbits, fpcr),
        FpType::D => scaled_from_int::<FD>(x, !unsigned, src_bits, fbits, fpcr),
    }
}

fn scaled_to_int_ft(
    ft: FpType,
    unsigned: bool,
    int64: bool,
    rmode: FpRound,
    fbits: i32,
    a: u64,
    fpcr: Fpcr,
) -> (u64, u32) {
    let rm = match rmode {
        FpRound::N => RMode::RN,
        FpRound::P => RMode::RP,
        FpRound::M => RMode::RM,
        FpRound::Z => RMode::RZ,
        FpRound::A => RMode::RA,
    };
    let dst_bits = if int64 { 64 } else { 32 };
    match ft {
        FpType::H => scaled_to_int::<FH>(a, rm, !unsigned, dst_bits, fbits, fpcr),
        FpType::S => scaled_to_int::<FS>(a, rm, !unsigned, dst_bits, fbits, fpcr),
        FpType::D => scaled_to_int::<FD>(a, rm, !unsigned, dst_bits, fbits, fpcr),
    }
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

/// Execute `insn` if this module handles it. Returns Ok(true) if executed, Ok(false) if not
/// one of ours (the interpreter then tries the next module). Must not touch cpu.pc.
pub fn exec(cpu: &mut Cpu, insn: &Insn, _word: u32, _pc: u64) -> Result<bool, Fault> {
    let fpcr = fpcr_of(cpu);
    match *insn {
        Insn::FpUnary { ftype, op, rn, rd } => {
            let a = get(cpu, rn, ftype);
            let (v, flags) = exec_unary(ftype, op, a, fpcr);
            add_flags(cpu, flags);
            put(cpu, rd, ftype, v);
        }
        Insn::FpBinary { ftype, op, rm, rn, rd } => {
            let a = get(cpu, rn, ftype);
            let b = get(cpu, rm, ftype);
            let (v, flags) = exec_binary(ftype, op, a, b, fpcr);
            add_flags(cpu, flags);
            put(cpu, rd, ftype, v);
        }
        Insn::FpFma { ftype, op, rm, ra, rn, rd } => {
            let a = get(cpu, rn, ftype);
            let b = get(cpu, rm, ftype);
            let c = get(cpu, ra, ftype);
            let (v, flags) = exec_fma(ftype, op, a, b, c, fpcr);
            add_flags(cpu, flags);
            put(cpu, rd, ftype, v);
        }
        Insn::FpCompare { ftype, signal, with_zero, rm, rn } => {
            let a = get(cpu, rn, ftype);
            let b = if with_zero { 0 } else { get(cpu, rm, ftype) };
            let (nz, flags) = exec_compare(ftype, signal, with_zero, a, b, fpcr);
            add_flags(cpu, flags);
            cpu.nzcv = (nz as u32 & 0xF) << 28;
        }
        Insn::FpCompareCond { ftype, signal, rm, cond, nzcv, rn } => {
            let a = get(cpu, rn, ftype);
            let b = get(cpu, rm, ftype);
            let holds = cond_holds(cond, cpu.nzcv);
            let (nz, flags) = exec_compare_cond(ftype, signal, holds, a, b, nzcv, fpcr);
            add_flags(cpu, flags);
            cpu.nzcv = (nz as u32 & 0xF) << 28;
        }
        Insn::FpSelect { ftype, cond, rm, rn, rd } => {
            let v = if cond_holds(cond, cpu.nzcv) {
                get(cpu, rn, ftype)
            } else {
                get(cpu, rm, ftype)
            };
            put(cpu, rd, ftype, v);
        }
        Insn::FpMovImm { ftype, imm8, rd } => {
            let v = expand_imm(ftype, imm8);
            put(cpu, rd, ftype, v);
        }
        Insn::FpMovGpr { ftype, to_gpr, rn, rd } => {
            if to_gpr {
                let v = get(cpu, rn, ftype);
                cpu.wx(rd, v);
            } else {
                let v = cpu.rx(rn);
                put(cpu, rd, ftype, v);
            }
        }
        Insn::FpFromInt { ftype, unsigned, int64, frac_bits, rn, rd } => {
            let x = cpu.rx(rn);
            let (v, flags) = if frac_bits == 0 {
                from_int(ftype, unsigned, int64, x, fpcr)
            } else {
                scaled_from_int_ft(ftype, unsigned, int64, frac_bits as i32, x, fpcr)
            };
            add_flags(cpu, flags);
            put(cpu, rd, ftype, v);
        }
        Insn::FpToInt { ftype, unsigned, int64, rmode, frac_bits, rn, rd } => {
            let a = get(cpu, rn, ftype);
            let (v, flags) = if frac_bits == 0 {
                to_int(ftype, unsigned, int64, rmode, a, fpcr)
            } else {
                scaled_to_int_ft(ftype, unsigned, int64, rmode, frac_bits as i32, a, fpcr)
            };
            add_flags(cpu, flags);
            let out = if int64 { v } else { v & 0xFFFF_FFFF };
            cpu.wx(rd, out);
        }
        Insn::FpCvt { src, dst, rn, rd } => {
            let a = get(cpu, rn, src);
            let (v, flags) = exec_cvt(src, dst, a, fpcr);
            add_flags(cpu, flags);
            put(cpu, rd, dst, v);
        }
        _ => return Ok(false),
    }
    Ok(true)
}
