//! Advanced SIMD (NEON) and crypto decoding.

use crate::mem;
use crate::*;

// ---------------------------------------------------------------------------
// Load/store multiple / single structures (op0 group 0110)
// ---------------------------------------------------------------------------

/// Op0 group 0110: FP/SIMD load/store pair, or SIMD load/store multiple
/// structures, or SIMD load/store single structure.
pub(crate) fn decode_simd_ldst(w: u32) -> Insn {
    // FP/SIMD load/store pair: bits 29:27 = 101 and V (bit26) = 1
    if (w >> 27) & 7 == 5 && (w >> 26) & 1 == 1 {
        return mem::decode_pair(w, true);
    }
    match (w >> 24) & 0x3f {
        0b001100 => decode_ldst_multiple(w),
        0b001101 => decode_ldst_single(w),
        _ => Insn::Undefined(w),
    }
}

fn decode_ldst_multiple(w: u32) -> Insn {
    if (w >> 31) & 1 != 0 || (w >> 21) & 1 != 0 {
        return Insn::Undefined(w);
    }
    let q = (w >> 30) & 1 != 0;
    let post_index = (w >> 23) & 1 != 0;
    let load = (w >> 22) & 1 != 0;
    let rm = ((w >> 16) & 0x1f) as u8;
    let opcode = ((w >> 12) & 0xf) as u8;
    let size = ((w >> 10) & 3) as u8;
    let rn = ((w >> 5) & 0x1f) as u8;
    let rt = (w & 0x1f) as u8;
    if !post_index && rm != 0 {
        return Insn::Undefined(w);
    }
    let (structures, nregs) = match opcode {
        0b0000 => (4u8, 4u8),
        0b0100 => (3, 3),
        0b1000 => (2, 2),
        0b0010 => (1, 4),
        0b0110 => (1, 3),
        0b1010 => (1, 2),
        0b0111 => (1, 1),
        _ => return Insn::Undefined(w),
    };
    // 1D arrangement (Q=0, size=D) is only valid for 1-structure forms.
    if size == 3 && !q && structures != 1 {
        return Insn::Undefined(w);
    }
    Insn::SimdLoadStoreMultiple {
        q,
        load,
        post_index,
        rm,
        size,
        structures,
        nregs,
        rn,
        rt,
    }
}

fn decode_ldst_single(w: u32) -> Insn {
    if (w >> 31) & 1 != 0 {
        return Insn::Undefined(w);
    }
    let q = (w >> 30) & 1 != 0;
    let post_index = (w >> 23) & 1 != 0;
    let load = (w >> 22) & 1 != 0;
    let r = (w >> 21) & 1 != 0;
    let rm = ((w >> 16) & 0x1f) as u8;
    let opc = ((w >> 13) & 7) as u8;
    let s = (w >> 12) & 1 != 0;
    let sz2 = ((w >> 10) & 3) as u8;
    let rn = ((w >> 5) & 0x1f) as u8;
    let rt = (w & 0x1f) as u8;
    if !post_index && rm != 0 {
        return Insn::Undefined(w);
    }

    let nregs = 1 + if opc & 1 != 0 { 2 } else { 0 } + if r { 1 } else { 0 };

    let (elem, index, replicate) = if opc & 0b110 == 0b110 {
        // LD1R .. LD4R (replicate) only: stores have no replicate form and
        // the S bit is reserved zero.
        if !load || s {
            return Insn::Undefined(w);
        }
        let elem = match sz2 {
            0 => ElemSize::B,
            1 => ElemSize::H,
            2 => ElemSize::S,
            _ => ElemSize::D,
        };
        (elem, 0u8, true)
    } else {
        match opc & 0b110 {
            0b000 => {
                // B lanes
                let index = ((q as u8) << 3) | ((s as u8) << 2) | sz2;
                (ElemSize::B, index, false)
            }
            0b010 => {
                // H lanes
                if sz2 & 1 != 0 {
                    return Insn::Undefined(w);
                }
                let index = ((q as u8) << 2) | ((s as u8) << 1) | ((sz2 >> 1) & 1);
                (ElemSize::H, index, false)
            }
            0b100 => {
                if sz2 == 0 {
                    let index = ((q as u8) << 1) | (s as u8);
                    (ElemSize::S, index, false)
                } else if sz2 == 1 {
                    if s {
                        return Insn::Undefined(w);
                    }
                    (ElemSize::D, q as u8, false)
                } else {
                    return Insn::Undefined(w);
                }
            }
            _ => return Insn::Undefined(w),
        }
    };

    Insn::SimdLoadStoreSingle {
        load,
        post_index,
        rm,
        nregs,
        elem,
        index,
        replicate,
        q,
        rn,
        rt,
    }
}

// ---------------------------------------------------------------------------
// Vector data processing (op0 group 0111)
// ---------------------------------------------------------------------------

/// Op0 group 0111: Advanced SIMD vector data processing and AES crypto.
pub(crate) fn decode_simd_vec(w: u32) -> Insn {
    // ARMv8.2 crypto extension instructions have top byte 0xCE; ordinary
    // Advanced SIMD vector data-processing requires bit31 = 0.
    if (w >> 24) == 0xce {
        return decode_crypto_ext(w);
    }
    if (w >> 31) & 1 != 0 {
        return Insn::Undefined(w);
    }
    match (w >> 24) & 0x1f {
        0b01111 => decode_shift_imm(w, false),
        0b01110 => decode_neon_01110(w),
        _ => Insn::Undefined(w),
    }
}

fn decode_crypto_ext(w: u32) -> Insn {
    use CryptoOp::*;
    let a = (w >> 21) & 7; // bits 23:21 select the instruction group
    let rm = ((w >> 16) & 0x1f) as u8;
    let rn = ((w >> 5) & 0x1f) as u8;
    let rd = (w & 0x1f) as u8;
    let low6 = ((w >> 10) & 0x3f) as u8;
    let bit15 = (w >> 15) & 1 != 0;
    let ra = ((w >> 10) & 0x1f) as u8;
    match a {
        0b000 if !bit15 => Insn::SimdCrypto {
            op: Eor3,
            rm,
            rn,
            rd,
            ra,
            imm: 0,
        },
        0b001 if !bit15 => Insn::SimdCrypto {
            op: Bcax,
            rm,
            rn,
            rd,
            ra,
            imm: 0,
        },
        0b010 => {
            if !bit15 {
                Insn::SimdCrypto {
                    op: Sm3ss1,
                    rm,
                    rn,
                    rd,
                    ra,
                    imm: 0,
                }
            } else {
                // SM3TT*: bit15=1, bit14=0, index = bits 13:12,
                // variant = bits 11:10.
                if (w >> 14) & 1 != 0 {
                    return Insn::Undefined(w);
                }
                let index = ((w >> 12) & 3) as u8;
                let variant = ((w >> 10) & 3) as u8;
                let op = match variant {
                    0 => Sm3tt1a,
                    1 => Sm3tt1b,
                    2 => Sm3tt2a,
                    _ => Sm3tt2b,
                };
                Insn::SimdCrypto {
                    op,
                    rm,
                    rn,
                    rd,
                    ra: 0,
                    imm: index,
                }
            }
        }
        0b100 => Insn::SimdCrypto {
            op: Xar,
            rm,
            rn,
            rd,
            ra: 0,
            imm: low6,
        },
        0b011 => {
            let op = match low6 {
                0x20 => Sha512h,
                0x21 => Sha512h2,
                0x22 => Sha512su1,
                0x23 => Rax1,
                0x30 => Sm3partw1,
                0x31 => Sm3partw2,
                0x32 => Sm4ekey,
                _ => return Insn::Undefined(w),
            };
            Insn::SimdCrypto {
                op,
                rm,
                rn,
                rd,
                ra: 0,
                imm: 0,
            }
        }
        0b110 => {
            let op = match low6 {
                0x20 => Sha512su0,
                0x21 => Sm4e,
                _ => return Insn::Undefined(w),
            };
            // Two-source unary encoding space has the Rm field fixed zero.
            if rm != 0 {
                return Insn::Undefined(w);
            }
            Insn::SimdCrypto {
                op,
                rm,
                rn,
                rd,
                ra: 0,
                imm: 0,
            }
        }
        _ => Insn::Undefined(w),
    }
}

