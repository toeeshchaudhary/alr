//! Debug disassembly formatting for [`Insn`](crate::Insn).

use crate::*;
use alloc::string::String;
use core::fmt::{self, Write};

fn reg(f: &mut fmt::Formatter<'_>, sf: bool, r: u8) -> fmt::Result {
    if r == 31 {
        f.write_str(if sf { "xzr" } else { "wzr" })
    } else {
        write!(f, "{}{}", if sf { 'x' } else { 'w' }, r)
    }
}

fn reg_sp(f: &mut fmt::Formatter<'_>, sf: bool, r: u8, allow_sp: bool) -> fmt::Result {
    if r == 31 && allow_sp {
        f.write_str(if sf { "sp" } else { "wsp" })
    } else {
        reg(f, sf, r)
    }
}

fn xreg(f: &mut fmt::Formatter<'_>, r: u8) -> fmt::Result {
    if r == 31 {
        f.write_str("sp")
    } else {
        write!(f, "x{}", r)
    }
}


fn gp_reg(f: &mut fmt::Formatter<'_>, sf: bool, r: u8) -> fmt::Result {
    if r == 31 {
        f.write_str(if sf { "xzr" } else { "wzr" })
    } else {
        write!(f, "{}{}", if sf { 'x' } else { 'w' }, r)
    }
}

fn freg(f: &mut fmt::Formatter<'_>, t: FpType, r: u8) -> fmt::Result {
    write!(f, "{}{}", t.name(), r)
}

fn vreg(f: &mut fmt::Formatter<'_>, arr: Arrangement, r: u8) -> fmt::Result {
    if arr.is_scalar() {
        let prefix = match arr.size_bits() {
            0 => 'b',
            1 => 'h',
            2 => 's',
            _ => 'd',
        };
        write!(f, "{}{}", prefix, r)
    } else {
        write!(f, "v{}.{}", r, arr.name())
    }
}


fn vreg_elem(f: &mut fmt::Formatter<'_>, elem: ElemSize, r: u8) -> fmt::Result {
    write!(f, "v{}.{}", r, elem.name())
}

fn arr_for_fp(q: bool, t: FpType) -> Arrangement {
    match t {
        FpType::H => {
            if q {
                Arrangement::H8
            } else {
                Arrangement::H4
            }
        }
        FpType::S => {
            if q {
                Arrangement::S4
            } else {
                Arrangement::S2
            }
        }
        FpType::D => Arrangement::D2,
    }
}

fn elem_to_fp(e: ElemSize) -> FpType {
    match e {
        ElemSize::H => FpType::H,
        ElemSize::S => FpType::S,
        _ => FpType::D,
    }
}

fn arr_for_fp2(t: FpType) -> &'static str {
    match t {
        FpType::H => "2h",
        FpType::S => "2s",
        FpType::D => "2d",
    }
}



fn offset_suffix(f: &mut fmt::Formatter<'_>, off: i32) -> fmt::Result {
    if off >= 0 {
        write!(f, ".+0x{:x}", off)
    } else {
        write!(f, ".-0x{:x}", -(off as i64))
    }
}

fn cond(f: &mut fmt::Formatter<'_>, c: Cond) -> fmt::Result {
    f.write_str(c.name())
}

fn shift_str(k: ShiftKind, amount: u8) -> Option<(&'static str, u8)> {
    if k == ShiftKind::Lsl && amount == 0 {
        None
    } else {
        Some((k.name(), amount))
    }
}



fn prfop_name(op: u8) -> Option<&'static str> {
    Some(match op {
        0 => "pldl1keep",
        1 => "pldl1strm",
        2 => "pldl2keep",
        3 => "pldl2strm",
        4 => "pldl3keep",
        5 => "pldl3strm",
        6 => "pldslckeep",
        7 => "pldslcstrm",
        8 => "plil1keep",
        9 => "plil1strm",
        10 => "plil2keep",
        11 => "plil2strm",
        12 => "plil3keep",
        13 => "plil3strm",
        14 => "plislckeep",
        15 => "plislcstrm",
        16 => "pstl1keep",
        17 => "pstl1strm",
        18 => "pstl2keep",
        19 => "pstl2strm",
        20 => "pstl3keep",
        21 => "pstl3strm",
        22 => "pstslckeep",
        23 => "pstslcstrm",
        24 => "ir",
        _ => return None,
    })
}

fn fp_mem_reg(f: &mut fmt::Formatter<'_>, size: MemSize, r: u8) -> fmt::Result {
    let p = match size {
        MemSize::B => 'b',
        MemSize::H => 'h',
        MemSize::W => 's',
        MemSize::X => 'd',
        MemSize::Q => 'q',
    };
    write!(f, "{}{}", p, r)
}

fn int_mem_mnemonic(kind: MemKind, size: MemSize, load: bool) -> &'static str {
    match (kind, size) {
        (MemKind::Store, MemSize::B) => "strb",
        (MemKind::Store, MemSize::H) => "strh",
        (MemKind::Store, _) => "str",
        (MemKind::Load, MemSize::B) => "ldrb",
        (MemKind::Load, MemSize::H) => "ldrh",
        (MemKind::Load, _) => "ldr",
        (MemKind::LoadS32, MemSize::B) => "ldrsb",
        (MemKind::LoadS32, MemSize::H) => "ldrsh",
        (MemKind::LoadS32, MemSize::W) => "ldrsw",
        (MemKind::LoadS64, MemSize::B) => "ldrsb",
        (MemKind::LoadS64, MemSize::H) => "ldrsh",
        (MemKind::LoadS64, _) => "ldrsw",
        (MemKind::Prefetch, _) => "prfm",
        _ => {
            if load {
                "ldr"
            } else {
                "str"
            }
        }
    }
}

fn int_mem_mnemonic_mode(
    kind: MemKind,
    size: MemSize,
    load: bool,
    mode: AddrMode,
) -> &'static str {
    if kind == MemKind::Prefetch {
        return if mode == AddrMode::Unscaled {
            "prfum"
        } else {
            "prfm"
        };
    }
    let base = int_mem_mnemonic(kind, size, load);
    match mode {
        AddrMode::Unscaled => match base {
            "ldr" => "ldur",
            "ldrb" => "ldurb",
            "ldrh" => "ldurh",
            "ldrsb" => "ldursb",
            "ldrsh" => "ldursh",
            "ldrsw" => "ldursw",
            "str" => "stur",
            "strb" => "sturb",
            "strh" => "sturh",
            other => other,
        },
        AddrMode::Unprivileged => match base {
            "ldr" => "ldtr",
            "ldrb" => "ldtrb",
            "ldrh" => "ldtrh",
            "ldrsb" => "ldtrsb",
            "ldrsh" => "ldtrsh",
            "ldrsw" => "ldtrsw",
            "str" => "sttr",
            "strb" => "sttrb",
            "strh" => "sttrh",
            other => other,
        },
        _ => base,
    }
}

fn write_mem_imm(
    f: &mut fmt::Formatter<'_>,
    mode: AddrMode,
    offset: i32,
    rn: u8,
) -> fmt::Result {
    f.write_str("[")?;
    match mode {
        AddrMode::PostIndex => {
            xreg(f, rn)?;
            write!(f, "], #{}", offset)?;
        }
        AddrMode::PreIndex => {
            xreg(f, rn)?;
            write!(f, ", #{}]!", offset)?;
        }
        _ => {
            xreg(f, rn)?;
            if offset != 0 {
                write!(f, ", #{}", offset)?;
            }
            write!(f, "]")?;
        }
    }
    Ok(())
}


fn shift_extend_operand(
    f: &mut fmt::Formatter<'_>,
    sf: bool,
    rm: u8,
    extend: ExtendKind,
    amount: u8,
) -> fmt::Result {
    let src_sf = match extend {
        ExtendKind::Uxtb | ExtendKind::Sxtb | ExtendKind::Uxth | ExtendKind::Sxth => false,
        ExtendKind::Uxtw | ExtendKind::Sxtw => false,
        ExtendKind::Uxtx | ExtendKind::Sxtx => sf,
    };
    reg(f, src_sf, rm)?;
    let name = match extend {
        ExtendKind::Uxtb => "uxtb",
        ExtendKind::Uxth => "uxth",
        ExtendKind::Uxtw => "uxtw",
        ExtendKind::Uxtx => "lsl",
        ExtendKind::Sxtb => "sxtb",
        ExtendKind::Sxth => "sxth",
        ExtendKind::Sxtw => "sxtw",
        ExtendKind::Sxtx => "sxtx",
    };
    if extend == ExtendKind::Uxtx {
        if amount != 0 {
            write!(f, ", lsl #{}", amount)?;
        }
    } else {
        write!(f, ", {}", name)?;
        if amount != 0 {
            write!(f, " #{}", amount)?;
        }
    }
    Ok(())
}

// --- scalar FP helpers ----------------------------------------------------

