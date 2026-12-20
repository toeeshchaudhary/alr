//! Integer data-processing, branch and system instruction decoding.

use crate::bitmask::decode_logical_imm;
use crate::*;

#[inline]
fn sign_extend(value: u32, bits: u32) -> i32 {
    let shift = 32 - bits;
    ((value << shift) as i32) >> shift
}

/// Bits 28:25 == 0b1000: PC-relative addressing and add/sub immediate.
pub(crate) fn decode_dp_imm_low(w: u32) -> Insn {
    match (w >> 24) & 0x1f {
        0b10000 => {
            // ADR / ADRP
            let page = (w >> 31) & 1 != 0;
            let immlo = (w >> 29) & 3;
            let immhi = (w >> 5) & 0x7ffff;
            let raw = (immhi << 2) | immlo;
            let imm = sign_extend(raw, 21) as i64;
            let imm = if page { imm << 12 } else { imm };
            Insn::Adr {
                page,
                imm,
                rd: (w & 0x1f) as u8,
            }
        }
        0b10001 => {
            // ADD/SUB (immediate)
            let sf = (w >> 31) & 1 != 0;
            let sub = (w >> 30) & 1 != 0;
            let set_flags = (w >> 29) & 1 != 0;
            if (w >> 22) & 3 > 1 {
                return Insn::Undefined(w);
            }
            let shift12 = (w >> 22) & 1 != 0;
            let imm = ((w >> 10) & 0xfff) as u16;
            let rn = ((w >> 5) & 0x1f) as u8;
            let rd = (w & 0x1f) as u8;
            Insn::AddSubImm {
                sf,
                sub,
                set_flags,
                shift12,
                imm,
                rn,
                rd,
            }
        }
        _ => Insn::Undefined(w),
    }
}

/// Bits 28:25 == 0b1001: logical immediate, move wide, bitfield, extract.
pub(crate) fn decode_dp_imm_high(w: u32) -> Insn {
    let sf = (w >> 31) & 1 != 0;
    let rd = (w & 0x1f) as u8;
    let rn = ((w >> 5) & 0x1f) as u8;
    match (w >> 23) & 0x3f {
        0b100100 => {
            // Logical (immediate)
            let opc = LogicalOp::from_bits(((w >> 29) & 3) as u8);
            let n = (w >> 22) & 1 != 0;
            let immr = ((w >> 16) & 0x3f) as u8;
            let imms = ((w >> 10) & 0x3f) as u8;
            match decode_logical_imm(n, imms, immr, sf) {
                Some(imm) => Insn::LogicalImm {
                    sf,
                    opc,
                    n,
                    immr,
                    imms,
                    imm,
                    rn,
                    rd,
                },
                None => Insn::Undefined(w),
            }
        }
        0b100101 => {
            // Move wide (MOVN/MOVZ/MOVK)
            let opc = match (w >> 29) & 3 {
                0 => MoveWideOp::Movn,
                2 => MoveWideOp::Movz,
                3 => MoveWideOp::Movk,
                _ => return Insn::Undefined(w),
            };
            let hw = ((w >> 21) & 3) as u8;
            if !sf && hw >= 2 {
                return Insn::Undefined(w);
            }
            let imm16 = ((w >> 5) & 0xffff) as u16;
            Insn::MoveWide {
                sf,
                opc,
                hw,
                imm16,
                rd,
            }
        }
        0b100110 => {
            // Bitfield (SBFM/BFM/UBFM)
            let opc = match (w >> 29) & 3 {
                0 => BitfieldOp::Sbfm,
                1 => BitfieldOp::Bfm,
                2 => BitfieldOp::Ubfm,
                _ => return Insn::Undefined(w),
            };
            let n = (w >> 22) & 1 != 0;
            if n != sf {
                return Insn::Undefined(w);
            }
            let immr = ((w >> 16) & 0x3f) as u8;
            let imms = ((w >> 10) & 0x3f) as u8;
            if !sf && (immr >= 32 || imms >= 32) {
                return Insn::Undefined(w);
            }
            Insn::Bitfield {
                sf,
                opc,
                n,
                immr,
                imms,
                rn,
                rd,
            }
        }
        0b100111 => {
            // Extract (EXTR)
            if (w >> 29) & 3 != 0 {
                return Insn::Undefined(w);
            }
            let n = (w >> 22) & 1 != 0;
            if n != sf || (w >> 21) & 1 != 0 {
                return Insn::Undefined(w);
            }
            let lsb = ((w >> 10) & 0x3f) as u8;
            if !sf && lsb >= 32 {
                return Insn::Undefined(w);
            }
            let rm = ((w >> 16) & 0x1f) as u8;
            Insn::Extract {
                sf,
                rm,
                lsb,
                rn,
                rd,
            }
        }
        _ => Insn::Undefined(w),
    }
}