fn decode_neon_01110(w: u32) -> Insn {
    let q = (w >> 30) & 1 != 0;
    let u = (w >> 29) & 1 != 0;
    let rd = (w & 0x1f) as u8;
    let rn = ((w >> 5) & 0x1f) as u8;

    // AES crypto: bits 31:16 = 0x4E28, bits 11:10 = 10
    if (w >> 16) == 0x4e28 && ((w >> 10) & 3) == 2 {
        let op = match (w >> 12) & 0xf {
            4 => AesOp::Aese,
            5 => AesOp::Aesd,
            6 => AesOp::Aesmc,
            7 => AesOp::Aesimc,
            _ => return Insn::Undefined(w),
        };
        return Insn::Aes { op, rn, rd };
    }

    let bit21 = (w >> 21) & 1;
    let bit10 = (w >> 10) & 1;
    let size = ((w >> 22) & 3) as u8;

    // --- bit21 = 0, bit10 = 1: FP16 / dotprod / copy ----------------------
    if bit21 == 0 && bit10 == 1 {
        let opcode5 = ((w >> 11) & 0x1f) as u8;
        // SQRDMLAH/SQRDMLSH integer (v8.1): 16-bit form lives in the
        // bit22=1 slot, 32-bit form in the size=10 (bit23=1) slot.
        if u && (opcode5 == 0x10 || opcode5 == 0x11) {
            let op = if opcode5 == 0x10 {
                SimdThreeOp::Sqrdmlah
            } else {
                SimdThreeOp::Sqrdmlsh
            };
            let bit22 = (w >> 22) & 1 != 0;
            let bit23 = (w >> 23) & 1 != 0;
            let arr = match (bit23, bit22) {
                (false, true) => Arrangement::from_q_size(q, 1), // H
                (true, false) => Arrangement::from_q_size(q, 2), // S
                _ => return Insn::Undefined(w),
            };
            return Insn::SimdThreeSame {
                arr,
                op,
                rm: ((w >> 16) & 0x1f) as u8,
                rn,
                rd,
            };
        }
        if (w >> 22) & 1 != 0 {
            // FP16 three-same: bit22=1, bit23 selects the op pair.
            let opcode = ((w >> 11) & 0x1f) as u8;
            let opbit = (w >> 23) & 1 != 0;
            if let Some(op) = fp16_three_same_op(u, opbit, opcode) {
                return Insn::SimdThreeSameFp {
                    scalar: false,
                    q,
                    ftype: FpType::H,
                    op,
                    rm: ((w >> 16) & 0x1f) as u8,
                    rn,
                    rd,
                };
            }
            return Insn::Undefined(w);
        }
        if (w >> 23) & 1 != 0 && ((w >> 11) & 0x1f) == 0x12 {
            // SDOT / UDOT
            return Insn::SimdDot {
                q,
                unsigned: u,
                rm: ((w >> 16) & 0x1f) as u8,
                rn,
                rd,
            };
        }
        if size == 0 {
            return decode_copy(w);
        }
        return Insn::Undefined(w);
    }

    // --- bit21 = 1, bit10 = 1: three-same (integer or FP) -----------------
    if bit21 == 1 && bit10 == 1 {
        let opcode = ((w >> 11) & 0x1f) as u8;
        let rm = ((w >> 16) & 0x1f) as u8;
        if opcode >= 0x18 {
            let ftype = if (w >> 22) & 1 != 0 {
                FpType::D
            } else {
                FpType::S
            };
            if ftype == FpType::D && !q {
                return Insn::Undefined(w);
            }
            let opbit = (w >> 23) & 1 != 0;
            let op = match fp_three_same_op(u, opcode, opbit) {
                Some(op) => op,
                None => return Insn::Undefined(w),
            };
            return Insn::SimdThreeSameFp {
                scalar: false,
                q,
                ftype,
                op,
                rm,
                rn,
                rd,
            };
        }
        let arr = Arrangement::from_q_size(q, size);
        // Bitwise ops use the size field as the operation selector.
        if opcode == 0x03 {
            let op = match (u, size) {
                (false, 0) => SimdThreeOp::And,
                (false, 1) => SimdThreeOp::Bic,
                (false, 2) => SimdThreeOp::Orr,
                (false, 3) => SimdThreeOp::Orn,
                (true, 0) => SimdThreeOp::Eor,
                (true, 1) => SimdThreeOp::Bsl,
                (true, 2) => SimdThreeOp::Bit,
                (true, 3) => SimdThreeOp::Bif,
                _ => unreachable!(),
            };
            return Insn::SimdThreeSame {
                arr: if q {
                    Arrangement::B16
                } else {
                    Arrangement::B8
                },
                op,
                rm,
                rn,
                rd,
            };
        }
        // Element-size restrictions for integer three-same ops.
        if opcode == 0x16 {
            // SQDMULH / SQRDMULH: H and S only.
            if size != 1 && size != 2 {
                return Insn::Undefined(w);
            }
        } else if opcode == 0x13 && u {
            // PMUL: 8-bit elements only.
            if size != 0 {
                return Insn::Undefined(w);
            }
        } else if size == 3 {
            // 64-bit elements are only defined for the ops/compares below,
            // and only in the 128-bit (Q=1) encoding.
            if !q
                || !matches!(
                    opcode,
                    0x01 | 0x05 | 0x06 | 0x07 | 0x08 | 0x09 | 0x0a | 0x0b | 0x10 | 0x11 | 0x17
                )
            {
                return Insn::Undefined(w);
            }
        }
        let op = match integer_three_same_op(u, opcode) {
            Some(op) => op,
            None => return Insn::Undefined(w),
        };
        return Insn::SimdThreeSame {
            arr,
            op,
            rm,
            rn,
            rd,
        };
    }

    // --- bit21 = 1, bits 11:10 = 00: three-different ----------------------
    if bit21 == 1 && (w >> 10) & 3 == 0 {
        return decode_three_diff(w);
    }

    // --- bit21 = 1, bits 11:10 = 10, bits 21:17 = 11000: across lanes -----
    if bit21 == 1 && (w >> 10) & 3 == 0b10 && (w >> 17) & 0x1f == 0b11000 {
        return decode_across(w);
    }

    // --- bit21 = 1, bit10 = 0, bit11 = 1: two-register misc ---------------
    if bit21 == 1 && bit10 == 0 && (w >> 11) & 1 == 1 {
        let b20_17 = (w >> 17) & 0xf;
        if b20_17 == 0b0000 {
            let opcode = (w >> 12) & 0x1f;
            if opcode == 0x16 || opcode == 0x17 {
                return decode_fp_cvt_narrow(w);
            }
            if is_fp_two_opcode(opcode) {
                return decode_two_reg_fp(w);
            }
            return decode_two_reg_misc(w, false);
        }
        if b20_17 == 0b1100 && (w >> 22) & 1 != 0 {
            // FP16 vector two-register miscellaneous
            return decode_two_reg_fp16(w);
        }
        return Insn::Undefined(w);
    }

    // --- bit21 = 0, bit10 = 0: EXT / TBL / TBX / permutes -----------------
    if bit21 == 0 && bit10 == 0 {
        if u {
            // EXT (requires U=1); encoding fixes bits 23:21 = 000, and for
            // 8B (Q=0) only byte indices 0..7 are encodable.
            if (w >> 15) & 1 != 0 || ((w >> 22) & 3) != 0 {
                return Insn::Undefined(w);
            }
            let imm4 = ((w >> 11) & 0xf) as u8;
            if !q && imm4 >= 8 {
                return Insn::Undefined(w);
            }
            return Insn::SimdExt {
                q,
                imm4,
                rm: ((w >> 16) & 0x1f) as u8,
                rn,
                rd,
            };
        }
        if (w >> 11) & 1 == 1 {
            // Permute
            if size == 3 && !q {
                return Insn::Undefined(w);
            }
            let op = match (w >> 11) & 0x1f {
                0b00011 => SimdPermuteOp::Uzp1,
                0b01011 => SimdPermuteOp::Uzp2,
                0b00111 => SimdPermuteOp::Zip1,
                0b01111 => SimdPermuteOp::Zip2,
                0b00101 => SimdPermuteOp::Trn1,
                0b01101 => SimdPermuteOp::Trn2,
                _ => return Insn::Undefined(w),
            };
            return Insn::SimdPermute {
                q,
                size,
                op,
                rm: ((w >> 16) & 0x1f) as u8,
                rn,
                rd,
            };
        } else {
            // TBL / TBX (bits 23:21 fixed 000)
            if (w >> 15) & 1 != 0 || ((w >> 22) & 3) != 0 {
                return Insn::Undefined(w);
            }
            return Insn::SimdTable {
                q,
                tbx: (w >> 12) & 1 != 0,
                len: ((w >> 13) & 3) as u8,
                rm: ((w >> 16) & 0x1f) as u8,
                rn,
                rd,
            };
        }
    }

    Insn::Undefined(w)
}