fn fmt_fp_unary(
    f: &mut fmt::Formatter<'_>,
    t: FpType,
    op: FpUnaryOp,
    rn: u8,
    rd: u8,
) -> fmt::Result {
    write!(f, "{} ", op.name())?;
    freg(f, t, rd)?;
    f.write_str(", ")?;
    freg(f, t, rn)
}

fn fmt_fp_binary(
    f: &mut fmt::Formatter<'_>,
    t: FpType,
    op: FpBinaryOp,
    rm: u8,
    rn: u8,
    rd: u8,
) -> fmt::Result {
    write!(f, "{} ", op.name())?;
    freg(f, t, rd)?;
    f.write_str(", ")?;
    freg(f, t, rn)?;
    f.write_str(", ")?;
    freg(f, t, rm)
}

fn fmt_fp_fma(
    f: &mut fmt::Formatter<'_>,
    t: FpType,
    op: FpFmaOp,
    rm: u8,
    ra: u8,
    rn: u8,
    rd: u8,
) -> fmt::Result {
    write!(f, "{} ", op.name())?;
    freg(f, t, rd)?;
    f.write_str(", ")?;
    freg(f, t, rn)?;
    f.write_str(", ")?;
    freg(f, t, rm)?;
    f.write_str(", ")?;
    freg(f, t, ra)
}

fn fmt_mem_single(
    f: &mut fmt::Formatter<'_>,
    fp: bool,
    size: MemSize,
    kind: MemKind,
    mode: AddrMode,
    rt: u8,
    tail: &str,
) -> fmt::Result {
    if kind == MemKind::Prefetch {
        f.write_str(if mode == AddrMode::Unscaled {
            "prfum "
        } else {
            "prfm "
        })?;
        match prfop_name(rt) {
            Some(n) => f.write_str(n)?,
            None => write!(f, "#{}", rt)?,
        }
        f.write_str(", ")?;
        f.write_str(tail)
    } else {
        let load = !matches!(kind, MemKind::Store);
        if fp {
            let mn = match mode {
                AddrMode::Unscaled => {
                    if load {
                        "ldur "
                    } else {
                        "stur "
                    }
                }
                AddrMode::Unprivileged => {
                    if load {
                        "ldtr "
                    } else {
                        "sttr "
                    }
                }
                _ => {
                    if load {
                        "ldr "
                    } else {
                        "str "
                    }
                }
            };
            f.write_str(mn)?;
            fp_mem_reg(f, size, rt)?;
        } else {
            f.write_str(int_mem_mnemonic_mode(kind, size, load, mode))?;
            f.write_str(" ")?;
            let sf = match kind {
                MemKind::LoadS64 => true,
                MemKind::LoadS32 => false,
                _ => size == MemSize::X,
            };
            gp_reg(f, sf, rt)?;
        }
        f.write_str(", ")?;
        f.write_str(tail)
    }
}

fn fmt_ls_imm(
    f: &mut fmt::Formatter<'_>,
    fp: bool,
    size: MemSize,
    kind: MemKind,
    mode: AddrMode,
    offset: i32,
    rn: u8,
    rt: u8,
) -> fmt::Result {
    // Compose the memory operand into a temporary buffer for the tail.
    let mut mem = String::new();
    {
        let mut w = MemFmt { s: &mut mem };
        match mode {
            AddrMode::PostIndex => {
                write!(w, "[x{}], #{}", rn, offset)?;
            }
            AddrMode::PreIndex => {
                write!(w, "[x{}, #{}]!", rn, offset)?;
            }
            _ => {
                if rn == 31 {
                    write!(w, "[sp")?;
                } else {
                    write!(w, "[x{}", rn)?;
                }
                if offset != 0 {
                    write!(w, ", #{}", offset)?;
                }
                w.write_char(']')?;
            }
        }
    }
    fmt_mem_single(f, fp, size, kind, mode, rt, &mem)
}

struct MemFmt<'a> {
    s: &'a mut String,
}

impl Write for MemFmt<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.s.push_str(s);
        Ok(())
    }
}


fn fmt_mem_operand_reg_into(
    out: &mut String,
    rn: u8,
    rm: u8,
    extend: ExtendKind,
    shift: u8,
) -> fmt::Result {
    if rn == 31 {
        out.push_str("[sp");
    } else {
        write!(out, "[x{}", rn)?;
    }
    match extend {
        ExtendKind::Uxtx => {
            if rm == 31 {
                out.push_str(", xzr");
            } else {
                write!(out, ", x{}", rm)?;
            }
            if shift != 0 {
                write!(out, ", lsl #{}", shift)?;
            }
        }
        ExtendKind::Uxtw => {
            if rm == 31 {
                out.push_str(", wzr");
            } else {
                write!(out, ", w{}", rm)?;
            }
            out.push_str(", uxtw");
            if shift != 0 {
                write!(out, " #{}", shift)?;
            }
        }
        other => {
            let w32 = matches!(other, ExtendKind::Sxtw);
            if w32 {
                write!(out, ", w{}", rm)?;
            } else {
                write!(out, ", x{}", rm)?;
            }
            write!(out, ", {}", other.name())?;
            if shift != 0 {
                write!(out, " #{}", shift)?;
            }
        }
    }
    out.push(']');
    Ok(())
}

// --- main formatter -------------------------------------------------------