/// Data-processing (register) decoder shared by op0 groups 0101 and 1101.
pub(crate) fn decode_dp_reg(w: u32) -> Insn {
    let sf = (w >> 31) & 1 != 0;
    let rd = (w & 0x1f) as u8;
    let rn = ((w >> 5) & 0x1f) as u8;
    match (w >> 24) & 0x1f {
        0b01010 => {
            // Logical (shifted register)
            let opc = LogicalOp::from_bits(((w >> 29) & 3) as u8);
            let invert = (w >> 21) & 1 != 0;
            let shift = ShiftKind::from_bits(((w >> 22) & 3) as u8);
            let rm = ((w >> 16) & 0x1f) as u8;
            let amount = ((w >> 10) & 0x3f) as u8;
            if !sf && amount >= 32 {
                return Insn::Undefined(w);
            }
            Insn::LogicalShifted {
                sf,
                opc,
                invert,
                shift,
                amount,
                rm,
                rn,
                rd,
            }
        }
        0b01011 => {
            let sub = (w >> 30) & 1 != 0;
            let set_flags = (w >> 29) & 1 != 0;
            if (w >> 21) & 1 == 0 {
                // ADD/SUB (shifted register)
                if (w >> 22) & 3 == 3 {
                    return Insn::Undefined(w);
                }
                let shift = ShiftKind::from_bits(((w >> 22) & 3) as u8);
                let rm = ((w >> 16) & 0x1f) as u8;
                let amount = ((w >> 10) & 0x3f) as u8;
                if !sf && amount >= 32 {
                    return Insn::Undefined(w);
                }
                Insn::AddSubShifted {
                    sf,
                    sub,
                    set_flags,
                    shift,
                    amount,
                    rm,
                    rn,
                    rd,
                }
            } else {
                // ADD/SUB (extended register)
                if (w >> 22) & 3 != 0 {
                    return Insn::Undefined(w);
                }
                let rm = ((w >> 16) & 0x1f) as u8;
                let extend = ExtendKind::from_bits(((w >> 13) & 7) as u8);
                let amount = ((w >> 10) & 7) as u8;
                if amount > 4 {
                    return Insn::Undefined(w);
                }
                Insn::AddSubExtended {
                    sf,
                    sub,
                    set_flags,
                    extend,
                    amount,
                    rm,
                    rn,
                    rd,
                }
            }
        }
        0b11010 => match (w >> 21) & 0xff {
            0xd0 => {
                // ADC/ADCS/SBC/SBCS
                if (w >> 10) & 0x3f != 0 {
                    return Insn::Undefined(w);
                }
                Insn::AddSubCarry {
                    sf,
                    sub: (w >> 30) & 1 != 0,
                    set_flags: (w >> 29) & 1 != 0,
                    rm: ((w >> 16) & 0x1f) as u8,
                    rn,
                    rd,
                }
            }
            0xd2 => {
                // CCMP/CCMN (register or immediate)
                if (w >> 29) & 1 == 0 {
                    return Insn::Undefined(w);
                }
                if (w >> 30) & 1 == 0 {
                    // bit30 = op: 0 => CCMN, 1 => CCMP
                    // still valid; sub flag records CCMP (subtract).
                }
                // bit10 is fixed 0 and bit4 is fixed 0; bits9:5 are Rn.
                if (w >> 10) & 1 != 0 || (w >> 4) & 1 != 0 {
                    return Insn::Undefined(w);
                }
                let is_imm = (w >> 11) & 1 != 0;
                let operand = ((w >> 16) & 0x1f) as u8;
                let cond = Cond::from_bits(((w >> 12) & 0xf) as u8);
                let nzcv = (w & 0xf) as u8;
                Insn::CondCompare {
                    sf,
                    sub: (w >> 30) & 1 != 0, // true = CCMP, false = CCMN
                    is_imm,
                    imm5: if is_imm { operand } else { 0 },
                    rm: if is_imm { 0 } else { operand },
                    cond,
                    nzcv,
                    rn,
                }
            }
            0xd4 => {
                // CSEL/CSINC/CSINV/CSNEG
                if (w >> 29) & 1 != 0 || (w >> 11) & 1 != 0 {
                    return Insn::Undefined(w);
                }
                let op = SelectOp::from_bits(((w >> 30) & 1) as u8, (w >> 10) & 1 != 0);
                Insn::CondSelect {
                    sf,
                    op,
                    cond: Cond::from_bits(((w >> 12) & 0xf) as u8),
                    rm: ((w >> 16) & 0x1f) as u8,
                    rn,
                    rd,
                }
            }
            0xd6 => {
                // Data-processing (2 source) or (1 source)
                let hi2 = (w >> 29) & 3;
                if hi2 == 0 {
                    let op = match (w >> 10) & 0x3f {
                        0b000010 => Dp2Op::Udiv,
                        0b000011 => Dp2Op::Sdiv,
                        0b001000 => Dp2Op::Lslv,
                        0b001001 => Dp2Op::Lsrv,
                        0b001010 => Dp2Op::Asrv,
                        0b001011 => Dp2Op::Rorv,
                        0b010000 => Dp2Op::Crc32b,
                        0b010001 => Dp2Op::Crc32h,
                        0b010010 => Dp2Op::Crc32w,
                        0b010011 => Dp2Op::Crc32x,
                        0b010100 => Dp2Op::Crc32cb,
                        0b010101 => Dp2Op::Crc32ch,
                        0b010110 => Dp2Op::Crc32cw,
                        0b010111 => Dp2Op::Crc32cx,
                        _ => return Insn::Undefined(w),
                    };
                    // CRC32X/CX are the only CRC forms with sf=1; the
                    // other six require the 32-bit sf=0 encoding.
                    let crc64 = matches!(op, Dp2Op::Crc32x | Dp2Op::Crc32cx);
                    if matches!(
                        op,
                        Dp2Op::Crc32b
                            | Dp2Op::Crc32h
                            | Dp2Op::Crc32w
                            | Dp2Op::Crc32x
                            | Dp2Op::Crc32cb
                            | Dp2Op::Crc32ch
                            | Dp2Op::Crc32cw
                            | Dp2Op::Crc32cx
                    ) && sf != crc64
                    {
                        return Insn::Undefined(w);
                    }
                    Insn::DataProc2Src {
                        sf,
                        op,
                        rm: ((w >> 16) & 0x1f) as u8,
                        rn,
                        rd,
                    }
                } else if hi2 == 2 {
                    // DP 1 source: fixed bits 20:16 = 00000
                    if (w >> 16) & 0x1f != 0 {
                        return Insn::Undefined(w);
                    }
                    let op = match (w >> 10) & 0x3f {
                        0 => Dp1Op::Rbit,
                        1 => Dp1Op::Rev16,
                        2 => Dp1Op::Rev32,
                        3 => {
                            // REV64 (opcode 3) only has the 64-bit sf=1 form;
                            // the 32-bit REV uses opcode 2.
                            if !sf {
                                return Insn::Undefined(w);
                            }
                            Dp1Op::Rev64
                        }
                        4 => Dp1Op::Clz,
                        5 => Dp1Op::Cls,
                        _ => return Insn::Undefined(w),
                    };
                    Insn::DataProc1Src { sf, op, rn, rd }
                } else {
                    Insn::Undefined(w)
                }
            }
            _ => Insn::Undefined(w),
        },
        0b11011 => {
            // MADD/MSUB, long multiply-add, SMULH/UMULH
            if (w >> 29) & 3 != 0 {
                return Insn::Undefined(w);
            }
            let u = (w >> 23) & 1 != 0;
            match (w >> 21) & 3 {
                0 => {
                    if u {
                        return Insn::Undefined(w);
                    }
                    Insn::Madd {
                        sf,
                        sub: (w >> 15) & 1 != 0,
                        rm: ((w >> 16) & 0x1f) as u8,
                        ra: ((w >> 10) & 0x1f) as u8,
                        rn,
                        rd,
                    }
                }
                1 => {
                    if !sf {
                        return Insn::Undefined(w);
                    }
                    Insn::MaddLong {
                        sub: (w >> 15) & 1 != 0,
                        signed: !u,
                        rm: ((w >> 16) & 0x1f) as u8,
                        ra: ((w >> 10) & 0x1f) as u8,
                        rn,
                        rd,
                    }
                }
                2 => {
                    if !sf || (w >> 10) & 0x3f != 0x1f {
                        return Insn::Undefined(w);
                    }
                    Insn::MulHi {
                        signed: !u,
                        rm: ((w >> 16) & 0x1f) as u8,
                        rn,
                        rd,
                    }
                }
                _ => Insn::Undefined(w),
            }
        }
        _ => Insn::Undefined(w),
    }
}