fn integer_three_same_op(u: bool, opcode: u8) -> Option<SimdThreeOp> {
    use SimdThreeOp::*;
    Some(match (opcode, u) {
        (0x00, false) => Shadd,
        (0x00, true) => Uhadd,
        (0x01, false) => Sqadd,
        (0x01, true) => Uqadd,
        (0x02, false) => Srhadd,
        (0x02, true) => Urhadd,
        (0x04, false) => Shsub,
        (0x04, true) => Uhsub,
        (0x05, false) => Sqsub,
        (0x05, true) => Uqsub,
        (0x06, false) => Cmgt,
        (0x06, true) => Cmhi,
        (0x07, false) => Cmge,
        (0x07, true) => Cmhs,
        (0x08, false) => Sshl,
        (0x08, true) => Ushl,
        (0x09, false) => Sqshl,
        (0x09, true) => Uqshl,
        (0x0a, false) => Srshl,
        (0x0a, true) => Urshl,
        (0x0b, false) => Sqrshl,
        (0x0b, true) => Uqrshl,
        (0x0c, false) => Smax,
        (0x0c, true) => Umax,
        (0x0d, false) => Smin,
        (0x0d, true) => Umin,
        (0x0e, false) => Sabd,
        (0x0e, true) => Uabd,
        (0x0f, false) => Saba,
        (0x0f, true) => Uaba,
        (0x10, false) => Add,
        (0x10, true) => Sub,
        (0x11, false) => Cmtst,
        (0x11, true) => Cmeq,
        (0x12, false) => Mla,
        (0x12, true) => Mls,
        (0x13, false) => Mul,
        (0x13, true) => Pmul,
        (0x14, false) => Smaxp,
        (0x14, true) => Umaxp,
        (0x15, false) => Sminp,
        (0x15, true) => Uminp,
        (0x16, false) => Sqdmulh,
        (0x16, true) => Sqrdmulh,
        (0x17, false) => Addp,
        _ => return None,
    })
}

fn fp_three_same_op(u: bool, opcode: u8, opbit: bool) -> Option<SimdThreeFpOp> {
    use SimdThreeFpOp::*;
    Some(match (u, opcode, opbit) {
        (false, 0x18, false) => Fmaxnm,
        (false, 0x18, true) => Fminnm,
        (true, 0x18, false) => Fmaxnmp,
        (true, 0x18, true) => Fminnmp,
        (false, 0x19, false) => Fmla,
        (false, 0x19, true) => Fmls,
        (false, 0x1a, false) => Fadd,
        (false, 0x1a, true) => Fsub,
        (true, 0x1a, false) => Faddp,
        (true, 0x1a, true) => Fabd,
        (false, 0x1b, false) => Fmulx,
        (true, 0x1b, false) => Fmul,
        (false, 0x1c, false) => Fcmeq,
        (true, 0x1c, false) => Fcmge,
        (true, 0x1c, true) => Fcmgt,
        (true, 0x1d, false) => Facge,
        (true, 0x1d, true) => Facgt,
        (false, 0x1e, false) => Fmax,
        (false, 0x1e, true) => Fmin,
        (true, 0x1e, false) => Fmaxp,
        (true, 0x1e, true) => Fminp,
        (false, 0x1f, false) => Frecps,
        (false, 0x1f, true) => Frsqrts,
        (true, 0x1f, false) => Fdiv,
        _ => return None,
    })
}

fn fp16_three_same_op(u: bool, opbit: bool, opcode: u8) -> Option<SimdThreeFpOp> {
    use SimdThreeFpOp::*;
    Some(match (u, opbit, opcode) {
        (false, false, 0x00) => Fmaxnm,
        (false, true, 0x00) => Fminnm,
        (true, false, 0x00) => Fmaxnmp,
        (true, true, 0x00) => Fminnmp,
        (false, false, 0x01) => Fmla,
        (false, true, 0x01) => Fmls,
        (false, false, 0x02) => Fadd,
        (false, true, 0x02) => Fsub,
        (true, false, 0x02) => Faddp,
        (true, true, 0x02) => Fabd,
        (false, false, 0x03) => Fmulx,
        (true, false, 0x03) => Fmul,
        (false, false, 0x04) => Fcmeq,
        (true, false, 0x04) => Fcmge,
        (true, true, 0x04) => Fcmgt,
        (true, false, 0x05) => Facge,
        (true, true, 0x05) => Facgt,
        (false, false, 0x06) => Fmax,
        (false, true, 0x06) => Fmin,
        (true, false, 0x06) => Fmaxp,
        (true, true, 0x06) => Fminp,
        (false, false, 0x07) => Frecps,
        (false, true, 0x07) => Frsqrts,
        (true, false, 0x07) => Fdiv,
        (true, false, 0x10) => Sqrdmlah,
        (true, false, 0x11) => Sqrdmlsh,
        _ => return None,
    })
}

