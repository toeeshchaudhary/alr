//! Loads, stores, exclusives, acquire/release and LSE atomics.

use crate::*;

#[inline]
fn sign_extend(value: u32, bits: u32) -> i32 {
    let shift = 32 - bits;
    ((value << shift) as i32) >> shift
}

/// Op0 group 0100 (V=0): load/store pair (integer), exclusives, LSE CAS.
pub(crate) fn decode_ldst_exclusive(w: u32) -> Insn {
    // Load/store pair with V = bit26 = 0
    if (w >> 27) & 7 == 5 && (w >> 26) & 1 == 0 {
        return decode_pair(w, false);
    }
    // Load/store exclusive, LSE CAS/CASP
    if (w >> 24) & 0x3f == 0x08 {
        let size = MemSize::from_size2(((w >> 30) & 3) as u8);
        let o2 = (w >> 23) & 1;
        let l = (w >> 22) & 1 != 0;
        let o1 = (w >> 21) & 1;
        let rs = ((w >> 16) & 0x1f) as u8;
        let o0 = (w >> 15) & 1 != 0;
        let rt2 = ((w >> 10) & 0x1f) as u8;
        let rn = ((w >> 5) & 0x1f) as u8;
        let rt = (w & 0x1f) as u8;
        let _ = size;
        match (o2, o1) {
            (1, 1) => {
                // CAS (the Rt2 field is fixed 11111 in the canonical encoding)
                if ((w >> 10) & 0x1f) != 0x1f {
                    return Insn::Undefined(w);
                }
                let sz = MemSize::from_size2(((w >> 30) & 3) as u8);
                Insn::Cas {
                    size: sz,
                    acquire: l,
                    release: o0,
                    rs,
                    rn,
                    rt,
                }
            }
            (1, 0) => {
                // LDAR/STLR (ordered=true) and LDLAR/STLLR (ordered=false).
                if rs != 0x1f || rt2 != 0x1f {
                    return Insn::Undefined(w);
                }
                Insn::LoadStoreAcquireRelease {
                    size,
                    load: l,
                    ordered: o0,
                    rt,
                    rn,
                }
            }
            (0, 1) => {
                // CASP uses size bits 00 (W) / 01 (X); pair exclusives use
                // size bits 10 (W) / 11 (X).
                let szbits = (w >> 30) & 3;
                if szbits < 2 {
                    if rt2 != 0x1f || (rs & 1) != 0 || (rt & 1) != 0 {
                        return Insn::Undefined(w);
                    }
                    let sz = if szbits == 0 {
                        MemSize::W
                    } else {
                        MemSize::X
                    };
                    Insn::Casp {
                        size: sz,
                        acquire: l,
                        release: o0,
                        rs,
                        rn,
                        rt,
                    }
                } else {
                    if l && rs != 0x1f {
                        return Insn::Undefined(w);
                    }
                    Insn::LoadStoreExclusive {
                        size,
                        load: l,
                        ordered: o0,
                        pair: true,
                        rs,
                        rt2,
                        rn,
                        rt,
                    }
                }
            }
            (0, 0) => {
                if rt2 != 0x1f || (l && rs != 0x1f) {
                    return Insn::Undefined(w);
                }
                Insn::LoadStoreExclusive {
                    size,
                    load: l,
                    ordered: o0,
                    pair: false,
                    rs,
                    rt2,
                    rn,
                    rt,
                }
            }
            _ => Insn::Undefined(w),
        }
    } else {
        Insn::Undefined(w)
    }
}

