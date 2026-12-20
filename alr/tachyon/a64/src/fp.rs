//! Scalar floating-point and the scalar/AdvSIMD part of op0 group 1111.

use crate::simd;
use crate::*;

/// Decode scalar FP data-processing (top byte 0x1E or 0x9E, bit21 semantics
/// handled internally).
fn decode_scalar_fp(w: u32) -> Insn {
    let sf_gp = (w >> 31) & 1 != 0;
    let rn = ((w >> 5) & 0x1f) as u8;
    let rd = (w & 0x1f) as u8;
    let bit21 = (w >> 21) & 1 != 0;
    if ((w >> 22) & 3) == 2 {
        // Reserved ftype=10 is used by the two 64-bit high-half FMOV
        // transfers between X and V.D[1] (Armv8.2? / FMOV scalar-general).
        if sf_gp && bit21 && ((w >> 10) & 0x3f) == 0 {
            match (w >> 16) & 0x1f {
                15 => {
                    return Insn::SimdFmovHigh {
                        to_gpr: false,
                        rn,
                        rd,
                    }
                }
                14 => {
                    return Insn::SimdFmovHigh {
                        to_gpr: true,
                        rn,
                        rd,
                    }
                }
                _ => {}
            }
        }
        return Insn::Undefined(w);
    }
    let ftype = match FpType::from_bits2(((w >> 22) & 3) as u8) {
        Some(t) => t,
        None => return Insn::Undefined(w),
    };

    if !bit21 {
        // Conversion between FP and fixed-point.
        let op = (w >> 16) & 0x1f;
        let scale = ((w >> 10) & 0x3f) as u8;
        // For 32-bit integer operands the encoded scale must be 32..63
        // (fbits 1..32); scale < 32 would mean fbits > 32.
        if !sf_gp && scale < 32 {
            return Insn::Undefined(w);
        }
        let frac_bits = 64u8 - scale;
        return match op {
            0b00010 => Insn::FpFromInt {
                ftype,
                unsigned: false,
                int64: sf_gp,
                frac_bits,
                rn,
                rd,
            },
            0b00011 => Insn::FpFromInt {
                ftype,
                unsigned: true,
                int64: sf_gp,
                frac_bits,
                rn,
                rd,
            },
            0b11000 => Insn::FpToInt {
                ftype,
                unsigned: false,
                int64: sf_gp,
                rmode: FpRound::Z,
                frac_bits,
                rn,
                rd,
            },
            0b11001 => Insn::FpToInt {
                ftype,
                unsigned: true,
                int64: sf_gp,
                rmode: FpRound::Z,
                frac_bits,
                rn,
                rd,
            },
            _ => Insn::Undefined(w),
        };
    }

    let b2016 = (w >> 16) & 0x1f;
    let b1510 = (w >> 10) & 0x3f;
    let low2 = (w >> 10) & 3;

    match low2 {
        0b10 => {
            if sf_gp {
                return Insn::Undefined(w);
            }
            // FP 2-source
            let opcode = ((w >> 12) & 0xf) as u8;
            let op = match opcode {
                0 => FpBinaryOp::Fmul,
                1 => FpBinaryOp::Fdiv,
                2 => FpBinaryOp::Fadd,
                3 => FpBinaryOp::Fsub,
                4 => FpBinaryOp::Fmax,
                5 => FpBinaryOp::Fmin,
                6 => FpBinaryOp::Fmaxnm,
                7 => FpBinaryOp::Fminnm,
                8 => FpBinaryOp::Fnmul,
                _ => return Insn::Undefined(w),
            };
            Insn::FpBinary {
                ftype,
                op,
                rm: b2016 as u8,
                rn,
                rd,
            }
        }
        0b11 => {
            if sf_gp {
                return Insn::Undefined(w);
            }
            // FCSEL
            let cond = Cond::from_bits(((w >> 12) & 0xf) as u8);
            Insn::FpSelect {
                ftype,
                cond,
                rm: b2016 as u8,
                rn,
                rd,
            }
        }
        0b01 => {
            if sf_gp {
                return Insn::Undefined(w);
            }
            // FCCMP / FCCMPE
            let cond = Cond::from_bits(((w >> 12) & 0xf) as u8);
            let signal = (w >> 4) & 1 != 0;
            let nzcv = (w & 0xf) as u8;
            Insn::FpCompareCond {
                ftype,
                signal,
                rm: b2016 as u8,
                cond,
                nzcv,
                rn,
            }
        }
        _ => {
            // bits11:10 == 00
            if b1510 == 0b001000 {
                if sf_gp || (w & 0x7) != 0 {
                    return Insn::Undefined(w);
                }
                // FCMP / FCMPE
                let signal = (w >> 4) & 1 != 0;
                let with_zero = (w >> 3) & 1 != 0;
                // The zero-compare form requires the Rm field to be zero.
                if with_zero && b2016 != 0 {
                    return Insn::Undefined(w);
                }
                let rm = if with_zero { 0 } else { b2016 as u8 };
                return Insn::FpCompare {
                    ftype,
                    signal,
                    with_zero,
                    rm,
                    rn,
                };
            }
            if b1510 == 0b000000 {
                match b2016 {
                    0b00110 => {
                        if (ftype == FpType::S && sf_gp)
                            || (ftype == FpType::D && !sf_gp)
                        {
                            return Insn::Undefined(w);
                        }
                        return Insn::FpMovGpr {
                            ftype,
                            to_gpr: true,
                            rn,
                            rd,
                        };
                    }
                    0b00111 => {
                        if (ftype == FpType::S && sf_gp)
                            || (ftype == FpType::D && !sf_gp)
                        {
                            return Insn::Undefined(w);
                        }
                        return Insn::FpMovGpr {
                            ftype,
                            to_gpr: false,
                            rn,
                            rd,
                        };
                    }
                    _ => {}
                }
                // Integer <-> FP conversions.
                if b2016 & 0b11_110 == 0b00_010 {
                    // SCVTF / UCVTF (b20:16 = 00010 / 00011)
                    return Insn::FpFromInt {
                        ftype,
                        unsigned: b2016 & 1 != 0,
                        int64: sf_gp,
                        frac_bits: 0,
                        rn,
                        rd,
                    };
                }
                if b2016 & 0b10 == 0 {
                    // FP -> integer
                    let unsigned = b2016 & 1 != 0;
                    let r2 = (b2016 >> 3) & 3; // bits20:19
                    let away = (b2016 >> 2) & 1 != 0; // bit18
                    let rmode = if away {
                        if r2 != 0 {
                            return Insn::Undefined(w);
                        }
                        FpRound::A
                    } else {
                        match r2 {
                            0 => FpRound::N,
                            1 => FpRound::P,
                            2 => FpRound::M,
                            _ => FpRound::Z,
                        }
                    };
                    return Insn::FpToInt {
                        ftype,
                        unsigned,
                        int64: sf_gp,
                        rmode,
                        frac_bits: 0,
                        rn,
                        rd,
                    };
                }
                return Insn::Undefined(w);
            }
            // Unary / precision conversion: bits14:10 == 10000
            if b1510 & 0x1f == 0b10000 {
                if sf_gp {
                    return Insn::Undefined(w);
                }
                let bit15 = (w >> 15) & 1 != 0;
                // FCVT between precisions.
                let cvt = match (ftype, b2016, bit15) {
                    (FpType::S, 2, true) => Some((FpType::S, FpType::D)),
                    (FpType::S, 3, true) => Some((FpType::S, FpType::H)),
                    (FpType::D, 2, false) => Some((FpType::D, FpType::S)),
                    (FpType::D, 3, true) => Some((FpType::D, FpType::H)),
                    (FpType::H, 2, false) => Some((FpType::H, FpType::S)),
                    (FpType::H, 2, true) => Some((FpType::H, FpType::D)),
                    _ => None,
                };
                if let Some((src, dst)) = cvt {
                    return Insn::FpCvt { src, dst, rn, rd };
                }
                let key = (b2016 << 1) | bit15 as u32;
                let op = match key {
                    0 => FpUnaryOp::Fmov,
                    1 => FpUnaryOp::Fabs,
                    2 => FpUnaryOp::Fneg,
                    3 => FpUnaryOp::Fsqrt,
                    8 => FpUnaryOp::Frintn,
                    9 => FpUnaryOp::Frintp,
                    10 => FpUnaryOp::Frintm,
                    11 => FpUnaryOp::Frintz,
                    12 => FpUnaryOp::Frinta,
                    14 => FpUnaryOp::Frintx,
                    15 => FpUnaryOp::Frinti,
                    _ => return Insn::Undefined(w),
                };
                return Insn::FpUnary {
                    ftype,
                    op,
                    rn,
                    rd,
                };
            }
            // FMOV (scalar, immediate): bits 20:13 = imm8, bits 12:10 = 100,
            // bits 9:5 = 00000, bits 4:0 = Rd.
            if (w >> 10) & 0x7 == 0b100 && (w >> 5) & 0x1f == 0 {
                if sf_gp {
                    return Insn::Undefined(w);
                }
                let imm8 = ((w >> 13) & 0xff) as u8;
                return Insn::FpMovImm { ftype, imm8, rd };
            }
            Insn::Undefined(w)
        }
    }
}