fn decode_copy(w: u32) -> Insn {
    let q = (w >> 30) & 1 != 0;
    let opbit = (w >> 29) & 1 != 0;
    let imm5 = ((w >> 16) & 0x1f) as u8;
    let rd = (w & 0x1f) as u8;
    let rn = ((w >> 5) & 0x1f) as u8;
    let bits15_10 = ((w >> 10) & 0x3f) as u8;
    let imm4 = ((w >> 11) & 0xf) as u8;

    if !opbit {
        let (op, elem_idx) = match bits15_10 {
            0b000001 => (SimdCopyOp::DupElement, ElemSize::from_imm5(imm5)),
            0b000011 => (SimdCopyOp::DupGeneral, ElemSize::from_imm5(imm5)),
            0b000111 => (SimdCopyOp::InsGeneral, ElemSize::from_imm5(imm5)),
            0b001011 => (SimdCopyOp::Smov, ElemSize::from_imm5(imm5)),
            0b001111 => (SimdCopyOp::Umov, ElemSize::from_imm5(imm5)),
            _ => return Insn::Undefined(w),
        };
        let (elem, index) = match elem_idx {
            Some(x) => x,
            None => return Insn::Undefined(w),
        };
        match op {
            SimdCopyOp::DupElement => {
                // D-element DUP requires the 128-bit Q=1 encoding.
                if elem == ElemSize::D && !q {
                    return Insn::Undefined(w);
                }
            }
            SimdCopyOp::DupGeneral => {
                // General DUP ignores lane bits: imm5 must be exactly 1/2/4/8.
                if imm5 != elem.to_imm5(0) {
                    return Insn::Undefined(w);
                }
                if elem == ElemSize::D && !q {
                    return Insn::Undefined(w);
                }
            }
            SimdCopyOp::InsGeneral => {
                if !q {
                    return Insn::Undefined(w);
                }
            }
            SimdCopyOp::Smov => {
                // Q=0 -> 32-bit destination (B/H only);
                // Q=1 -> 64-bit destination (B/H/S); D is never valid.
                if elem == ElemSize::D {
                    return Insn::Undefined(w);
                }
                if !q && elem == ElemSize::S {
                    return Insn::Undefined(w);
                }
            }
            SimdCopyOp::Umov => {
                // Q=0 selects B/H/S to W, Q=1 selects D to X.
                if q != (elem == ElemSize::D) {
                    return Insn::Undefined(w);
                }
            }
            SimdCopyOp::InsElement => unreachable!(),
        }
        return Insn::SimdCopy {
            q,
            op,
            elem,
            index,
            src_index: 0,
            rn,
            rd,
        };
    }

    // INS (element): bit29 = 1, bit15 = 0, bit10 = 1; imm4 = bits14:11.
    // Q is fixed 1 and the low log2(element size) bits of imm4 are reserved.
    if (w >> 15) & 1 == 0 && (w >> 10) & 1 == 1 {
        if !q {
            return Insn::Undefined(w);
        }
        let (elem, index) = match ElemSize::from_imm5(imm5) {
            Some(x) => x,
            None => return Insn::Undefined(w),
        };
        let k = elem.log2();
        if (imm4 & ((1u8 << k) - 1)) != 0 {
            return Insn::Undefined(w);
        }
        let src_index = elem.imm4_index(imm4);
        return Insn::SimdCopy {
            q,
            op: SimdCopyOp::InsElement,
            elem,
            index,
            src_index,
            rn,
            rd,
        };
    }
    Insn::Undefined(w)
}

// ---------------------------------------------------------------------------
// Two-register miscellaneous
// ---------------------------------------------------------------------------

/// Decode a vector (or scalar, when `scalar` is true) two-register misc op.
/// Assumes the caller already matched the encoding space.
fn decode_two_reg_misc(w: u32, scalar: bool) -> Insn {
    let q = (w >> 30) & 1 != 0;
    let u = (w >> 29) & 1 != 0;
    let size = ((w >> 22) & 3) as u8;
    let opcode = ((w >> 12) & 0x1f) as u8;
    let rn = ((w >> 5) & 0x1f) as u8;
    let rd = (w & 0x1f) as u8;

    let arr = if scalar {
        Arrangement::scalar(size)
    } else {
        if !q && size == 3 {
            return Insn::Undefined(w);
        }
        Arrangement::from_q_size(q, size)
    };

    use SimdTwoOp::*;
    let op = match (opcode, u) {
        (0x00, false) => {
            if size > 2 {
                return Insn::Undefined(w);
            }
            Rev64
        }
        (0x00, true) => {
            if size > 1 {
                return Insn::Undefined(w);
            }
            Rev32
        }
        (0x01, false) => {
            if size != 0 {
                return Insn::Undefined(w);
            }
            Rev16
        }
        (0x02, false) => Saddlp,
        (0x02, true) => Uaddlp,
        (0x03, false) => Suqadd,
        (0x03, true) => Usqadd,
        (0x04, false) => Cls,
        (0x04, true) => Clz,
        (0x05, false) => {
            if size != 0 {
                return Insn::Undefined(w);
            }
            Cnt
        }
        (0x05, true) => {
            if size == 0 {
                Mvn
            } else if size == 1 {
                Rbit
            } else {
                return Insn::Undefined(w);
            }
        }
        (0x06, false) => Sadalp,
        (0x06, true) => Uadalp,
        (0x07, false) => Sqabs,
        (0x07, true) => Sqneg,
        (0x08, false) => CmgtZero,
        (0x08, true) => CmgeZero,
        (0x09, false) => CmeqZero,
        (0x09, true) => CmleZero,
        (0x0a, false) => CmltZero,
        (0x0b, false) => Abs,
        (0x0b, true) => Neg,
        (0x12, false) => Xtn,
        (0x12, true) => Sqxtun,
        (0x13, true) => Shll,
        (0x14, false) => Sqxtn,
        (0x14, true) => Uqxtn,
        _ => return Insn::Undefined(w),
    };
    if !scalar
        && size == 3
        && matches!(opcode, 0x02 | 0x04 | 0x06 | 0x12 | 0x13 | 0x14)
    {
        return Insn::Undefined(w);
    }
    // RBIT / MVN: the encoding uses size=01 for RBIT but the arrangement is
    // 8B/16B; the decode above already checked size. Fix up RBIT's arr.
    let arr = if matches!(op, Rbit) {
        Arrangement::from_q_size(q, 0)
    } else {
        arr
    };
    Insn::SimdTwoReg { arr, op, rn, rd }
}

fn is_fp_two_opcode(opcode: u32) -> bool {
    matches!(opcode, 0x0c..=0x0f | 0x18..=0x1f)
}

fn decode_two_reg_fp16(w: u32) -> Insn {
    let q = (w >> 30) & 1 != 0;
    let u = (w >> 29) & 1 != 0;
    let opbit = (w >> 23) & 1 != 0;
    let opcode = ((w >> 12) & 0x1f) as u8;
    let op = match fp_two_op(u, opcode, opbit) {
        Some(op) => op,
        None => return Insn::Undefined(w),
    };
    if matches!(
        op,
        SimdFpTwoOp::Urecpe | SimdFpTwoOp::Ursqrte | SimdFpTwoOp::Frecpx
    ) {
        return Insn::Undefined(w);
    }
    Insn::SimdFpTwoReg {
        scalar: false,
        q,
        ftype: FpType::H,
        op,
        rn: ((w >> 5) & 0x1f) as u8,
        rd: (w & 0x1f) as u8,
    }
}