/// Decode a load/store pair (fp selects the FP/SIMD form).
pub(crate) fn decode_pair(w: u32, fp: bool) -> Insn {
    let opc = (w >> 30) & 3;
    let mode_bits = (w >> 23) & 7;
    let mode = match mode_bits {
        0 => AddrMode::NonTemporal,
        1 => AddrMode::PostIndex,
        2 => AddrMode::Offset,
        3 => AddrMode::PreIndex,
        _ => return Insn::Undefined(w),
    };
    let load = (w >> 22) & 1 != 0;
    let imm7 = sign_extend((w >> 15) & 0x7f, 7);
    let rt2 = ((w >> 10) & 0x1f) as u8;
    let rn = ((w >> 5) & 0x1f) as u8;
    let rt = (w & 0x1f) as u8;
    if !fp {
        let (size, signed) = match opc {
            0 => (MemSize::W, false),
            1 => {
                if !load || mode == AddrMode::NonTemporal {
                    return Insn::Undefined(w);
                }
                (MemSize::W, true) // LDPSW
            }
            2 => (MemSize::X, false),
            _ => return Insn::Undefined(w),
        };
        let offset = imm7 * size.bytes() as i32;
        Insn::LoadStorePair {
            fp: false,
            size,
            load,
            signed,
            mode,
            offset,
            rt,
            rt2,
            rn,
        }
    } else {
        let size = match opc {
            0 => MemSize::W, // S
            1 => MemSize::X, // D
            2 => MemSize::Q,
            _ => return Insn::Undefined(w),
        };
        let offset = imm7 * size.bytes() as i32;
        Insn::LoadStorePair {
            fp: true,
            size,
            load,
            signed: false,
            mode,
            offset,
            rt,
            rt2,
            rn,
        }
    }
}

/// Decode single-register load/store (integer or FP) and literal loads.
/// Called for op0 groups 1100 (integer, fp=false) and 1110 (FP, fp=true).
pub(crate) fn decode_ldst(w: u32, fp: bool) -> Insn {
    let v = (w >> 26) & 1 != 0;
    if v != fp {
        return Insn::Undefined(w);
    }
    // Literal: bits 29:27 = 011, bits 25:24 = 00
    if (w & 0x3b00_0000) == 0x1800_0000 {
        let opc = (w >> 30) & 3;
        let imm19 = (w >> 5) & 0x7ffff;
        let offset = sign_extend(imm19, 19) << 2;
        let rt = (w & 0x1f) as u8;
        if !fp {
            let (size, kind) = match opc {
                0 => (MemSize::W, MemKind::Load),
                1 => (MemSize::X, MemKind::Load),
                2 => (MemSize::W, MemKind::LoadS64),
                3 => (MemSize::X, MemKind::Prefetch),
                _ => unreachable!(),
            };
            return Insn::LoadStoreLiteral {
                fp: false,
                size,
                kind,
                offset,
                rt,
            };
        } else {
            let size = match opc {
                0 => MemSize::W,
                1 => MemSize::X,
                2 => MemSize::Q,
                _ => return Insn::Undefined(w),
            };
            return Insn::LoadStoreLiteral {
                fp: true,
                size,
                kind: MemKind::Load,
                offset,
                rt,
            };
        }
    }
    // Register unsigned immediate: bits 29:27 = 111, bits 25:24 = 01
    if (w & 0x3b00_0000) == 0x3900_0000 {
        return decode_ldst_imm12(w, fp);
    }
    // Register with unscaled / pre / post / reg-offset: bits 29:27 = 111,
    // bits 25:24 = 00
    if (w & 0x3b00_0000) == 0x3800_0000 {
        let bit21 = (w >> 21) & 1;
        if bit21 == 0 {
            let mode_bits = (w >> 10) & 3;
            let mode = match mode_bits {
                0 => AddrMode::Unscaled,
                1 => AddrMode::PostIndex,
                2 => AddrMode::Unprivileged,
                3 => AddrMode::PreIndex,
                _ => unreachable!(),
            };
            let offset = sign_extend((w >> 12) & 0x1ff, 9);
            return make_ldst_imm(w, fp, mode, offset);
        } else {
            if fp || (w >> 10) & 3 == 0b10 {
                if (w >> 10) & 3 != 0b10 {
                    return Insn::Undefined(w);
                }
                return decode_ldst_reg_off(w, fp);
            }
            if (w >> 10) & 3 == 0b00 {
                return decode_lse(w);
            }
            return Insn::Undefined(w);
        }
    }
    Insn::Undefined(w)
}

/// FP/SIMD decode entry (op0 group 1110).
pub(crate) fn decode_ldst_fp(w: u32) -> Insn {
    decode_ldst(w, true)
}