/// FP 3-source (FMADD/FMSUB/FNMADD/FNMSUB), top byte 0x1F.
fn decode_fp_fma(w: u32) -> Insn {
    let ftype = match FpType::from_bits2(((w >> 22) & 3) as u8) {
        Some(t) => t,
        None => return Insn::Undefined(w),
    };
    let o1 = (w >> 21) & 1 != 0;
    let o0 = (w >> 15) & 1 != 0;
    let op = match (o1, o0) {
        (false, false) => FpFmaOp::Fmadd,
        (false, true) => FpFmaOp::Fmsub,
        (true, false) => FpFmaOp::Fnmadd,
        (true, true) => FpFmaOp::Fnmsub,
    };
    Insn::FpFma {
        ftype,
        op,
        rm: ((w >> 16) & 0x1f) as u8,
        ra: ((w >> 10) & 0x1f) as u8,
        rn: ((w >> 5) & 0x1f) as u8,
        rd: (w & 0x1f) as u8,
    }
}

/// Op0 group 1111: scalar FP, SHA crypto, scalar NEON.
pub(crate) fn decode_fp_simd_scalar(w: u32) -> Insn {
    match (w >> 24) & 0xff {
        0x1e | 0x9e => decode_scalar_fp(w),
        0x1f => decode_fp_fma(w),
        0x5f | 0x7f => simd::decode_shift_imm(w, true),
        0x5e | 0x7e => {
            // SHA3-style three-operand SHA: top 11 bits 0x5E02, bits 11:10 = 0
            if (w >> 24) == 0x5e && (w >> 21) == 0x2f0 && ((w >> 10) & 3) == 0 {
                let opcode = ((w >> 12) & 0xf) as u8;
                let op = match opcode {
                    0 => ShaOp::Sha1c,
                    1 => ShaOp::Sha1p,
                    2 => ShaOp::Sha1m,
                    3 => ShaOp::Sha1su0,
                    4 => ShaOp::Sha256h,
                    5 => ShaOp::Sha256h2,
                    6 => ShaOp::Sha256su1,
                    _ => return Insn::Undefined(w),
                };
                return Insn::Sha {
                    op,
                    rm: ((w >> 16) & 0x1f) as u8,
                    rn: ((w >> 5) & 0x1f) as u8,
                    rd: (w & 0x1f) as u8,
                };
            }
            // SHA two-operand: high 16 bits 0x5E28, bits 11:10 = 10.
            if (w >> 16) == 0x5e28 && ((w >> 10) & 3) == 2 {
                let opcode = ((w >> 12) & 0xf) as u8;
                let op = match opcode {
                    0 => ShaOp::Sha1h,
                    1 => ShaOp::Sha1su1,
                    2 => ShaOp::Sha256su0,
                    _ => return Insn::Undefined(w),
                };
                return Insn::Sha {
                    op,
                    rm: 0,
                    rn: ((w >> 5) & 0x1f) as u8,
                    rd: (w & 0x1f) as u8,
                };
            }
            simd::decode_scalar_neon(w)
        }
        _ => Insn::Undefined(w),
    }
}