fn decode_two_reg_fp(w: u32) -> Insn {
    let q = (w >> 30) & 1 != 0;
    let u = (w >> 29) & 1 != 0;
    let opbit = (w >> 23) & 1 != 0;
    let szbit = (w >> 22) & 1 != 0;
    let opcode = ((w >> 12) & 0x1f) as u8;
    let op = match fp_two_op(u, opcode, opbit) {
        Some(op) => op,
        None => return Insn::Undefined(w),
    };
    let ftype = if szbit { FpType::D } else { FpType::S };
    if ftype == FpType::D && !q {
        return Insn::Undefined(w);
    }
    if matches!(op, SimdFpTwoOp::Urecpe | SimdFpTwoOp::Ursqrte) && szbit {
        return Insn::Undefined(w);
    }
    // FRECPX is a scalar-only AdvSIMD operation.
    if matches!(op, SimdFpTwoOp::Frecpx) {
        return Insn::Undefined(w);
    }
    Insn::SimdFpTwoReg {
        scalar: false,
        q,
        ftype,
        op,
        rn: ((w >> 5) & 0x1f) as u8,
        rd: (w & 0x1f) as u8,
    }
}

fn decode_fp_cvt_narrow(w: u32) -> Insn {
    let q = (w >> 30) & 1 != 0;
    let u = (w >> 29) & 1 != 0;
    let size = ((w >> 22) & 3) as u8;
    let opcode = ((w >> 12) & 0x1f) as u8;
    let rn = ((w >> 5) & 0x1f) as u8;
    let rd = (w & 0x1f) as u8;
    let (op, src, dst) = match (opcode, u, size) {
        (0x16, false, 0) => (SimdFpCvtOp::Fcvtn, FpType::S, FpType::H),
        (0x16, false, 1) => (SimdFpCvtOp::Fcvtn, FpType::D, FpType::S),
        (0x16, true, 1) => (SimdFpCvtOp::Fcvtxn, FpType::D, FpType::S),
        (0x17, false, 0) => (SimdFpCvtOp::Fcvtl, FpType::H, FpType::S),
        (0x17, false, 1) => (SimdFpCvtOp::Fcvtl, FpType::S, FpType::D),
        _ => return Insn::Undefined(w),
    };
    Insn::SimdFpConvert {
        scalar: false,
        q,
        op,
        src,
        dst,
        rn,
        rd,
    }
}