#[inline]
fn make_ldst_imm(w: u32, fp: bool, mode: AddrMode, offset: i32) -> Insn {
    if fp && matches!(mode, AddrMode::Unprivileged) {
        return Insn::Undefined(w);
    }
    let size2 = ((w >> 30) & 3) as u8;
    let opc = ((w >> 22) & 3) as u8;
    let rn = ((w >> 5) & 0x1f) as u8;
    let rt = (w & 0x1f) as u8;
    if !fp {
        let (size, kind) = match (size2, opc) {
            (0, 0) => (MemSize::B, MemKind::Store),
            (0, 1) => (MemSize::B, MemKind::Load),
            (0, 2) => (MemSize::B, MemKind::LoadS64),
            (0, 3) => (MemSize::B, MemKind::LoadS32),
            (1, 0) => (MemSize::H, MemKind::Store),
            (1, 1) => (MemSize::H, MemKind::Load),
            (1, 2) => (MemSize::H, MemKind::LoadS64),
            (1, 3) => (MemSize::H, MemKind::LoadS32),
            (2, 0) => (MemSize::W, MemKind::Store),
            (2, 1) => (MemSize::W, MemKind::Load),
            (2, 2) => (MemSize::W, MemKind::LoadS64),
            (2, _) => return Insn::Undefined(w),
            (3, 0) => (MemSize::X, MemKind::Store),
            (3, 1) => (MemSize::X, MemKind::Load),
            (3, 2) => (MemSize::X, MemKind::Prefetch),
            (3, _) => return Insn::Undefined(w),
            _ => unreachable!(),
        };
        if matches!(kind, MemKind::Prefetch) && !matches!(mode, AddrMode::Unscaled) {
            return Insn::Undefined(w);
        }
        Insn::LoadStoreImm {
            fp: false,
            size,
            kind,
            mode,
            offset,
            rn,
            rt,
        }
    } else {
        let (size, kind) = match (size2, opc) {
            (s, 0) => (MemSize::from_size2(s), MemKind::Store),
            (s, 1) => (MemSize::from_size2(s), MemKind::Load),
            (0, 2) => (MemSize::Q, MemKind::Store),
            (0, 3) => (MemSize::Q, MemKind::Load),
            _ => return Insn::Undefined(w),
        };
        Insn::LoadStoreImm {
            fp: true,
            size,
            kind,
            mode,
            offset,
            rn,
            rt,
        }
    }
}

fn decode_ldst_imm12(w: u32, fp: bool) -> Insn {
    let size2 = ((w >> 30) & 3) as u8;
    let opc = ((w >> 22) & 3) as u8;
    let imm12 = (w >> 10) & 0xfff;
    let rn = ((w >> 5) & 0x1f) as u8;
    let rt = (w & 0x1f) as u8;
    if !fp {
        let (size, kind) = match (size2, opc) {
            (0, 0) => (MemSize::B, MemKind::Store),
            (0, 1) => (MemSize::B, MemKind::Load),
            (0, 2) => (MemSize::B, MemKind::LoadS64),
            (0, 3) => (MemSize::B, MemKind::LoadS32),
            (1, 0) => (MemSize::H, MemKind::Store),
            (1, 1) => (MemSize::H, MemKind::Load),
            (1, 2) => (MemSize::H, MemKind::LoadS64),
            (1, 3) => (MemSize::H, MemKind::LoadS32),
            (2, 0) => (MemSize::W, MemKind::Store),
            (2, 1) => (MemSize::W, MemKind::Load),
            (2, 2) => (MemSize::W, MemKind::LoadS64),
            (2, _) => return Insn::Undefined(w),
            (3, 0) => (MemSize::X, MemKind::Store),
            (3, 1) => (MemSize::X, MemKind::Load),
            (3, 2) => (MemSize::X, MemKind::Prefetch),
            (3, _) => return Insn::Undefined(w),
            _ => unreachable!(),
        };
        let offset = (imm12 * size.bytes()) as i32;
        Insn::LoadStoreImm {
            fp: false,
            size,
            kind,
            mode: AddrMode::Offset,
            offset,
            rn,
            rt,
        }
    } else {
        let (size, kind) = match (size2, opc) {
            (s, 0) => (MemSize::from_size2(s), MemKind::Store),
            (s, 1) => (MemSize::from_size2(s), MemKind::Load),
            (0, 2) => (MemSize::Q, MemKind::Store),
            (0, 3) => (MemSize::Q, MemKind::Load),
            _ => return Insn::Undefined(w),
        };
        let offset = (imm12 * size.bytes()) as i32;
        Insn::LoadStoreImm {
            fp: true,
            size,
            kind,
            mode: AddrMode::Offset,
            offset,
            rn,
            rt,
        }
    }
}