/// Decode the "branches, exception generating and system" groups.
/// `group_hi` is false for op0 = 1010 and true for op0 = 1011.
pub(crate) fn decode_branch_sys(w: u32, group_hi: bool) -> Insn {
    // Unconditional branch B / BL: bits 30:26 = 00101
    if (w & 0x7c000000) == 0x14000000 {
        let link = (w >> 31) & 1 != 0;
        let imm26 = w & 0x03ff_ffff;
        return Insn::Branch {
            link,
            offset: sign_extend(imm26, 26) << 2,
        };
    }
    // Conditional branch B.cond
    if (w & 0xff00_0010) == 0x5400_0000 {
        let cond = Cond::from_bits((w & 0xf) as u8);
        let imm19 = (w >> 5) & 0x7ffff;
        return Insn::BranchCond {
            cond,
            offset: sign_extend(imm19, 19) << 2,
        };
    }
    // CBZ / CBNZ
    if (w & 0x7e00_0000) == 0x3400_0000 {
        let sf = (w >> 31) & 1 != 0;
        let nz = (w >> 24) & 1 != 0;
        let imm19 = (w >> 5) & 0x7ffff;
        return Insn::CompareBranch {
            nz,
            sf,
            rt: (w & 0x1f) as u8,
            offset: sign_extend(imm19, 19) << 2,
        };
    }
    // TBZ / TBNZ
    if (w & 0x7e00_0000) == 0x3600_0000 {
        let b5 = (w >> 31) & 1;
        let nz = (w >> 24) & 1 != 0;
        let b40 = (w >> 19) & 0x1f;
        let imm14 = (w >> 5) & 0x3fff;
        let bit = ((b5 << 5) | b40) as u8;
        return Insn::TestBranch {
            nz,
            bit,
            rt: (w & 0x1f) as u8,
            offset: sign_extend(imm14, 14) << 2,
        };
    }
    // System register / hint / barrier / exception space (bits 31:24 == 0xD4/D5)
    let top8 = (w >> 24) & 0xff;
    if top8 == 0xd4 {
        // Exception generation
        let opc = ((w >> 21) & 7) as u8;
        let imm = ((w >> 5) & 0xffff) as u16;
        let ll = (w & 0x1f) as u8;
        let kind = match (opc, ll) {
            (0, 1) => ExceptionKind::Svc,
            (0, 2) => ExceptionKind::Hvc,
            (0, 3) => ExceptionKind::Smc,
            (1, 0) => ExceptionKind::Brk,
            (2, 0) => ExceptionKind::Hlt,
            _ => return Insn::Undefined(w),
        };
        return Insn::Exception { kind, imm };
    }
    if top8 == 0xd6 {
        // Branch to register / exception return
        if (w & 0xff1f_fc1f) == 0xd61f_0000 {
            let opc = (w >> 21) & 7;
            let rn = ((w >> 5) & 0x1f) as u8;
            let kind = match opc {
                0 => RegBranchKind::Br,
                1 => RegBranchKind::Blr,
                2 => RegBranchKind::Ret,
                4 => {
                    if w == 0xd69f_03e0 {
                        return Insn::Eret;
                    }
                    return Insn::Undefined(w);
                }
                _ => return Insn::Undefined(w),
            };
            return Insn::BranchReg { kind, rn };
        }
        return Insn::Undefined(w);
    }
    if top8 == 0xd5 {
        let rt5 = (w & 0x1f) as u8;
        // Hints: bits 31:12 = 0xD5032, Rt = 31
        if (w & 0xffff_f000) == 0xd503_2000 && rt5 == 31 {
            let imm = (((w >> 8) & 0xf) << 3 | ((w >> 5) & 7)) as u8;
            return Insn::Hints { imm };
        }
        // Barriers: bits 31:12 = 0xD5033, Rt = 31. Unmatched CRm/op2
        // encodings fall through to the MSR-register system-register space.
        if (w & 0xffff_f000) == 0xd503_3000 && rt5 == 31 {
            let option = ((w >> 8) & 0xf) as u8;
            let op2 = (w >> 5) & 7;
            let kind = match op2 {
                2 => Some(BarrierKind::Clrex),
                4 => Some(BarrierKind::Dsb),
                5 => Some(BarrierKind::Dmb),
                6 => Some(BarrierKind::Isb),
                7 if option == 0 => Some(BarrierKind::Sb),
                _ => None,
            };
            if let Some(kind) = kind {
                return Insn::Barrier { kind, option };
            }
        }
        // MRS / MSR (register) / SYS / MSR (immediate) all have
        // bits 31:22 == 0b1101010100 (0x354).
        if (w >> 22) == 0x354 {
            let l = (w >> 21) & 1 != 0;
            let op0 = ((w >> 19) & 3) as u8;
            let op1 = ((w >> 16) & 7) as u8;
            let crn = ((w >> 12) & 0xf) as u8;
            let crm = ((w >> 8) & 0xf) as u8;
            let op2 = ((w >> 5) & 7) as u8;
            let rt = rt5;
            let sysreg = SysReg::new(op0, op1, crn, crm, op2);
            if l {
                return Insn::Mrs { sysreg, rt };
            }
            if op0 == 1 {
                // SYS: bit19 = 1, bit20 = 0
                return Insn::Sys {
                    op1,
                    crn,
                    crm,
                    op2,
                    rt,
                };
            }
            if op0 == 0 && crn == 4 && rt == 31 {
                // MSR (immediate) PSTATE field; immediate is CRm.
                return Insn::MsrImm { op1, op2, imm: crm };
            }
            return Insn::MsrReg { sysreg, rt };
        }
        return Insn::Undefined(w);
    }
    let _ = group_hi;
    Insn::Undefined(w)
}

/// Convenience wrapper used by `decode`: handles both branch groups.
pub(crate) fn decode_branch_any(w: u32, group_hi: bool) -> Insn {
    decode_branch_sys(w, group_hi)
}