/// Map (U, opcode, opbit) for floating-point two-register miscellaneous.
/// `opbit` is bit 23 of the vector encoding.
fn fp_two_op(u: bool, opcode: u8, opbit: bool) -> Option<SimdFpTwoOp> {
    use SimdFpTwoOp::*;
    Some(match (opcode, u, opbit) {
        (0x0c, false, true) => FcmgtZero,
        (0x0c, true, true) => FcmgeZero,
        (0x0d, false, true) => FcmeqZero,
        (0x0d, true, true) => FcmleZero,
        (0x0e, false, true) => FcmltZero,
        (0x0f, false, true) => Fabs,
        (0x0f, true, true) => Fneg,
        (0x18, false, false) => Frintn,
        (0x18, true, false) => Frinta,
        (0x18, false, true) => Frintp,
        (0x19, false, false) => Frintm,
        (0x19, true, false) => Frintx,
        (0x19, false, true) => Frintz,
        (0x19, true, true) => Frinti,
        (0x1a, false, false) => Fcvtns,
        (0x1a, true, false) => Fcvtnu,
        (0x1a, false, true) => Fcvtps,
        (0x1a, true, true) => Fcvtpu,
        (0x1b, false, false) => Fcvtms,
        (0x1b, true, false) => Fcvtmu,
        (0x1b, false, true) => Fcvtzs,
        (0x1b, true, true) => Fcvtzu,
        (0x1c, false, false) => Fcvtas,
        (0x1c, true, false) => Fcvtau,
        (0x1c, false, true) => Urecpe,
        (0x1c, true, true) => Ursqrte,
        (0x1d, false, false) => Scvtf,
        (0x1d, true, false) => Ucvtf,
        (0x1d, false, true) => Frecpe,
        (0x1d, true, true) => Frsqrte,
        (0x1f, true, true) => Fsqrt,
        (0x1f, false, true) => Frecpx,
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// Three different, across lanes, pairwise (vector)
// ---------------------------------------------------------------------------

fn decode_three_diff(w: u32) -> Insn {
    let q = (w >> 30) & 1 != 0;
    let u = (w >> 29) & 1 != 0;
    let size = ((w >> 22) & 3) as u8;
    let rm = ((w >> 16) & 0x1f) as u8;
    let opcode = ((w >> 12) & 0xf) as u8;
    let rn = ((w >> 5) & 0x1f) as u8;
    let rd = (w & 0x1f) as u8;
    use SimdThreeDiffOp::*;
    // PMULL has its own representation.
    if opcode == 0x0e && !u && (size == 0 || size == 3) {
        return Insn::SimdPmull {
            q,
            d64: size == 3,
            rm,
            rn,
            rd,
        };
    }
    if opcode != 0x0e {
        // Widening/narrowing three-different ops never encode 64-bit source
        // elements (size=3), and saturating doubling widening ops only exist
        // for H and S.
        if size == 3
            || (matches!(opcode, 0x09 | 0x0b | 0x0d) && !u && size == 0)
        {
            return Insn::Undefined(w);
        }
    }
    let op = match (opcode, u) {
        (0x00, false) => Saddl,
        (0x00, true) => Uaddl,
        (0x01, false) => Saddw,
        (0x01, true) => Uaddw,
        (0x02, false) => Ssubl,
        (0x02, true) => Usubl,
        (0x03, false) => Ssubw,
        (0x03, true) => Usubw,
        (0x04, false) => Addhn,
        (0x04, true) => Raddhn,
        (0x05, false) => Sabal,
        (0x05, true) => Uabal,
        (0x06, false) => Subhn,
        (0x06, true) => Rsubhn,
        (0x07, false) => Sabdl,
        (0x07, true) => Uabdl,
        (0x08, false) => Smlal,
        (0x08, true) => Umlal,
        (0x09, false) => Sqdmlal,
        (0x0a, false) => Smlsl,
        (0x0a, true) => Umlsl,
        (0x0b, false) => Sqdmlsl,
        (0x0c, false) => Smull,
        (0x0c, true) => Umull,
        (0x0d, false) => Sqdmull,
        _ => return Insn::Undefined(w),
    };
    Insn::SimdThreeDiff {
        arr: Arrangement::from_q_size(q, size),
        op,
        rm,
        rn,
        rd,
    }
}

fn decode_across(w: u32) -> Insn {
    let q = (w >> 30) & 1 != 0;
    let u = (w >> 29) & 1 != 0;
    let size = ((w >> 22) & 3) as u8;
    let opcode = ((w >> 12) & 0x1f) as u8;
    let rn = ((w >> 5) & 0x1f) as u8;
    let rd = (w & 0x1f) as u8;
    let bit23 = (w >> 23) & 1 != 0;
    let szbit = (w >> 22) & 1 != 0;

    // FP reductions: U=0 selects the FP16 (4H/8H) form, U=1 selects the
    // 128-bit single-precision (4S) form. Bit22 (element-size extension) is
    // fixed 0 and bit23 selects max vs min (NM variants share opcodes).
    if opcode == 0x0c || opcode == 0x0f {
        if szbit {
            return Insn::Undefined(w);
        }
        let op = match (opcode, bit23) {
            (0x0c, false) => SimdAcrossFpOp::Fmaxnmv,
            (0x0c, true) => SimdAcrossFpOp::Fminnmv,
            (0x0f, false) => SimdAcrossFpOp::Fmaxv,
            (0x0f, true) => SimdAcrossFpOp::Fminv,
            _ => unreachable!(),
        };
        let (ftype, ok) = if u {
            (FpType::S, q)
        } else {
            (FpType::H, true)
        };
        if !ok {
            return Insn::Undefined(w);
        }
        return Insn::SimdAcrossFp {
            q,
            ftype,
            op,
            rn,
            rd,
        };
    }

    let op = match (opcode, u) {
        (0x03, false) => SimdAcrossOp::Saddlv,
        (0x03, true) => SimdAcrossOp::Uaddlv,
        (0x0a, false) => SimdAcrossOp::Smaxv,
        (0x0a, true) => SimdAcrossOp::Umaxv,
        (0x1a, false) => SimdAcrossOp::Sminv,
        (0x1a, true) => SimdAcrossOp::Uminv,
        (0x1b, false) => SimdAcrossOp::Addv,
        _ => return Insn::Undefined(w),
    };
    // Integer reductions: size 0..2 (D not valid). 32-bit elements require
    // the 128-bit encoding (Q=1); B/H allow Q=0 or Q=1.
    if size == 3 || (size == 2 && !q) {
        return Insn::Undefined(w);
    }
    Insn::SimdAcross {
        arr: Arrangement::from_q_size(q, size),
        op,
        rn,
        rd,
    }
}

// ---------------------------------------------------------------------------
// Shift by immediate / modified immediate (bits 28:24 = 01111)
// ---------------------------------------------------------------------------

pub(crate) fn decode_shift_imm(w: u32, scalar: bool) -> Insn {
    let q = (w >> 30) & 1 != 0;
    let u = (w >> 29) & 1 != 0;
    let immh = ((w >> 19) & 0xf) as u8;
    let immb = ((w >> 16) & 7) as u8;
    let opcode = ((w >> 11) & 0x1f) as u8;
    let rn = ((w >> 5) & 0x1f) as u8;
    let rd = (w & 0x1f) as u8;

    // Vector/scalar by-element forms share this encoding space but have
    // bit 10 = 0 (shift-immediate/modified-immediate have bit 10 = 1).
    if (w >> 10) & 1 == 0 {
        return decode_by_element(w, scalar);
    }

    if (w >> 23) & 1 != 0 {
        return Insn::Undefined(w);
    }
    if immh == 0 {
        if scalar {
            return Insn::Undefined(w);
        }
        if (w >> 10) & 1 == 0 {
            return Insn::Undefined(w);
        }
        let abc = ((w >> 16) & 7) as u8;
        let defgh = ((w >> 5) & 0x1f) as u8;
        let imm8 = (abc << 5) | defgh;
        let cmode = ((w >> 12) & 0xf) as u8;
        let o2 = (w >> 11) & 1 != 0;
        if cmode == 0xf {
            // cmode=1111: FMOV vector immediate / FMOV (2D) forms.
            // op=1 uses only the Q=1, o2=0 encoding.
            if u && (!q || o2) {
                return Insn::Undefined(w);
            }
        } else if o2 {
            return Insn::Undefined(w);
        }
        return Insn::SimdModifiedImm {
            q,
            op: u,
            cmode,
            o2,
            imm8,
            rd,
        };
    }

    let elem = match 31 - (immh as u32).leading_zeros() {
        0 => ElemSize::B,
        1 => ElemSize::H,
        2 => ElemSize::S,
        3 => ElemSize::D,
        _ => return Insn::Undefined(w),
    };
    let elem_bits = elem.bits();

    use SimdShiftOp::*;
    let (op, is_left) = match (opcode, u) {
        (0x00, false) => (Sshr, false),
        (0x00, true) => (Ushr, false),
        (0x02, false) => (Ssra, false),
        (0x02, true) => (Usra, false),
        (0x04, false) => (Srshr, false),
        (0x04, true) => (Urshr, false),
        (0x06, false) => (Srsra, false),
        (0x06, true) => (Ursra, false),
        (0x08, true) => (Sri, false),
        (0x0a, false) => (Shl, true),
        (0x0a, true) => (Sli, true),
        (0x0c, true) => (Sqshlu, true),
        (0x0e, false) => (Sqshl, true),
        (0x0e, true) => (Uqshl, true),
        (0x10, false) => (Shrn, false),
        (0x10, true) => (Sqshrun, false),
        (0x11, false) => (Rshrn, false),
        (0x11, true) => (Sqrshrun, false),
        (0x12, false) => (Sqshrn, false),
        (0x12, true) => (Uqshrn, false),
        (0x13, false) => (Sqrshrn, false),
        (0x13, true) => (Uqrshrn, false),
        (0x14, false) => (Sshll, true),
        (0x14, true) => (Ushll, true),
        (0x1c, false) => (Scvtf, false),
        (0x1c, true) => (Ucvtf, false),
        (0x1f, false) => (Fcvtzs, false),
        (0x1f, true) => (Fcvtzu, false),
        _ => return Insn::Undefined(w),
    };

    // Element size / scalar-vector validity constraints for shift ops.
    if scalar {
        if !matches!(
            opcode,
            0x00 | 0x02 | 0x04 | 0x06 | 0x08 | 0x0a | 0x0c | 0x0e | 0x10 | 0x11 | 0x12 | 0x13
                | 0x1c | 0x1f
        ) {
            return Insn::Undefined(w);
        }
        match opcode {
            0x00 | 0x02 | 0x04 | 0x06 | 0x08 | 0x0a => {
                if elem != ElemSize::D {
                    return Insn::Undefined(w);
                }
            }
            0x10 | 0x11 => {
                // Scalar SHRN/RSHRN do not exist; only the saturating
                // unsigned forms (U=1) are encodable.
                if !u || elem == ElemSize::D {
                    return Insn::Undefined(w);
                }
            }
            0x12 | 0x13 => {
                if elem == ElemSize::D {
                    return Insn::Undefined(w);
                }
            }
            0x1c | 0x1f => {
                if elem == ElemSize::B {
                    return Insn::Undefined(w);
                }
            }
            _ => {}
        }
    } else {
        if elem == ElemSize::D && !q {
            return Insn::Undefined(w);
        }
        match opcode {
            0x10 | 0x11 | 0x12 | 0x13 | 0x14 => {
                if elem == ElemSize::D {
                    return Insn::Undefined(w);
                }
            }
            0x1c | 0x1f => {
                if elem == ElemSize::B {
                    return Insn::Undefined(w);
                }
            }
            _ => {}
        }
    }
    let imm = ((immh as u32) << 3) | immb as u32;
    let sh = if is_left {
        imm as i32 - elem_bits as i32
    } else {
        2 * elem_bits as i32 - imm as i32
    };
    if sh < 0 || sh > elem_bits as i32 {
        return Insn::Undefined(w);
    }
    if is_left && sh >= elem_bits as i32 {
        return Insn::Undefined(w);
    }
    if scalar {
        return Insn::SimdScalarShiftImm {
            elem,
            op,
            shift: sh as u8,
            rn,
            rd,
        };
    }
    Insn::SimdShiftImm {
        q,
        elem,
        op,
        shift: sh as u8,
        rn,
        rd,
    }
}

// ---------------------------------------------------------------------------
// Scalar NEON (op0 group 1111, top byte 0x5E/0x7E)
// ---------------------------------------------------------------------------

/// Validate the (U, opcode, bit23) combination for the scalar AdvSIMD
/// two-register FP/FP16 encodings (top byte 0x5E/0x7E).
#[inline]
fn scalar_fp_two_ok(u: bool, opcode: u8, opbit: bool) -> bool {
    match opcode {
        0x0c | 0x0d | 0x0e => opbit,
        0x1a | 0x1b | 0x1d => true,
        0x1c => !opbit,
        0x1f => !u && opbit,
        _ => false,
    }
}

pub(crate) fn decode_scalar_neon(w: u32) -> Insn {
    let u = (w >> 29) & 1 != 0;
    // Scalar DUP (element) / scalar MOV element: U=0, bits23:21=000,
    // bits15:10=000001, imm5 encoding the element/index.
    if !u && (w >> 21) & 7 == 0 && (w >> 10) & 0x3f == 1 {
        let imm5 = ((w >> 16) & 0x1f) as u8;
        let (elem, index) = match ElemSize::from_imm5(imm5) {
            Some(x) => x,
            None => return Insn::Undefined(w),
        };
        return Insn::SimdScalarDup {
            elem,
            index,
            rn: ((w >> 5) & 0x1f) as u8,
            rd: (w & 0x1f) as u8,
        };
    }
    let rd = (w & 0x1f) as u8;
    let rn = ((w >> 5) & 0x1f) as u8;
    let size = ((w >> 22) & 3) as u8;
    let bit21 = (w >> 21) & 1;
    let bit10 = (w >> 10) & 1;

    // Scalar SQRDMLAH/SQRDMLSH (v8.1): bit21=0, bit10=1, U=1, opcode 0x10/0x11.
    if bit21 == 0 && bit10 == 1 && u {
        let opcode5 = ((w >> 11) & 0x1f) as u8;
        if opcode5 == 0x10 || opcode5 == 0x11 {
            let bit22 = (w >> 22) & 1 != 0;
            let bit23 = (w >> 23) & 1 != 0;
            let elem_size = match (bit22, bit23) {
                (true, false) => 1u8, // H
                (false, true) => 2u8, // S
                _ => return Insn::Undefined(w),
            };
            return Insn::SimdThreeSame {
                arr: Arrangement::scalar(elem_size),
                op: if opcode5 == 0x10 {
                    SimdThreeOp::Sqrdmlah
                } else {
                    SimdThreeOp::Sqrdmlsh
                },
                rm: ((w >> 16) & 0x1f) as u8,
                rn,
                rd,
            };
        }
    }

    // Scalar FP16 three-same: bit21=0, bit22=1, bit10=1.
    if bit21 == 0 && bit10 == 1 && (w >> 22) & 1 != 0 {
        let opcode5 = ((w >> 11) & 0x1f) as u8;
        let opbit = (w >> 23) & 1 != 0;
        if let Some(op) = fp16_three_same_op(u, opbit, opcode5) {
            if matches!(
                op,
                SimdThreeFpOp::Fmulx
                    | SimdThreeFpOp::Fcmeq
                    | SimdThreeFpOp::Fcmge
                    | SimdThreeFpOp::Fcmgt
                    | SimdThreeFpOp::Facge
                    | SimdThreeFpOp::Facgt
                    | SimdThreeFpOp::Fabd
                    | SimdThreeFpOp::Frecps
                    | SimdThreeFpOp::Frsqrts
                    | SimdThreeFpOp::Sqrdmlah
                    | SimdThreeFpOp::Sqrdmlsh
            ) {
                return Insn::SimdThreeSameFp {
                    scalar: true,
                    q: true,
                    ftype: FpType::H,
                    op,
                    rm: ((w >> 16) & 0x1f) as u8,
                    rn,
                    rd,
                };
            }
        } else {
            return Insn::Undefined(w);
        }
    }

    // Scalar three-same: bit21 = 1, bit10 = 1; size bits are B/H/S/D.
    if bit21 == 1 && bit10 == 1 {
        let opcode = ((w >> 11) & 0x1f) as u8;
        if opcode >= 0x18 {
            let ftype = if (w >> 22) & 1 != 0 {
                FpType::D
            } else {
                FpType::S
            };
            let opbit = (w >> 23) & 1 != 0;
            let op = match fp_three_same_op(u, opcode, opbit) {
                Some(op) => op,
                None => return Insn::Undefined(w),
            };
            // Scalar NEON only implements the FP ops that are not in the
            // scalar-FP (0x1E) encoding space.
            if !matches!(
                op,
                SimdThreeFpOp::Fmulx
                    | SimdThreeFpOp::Fcmeq
                    | SimdThreeFpOp::Fcmge
                    | SimdThreeFpOp::Fcmgt
                    | SimdThreeFpOp::Facge
                    | SimdThreeFpOp::Facgt
                    | SimdThreeFpOp::Fabd
                    | SimdThreeFpOp::Frecps
                    | SimdThreeFpOp::Frsqrts
            ) {
                return Insn::Undefined(w);
            }
            return Insn::SimdThreeSameFp {
                scalar: true,
                q: true,
                ftype,
                op,
                rm: ((w >> 16) & 0x1f) as u8,
                rn,
                rd,
            };
        }
        let ok = match opcode {
            0x01 | 0x05 | 0x09 | 0x0b => true,
            0x16 => size == 1 || size == 2,
            0x06 | 0x07 | 0x08 | 0x0a | 0x10 | 0x11 => size == 3,
            _ => false,
        };
        if !ok {
            return Insn::Undefined(w);
        }
        let op = match integer_three_same_op(u, opcode) {
            Some(op) => op,
            None => return Insn::Undefined(w),
        };
        return Insn::SimdThreeSame {
            arr: Arrangement::scalar(size),
            op,
            rm: ((w >> 16) & 0x1f) as u8,
            rn,
            rd,
        };
    }

    // Scalar FP16 two-register misc: bits21:17 = 11100, bit22 = 1,
    // bits11:10 = 10.
    if (w >> 17) & 0x1f == 0b11100
        && (w >> 22) & 1 != 0
        && (w >> 10) & 3 == 0b10
    {
        let opbit = (w >> 23) & 1 != 0;
        let opcode = ((w >> 12) & 0x1f) as u8;
        if !scalar_fp_two_ok(u, opcode, opbit) {
            return Insn::Undefined(w);
        }
        if let Some(op) = fp_two_op(u, opcode, opbit) {
            return Insn::SimdFpTwoReg {
                scalar: true,
                q: true,
                ftype: FpType::H,
                op,
                rn,
                rd,
            };
        }
        return Insn::Undefined(w);
    }

    // Scalar three-different (long / widening forms): bit21 = 1,
    // bits11:10 = 00.
    if bit21 == 1 && (w >> 10) & 3 == 0 {
        // Scalar three-different only implements the saturating doubling
        // multiply-accumulate family, for H/S source elements.
        let opcode = ((w >> 12) & 0xf) as u8;
        if u || (size != 1 && size != 2) {
            return Insn::Undefined(w);
        }
        let op = match opcode {
            0x09 => SimdThreeDiffOp::Sqdmlal,
            0x0b => SimdThreeDiffOp::Sqdmlsl,
            0x0d => SimdThreeDiffOp::Sqdmull,
            _ => return Insn::Undefined(w),
        };
        return Insn::SimdThreeDiff {
            arr: Arrangement::scalar(size),
            op,
            rm: ((w >> 16) & 0x1f) as u8,
            rn,
            rd,
        };
    }

    // Scalar two-register misc: bits21:17 = 10000, bits11:10 = 10.
    if (w >> 17) & 0x1f == 0b10000 && (w >> 10) & 3 == 0b10 {
        let opcode = (w >> 12) & 0x1f;
        if is_fp_two_opcode(opcode) {
            let opbit = (w >> 23) & 1 != 0;
            let szbit = (w >> 22) & 1 != 0;
            if !scalar_fp_two_ok(u, opcode as u8, opbit) {
                return Insn::Undefined(w);
            }
            let op = match fp_two_op(u, opcode as u8, opbit) {
                Some(op) => op,
                None => return Insn::Undefined(w),
            };
            let ftype = if szbit { FpType::D } else { FpType::S };
            return Insn::SimdFpTwoReg {
                scalar: true,
                q: true,
                ftype,
                op,
                rn,
                rd,
            };
        }
        if opcode == 0x16 {
            // Scalar FCVTXN (D->S) uses the size=1 encoding only.
            if u && size == 1 {
                return Insn::SimdFpConvert {
                    scalar: true,
                    q: false,
                    op: SimdFpCvtOp::Fcvtxn,
                    src: FpType::D,
                    dst: FpType::S,
                    rn,
                    rd,
                };
            }
            return Insn::Undefined(w);
        }
        let ok = match opcode {
            0x03 | 0x07 => true,
            0x12 => u && size <= 2,
            0x14 => size <= 2,
            0x08 | 0x09 | 0x0a | 0x0b => size == 3,
            _ => false,
        };
        if !ok {
            return Insn::Undefined(w);
        }
        return decode_two_reg_misc(w, true);
    }

    // Scalar pairwise: bits21:17 = 11000, bits11:10 = 10
    if (w >> 17) & 0x1f == 0b11000 && (w >> 10) & 3 == 0b10 {
        let opcode = ((w >> 12) & 0x1f) as u8;
        if !u && size == 3 && opcode == 0x1b {
            // integer ADDP Dd, Vn.2D
            return Insn::SimdScalarAddp { rn, rd };
        }
        if opcode == 0x0d && !((w >> 23) & 1 != 0) {
            let ftype = if !u {
                FpType::H
            } else if size & 1 == 0 {
                FpType::S
            } else {
                FpType::D
            };
            if !u && size != 0 {
                return Insn::Undefined(w);
            }
            return Insn::SimdScalarPair {
                ftype,
                op: SimdScalarPairOp::Faddp,
                rn,
                rd,
            };
        }
        let (is_max, is_nm) = match opcode {
            0x0c => (false, true),
            0x0f => (true, false),
            _ => return Insn::Undefined(w),
        };
        let ftype = if !u {
            FpType::H
        } else if size & 1 == 0 {
            FpType::S
        } else {
            FpType::D
        };
        // For U=0 (H), only size bit22=0 (size 0/2) is valid.
        if !u && size & 1 != 0 {
            return Insn::Undefined(w);
        }
        let bit23 = (w >> 23) & 1 != 0;
        let op = match (is_max, is_nm, bit23) {
            (true, false, false) => SimdScalarPairOp::Fmaxp,
            (true, false, true) => SimdScalarPairOp::Fminp,
            (false, true, false) => SimdScalarPairOp::Fmaxnmp,
            (false, true, true) => SimdScalarPairOp::Fminnmp,
            _ => unreachable!(),
        };
        return Insn::SimdScalarPair {
            ftype,
            op,
            rn,
            rd,
        };
    }

    Insn::Undefined(w)
}


fn decode_by_element(w: u32, scalar: bool) -> Insn {
    use SimdByElementOp::*;
    let q = (w >> 30) & 1 != 0;
    let u = (w >> 29) & 1 != 0;
    let size = ((w >> 22) & 3) as u8;
    let l = (w >> 21) & 1 != 0;
    let m = (w >> 20) & 1 != 0;
    let opcode = ((w >> 12) & 0xf) as u8;
    let h = (w >> 11) & 1 != 0;
    let rn = ((w >> 5) & 0x1f) as u8;
    let rd = (w & 0x1f) as u8;

    let op = match (u, opcode) {
        (false, 1) => Fmla,
        (false, 5) => Fmls,
        (false, 9) => Fmul,
        (true, 9) => Fmulx,
        (true, 0) => Mla,
        (true, 4) => Mls,
        (false, 8) => Mul,
        (false, 2) => Smlal,
        (true, 2) => Umlal,
        (false, 6) => Smlsl,
        (true, 6) => Umlsl,
        (false, 10) => Smull,
        (true, 10) => Umull,
        (false, 3) => Sqdmlal,
        (false, 7) => Sqdmlsl,
        (false, 11) => Sqdmull,
        (false, 12) => Sqdmulh,
        (false, 13) => Sqrdmulh,
        (true, 13) => Sqrdmlah,
        (true, 15) => Sqrdmlsh,
        (false, 14) => Sdot,
        (true, 14) => Udot,
        _ => return Insn::Undefined(w),
    };

    let elem = if op.is_fp() {
        match size {
            0 => ElemSize::H,
            2 => ElemSize::S,
            3 => ElemSize::D,
            _ => return Insn::Undefined(w),
        }
    } else if op.is_dot() {
        if size != 2 {
            return Insn::Undefined(w);
        }
        ElemSize::B
    } else {
        match size {
            1 => ElemSize::H,
            2 => ElemSize::S,
            3 => ElemSize::D,
            _ => return Insn::Undefined(w),
        }
    };

    if scalar {
        // Scalar by-element only exists for a subset of operations.
        if !matches!(
            op,
            Fmla | Fmls
                | Fmul
                | Fmulx
                | Sqdmlal
                | Sqdmlsl
                | Sqdmull
                | Sqdmulh
                | Sqrdmulh
                | Sqrdmlah
                | Sqrdmlsh
        ) {
            return Insn::Undefined(w);
        }
    }

    // Element-size dependent constraints and field packing:
    //  * H uses M (bit20) as index bit and restricts Vm to 4 bits.
    //  * S/D and dot-product B use the full 5-bit Vm (bits20:16).
    //  * D elements are only valid for the four FP by-element ops, require
    //    Q=1 in the vector form, and leave L (bit21) reserved zero.
    if elem == ElemSize::D {
        if !op.is_fp() || l || (!scalar && !q) {
            return Insn::Undefined(w);
        }
    }
    let (rm, index) = match elem {
        ElemSize::D => {
            // Vm is 5-bit; index is H (bit11).
            let rm = ((w >> 16) & 0x1f) as u8;
            (rm, h as u8)
        }
        ElemSize::S | ElemSize::B => {
            let rm = ((w >> 16) & 0x1f) as u8;
            let idx = ((h as u8) << 1) | (l as u8);
            (rm, idx)
        }
        ElemSize::H => {
            let rm = ((w >> 16) & 0xf) as u8;
            let index = ((h as u8) << 2) | ((l as u8) << 1) | (m as u8);
            (rm, index)
        }
    };
    Insn::SimdByElement {
        q,
        scalar,
        elem,
        op,
        rm,
        index,
        rn,
        rd,
    }
}