pub(crate) fn fmt_insn(insn: Insn, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    use Insn::*;
    match insn {
        AddSubImm {
            sf,
            sub,
            set_flags,
            shift12,
            imm,
            rn,
            rd,
        } => {
            let mn = match (sub, set_flags) {
                (false, false) => "add",
                (false, true) => "adds",
                (true, false) => "sub",
                (true, true) => "subs",
            };
            write!(f, "{} ", mn)?;
            reg_sp(f, sf, rd, !set_flags)?;
            f.write_str(", ")?;
            reg_sp(f, sf, rn, true)?;
            write!(f, ", #0x{:x}", imm)?;
            if shift12 {
                f.write_str(", lsl #12")?;
            }
            Ok(())
        }
        LogicalImm {
            sf,
            opc,
            imm,
            rn,
            rd,
            ..
        } => {
            write!(f, "{} ", opc.name())?;
            reg_sp(f, sf, rd, false)?;
            f.write_str(", ")?;
            reg_sp(f, sf, rn, false)?;
            if sf {
                write!(f, ", #0x{:x}", imm)?;
            } else {
                write!(f, ", #0x{:x}", imm & 0xffff_ffff)?;
            }
            Ok(())
        }
        MoveWide {
            sf,
            opc,
            hw,
            imm16,
            rd,
        } => {
            write!(f, "{} ", opc.name())?;
            reg(f, sf, rd)?;
            write!(f, ", #0x{:x}", imm16)?;
            if hw != 0 {
                write!(f, ", lsl #{}", hw * 16)?;
            }
            Ok(())
        }
        Bitfield {
            sf,
            opc,
            immr,
            imms,
            rn,
            rd,
            ..
        } => {
            write!(f, "{} ", opc.name())?;
            reg(f, sf, rd)?;
            f.write_str(", ")?;
            reg(f, sf, rn)?;
            write!(f, ", #{}, #{}", immr, imms)?;
            Ok(())
        }
        Extract {
            sf,
            rm,
            lsb,
            rn,
            rd,
        } => {
            f.write_str("extr ")?;
            reg(f, sf, rd)?;
            f.write_str(", ")?;
            reg(f, sf, rn)?;
            f.write_str(", ")?;
            reg(f, sf, rm)?;
            write!(f, ", #{}", lsb)
        }
        Adr { page, imm, rd } => {
            if page {
                write!(f, "adrp x{}, #0x{:x}", rd, imm)?;
            } else {
                write!(f, "adr x{}, #{}", rd, imm)?;
            }
            Ok(())
        }
        LogicalShifted {
            sf,
            opc,
            invert,
            shift,
            amount,
            rm,
            rn,
            rd,
        } => {
            let mn = match (opc, invert) {
                (LogicalOp::And, false) => "and",
                (LogicalOp::And, true) => "bic",
                (LogicalOp::Orr, false) => "orr",
                (LogicalOp::Orr, true) => "orn",
                (LogicalOp::Eor, false) => "eor",
                (LogicalOp::Eor, true) => "eon",
                (LogicalOp::Ands, false) => "ands",
                (LogicalOp::Ands, true) => "bics",
            };
            write!(f, "{} ", mn)?;
            reg(f, sf, rd)?;
            f.write_str(", ")?;
            reg(f, sf, rn)?;
            f.write_str(", ")?;
            reg(f, sf, rm)?;
            if let Some((n, amt)) = shift_str(shift, amount) {
                write!(f, ", {} #{}", n, amt)?;
            }
            Ok(())
        }
        AddSubShifted {
            sf,
            sub,
            set_flags,
            shift,
            amount,
            rm,
            rn,
            rd,
        } => {
            let mn = match (sub, set_flags) {
                (false, false) => "add",
                (false, true) => "adds",
                (true, false) => "sub",
                (true, true) => "subs",
            };
            write!(f, "{} ", mn)?;
            reg(f, sf, rd)?;
            f.write_str(", ")?;
            reg(f, sf, rn)?;
            f.write_str(", ")?;
            reg(f, sf, rm)?;
            if let Some((n, amt)) = shift_str(shift, amount) {
                write!(f, ", {} #{}", n, amt)?;
            }
            Ok(())
        }
        AddSubExtended {
            sf,
            sub,
            set_flags,
            extend,
            amount,
            rm,
            rn,
            rd,
        } => {
            let mn = match (sub, set_flags) {
                (false, false) => "add",
                (false, true) => "adds",
                (true, false) => "sub",
                (true, true) => "subs",
            };
            write!(f, "{} ", mn)?;
            reg_sp(f, sf, rd, !set_flags)?;
            f.write_str(", ")?;
            reg_sp(f, sf, rn, true)?;
            f.write_str(", ")?;
            shift_extend_operand(f, sf, rm, extend, amount)
        }
        AddSubCarry {
            sf,
            sub,
            set_flags,
            rm,
            rn,
            rd,
        } => {
            let mn = match (sub, set_flags) {
                (false, false) => "adc",
                (false, true) => "adcs",
                (true, false) => "sbc",
                (true, true) => "sbcs",
            };
            write!(f, "{} ", mn)?;
            reg(f, sf, rd)?;
            f.write_str(", ")?;
            reg(f, sf, rn)?;
            f.write_str(", ")?;
            reg(f, sf, rm)
        }
        CondCompare {
            sf,
            sub,
            is_imm,
            imm5,
            rm,
            cond: c,
            nzcv,
            rn,
        } => {
            write!(f, "{} ", if sub { "ccmp" } else { "ccmn" })?;
            reg_sp(f, sf, rn, false)?;
            f.write_str(", ")?;
            if is_imm {
                write!(f, "#{}", imm5)?;
            } else {
                reg(f, sf, rm)?;
            }
            write!(f, ", #{}, ", nzcv)?;
            cond(f, c)
        }
        CondSelect {
            sf,
            op,
            cond: c,
            rm,
            rn,
            rd,
        } => {
            write!(f, "{} ", op.name())?;
            reg(f, sf, rd)?;
            f.write_str(", ")?;
            reg(f, sf, rn)?;
            f.write_str(", ")?;
            reg(f, sf, rm)?;
            f.write_str(", ")?;
            cond(f, c)
        }
        DataProc2Src {
            sf,
            op,
            rm,
            rn,
            rd,
        } => {
            write!(f, "{} ", op.name())?;
            let is_crc = matches!(
                op,
                Dp2Op::Crc32b
                    | Dp2Op::Crc32h
                    | Dp2Op::Crc32w
                    | Dp2Op::Crc32x
                    | Dp2Op::Crc32cb
                    | Dp2Op::Crc32ch
                    | Dp2Op::Crc32cw
                    | Dp2Op::Crc32cx
            );
            if is_crc {
                reg(f, false, rd)?;
                f.write_str(", ")?;
                reg(f, false, rn)?;
                f.write_str(", ")?;
                let rm_sf = matches!(op, Dp2Op::Crc32x | Dp2Op::Crc32cx);
                reg(f, rm_sf, rm)
            } else {
                reg(f, sf, rd)?;
                f.write_str(", ")?;
                reg(f, sf, rn)?;
                f.write_str(", ")?;
                reg(f, sf, rm)
            }
        }
        DataProc1Src { sf, op, rn, rd } => {
            write!(f, "{} ", op.name_sf(sf))?;
            reg(f, sf, rd)?;
            f.write_str(", ")?;
            reg(f, sf, rn)
        }
        Madd {
            sf,
            sub,
            rm,
            ra,
            rn,
            rd,
        } => {
            if ra == 31 {
                write!(f, "{} ", if sub { "mneg" } else { "mul" })?;
                reg(f, sf, rd)?;
                f.write_str(", ")?;
                reg(f, sf, rn)?;
                f.write_str(", ")?;
                reg(f, sf, rm)
            } else {
                write!(f, "{} ", if sub { "msub" } else { "madd" })?;
                reg(f, sf, rd)?;
                f.write_str(", ")?;
                reg(f, sf, rn)?;
                f.write_str(", ")?;
                reg(f, sf, rm)?;
                f.write_str(", ")?;
                reg(f, sf, ra)
            }
        }
        MaddLong {
            sub,
            signed,
            rm,
            ra,
            rn,
            rd,
        } => {
            if ra == 31 && !sub {
                write!(f, "{} ", if signed { "smull" } else { "umull" })?;
                reg(f, true, rd)?;
                f.write_str(", ")?;
                reg(f, false, rn)?;
                f.write_str(", ")?;
                reg(f, false, rm)
            } else {
                let mn = match (signed, sub) {
                    (true, false) => "smaddl",
                    (true, true) => "smsubl",
                    (false, false) => "umaddl",
                    (false, true) => "umsubl",
                };
                write!(f, "{} ", mn)?;
                reg(f, true, rd)?;
                f.write_str(", ")?;
                reg(f, false, rn)?;
                f.write_str(", ")?;
                reg(f, false, rm)?;
                f.write_str(", ")?;
                reg(f, true, ra)
            }
        }
        MulHi { signed, rm, rn, rd } => {
            write!(f, "{} ", if signed { "smulh" } else { "umulh" })?;
            reg(f, true, rd)?;
            f.write_str(", ")?;
            reg(f, true, rn)?;
            f.write_str(", ")?;
            reg(f, true, rm)
        }
        Branch { link, offset } => {
            f.write_str(if link { "bl " } else { "b " })?;
            offset_suffix(f, offset)
        }
        BranchCond { cond: c, offset } => {
            write!(f, "b.{} ", c.name())?;
            offset_suffix(f, offset)
        }
        CompareBranch {
            nz,
            sf,
            rt,
            offset,
        } => {
            write!(f, "{} ", if nz { "cbnz" } else { "cbz" })?;
            reg(f, sf, rt)?;
            f.write_str(", ")?;
            offset_suffix(f, offset)
        }
        TestBranch {
            nz,
            bit,
            rt,
            offset,
        } => {
            write!(f, "{} ", if nz { "tbnz" } else { "tbz" })?;
            reg(f, bit >= 32, rt)?;
            write!(f, ", #{}, ", bit)?;
            offset_suffix(f, offset)
        }
        BranchReg { kind, rn } => match kind {
            RegBranchKind::Ret => {
                f.write_str("ret")?;
                if rn != 30 {
                    f.write_str(" ")?;
                    xreg(f, rn)?;
                }
                Ok(())
            }
            other => {
                write!(f, "{} ", other.name())?;
                xreg(f, rn)
            }
        },
        Eret => f.write_str("eret"),
        LoadStoreImm {
            fp,
            size,
            kind,
            mode,
            offset,
            rn,
            rt,
        } => fmt_ls_imm(f, fp, size, kind, mode, offset, rn, rt),
        LoadStoreReg {
            fp,
            size,
            kind,
            rm,
            extend,
            shift,
            rn,
            rt,
        } => {
            let mut mem = String::new();
            fmt_mem_operand_reg_into(&mut mem, rn, rm, extend, shift)?;
            fmt_mem_single(f, fp, size, kind, AddrMode::Offset, rt, &mem)
        }
        LoadStoreLiteral {
            fp,
            size,
            kind,
            offset,
            rt,
        } => {
            let load = !matches!(kind, MemKind::Store);
            if fp {
                f.write_str(if load { "ldr " } else { "str " })?;
                fp_mem_reg(f, size, rt)?;
            } else if kind == MemKind::Prefetch {
                f.write_str("prfm ")?;
                match prfop_name(rt) {
                    Some(n) => f.write_str(n)?,
                    None => write!(f, "#{}", rt)?,
                }
            } else {
                f.write_str(int_mem_mnemonic(kind, size, load))?;
                f.write_str(" ")?;
                let sf = matches!(kind, MemKind::LoadS64) || size == MemSize::X;
                gp_reg(f, sf, rt)?;
            }
            f.write_str(", ")?;
            offset_suffix(f, offset)
        }
        LoadStorePair {
            fp,
            size,
            load,
            signed,
            mode,
            offset,
            rt,
            rt2,
            rn,
        } => {
            let mn = if signed {
                "ldpsw"
            } else if mode == AddrMode::NonTemporal {
                if load {
                    "ldnp"
                } else {
                    "stnp"
                }
            } else if load {
                "ldp"
            } else {
                "stp"
            };
            write!(f, "{} ", mn)?;
            if fp {
                fp_mem_reg(f, size, rt)?;
                f.write_str(", ")?;
                fp_mem_reg(f, size, rt2)?;
            } else {
                let sf = size == MemSize::X || signed;
                gp_reg(f, sf, rt)?;
                f.write_str(", ")?;
                gp_reg(f, sf, rt2)?;
            }
            f.write_str(", ")?;
            write_mem_imm(f, mode, offset, rn)
        }
        LoadStoreExclusive {
            size,
            load,
            ordered,
            pair,
            rs,
            rt2,
            rn,
            rt,
        } => {
            let base = match (load, ordered, pair) {
                (true, false, false) => "ldxr",
                (true, true, false) => "ldaxr",
                (false, false, false) => "stxr",
                (false, true, false) => "stlxr",
                (true, false, true) => "ldxp",
                (true, true, true) => "ldaxp",
                (false, false, true) => "stxp",
                (false, true, true) => "stlxp",
            };
            let suf = if size == MemSize::B {
                "b"
            } else if size == MemSize::H {
                "h"
            } else {
                ""
            };
            write!(f, "{}{} ", base, suf)?;
            if !load {
                reg(f, false, rs)?;
                f.write_str(", ")?;
            }
            let sf = size == MemSize::X;
            gp_reg(f, sf, rt)?;
            if pair {
                f.write_str(", ")?;
                gp_reg(f, sf, rt2)?;
            }
            f.write_str(", [")?;
            xreg(f, rn)?;
            f.write_str("]")
        }
        LoadStoreAcquireRelease {
            size,
            load,
            ordered,
            rt,
            rn,
        } => {
            let base = match (load, ordered) {
                (true, true) => "ldar",
                (false, true) => "stlr",
                (true, false) => "ldlar",
                (false, false) => "stllr",
            };
            let suf = if size == MemSize::B {
                "b"
            } else if size == MemSize::H {
                "h"
            } else {
                ""
            };
            write!(f, "{}{} ", base, suf)?;
            gp_reg(f, size == MemSize::X, rt)?;
            f.write_str(", [")?;
            xreg(f, rn)?;
            f.write_str("]")
        }
        AtomicMem {
            size,
            op,
            acquire,
            release,
            rs,
            rn,
            rt,
        } => {
            let order = match (acquire, release) {
                (true, true) => "al",
                (true, false) => "a",
                (false, true) => "l",
                (false, false) => "",
            };
            let suf = if size == MemSize::B {
                "b"
            } else if size == MemSize::H {
                "h"
            } else {
                ""
            };
            let sf = size == MemSize::X;
            if rt == 31 && op != AtomicOp::Swp {
                // STADD/STCLR/STEOR/STSET/STSMAX/STSMIN/STUMAX/STUMIN alias
                let full = op.name();
                let st = &full[2..];
                write!(f, "st{}{}{} ", st, order, suf)?;
                gp_reg(f, sf, rs)?;
                f.write_str(", [")?;
                xreg(f, rn)?;
                return f.write_str("]");
            }
            write!(f, "{}{}{} ", op.name(), order, suf)?;
            gp_reg(f, sf, rs)?;
            f.write_str(", ")?;
            gp_reg(f, sf, rt)?;
            f.write_str(", [")?;
            xreg(f, rn)?;
            f.write_str("]")
        }
        Cas {
            size,
            acquire,
            release,
            rs,
            rn,
            rt,
        } => {
            let order = match (acquire, release) {
                (true, true) => "al",
                (true, false) => "a",
                (false, true) => "l",
                (false, false) => "",
            };
            let suf = match size {
                MemSize::B => "b",
                MemSize::H => "h",
                _ => "",
            };
            write!(f, "cas{}{} ", order, suf)?;
            let sf = size == MemSize::X;
            gp_reg(f, sf, rs)?;
            f.write_str(", ")?;
            gp_reg(f, sf, rt)?;
            f.write_str(", [")?;
            xreg(f, rn)?;
            f.write_str("]")
        }
        Casp {
            size,
            acquire,
            release,
            rs,
            rn,
            rt,
        } => {
            let order = match (acquire, release) {
                (true, true) => "al",
                (true, false) => "a",
                (false, true) => "l",
                (false, false) => "",
            };
            let sf = size == MemSize::X;
            write!(f, "casp{} ", order)?;
            gp_reg(f, sf, rs)?;
            write!(f, ", {}{}", if sf { 'x' } else { 'w' }, rs.wrapping_add(1))?;
            f.write_str(", ")?;
            gp_reg(f, sf, rt)?;
            write!(f, ", {}{}, [", if sf { 'x' } else { 'w' }, rt.wrapping_add(1))?;
            xreg(f, rn)?;
            f.write_str("]")
        }
        Ldapr { size, rt, rn } => {
            let suf = match size {
                MemSize::B => "b",
                MemSize::H => "h",
                _ => "",
            };
            write!(f, "ldapr{} ", suf)?;
            gp_reg(f, size == MemSize::X, rt)?;
            f.write_str(", [")?;
            xreg(f, rn)?;
            f.write_str("]")
        }
        Mrs { sysreg, rt } => {
            f.write_str("mrs ")?;
            reg(f, true, rt)?;
            f.write_str(", ")?;
            fmt_sysreg(f, sysreg)
        }
        MsrReg { sysreg, rt } => {
            f.write_str("msr ")?;
            fmt_sysreg(f, sysreg)?;
            f.write_str(", ")?;
            reg(f, true, rt)
        }
        MsrImm { op1, op2, imm } => {
            let name = match (op1, op2) {
                (3, 6) => "daifset",
                (3, 7) => "daifclr",
                (0, 5) => "spsel",
                (0, 3) => "uao",
                (0, 4) => "pan",
                (3, 4) => "dit",
                (0, 1) => "allint",
                _ => "pstate",
            };
            write!(f, "msr {}, #{}", name, imm)
        }
        Sys {
            op1,
            crn,
            crm,
            op2,
            rt,
        } => {
            // Known cache maintenance operations
            let name: Option<(&str, bool)> = match (op1, crn, crm, op2) {
                (3, 7, 11, 1) => Some(("dc cvau", true)),
                (3, 7, 10, 1) => Some(("dc cvac", true)),
                (3, 7, 14, 1) => Some(("dc civac", true)),
                (0, 7, 6, 1) => Some(("dc ivac", true)),
                (3, 7, 4, 1) => Some(("dc zva", true)),
                (3, 7, 5, 1) => Some(("ic ivau", true)),
                (0, 7, 5, 0) => Some(("ic iallu", false)),
                (0, 7, 1, 0) => Some(("ic ialluis", false)),
                (0, 7, 6, 2) => Some(("dc isw", true)),
                (0, 7, 10, 2) => Some(("dc csw", true)),
                (0, 7, 14, 2) => Some(("dc cisw", true)),
                _ => None,
            };
            if let Some((mn, has_rt)) = name {
                f.write_str(mn)?;
                if has_rt {
                    f.write_str(", ")?;
                    xreg(f, rt)?;
                }
                Ok(())
            } else {
                write!(f, "sys #{}, c{}, c{}, #{}, ", op1, crn, crm, op2)?;
                xreg(f, rt)
            }
        }
        Barrier { kind, option } => {
            let mn = match kind {
                BarrierKind::Dmb => "dmb",
                BarrierKind::Dsb => "dsb",
                BarrierKind::Isb => "isb",
                BarrierKind::Clrex => "clrex",
                BarrierKind::Sb => "sb",
            };
            f.write_str(mn)?;
            if kind != BarrierKind::Isb && kind != BarrierKind::Clrex && kind != BarrierKind::Sb {
                let opt = match option {
                    0xf => "sy",
                    0xe => "st",
                    0xd => "ld",
                    0xb => "ish",
                    0xa => "ishst",
                    0x9 => "ishld",
                    0x7 => "nsh",
                    0x6 => "nshst",
                    0x5 => "nshld",
                    0x3 => "osh",
                    0x2 => "oshst",
                    0x1 => "oshld",
                    _ => "",
                };
                if opt.is_empty() {
                    write!(f, " #{}", option)?;
                } else {
                    write!(f, " {}", opt)?;
                }
            }
            Ok(())
        }
        Exception { kind, imm } => {
            write!(f, "{} #{}", kind.name(), imm)
        }
        Hints { imm } => {
            let name = match imm {
                0 => Some("nop"),
                1 => Some("yield"),
                2 => Some("wfe"),
                3 => Some("wfi"),
                4 => Some("sev"),
                5 => Some("sevl"),
                20 => Some("csdb"),
                32 => Some("bti"),
                34 => Some("bti c"),
                36 => Some("bti j"),
                38 => Some("bti jc"),
                25 => Some("paciasp"),
                27 => Some("pacibsp"),
                29 => Some("autiasp"),
                31 => Some("autibsp"),
                _ => None,
            };
            if let Some(n) = name {
                f.write_str(n)
            } else {
                write!(f, "hint #{}", imm)
            }
        }
        FpUnary { ftype, op, rn, rd } => fmt_fp_unary(f, ftype, op, rn, rd),
        FpBinary {
            ftype,
            op,
            rm,
            rn,
            rd,
        } => fmt_fp_binary(f, ftype, op, rm, rn, rd),
        FpFma {
            ftype,
            op,
            rm,
            ra,
            rn,
            rd,
        } => fmt_fp_fma(f, ftype, op, rm, ra, rn, rd),
        FpCompare {
            ftype,
            signal,
            with_zero,
            rm,
            rn,
        } => {
            f.write_str(if signal { "fcmpe " } else { "fcmp " })?;
            freg(f, ftype, rn)?;
            f.write_str(", ")?;
            if with_zero {
                f.write_str("#0.0")
            } else {
                freg(f, ftype, rm)
            }
        }
        FpCompareCond {
            ftype,
            signal,
            rm,
            cond: c,
            nzcv,
            rn,
        } => {
            f.write_str(if signal { "fccmpe " } else { "fccmp " })?;
            freg(f, ftype, rn)?;
            f.write_str(", ")?;
            freg(f, ftype, rm)?;
            write!(f, ", #{}, ", nzcv)?;
            cond(f, c)
        }
        FpSelect {
            ftype,
            cond: c,
            rm,
            rn,
            rd,
        } => {
            f.write_str("fcsel ")?;
            freg(f, ftype, rd)?;
            f.write_str(", ")?;
            freg(f, ftype, rn)?;
            f.write_str(", ")?;
            freg(f, ftype, rm)?;
            f.write_str(", ")?;
            cond(f, c)
        }
        FpMovImm { ftype, imm8, rd } => {
            write!(f, "fmov ")?;
            freg(f, ftype, rd)?;
            write!(f, ", #0x{:02x}", imm8)
        }
        FpMovGpr {
            ftype,
            to_gpr,
            rn,
            rd,
        } => {
            f.write_str("fmov ")?;
            if to_gpr {
                let gp_sf = ftype == FpType::D;
                gp_reg(f, gp_sf, rd)?;
                f.write_str(", ")?;
                freg(f, ftype, rn)
            } else {
                freg(f, ftype, rd)?;
                f.write_str(", ")?;
                let gp_sf = ftype == FpType::D;
                gp_reg(f, gp_sf, rn)
            }
        }
        FpFromInt {
            ftype,
            unsigned,
            int64,
            frac_bits,
            rn,
            rd,
        } => {
            write!(f, "{} ", if unsigned { "ucvtf" } else { "scvtf" })?;
            freg(f, ftype, rd)?;
            f.write_str(", ")?;
            gp_reg(f, int64, rn)?;
            if frac_bits > 0 {
                write!(f, ", #{}", frac_bits)?;
            }
            Ok(())
        }
        FpToInt {
            ftype,
            unsigned,
            int64,
            rmode,
            frac_bits,
            rn,
            rd,
        } => {
            write!(
                f,
                "fcvt{}{} ",
                rmode.name(),
                if unsigned { "u" } else { "s" }
            )?;
            gp_reg(f, int64, rd)?;
            f.write_str(", ")?;
            freg(f, ftype, rn)?;
            if frac_bits > 0 {
                write!(f, ", #{}", frac_bits)?;
            }
            Ok(())
        }
        FpCvt { src, dst, rn, rd } => {
            f.write_str("fcvt ")?;
            freg(f, dst, rd)?;
            f.write_str(", ")?;
            freg(f, src, rn)
        }
        // ---------------- NEON / SIMD ----------------
        SimdLoadStoreMultiple {
            q,
            load,
            post_index,
            rm,
            size,
            structures,
            nregs,
            rn,
            rt,
        } => {
            let base = if load { "ld" } else { "st" };
            write!(f, "{}{} {{", base, structures)?;
            let arr = Arrangement::from_q_size(q, size);
            for i in 0..nregs {
                if i > 0 {
                    f.write_str(", ")?;
                }
                write!(f, "v{}.{}", rt.wrapping_add(i) & 31, arr.name())?;
            }
            f.write_str("}, [")?;
            xreg(f, rn)?;
            f.write_str("]")?;
            if post_index {
                f.write_str(", ")?;
                if rm == 31 {
                    let bytes = nregs as u32 * if q { 16 } else { 8 };
                    write!(f, "#{}", bytes)?;
                } else {
                    xreg(f, rm)?;
                }
            }
            Ok(())
        }
        SimdLoadStoreSingle {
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
        } => {
            let base = if load { "ld" } else { "st" };
            if replicate {
                write!(f, "{}{}r {{", base, nregs)?;
                let arr = match elem {
                    ElemSize::B => {
                        if q {
                            "16b"
                        } else {
                            "8b"
                        }
                    }
                    ElemSize::H => {
                        if q {
                            "8h"
                        } else {
                            "4h"
                        }
                    }
                    ElemSize::S => {
                        if q {
                            "4s"
                        } else {
                            "2s"
                        }
                    }
                    ElemSize::D => {
                        if q {
                            "2d"
                        } else {
                            "1d"
                        }
                    }
                };
                for i in 0..nregs {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "v{}.{}", rt.wrapping_add(i) & 31, arr)?;
                }
                f.write_str("}, [")?;
                xreg(f, rn)?;
                f.write_str("]")?;
            } else {
                write!(f, "{}{} {{", base, nregs)?;
                for i in 0..nregs {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "v{}.{}", rt.wrapping_add(i) & 31, elem.name())?;
                }
                write!(f, "}}[{}], [", index)?;
                xreg(f, rn)?;
                f.write_str("]")?;
            }
            if post_index {
                f.write_str(", ")?;
                if rm == 31 {
                    write!(f, "#{}", nregs as u32 * elem.bytes())?;
                } else {
                    xreg(f, rm)?;
                }
            }
            Ok(())
        }
        SimdThreeSame {
            arr,
            op,
            rm,
            rn,
            rd,
        } => {
            write!(f, "{} ", op.name())?;
            vreg(f, arr, rd)?;
            f.write_str(", ")?;
            vreg(f, arr, rn)?;
            f.write_str(", ")?;
            vreg(f, arr, rm)
        }
        SimdThreeSameFp {
            scalar,
            q,
            ftype,
            op,
            rm,
            rn,
            rd,
        } => {
            write!(f, "{} ", op.name())?;
            if scalar {
                freg(f, ftype, rd)?;
                f.write_str(", ")?;
                freg(f, ftype, rn)?;
                f.write_str(", ")?;
                freg(f, ftype, rm)
            } else {
                let arr = arr_for_fp(q, ftype);
                vreg(f, arr, rd)?;
                f.write_str(", ")?;
                vreg(f, arr, rn)?;
                f.write_str(", ")?;
                vreg(f, arr, rm)
            }
        }
        SimdTwoReg { arr, op, rn, rd } => {
            let mn = op.name();
            let narrow = matches!(
                op,
                SimdTwoOp::Xtn
                    | SimdTwoOp::Sqxtn
                    | SimdTwoOp::Uqxtn
                    | SimdTwoOp::Sqxtun
                    | SimdTwoOp::Shll
            );
            if narrow {
                if op == SimdTwoOp::Shll {
                    // SHLL: dest is double element size, source is narrow.
                    let src = arr;
                    let dst = Arrangement::from_q_size(true, src.size_bits() + 1);
                    write!(f, "{}{} ", mn, if src.q() { "2" } else { "" })?;
                    vreg(f, dst, rd)?;
                    f.write_str(", ")?;
                    vreg(f, src, rn)?;
                    write!(f, ", #{}", src.elem_bits())?;
                    return Ok(());
                }
                if arr.is_scalar() {
                    // scalar narrowing: sqxtn s0, d1
                    write!(f, "{} ", mn)?;
                    vreg(f, arr, rd)?;
                    f.write_str(", ")?;
                    let src_elem = match arr {
                        Arrangement::B1 => Arrangement::H1,
                        Arrangement::H1 => Arrangement::S1,
                        Arrangement::S1 => Arrangement::D1,
                        _ => Arrangement::D1,
                    };
                    vreg(f, src_elem, rn)
                } else {
                    let suffix = if arr.q() { "2" } else { "" };
                    let src = Arrangement::from_q_size(true, arr.size_bits() + 1);
                    write!(f, "{}{} ", mn, suffix)?;
                    vreg(f, arr, rd)?;
                    f.write_str(", ")?;
                    vreg(f, src, rn)
                }
            } else if matches!(
                op,
                SimdTwoOp::Saddlp | SimdTwoOp::Uaddlp | SimdTwoOp::Sadalp | SimdTwoOp::Uadalp
            ) {
                let d_arr = Arrangement::from_q_size(arr.q(), arr.size_bits() + 1);
                write!(f, "{} ", mn)?;
                vreg(f, d_arr, rd)?;
                f.write_str(", ")?;
                vreg(f, arr, rn)
            } else {
                write!(f, "{} ", mn)?;
                vreg(f, arr, rd)?;
                f.write_str(", ")?;
                // compare-to-zero ops have no second vector operand
                if matches!(
                    op,
                    SimdTwoOp::CmgtZero
                        | SimdTwoOp::CmgeZero
                        | SimdTwoOp::CmeqZero
                        | SimdTwoOp::CmleZero
                        | SimdTwoOp::CmltZero
                ) {
                    vreg(f, arr, rn)?;
                    f.write_str(", #0")
                } else {
                    vreg(f, arr, rn)
                }
            }
        }
        SimdFpTwoReg {
            scalar,
            q,
            ftype,
            op,
            rn,
            rd,
        } => {
            write!(f, "{} ", op.name())?;
            if scalar {
                freg(f, ftype, rd)?;
                f.write_str(", ")?;
                freg(f, ftype, rn)?;
            } else {
                let arr = arr_for_fp(q, ftype);
                vreg(f, arr, rd)?;
                f.write_str(", ")?;
                vreg(f, arr, rn)?;
            }
            if matches!(
                op,
                SimdFpTwoOp::FcmgtZero
                    | SimdFpTwoOp::FcmgeZero
                    | SimdFpTwoOp::FcmeqZero
                    | SimdFpTwoOp::FcmleZero
                    | SimdFpTwoOp::FcmltZero
            ) {
                f.write_str(", #0.0")?;
            }
            Ok(())
        }
        SimdFpConvert {
            scalar,
            q,
            op,
            src,
            dst,
            rn,
            rd,
        } => {
            let suffix = if !scalar && q { "2" } else { "" };
            write!(f, "{}{} ", op.name(), suffix)?;
            if scalar {
                freg(f, dst, rd)?;
                f.write_str(", ")?;
                freg(f, src, rn)?;
                return Ok(());
            }
            let (src_arr, dst_arr) = match op {
                SimdFpCvtOp::Fcvtn | SimdFpCvtOp::Fcvtxn => {
                    let s = Arrangement::from_q_size(
                        true,
                        match src {
                            FpType::H => 1,
                            FpType::S => 2,
                            FpType::D => 3,
                        },
                    );
                    let d = Arrangement::from_q_size(
                        q,
                        match dst {
                            FpType::H => 1,
                            FpType::S => 2,
                            FpType::D => 3,
                        },
                    );
                    (s, d)
                }
                SimdFpCvtOp::Fcvtl => {
                    let s = Arrangement::from_q_size(
                        q,
                        match src {
                            FpType::H => 1,
                            FpType::S => 2,
                            FpType::D => 3,
                        },
                    );
                    let d = Arrangement::from_q_size(
                        true,
                        match dst {
                            FpType::H => 1,
                            FpType::S => 2,
                            FpType::D => 3,
                        },
                    );
                    (s, d)
                }
            };
            vreg(f, dst_arr, rd)?;
            f.write_str(", ")?;
            vreg(f, src_arr, rn)
        }
        SimdThreeDiff {
            arr,
            op,
            rm,
            rn,
            rd,
        } => {
            use SimdThreeDiffOp::*;
            let mn = op.name();
            let wide_ops = matches!(
                op,
                Saddl
                    | Uaddl
                    | Ssubl
                    | Usubl
                    | Sabal
                    | Uabal
                    | Sabdl
                    | Uabdl
                    | Smlal
                    | Umlal
                    | Smlsl
                    | Umlsl
                    | Smull
                    | Umull
                    | Sqdmlal
                    | Sqdmlsl
                    | Sqdmull
            );
            let narrow_ops = matches!(op, Addhn | Raddhn | Subhn | Rsubhn);
            let mixed_ops = matches!(op, Saddw | Uaddw | Ssubw | Usubw);
            if arr.is_scalar() {
                let src = arr;
                let wide = Arrangement::scalar(src.size_bits() + 1);
                if wide_ops {
                    write!(f, "{} ", mn)?;
                    vreg(f, wide, rd)?;
                    f.write_str(", ")?;
                    vreg(f, src, rn)?;
                    f.write_str(", ")?;
                    vreg(f, src, rm)
                } else if mixed_ops {
                    write!(f, "{} ", mn)?;
                    vreg(f, wide, rd)?;
                    f.write_str(", ")?;
                    vreg(f, wide, rn)?;
                    f.write_str(", ")?;
                    vreg(f, src, rm)
                } else if narrow_ops {
                    write!(f, "{} ", mn)?;
                    vreg(f, src, rd)?;
                    f.write_str(", ")?;
                    vreg(f, wide, rn)?;
                    f.write_str(", ")?;
                    vreg(f, wide, rm)
                } else {
                    write!(f, "{} ", mn)?;
                    vreg(f, src, rd)?;
                    f.write_str(", ")?;
                    vreg(f, src, rn)?;
                    f.write_str(", ")?;
                    vreg(f, src, rm)
                }
            } else if wide_ops {
                let d_arr = Arrangement::from_q_size(true, arr.size_bits() + 1);
                if arr.q() {
                    write!(f, "{}2 ", mn)?;
                } else {
                    write!(f, "{} ", mn)?;
                }
                vreg(f, d_arr, rd)?;
                f.write_str(", ")?;
                vreg(f, arr, rn)?;
                f.write_str(", ")?;
                vreg(f, arr, rm)
            } else if narrow_ops {
                let s_arr = Arrangement::from_q_size(true, arr.size_bits() + 1);
                let d_arr = if arr.q() {
                    Arrangement::from_q_size(true, arr.size_bits())
                } else {
                    Arrangement::from_q_size(false, arr.size_bits())
                };
                write!(f, "{}{} ", mn, if arr.q() { "2" } else { "" })?;
                vreg(f, d_arr, rd)?;
                f.write_str(", ")?;
                vreg(f, s_arr, rn)?;
                f.write_str(", ")?;
                vreg(f, s_arr, rm)
            } else if mixed_ops {
                let wide = Arrangement::from_q_size(true, arr.size_bits() + 1);
                write!(f, "{}{} ", mn, if arr.q() { "2" } else { "" })?;
                vreg(f, wide, rd)?;
                f.write_str(", ")?;
                vreg(f, wide, rn)?;
                f.write_str(", ")?;
                vreg(f, arr, rm)
            } else {
                write!(f, "{} ", mn)?;
                vreg(f, arr, rd)?;
                f.write_str(", ")?;
                vreg(f, arr, rn)?;
                f.write_str(", ")?;
                vreg(f, arr, rm)
            }
        }
        SimdShiftImm {
            q,
            elem,
            op,
            shift,
            rn,
            rd,
        } => {
            use SimdShiftOp::*;
            let mn = op.name();
            let narrow_wide = matches!(
                op,
                Shrn | Rshrn | Sqshrn | Sqrshrn | Uqshrn | Uqrshrn | Sqshrun | Sqrshrun
                    | Sshll | Ushll
            );
            let narrowing = matches!(
                op,
                Shrn | Rshrn | Sqshrn | Sqrshrn | Uqshrn | Uqrshrn | Sqshrun | Sqrshrun
            );
            if narrow_wide {
                if q {
                    write!(f, "{}2 ", mn)?;
                } else {
                    write!(f, "{} ", mn)?;
                }
                if narrowing {
                    let d_arr = Arrangement::from_q_size(q, elem.size_bits());
                    let s_arr = Arrangement::from_q_size(true, elem.size_bits() + 1);
                    vreg(f, d_arr, rd)?;
                    f.write_str(", ")?;
                    vreg(f, s_arr, rn)?;
                } else {
                    let s_arr = Arrangement::from_q_size(q, elem.size_bits());
                    let d_arr = Arrangement::from_q_size(true, elem.size_bits() + 1);
                    vreg(f, d_arr, rd)?;
                    f.write_str(", ")?;
                    vreg(f, s_arr, rn)?;
                }
                write!(f, ", #{}", shift)
            } else {
                let arr = Arrangement::from_q_size(q, elem.size_bits());
                write!(f, "{} ", mn)?;
                vreg(f, arr, rd)?;
                f.write_str(", ")?;
                vreg(f, arr, rn)?;
                write!(f, ", #{}", shift)
            }
        }
        SimdScalarShiftImm {
            elem,
            op,
            shift,
            rn,
            rd,
        } => {
            let narrowing = matches!(
                op,
                SimdShiftOp::Shrn
                    | SimdShiftOp::Rshrn
                    | SimdShiftOp::Sqshrn
                    | SimdShiftOp::Sqrshrn
                    | SimdShiftOp::Uqshrn
                    | SimdShiftOp::Uqrshrn
                    | SimdShiftOp::Sqshrun
                    | SimdShiftOp::Sqrshrun
            );
            let widening = matches!(op, SimdShiftOp::Sshll | SimdShiftOp::Ushll);
            let (delem, selem) = if narrowing {
                let double = match elem {
                    ElemSize::B => ElemSize::H,
                    ElemSize::H => ElemSize::S,
                    _ => ElemSize::D,
                };
                (elem, double)
            } else if widening {
                let double = match elem {
                    ElemSize::B => ElemSize::H,
                    ElemSize::H => ElemSize::S,
                    _ => ElemSize::D,
                };
                (double, elem)
            } else {
                (elem, elem)
            };
            write!(
                f,
                "{} {}{}, {}{}, #{}",
                op.name(),
                delem.name(),
                rd,
                selem.name(),
                rn,
                shift
            )
        }
        SimdAcross { arr, op, rn, rd } => {
            write!(f, "{} ", op.name())?;
            let dest_elem = if matches!(op, SimdAcrossOp::Saddlv | SimdAcrossOp::Uaddlv) {
                arr.elem_bits() * 2
            } else {
                arr.elem_bits()
            };
            let p = match dest_elem {
                8 => 'b',
                16 => 'h',
                32 => 's',
                _ => 'd',
            };
            write!(f, "{}{}, ", p, rd)?;
            vreg(f, arr, rn)
        }
        SimdAcrossFp {
            q,
            ftype,
            op,
            rn,
            rd,
        } => {
            write!(f, "{} ", op.name())?;
            freg(f, ftype, rd)?;
            f.write_str(", ")?;
            vreg(f, arr_for_fp(q, ftype), rn)
        }
        SimdScalarAddp { rn, rd } => {
            write!(f, "addp d{}, v{}.2d", rd, rn)
        }
        SimdScalarPair {
            ftype,
            op,
            rn,
            rd,
        } => {
            write!(f, "{} ", op.name())?;
            freg(f, ftype, rd)?;
            write!(f, ", v{}.{}", rn, arr_for_fp2(ftype))
        }
        SimdCopy {
            q,
            op,
            elem,
            index,
            src_index,
            rn,
            rd,
        } => {
            match op {
                SimdCopyOp::DupGeneral => {
                    let arr = match elem {
                        ElemSize::B => {
                            if q {
                                "16b"
                            } else {
                                "8b"
                            }
                        }
                        ElemSize::H => {
                            if q {
                                "8h"
                            } else {
                                "4h"
                            }
                        }
                        ElemSize::S => {
                            if q {
                                "4s"
                            } else {
                                "2s"
                            }
                        }
                        ElemSize::D => "2d",
                    };
                    write!(f, "dup v{}.{}, ", rd, arr)?;
                    let sf = elem == ElemSize::D;
                    gp_reg(f, sf, rn)
                }
                SimdCopyOp::DupElement => {
                    let arr = match elem {
                        ElemSize::B => {
                            if q {
                                "16b"
                            } else {
                                "8b"
                            }
                        }
                        ElemSize::H => {
                            if q {
                                "8h"
                            } else {
                                "4h"
                            }
                        }
                        ElemSize::S => {
                            if q {
                                "4s"
                            } else {
                                "2s"
                            }
                        }
                        ElemSize::D => "2d",
                    };
                    write!(f, "dup v{}.{}, ", rd, arr)?;
                    vreg_elem(f, elem, rn)?;
                    write!(f, "[{}]", index)
                }
                SimdCopyOp::InsGeneral => {
                    f.write_str("ins ")?;
                    vreg_elem(f, elem, rd)?;
                    write!(f, "[{}], ", index)?;
                    let sf = elem == ElemSize::D;
                    gp_reg(f, sf, rn)
                }
                SimdCopyOp::InsElement => {
                    write!(f, "ins ")?;
                    vreg_elem(f, elem, rd)?;
                    write!(f, "[{}], ", index)?;
                    vreg_elem(f, elem, rn)?;
                    write!(f, "[{}]", src_index)
                }
                SimdCopyOp::Umov => {
                    f.write_str("umov ")?;
                    let sf = elem == ElemSize::D;
                    gp_reg(f, sf, rd)?;
                    f.write_str(", ")?;
                    vreg_elem(f, elem, rn)?;
                    write!(f, "[{}]", index)
                }
                SimdCopyOp::Smov => {
                    f.write_str("smov ")?;
                    gp_reg(f, q, rd)?;
                    f.write_str(", ")?;
                    vreg_elem(f, elem, rn)?;
                    write!(f, "[{}]", index)
                }
            }
        }
        SimdExt {
            q,
            imm4,
            rm,
            rn,
            rd,
        } => {
            let arr = if q {
                Arrangement::B16
            } else {
                Arrangement::B8
            };
            f.write_str("ext ")?;
            vreg(f, arr, rd)?;
            f.write_str(", ")?;
            vreg(f, arr, rn)?;
            f.write_str(", ")?;
            vreg(f, arr, rm)?;
            write!(f, ", #{}", imm4)
        }
        SimdTable {
            q,
            tbx,
            len,
            rm,
            rn,
            rd,
        } => {
            let arr = if q {
                Arrangement::B16
            } else {
                Arrangement::B8
            };
            write!(f, "{} ", if tbx { "tbx" } else { "tbl" })?;
            vreg(f, arr, rd)?;
            f.write_str(", {")?;
            for i in 0..=len {
                if i > 0 {
                    f.write_str(", ")?;
                }
                vreg(f, Arrangement::B16, rn.wrapping_add(i) & 31)?;
            }
            f.write_str("}, ")?;
            vreg(f, arr, rm)
        }
        SimdPermute {
            q,
            size,
            op,
            rm,
            rn,
            rd,
        } => {
            let arr = Arrangement::from_q_size(q, size);
            write!(f, "{} ", op.name())?;
            vreg(f, arr, rd)?;
            f.write_str(", ")?;
            vreg(f, arr, rn)?;
            f.write_str(", ")?;
            vreg(f, arr, rm)
        }
        SimdModifiedImm {
            q,
            op,
            cmode,
            o2,
            imm8,
            rd,
        } => fmt_simd_modified_imm(f, q, op, cmode, o2, imm8, rd),
        SimdDot {
            q,
            unsigned,
            rm,
            rn,
            rd,
        } => {
            let (darr, sarr) = if q { ("4s", "16b") } else { ("2s", "8b") };
            write!(f, "{} ", if unsigned { "udot" } else { "sdot" })?;
            write!(f, "v{}.{}, v{}.{}, v{}.{}", rd, darr, rn, sarr, rm, sarr)
        }
        SimdByElement {
            q,
            scalar,
            elem,
            op,
            rm,
            index,
            rn,
            rd,
        } => {
            let base = op.name();
            if op.is_dot() {
                let (darr, sarr) = if q { ("4s", "16b") } else { ("2s", "8b") };
                write!(
                    f,
                    "{} v{}.{}, v{}.{}, v{}.4b[{}]",
                    base, rd, darr, rn, sarr, rm, index
                )
            } else if op.is_fp() {
                let arr = if scalar {
                    None
                } else {
                    Some(arr_for_fp(q, elem_to_fp(elem)))
                };
                write!(f, "{} ", base)?;
                match arr {
                    Some(a) => {
                        vreg(f, a, rd)?;
                        f.write_str(", ")?;
                        vreg(f, a, rn)?;
                    }
                    None => {
                        let t = elem_to_fp(elem);
                        freg(f, t, rd)?;
                        f.write_str(", ")?;
                        freg(f, t, rn)?;
                    }
                }
                f.write_str(", ")?;
                vreg_elem(f, elem, rm)?;
                write!(f, "[{}]", index)
            } else if scalar {
                if op.is_long() {
                    // dest is D (double source element), source is scalar elem.
                    let src_elem = elem;
                    let dst_t = match src_elem {
                        ElemSize::H => 's',
                        ElemSize::S => 'd',
                        _ => 'd',
                    };
                    write!(f, "{} {}{}, ", base, dst_t, rd)?;
                    write!(f, "{}{}", src_elem.name(), rn)?;
                    f.write_str(", ")?;
                    vreg_elem(f, elem, rm)?;
                    write!(f, "[{}]", index)
                } else {
                    write!(f, "{} ", base)?;
                    write!(f, "{}{}, {}{}, ", elem.name(), rd, elem.name(), rn)?;
                    vreg_elem(f, elem, rm)?;
                    write!(f, "[{}]", index)
                }
            } else if op.is_long() {
                let d_arr = Arrangement::from_q_size(true, elem.size_bits() + 1);
                let s_arr = Arrangement::from_q_size(q, elem.size_bits());
                if q {
                    write!(f, "{}2 ", base)?;
                } else {
                    write!(f, "{} ", base)?;
                }
                vreg(f, d_arr, rd)?;
                f.write_str(", ")?;
                vreg(f, s_arr, rn)?;
                f.write_str(", ")?;
                vreg_elem(f, elem, rm)?;
                write!(f, "[{}]", index)
            } else {
                let arr = Arrangement::from_q_size(q, elem.size_bits());
                write!(f, "{} ", base)?;
                vreg(f, arr, rd)?;
                f.write_str(", ")?;
                vreg(f, arr, rn)?;
                f.write_str(", ")?;
                vreg_elem(f, elem, rm)?;
                write!(f, "[{}]", index)
            }
        }
        SimdPmull {
            q,
            d64,
            rm,
            rn,
            rd,
        } => {
            let suf2 = if q { "2" } else { "" };
            if d64 {
                write!(
                    f,
                    "pmull{} v{}.1q, v{}.{}, v{}.{}",
                    suf2,
                    rd,
                    rn,
                    if q { "2d" } else { "1d" },
                    rm,
                    if q { "2d" } else { "1d" }
                )
            } else {
                let sarr = if q { "16b" } else { "8b" };
                write!(
                    f,
                    "pmull{} v{}.8h, v{}.{}, v{}.{}",
                    suf2, rd, rn, sarr, rm, sarr
                )
            }
        }
        SimdCrypto {
            op,
            rm,
            rn,
            rd,
            ra,
            imm,
        } => {
            use CryptoOp::*;
            match op {
                Eor3 | Bcax => {
                    write!(
                        f,
                        "{} v{}.16b, v{}.16b, v{}.16b, v{}.16b",
                        op.name(),
                        rd,
                        rn,
                        rm,
                        ra
                    )
                }
                Sm3ss1 => {
                    write!(
                        f,
                        "sm3ss1 v{}.4s, v{}.4s, v{}.4s, v{}.4s",
                        rd, rn, rm, ra
                    )
                }
                Xar => {
                    write!(
                        f,
                        "xar v{}.2d, v{}.2d, v{}.2d, #{}",
                        rd, rn, rm, imm
                    )
                }
                Rax1 => write!(f, "rax1 v{}.2d, v{}.2d, v{}.2d", rd, rn, rm),
                Sha512h | Sha512h2 => {
                    write!(f, "{} q{}, q{}, v{}.2d", op.name(), rd, rn, rm)
                }
                Sha512su1 => write!(
                    f,
                    "sha512su1 v{}.2d, v{}.2d, v{}.2d",
                    rd, rn, rm
                ),
                Sha512su0 => write!(f, "sha512su0 v{}.2d, v{}.2d", rd, rn),
                Sm3tt1a | Sm3tt1b | Sm3tt2a | Sm3tt2b => {
                    write!(
                        f,
                        "{} v{}.4s, v{}.4s, v{}.s[{}]",
                        op.name(),
                        rd,
                        rn,
                        rm,
                        imm
                    )
                }
                Sm3partw1 | Sm3partw2 | Sm4ekey => {
                    write!(
                        f,
                        "{} v{}.4s, v{}.4s, v{}.4s",
                        op.name(),
                        rd,
                        rn,
                        rm
                    )
                }
                Sm4e => write!(f, "sm4e v{}.4s, v{}.4s", rd, rn),
            }
        }
        Aes { op, rn, rd } => {
            write!(f, "{} v{}.16b, v{}.16b", op.name(), rd, rn)
        }
        Sha {
            op,
            rm,
            rn,
            rd,
        } => match op {
            ShaOp::Sha1c | ShaOp::Sha1p | ShaOp::Sha1m => {
                write!(f, "{} q{}, s{}, v{}.4s", op.name(), rd, rn, rm)
            }
            ShaOp::Sha1su0 | ShaOp::Sha256su1 => {
                write!(f, "{} v{}.4s, v{}.4s, v{}.4s", op.name(), rd, rn, rm)
            }
            ShaOp::Sha256h | ShaOp::Sha256h2 => {
                write!(f, "{} q{}, q{}, v{}.4s", op.name(), rd, rn, rm)
            }
            ShaOp::Sha1h => write!(f, "sha1h s{}, s{}", rd, rn),
            ShaOp::Sha1su1 | ShaOp::Sha256su0 => {
                write!(f, "{} v{}.4s, v{}.4s", op.name(), rd, rn)
            }
        },
        Udf { imm } => write!(f, "udf #{}", imm),
        SimdFmovHigh { to_gpr, rn, rd } => {
            if to_gpr {
                write!(f, "fmov x{}, v{}.d[1]", rd, rn)
            } else {
                write!(f, "fmov v{}.d[1], x{}", rd, rn)
            }
        }
        SimdScalarDup { elem, index, rn, rd } => {
            let pfx = match elem {
                ElemSize::B => 'b',
                ElemSize::H => 'h',
                ElemSize::S => 's',
                ElemSize::D => 'd',
            };
            write!(f, "mov {}{}, v{}.{}[{}]", pfx, rd, rn, elem.name(), index)
        }
        Undefined(w) => write!(f, "undefined 0x{:08x}", w),
    }
}