fn decode_ldst_reg_off(w: u32, fp: bool) -> Insn {
    let size2 = ((w >> 30) & 3) as u8;
    let opc = ((w >> 22) & 3) as u8;
    let rm = ((w >> 16) & 0x1f) as u8;
    let option = ((w >> 13) & 7) as u8;
    let s = (w >> 12) & 1 != 0;
    let rn = ((w >> 5) & 0x1f) as u8;
    let rt = (w & 0x1f) as u8;
    // Only UXTW/LSL/SXTW/SXTX are valid register-offset extend options.
    if !matches!(option, 0b010 | 0b011 | 0b110 | 0b111) {
        return Insn::Undefined(w);
    }
    let extend = ExtendKind::from_bits(option);
    let (size, kind, fp) = if !fp {
        let (size, kind) = match (size2, opc) {
            (0, 0) => (MemSize::B, MemKind::Store),
            (0, 1) => (MemSize::B, MemKind::Load),
            (0, 2) => (MemSize::B, MemKind::LoadS64),
            (0, 3) => (MemSize::B, MemKind::LoadS32),
            (1, 0) => (MemSize::H, MemKind::Store),
            (1, 1) => (MemSize::H, MemKind::Load),
            (1, 2) => (MemSize::H, MemKind::LoadS64),
            (1, 3) => (MemSize::H, MemKind::LoadS32),
            (2, 0) => (MemSize::W, MemKind::Store),
            (2, 1) => (MemSize::W, MemKind::Load),
            (2, 2) => (MemSize::W, MemKind::LoadS64),
            (2, _) => return Insn::Undefined(w),
            (3, 0) => (MemSize::X, MemKind::Store),
            (3, 1) => (MemSize::X, MemKind::Load),
            (3, 2) => (MemSize::X, MemKind::Prefetch),
            (3, _) => return Insn::Undefined(w),
            _ => unreachable!(),
        };
        (size, kind, false)
    } else {
        let (size, kind) = match (size2, opc) {
            (s, 0) => (MemSize::from_size2(s), MemKind::Store),
            (s, 1) => (MemSize::from_size2(s), MemKind::Load),
            (0, 2) => (MemSize::Q, MemKind::Store),
            (0, 3) => (MemSize::Q, MemKind::Load),
            _ => return Insn::Undefined(w),
        };
        (size, kind, true)
    };
    let shift = if s { size.log2() } else { 0 };
    Insn::LoadStoreReg {
        fp,
        size,
        kind,
        rm,
        extend,
        shift,
        rn,
        rt,
    }
}

/// LSE atomic memory operations (LDADD/SWP/...), and LDAPR.
fn decode_lse(w: u32) -> Insn {
    let size = MemSize::from_size2(((w >> 30) & 3) as u8);
    let acquire = (w >> 23) & 1 != 0;
    let release = (w >> 22) & 1 != 0;
    if (w >> 21) & 1 == 0 {
        return Insn::Undefined(w);
    }
    let rs = ((w >> 16) & 0x1f) as u8;
    let opcode = ((w >> 12) & 0xf) as u8;
    let rn = ((w >> 5) & 0x1f) as u8;
    let rt = (w & 0x1f) as u8;
    if opcode == 0xc {
        // LDAPR (acquire-RCpc load); require A=1, R=0, Rs=31.
        if acquire && !release && rs == 31 {
            return Insn::Ldapr { size, rt, rn };
        }
        return Insn::Undefined(w);
    }
    let op = match opcode {
        0 => AtomicOp::Ldadd,
        1 => AtomicOp::Ldclr,
        2 => AtomicOp::Ldeor,
        3 => AtomicOp::Ldset,
        4 => AtomicOp::Ldsmax,
        5 => AtomicOp::Ldsmin,
        6 => AtomicOp::Ldumax,
        7 => AtomicOp::Ldumin,
        8 => AtomicOp::Swp,
        _ => return Insn::Undefined(w),
    };
    Insn::AtomicMem {
        size,
        op,
        acquire,
        release,
        rs,
        rn,
        rt,
    }
}