fn fmt_sysreg(f: &mut fmt::Formatter<'_>, r: SysReg) -> fmt::Result {
    if let Some(n) = r.name() {
        // print in lower case (the constants are lower already except none)
        f.write_str(n)
    } else {
        write!(
            f,
            "s{}_{}_c{}_c{}_{}",
            r.op0(),
            r.op1(),
            r.crn(),
            r.crm(),
            r.op2()
        )
    }
}

fn fmt_simd_modified_imm(
    f: &mut fmt::Formatter<'_>,
    q: bool,
    op: bool,
    cmode: u8,
    o2: bool,
    imm8: u8,
    rd: u8,
) -> fmt::Result {
    // Expand the 8-bit immediate for the 64-bit MOVI form (each imm8 bit
    // becomes a full byte of 0x00 or 0xff).
    let expand_64 = || -> u64 {
        let mut v = 0u64;
        for i in 0..8u32 {
            if (imm8 >> i) & 1 != 0 {
                v |= 0xffu64 << (8 * i);
            }
        }
        v
    };
    if cmode == 0b1111 {
        if o2 {
            // FMOV (vector, FP16 immediate) — display the raw imm8.
            let arr = if q { "8h" } else { "4h" };
            write!(f, "fmov v{}.{}, #0x{:02x}", rd, arr, imm8)
        } else if op {
            // FMOV Dd / Vd.2D
            if q {
                write!(f, "fmov v{}.2d, #0x{:02x}", rd, imm8)
            } else {
                write!(f, "fmov d{}, #0x{:02x}", rd, imm8)
            }
        } else {
            let arr = if q { "4s" } else { "2s" };
            write!(f, "fmov v{}.{}, #0x{:02x}", rd, arr, imm8)
        }
    } else if cmode == 0b1110 {
        if op {
            // MOVI (64-bit): replicate each imm8 bit as a full byte.
            if q {
                write!(f, "movi v{}.2d, #0x{:x}", rd, expand_64())
            } else {
                write!(f, "movi d{}, #0x{:x}", rd, expand_64())
            }
        } else {
            let arr = if q { "16b" } else { "8b" };
            write!(f, "movi v{}.{}, #0x{:x}", rd, arr, imm8)
        }
    } else if (cmode & 1) == 1 && cmode < 0b1100 {
        // ORR / BIC (vector, immediate)
        let mn = if op { "bic" } else { "orr" };
        let (elem_bytes, shift) = match cmode >> 1 {
            0 => (4u32, 0u32),
            1 => (4, 8),
            2 => (4, 16),
            3 => (4, 24),
            4 => (2, 0),
            5 => (2, 8),
            _ => (4, 0),
        };
        let arr = match (elem_bytes, q) {
            (4, false) => "2s",
            (4, true) => "4s",
            (2, false) => "4h",
            _ => "8h",
        };
        write!(f, "{} v{}.{}, #0x{:x}", mn, rd, arr, imm8)?;
        if shift != 0 {
            write!(f, ", lsl #{}", shift)?;
        }
        Ok(())
    } else if cmode == 0b1100 || cmode == 0b1101 {
        let mn = if op { "mvni" } else { "movi" };
        let shift = if cmode == 0b1100 { 8 } else { 16 };
        let arr = if q { "4s" } else { "2s" };
        write!(f, "{} v{}.{}, #0x{:x}, msl #{}", mn, rd, arr, imm8, shift)
    } else {
        let mn = if op { "mvni" } else { "movi" };
        let (elem_bytes, shift) = match cmode {
            0b0000 => (4u32, 0u32),
            0b0010 => (4, 8),
            0b0100 => (4, 16),
            0b0110 => (4, 24),
            0b1000 => (2, 0),
            0b1010 => (2, 8),
            _ => (4, 0),
        };
        let arr = match (elem_bytes, q) {
            (4, false) => "2s",
            (4, true) => "4s",
            (2, false) => "4h",
            _ => "8h",
        };
        write!(f, "{} v{}.{}, #0x{:x}", mn, rd, arr, imm8)?;
        if shift != 0 {
            write!(f, ", lsl #{}", shift)?;
        }
        Ok(())
    }
}
