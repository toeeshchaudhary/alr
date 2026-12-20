#![allow(non_snake_case)]
//! Integer instruction encoders (general purpose registers, memory, control).

use crate::code::Code;
use crate::enc::{byte_needs_rex, ModRmInsn, OpRm, Rex};
use crate::mem::Mem;
use crate::reg::*;

#[inline]
fn fits_i8(v: i64) -> bool {
    v >= i8::MIN as i64 && v <= i8::MAX as i64
}

#[inline]
fn fits_i16(v: i64) -> bool {
    v >= i16::MIN as i64 && v <= i16::MAX as i64
}

#[inline]
fn fits_i32(v: i64) -> bool {
    v >= i32::MIN as i64 && v <= i32::MAX as i64
}

/// Emit a ModRM instruction with a GPR in the ModRM.reg field.
#[inline]
pub(crate) fn emit_gpr(
    c: &mut Code,
    width: u8,
    op: &[u8],
    reg: u8,
    rm: OpRm,
    lock: bool,
) {
    emit_gpr_force(c, width, op, reg, rm, lock, false);
}

/// Like `emit_gpr` with an extra REX-force flag (e.g. movzx r32, spl).
#[inline]
pub(crate) fn emit_gpr_force(
    c: &mut Code,
    width: u8,
    op: &[u8],
    reg: u8,
    rm: OpRm,
    lock: bool,
    force_extra: bool,
) {
    let p66 = width == 2;
    let rex_w = width == 8;
    let force = force_extra || (width == 1 && (byte_needs_rex(reg) || rm.byte_needs_rex()));
    let mut opb = [0u8; 3];
    opb[..op.len()].copy_from_slice(op);
    c.emit_modrm_raw(ModRmInsn {
        lock, p66, pF2: false, pF3: false,
        rex_w, force_rex: force,
        op: opb, op_len: op.len() as u8,
        reg, rm,
    });
}

/// Emit a ModRM instruction with an opcode extension in ModRM.reg (0..=7).
#[inline]
pub(crate) fn emit_ext(
    c: &mut Code,
    width: u8,
    op: &[u8],
    ext: u8,
    rm: OpRm,
    lock: bool,
) {
    let p66 = width == 2;
    let rex_w = width == 8;
    let force = width == 1 && rm.byte_needs_rex();
    let mut opb = [0u8; 3];
    opb[..op.len()].copy_from_slice(op);
    c.emit_modrm_raw(ModRmInsn {
        lock, p66, pF2: false, pF3: false,
        rex_w, force_rex: force,
        op: opb, op_len: op.len() as u8,
        reg: ext, rm,
    });
}

/// Emit a prefixed integer ModRM instruction (e.g. F3 0F BD lzcnt).
    #[inline]
pub(crate) fn emit_pref_gpr(
    c: &mut Code,
    width: u8,
    p66: bool,
    pF3: bool,
    pF2: bool,
    op: &[u8],
    reg: u8,
    rm: OpRm,
) {
    let force = width == 1 && (byte_needs_rex(reg) || rm.byte_needs_rex());
    let mut opb = [0u8; 3];
    opb[..op.len()].copy_from_slice(op);
    c.emit_modrm_raw(ModRmInsn {
        lock: false, p66, pF2, pF3,
        rex_w: width == 8, force_rex: force,
        op: opb, op_len: op.len() as u8,
        reg, rm,
    });
}

/// Emit an opcode with an embedded GPR (e.g. B8+rd mov, 0F C8+rd bswap).
fn emit_rd(c: &mut Code, width: u8, op: &[u8], last_op_base: u8, reg: u8, imm: Option<u64>) {
    if width == 2 {
        c.push_u8(0x66);
    }
    let force = width == 1 && byte_needs_rex(reg);
    c.emit_rex(Rex { w: width == 8, r: false, x: false, b: reg >= 8, force });
    for &b in op { c.push_u8(b); }
    c.push_u8(last_op_base + (reg & 7));
    if let Some(v) = imm {
        match width {
            1 => c.push_u8(v as u8),
            2 => c.push_u16(v as u16),
            4 => c.push_i32(v as u32 as i32),
            8 => c.push_i64(v as i64),
            _ => unreachable!(),
        }
    }
}

// ---------------------------------------------------------------------------
// mov / movzx / movsx / lea
// ---------------------------------------------------------------------------

impl Code {
    /// `mov dst, src` (register to register), all widths.
    #[inline]
    pub fn mov_rr<R: Gpr>(&mut self, dst: R, src: R) {
        let op = if R::WIDTH == 1 { 0x88u8 } else { 0x89u8 };
        emit_gpr(self, R::WIDTH, &[op], src.rnum(), OpRm::Reg(dst.rnum()), false);
    }

    /// `mov dst, [mem]`
    #[inline]
    pub fn mov_rm<R: Gpr>(&mut self, dst: R, m: Mem) {
        let op = if R::WIDTH == 1 { 0x8Au8 } else { 0x8Bu8 };
        emit_gpr(self, R::WIDTH, &[op], dst.rnum(), OpRm::Mem(m), false);
    }

    /// `mov [mem], src`
    #[inline]
    pub fn mov_mr<R: Gpr>(&mut self, m: Mem, src: R) {
        let op = if R::WIDTH == 1 { 0x88u8 } else { 0x89u8 };
        emit_gpr(self, R::WIDTH, &[op], src.rnum(), OpRm::Mem(m), false);
    }

    /// `mov dst, imm` (register immediate).
    ///
    /// For R64 a sign-extendable imm32 uses `C7 /0`; otherwise `movabs`.
    #[inline]
    pub fn mov_ri<R: Gpr>(&mut self, dst: R, imm: i64) {
        match R::WIDTH {
            8 => {
                if fits_i32(imm) {
                    emit_ext(self, 8, &[0xC7], 0, OpRm::Reg(dst.rnum()), false);
                    self.push_i32(imm as i32);
                } else {
                    emit_rd(self, 8, &[], 0xB8, dst.rnum(), Some(imm as u64));
                }
            }
            4 => {
                let v = imm as u32;
                emit_rd(self, 4, &[], 0xB8, dst.rnum(), Some(v as u64));
            }
            2 => {
                let v = imm as u16;
                emit_rd(self, 2, &[], 0xB8, dst.rnum(), Some(v as u64));
            }
            1 => {
                let v = imm as u8;
                emit_rd(self, 1, &[], 0xB0, dst.rnum(), Some(v as u64));
            }
            _ => unreachable!(),
        }
    }

    /// `mov r64, imm64` forced to the 10-byte `movabs` encoding.
    #[inline]
    pub fn movabs_r64(&mut self, dst: R64, imm: i64) {
        emit_rd(self, 8, &[], 0xB8, dst.rnum(), Some(imm as u64));
    }

    /// `mov [mem], imm` with explicit width.
    #[inline]
    pub fn mov_mi(&mut self, m: Mem, width: Width, imm: i64) {
        match width {
            Width::B => {
                let v = imm as u8;
                emit_ext(self, 1, &[0xC6], 0, OpRm::Mem(m), false);
                self.push_u8(v);
            }
            Width::W => {
                let v = imm as u16;
                emit_ext(self, 2, &[0xC7], 0, OpRm::Mem(m), false);
                self.push_u16(v);
            }
            Width::D => {
                let v = imm as u32;
                emit_ext(self, 4, &[0xC7], 0, OpRm::Mem(m), false);
                self.push_i32(v as i32);
            }
            Width::Q => {
                assert!(fits_i32(imm), "mov qword [mem], imm requires a sign-extended imm32");
                emit_ext(self, 8, &[0xC7], 0, OpRm::Mem(m), false);
                self.push_i32(imm as i32);
            }
        }
    }

    /// `movzx dst32/64, src8`
    #[inline]
    pub fn movzx_r32_r8(&mut self, dst: R32, src: R8) {
        emit_gpr_force(self, 4, &[0x0F, 0xB6], dst.rnum(), OpRm::Reg(src.rnum()), false, byte_needs_rex(src.rnum()));
    }
    #[inline]
    pub fn movzx_r64_r8(&mut self, dst: R64, src: R8) {
        emit_gpr_force(self, 8, &[0x0F, 0xB6], dst.rnum(), OpRm::Reg(src.rnum()), false, byte_needs_rex(src.rnum()));
    }
    #[inline]
    pub fn movzx_r32_m8(&mut self, dst: R32, m: Mem) {
        emit_gpr(self, 4, &[0x0F, 0xB6], dst.rnum(), OpRm::Mem(m), false);
    }
    #[inline]
    pub fn movzx_r64_m8(&mut self, dst: R64, m: Mem) {
        emit_gpr(self, 8, &[0x0F, 0xB6], dst.rnum(), OpRm::Mem(m), false);
    }
    /// `movzx dst32/64, src16`
    #[inline]
    pub fn movzx_r32_r16(&mut self, dst: R32, src: R16) {
        emit_gpr(self, 4, &[0x0F, 0xB7], dst.rnum(), OpRm::Reg(src.rnum()), false);
    }
    #[inline]
    pub fn movzx_r64_r16(&mut self, dst: R64, src: R16) {
        emit_gpr(self, 8, &[0x0F, 0xB7], dst.rnum(), OpRm::Reg(src.rnum()), false);
    }
    #[inline]
    pub fn movzx_r32_m16(&mut self, dst: R32, m: Mem) {
        emit_gpr(self, 4, &[0x0F, 0xB7], dst.rnum(), OpRm::Mem(m), false);
    }
    #[inline]
    pub fn movzx_r64_m16(&mut self, dst: R64, m: Mem) {
        emit_gpr(self, 8, &[0x0F, 0xB7], dst.rnum(), OpRm::Mem(m), false);
    }

    /// `movsx dst32/64, src8/16`
    #[inline]
    pub fn movsx_r32_r8(&mut self, dst: R32, src: R8) {
        emit_gpr_force(self, 4, &[0x0F, 0xBE], dst.rnum(), OpRm::Reg(src.rnum()), false, byte_needs_rex(src.rnum()));
    }
    #[inline]
    pub fn movsx_r64_r8(&mut self, dst: R64, src: R8) {
        emit_gpr_force(self, 8, &[0x0F, 0xBE], dst.rnum(), OpRm::Reg(src.rnum()), false, byte_needs_rex(src.rnum()));
    }
    #[inline]
    pub fn movsx_r32_m8(&mut self, dst: R32, m: Mem) {
        emit_gpr(self, 4, &[0x0F, 0xBE], dst.rnum(), OpRm::Mem(m), false);
    }
    #[inline]
    pub fn movsx_r64_m8(&mut self, dst: R64, m: Mem) {
        emit_gpr(self, 8, &[0x0F, 0xBE], dst.rnum(), OpRm::Mem(m), false);
    }
    #[inline]
    pub fn movsx_r32_r16(&mut self, dst: R32, src: R16) {
        emit_gpr(self, 4, &[0x0F, 0xBF], dst.rnum(), OpRm::Reg(src.rnum()), false);
    }
    #[inline]
    pub fn movsx_r64_r16(&mut self, dst: R64, src: R16) {
        emit_gpr(self, 8, &[0x0F, 0xBF], dst.rnum(), OpRm::Reg(src.rnum()), false);
    }
    #[inline]
    pub fn movsx_r32_m16(&mut self, dst: R32, m: Mem) {
        emit_gpr(self, 4, &[0x0F, 0xBF], dst.rnum(), OpRm::Mem(m), false);
    }
    #[inline]
    pub fn movsx_r64_m16(&mut self, dst: R64, m: Mem) {
        emit_gpr(self, 8, &[0x0F, 0xBF], dst.rnum(), OpRm::Mem(m), false);
    }

    /// `movsxd dst64, src32`
    #[inline]
    pub fn movsxd_r64_r32(&mut self, dst: R64, src: R32) {
        emit_gpr(self, 8, &[0x63], dst.rnum(), OpRm::Reg(src.rnum()), false);
    }
    #[inline]
    pub fn movsxd_r64_m32(&mut self, dst: R64, m: Mem) {
        emit_gpr(self, 8, &[0x63], dst.rnum(), OpRm::Mem(m), false);
    }

    /// `lea dst, [mem]`
    #[inline]
    pub fn lea_r64(&mut self, dst: R64, m: Mem) {
        emit_gpr(self, 8, &[0x8D], dst.rnum(), OpRm::Mem(m), false);
    }
    #[inline]
    pub fn lea_r32(&mut self, dst: R32, m: Mem) {
        emit_gpr(self, 4, &[0x8D], dst.rnum(), OpRm::Mem(m), false);
    }

    /// `xchg r, r`
    #[inline]
    pub fn xchg_rr<R: Gpr>(&mut self, a: R, b: R) {
        // Gas uses the one-byte 90+rd form for 16/32/64-bit xchg with the
        // accumulator when the two operands differ. `xchg rax, rax` is plain
        // NOP (90); `xchg eax, eax` uses 87 /r.
        if R::WIDTH != 1 && a.rnum() == 0 && b.rnum() == 0 {
            if R::WIDTH == 8 {
                self.push_u8(0x90);
            } else if R::WIDTH == 2 {
                self.push_u8(0x66);
                self.push_u8(0x90);
            } else {
                emit_gpr(self, 4, &[0x87], b.rnum(), OpRm::Reg(a.rnum()), false);
            }
        } else if R::WIDTH != 1 && (a.rnum() == 0 || b.rnum() == 0) {
            let other = if a.rnum() == 0 { b.rnum() } else { a.rnum() };
            emit_rd(self, R::WIDTH, &[], 0x90, other, None);
        } else {
            let op = if R::WIDTH == 1 { 0x86u8 } else { 0x87u8 };
            emit_gpr(self, R::WIDTH, &[op], b.rnum(), OpRm::Reg(a.rnum()), false);
        }
    }

    /// `xchg [mem], r`
    #[inline]
    pub fn xchg_mr<R: Gpr>(&mut self, m: Mem, r: R) {
        let op = if R::WIDTH == 1 { 0x86u8 } else { 0x87u8 };
        emit_gpr(self, R::WIDTH, &[op], r.rnum(), OpRm::Mem(m), false);
    }

    /// `xchg r, [mem]` (same encoding as `xchg_mr`)
    #[inline]
    pub fn xchg_rm<R: Gpr>(&mut self, r: R, m: Mem) {
        let op = if R::WIDTH == 1 { 0x86u8 } else { 0x87u8 };
        emit_gpr(self, R::WIDTH, &[op], r.rnum(), OpRm::Mem(m), false);
    }
}

// ---------------------------------------------------------------------------
// ALU binary ops: add/or/adc/sbb/and/sub/xor/cmp
// ---------------------------------------------------------------------------

macro_rules! def_alu {
    ($rr:ident, $rm:ident, $mr:ident, $ri:ident, $mi:ident,
     $base_rr:expr, $base_rm:expr, $ext:expr, $acc:expr) => {
        impl Code {
            /// dst = dst op src (register, register)
    #[inline]
            pub fn $rr<R: Gpr>(&mut self, dst: R, src: R) {
                let op = if R::WIDTH == 1 { $base_rr } else { $base_rr + 1 };
                emit_gpr(self, R::WIDTH, &[op], src.rnum(), OpRm::Reg(dst.rnum()), false);
            }
            /// dst = dst op [mem]
    #[inline]
            pub fn $rm<R: Gpr>(&mut self, dst: R, m: Mem) {
                let op = if R::WIDTH == 1 { $base_rm } else { $base_rm + 1 };
                emit_gpr(self, R::WIDTH, &[op], dst.rnum(), OpRm::Mem(m), false);
            }
            /// [mem] = [mem] op src
    #[inline]
            pub fn $mr<R: Gpr>(&mut self, m: Mem, src: R) {
                let op = if R::WIDTH == 1 { $base_rr } else { $base_rr + 1 };
                emit_gpr(self, R::WIDTH, &[op], src.rnum(), OpRm::Mem(m), false);
            }
            /// dst = dst op imm
    #[inline]
            pub fn $ri<R: Gpr>(&mut self, dst: R, imm: i64) {
                let w = R::WIDTH;
                let n = dst.rnum();
                if w == 1 {
                    if n == 0 {
                        // accumulator form
                        self.push_u8($acc);
                        self.push_u8(imm as u8);
                    } else {
                        emit_ext(self, 1, &[0x80], $ext, OpRm::Reg(n), false);
                        self.push_u8(imm as u8);
                    }
                } else if fits_i8(imm) {
                    emit_ext(self, w, &[0x83], $ext, OpRm::Reg(n), false);
                    self.push_u8(imm as i8 as u8);
                } else {
                    if w == 2 { assert!(fits_i16(imm)); } else { assert!(fits_i32(imm)); }
                    if n == 0 {
                        if w == 2 { self.push_u8(0x66); }
                        if w == 8 { self.push_u8(0x48); }
                        self.push_u8($acc + 1);
                        match w {
                            2 => self.push_u16(imm as u16),
                            4 => self.push_i32(imm as i32),
                            8 => self.push_i32(imm as i32),
                            _ => unreachable!(),
                        }
                    } else {
                        emit_ext(self, w, &[0x81], $ext, OpRm::Reg(n), false);
                        match w {
                            2 => self.push_u16(imm as u16),
                            4 => self.push_i32(imm as i32),
                            8 => self.push_i32(imm as i32),
                            _ => unreachable!(),
                        }
                    }
                }
            }
            /// [mem] op= imm
    #[inline]
            pub fn $mi(&mut self, m: Mem, width: Width, imm: i64) {
                let w = width.bytes();
                if w == 1 {
                    emit_ext(self, 1, &[0x80], $ext, OpRm::Mem(m), false);
                    self.push_u8(imm as u8);
                } else if fits_i8(imm) {
                    emit_ext(self, w, &[0x83], $ext, OpRm::Mem(m), false);
                    self.push_u8(imm as i8 as u8);
                } else {
                    if w == 2 { assert!(fits_i16(imm)); } else { assert!(fits_i32(imm)); }
                    emit_ext(self, w, &[0x81], $ext, OpRm::Mem(m), false);
                    match w {
                        2 => self.push_u16(imm as u16),
                        4 => self.push_i32(imm as i32),
                        8 => self.push_i32(imm as i32),
                        _ => unreachable!(),
                    }
                }
            }
        }
    };
}

// The placeholder method in the macro above is removed by defining the lock
// variants separately below.
def_alu!(add_rr, add_rm, add_mr, add_ri, add_mi, 0x00, 0x02, 0, 0x04);
def_alu!(or_rr, or_rm, or_mr, or_ri, or_mi, 0x08, 0x0A, 1, 0x0C);
def_alu!(adc_rr, adc_rm, adc_mr, adc_ri, adc_mi, 0x10, 0x12, 2, 0x14);
def_alu!(sbb_rr, sbb_rm, sbb_mr, sbb_ri, sbb_mi, 0x18, 0x1A, 3, 0x1C);
def_alu!(and_rr, and_rm, and_mr, and_ri, and_mi, 0x20, 0x22, 4, 0x24);
def_alu!(sub_rr, sub_rm, sub_mr, sub_ri, sub_mi, 0x28, 0x2A, 5, 0x2C);
def_alu!(xor_rr, xor_rm, xor_mr, xor_ri, xor_mi, 0x30, 0x32, 6, 0x34);
def_alu!(cmp_rr, cmp_rm, cmp_mr, cmp_ri, cmp_mi, 0x38, 0x3A, 7, 0x3C);

macro_rules! def_test {
    ($rr:ident, $rm:ident, $mr:ident, $ri:ident, $mi:ident) => {
        impl Code {
    #[inline]
            pub fn $rr<R: Gpr>(&mut self, dst: R, src: R) {
                let op = if R::WIDTH == 1 { 0x84u8 } else { 0x85u8 };
                emit_gpr(self, R::WIDTH, &[op], src.rnum(), OpRm::Reg(dst.rnum()), false);
            }
    #[inline]
            pub fn $rm<R: Gpr>(&mut self, dst: R, m: Mem) {
                let op = if R::WIDTH == 1 { 0x84u8 } else { 0x85u8 };
                emit_gpr(self, R::WIDTH, &[op], dst.rnum(), OpRm::Mem(m), false);
            }
    #[inline]
            pub fn $mr<R: Gpr>(&mut self, m: Mem, src: R) {
                let op = if R::WIDTH == 1 { 0x84u8 } else { 0x85u8 };
                emit_gpr(self, R::WIDTH, &[op], src.rnum(), OpRm::Mem(m), false);
            }
    #[inline]
            pub fn $ri<R: Gpr>(&mut self, dst: R, imm: i64) {
                let w = R::WIDTH;
                let n = dst.rnum();
                if n == 0 {
                    // accumulator form: A8/A9
                    if w == 2 { self.push_u8(0x66); }
                    if w == 8 { self.push_u8(0x48); }
                    self.push_u8(if w == 1 { 0xA8 } else { 0xA9 });
                    match w {
                        1 => self.push_u8(imm as u8),
                        2 => self.push_u16(imm as u16),
                        4 => self.push_i32(imm as i32),
                        8 => self.push_i32(imm as i32),
                        _ => unreachable!(),
                    }
                } else if w == 1 {
                    emit_gpr(self, 1, &[0xF6], 0, OpRm::Reg(n), false);
                    self.push_u8(imm as u8);
                } else if w == 2 {
                    emit_gpr(self, 2, &[0xF7], 0, OpRm::Reg(n), false);
                    self.push_u16(imm as u16);
                } else if w == 4 {
                    emit_gpr(self, 4, &[0xF7], 0, OpRm::Reg(n), false);
                    self.push_i32(imm as i32);
                } else {
                    emit_gpr(self, 8, &[0xF7], 0, OpRm::Reg(n), false);
                    self.push_i32(imm as i32);
                }
            }
    #[inline]
            pub fn $mi(&mut self, m: Mem, width: Width, imm: i64) {
                let w = width.bytes();
                if w == 1 {
                    emit_ext(self, 1, &[0xF6], 0, OpRm::Mem(m), false);
                    self.push_u8(imm as u8);
                } else {
                    emit_ext(self, w, &[0xF7], 0, OpRm::Mem(m), false);
                    match w {
                        2 => self.push_u16(imm as u16),
                        4 => self.push_i32(imm as i32),
                        8 => self.push_i32(imm as i32),
                        _ => unreachable!(),
                    }
                }
            }
        }
    };
}

def_test!(test_rr, test_rm, test_mr, test_ri, test_mi);

// ---------------------------------------------------------------------------
// Unary ops and shifts
// ---------------------------------------------------------------------------

macro_rules! def_unary {
    ($rname:ident, $mname:ident, $ext:expr) => {
        impl Code {
    #[inline]
            pub fn $rname<R: Gpr>(&mut self, dst: R) {
                let w = R::WIDTH;
                if w == 1 {
                    emit_ext(self, 1, &[0xF6], $ext, OpRm::Reg(dst.rnum()), false);
                } else {
                    emit_ext(self, w, &[0xF7], $ext, OpRm::Reg(dst.rnum()), false);
                }
            }
    #[inline]
            pub fn $mname(&mut self, m: Mem, width: Width) {
                let w = width.bytes();
                if w == 1 {
                    emit_ext(self, 1, &[0xF6], $ext, OpRm::Mem(m), false);
                } else {
                    emit_ext(self, w, &[0xF7], $ext, OpRm::Mem(m), false);
                }
            }
        }
    };
}

def_unary!(not_r, not_m, 2);
def_unary!(neg_r, neg_m, 3);
def_unary!(mul_r, mul_m, 4);
def_unary!(imul1_r, imul1_m, 5);
def_unary!(div_r, div_m, 6);
def_unary!(idiv_r, idiv_m, 7);

macro_rules! def_incdec {
    ($rname:ident, $mname:ident, $ext:expr) => {
        impl Code {
    #[inline]
            pub fn $rname<R: Gpr>(&mut self, dst: R) {
                let w = R::WIDTH;
                if w == 1 {
                    emit_ext(self, 1, &[0xFE], $ext, OpRm::Reg(dst.rnum()), false);
                } else {
                    emit_ext(self, w, &[0xFF], $ext, OpRm::Reg(dst.rnum()), false);
                }
            }
    #[inline]
            pub fn $mname(&mut self, m: Mem, width: Width) {
                let w = width.bytes();
                if w == 1 {
                    emit_ext(self, 1, &[0xFE], $ext, OpRm::Mem(m), false);
                } else {
                    emit_ext(self, w, &[0xFF], $ext, OpRm::Mem(m), false);
                }
            }
        }
    };
}

def_incdec!(inc_r, inc_m, 0);
def_incdec!(dec_r, dec_m, 1);

// Shifts / rotates.
// name, extension, (bit-test)
macro_rules! def_shift {
    ($ri:ident, $rcl:ident, $mi:ident, $mcl:ident, $ext:expr) => {
        impl Code {
            /// Shift/rotate register by immediate count (gas picks D1 for count 1).
    #[inline]
            pub fn $ri<R: Gpr>(&mut self, dst: R, count: u8) {
                let w = R::WIDTH;
                if count == 1 {
                    if w == 1 {
                        emit_ext(self, 1, &[0xD0], $ext, OpRm::Reg(dst.rnum()), false);
                    } else {
                        emit_ext(self, w, &[0xD1], $ext, OpRm::Reg(dst.rnum()), false);
                    }
                } else if w == 1 {
                    emit_ext(self, 1, &[0xC0], $ext, OpRm::Reg(dst.rnum()), false);
                    self.push_u8(count);
                } else {
                    emit_ext(self, w, &[0xC1], $ext, OpRm::Reg(dst.rnum()), false);
                    self.push_u8(count);
                }
            }
            /// Shift/rotate register by CL.
    #[inline]
            pub fn $rcl<R: Gpr>(&mut self, dst: R) {
                let w = R::WIDTH;
                if w == 1 {
                    emit_ext(self, 1, &[0xD2], $ext, OpRm::Reg(dst.rnum()), false);
                } else {
                    emit_ext(self, w, &[0xD3], $ext, OpRm::Reg(dst.rnum()), false);
                }
            }
            /// Shift/rotate memory by immediate count.
    #[inline]
            pub fn $mi(&mut self, m: Mem, width: Width, count: u8) {
                let w = width.bytes();
                if count == 1 {
                    if w == 1 {
                        emit_ext(self, 1, &[0xD0], $ext, OpRm::Mem(m), false);
                    } else {
                        emit_ext(self, w, &[0xD1], $ext, OpRm::Mem(m), false);
                    }
                } else if w == 1 {
                    emit_ext(self, 1, &[0xC0], $ext, OpRm::Mem(m), false);
                    self.push_u8(count);
                } else {
                    emit_ext(self, w, &[0xC1], $ext, OpRm::Mem(m), false);
                    self.push_u8(count);
                }
            }
            /// Shift/rotate memory by CL.
    #[inline]
            pub fn $mcl(&mut self, m: Mem, width: Width) {
                let w = width.bytes();
                if w == 1 {
                    emit_ext(self, 1, &[0xD2], $ext, OpRm::Mem(m), false);
                } else {
                    emit_ext(self, w, &[0xD3], $ext, OpRm::Mem(m), false);
                }
            }
        }
    };
}

def_shift!(rol_ri, rol_rcl, rol_mi, rol_mcl, 0);
def_shift!(ror_ri, ror_rcl, ror_mi, ror_mcl, 1);
def_shift!(rcl_ri, rcl_rcl, rcl_mi, rcl_mcl, 2);
def_shift!(rcr_ri, rcr_rcl, rcr_mi, rcr_mcl, 3);
def_shift!(shl_ri, shl_rcl, shl_mi, shl_mcl, 4);
def_shift!(shr_ri, shr_rcl, shr_mi, shr_mcl, 5);
def_shift!(sar_ri, sar_rcl, sar_mi, sar_mcl, 7);

impl Code {
    /// `shld dst, src, imm8`
    #[inline]
    pub fn shld_rr_ri<R: Gpr>(&mut self, dst: R, src: R, count: u8) {
        assert!(R::WIDTH >= 2);
        emit_gpr(self, R::WIDTH, &[0x0F, 0xA4], src.rnum(), OpRm::Reg(dst.rnum()), false);
        self.push_u8(count);
    }
    /// `shld dst, src, cl`
    #[inline]
    pub fn shld_rr_cl<R: Gpr>(&mut self, dst: R, src: R) {
        assert!(R::WIDTH >= 2);
        emit_gpr(self, R::WIDTH, &[0x0F, 0xA5], src.rnum(), OpRm::Reg(dst.rnum()), false);
    }
    /// `shld [mem], src, imm8`
    #[inline]
    pub fn shld_mr_ri<R: Gpr>(&mut self, m: Mem, src: R, count: u8) {
        assert!(R::WIDTH >= 2);
        emit_gpr(self, R::WIDTH, &[0x0F, 0xA4], src.rnum(), OpRm::Mem(m), false);
        self.push_u8(count);
    }
    /// `shld [mem], src, cl`
    #[inline]
    pub fn shld_mr_cl<R: Gpr>(&mut self, m: Mem, src: R) {
        assert!(R::WIDTH >= 2);
        emit_gpr(self, R::WIDTH, &[0x0F, 0xA5], src.rnum(), OpRm::Mem(m), false);
    }
    /// `shrd dst, src, imm8`
    #[inline]
    pub fn shrd_rr_ri<R: Gpr>(&mut self, dst: R, src: R, count: u8) {
        assert!(R::WIDTH >= 2);
        emit_gpr(self, R::WIDTH, &[0x0F, 0xAC], src.rnum(), OpRm::Reg(dst.rnum()), false);
        self.push_u8(count);
    }
    /// `shrd dst, src, cl`
    #[inline]
    pub fn shrd_rr_cl<R: Gpr>(&mut self, dst: R, src: R) {
        assert!(R::WIDTH >= 2);
        emit_gpr(self, R::WIDTH, &[0x0F, 0xAD], src.rnum(), OpRm::Reg(dst.rnum()), false);
    }
    /// `shrd [mem], src, imm8`
    #[inline]
    pub fn shrd_mr_ri<R: Gpr>(&mut self, m: Mem, src: R, count: u8) {
        assert!(R::WIDTH >= 2);
        emit_gpr(self, R::WIDTH, &[0x0F, 0xAC], src.rnum(), OpRm::Mem(m), false);
        self.push_u8(count);
    }
    /// `shrd [mem], src, cl`
    #[inline]
    pub fn shrd_mr_cl<R: Gpr>(&mut self, m: Mem, src: R) {
        assert!(R::WIDTH >= 2);
        emit_gpr(self, R::WIDTH, &[0x0F, 0xAD], src.rnum(), OpRm::Mem(m), false);
    }
}

// ---------------------------------------------------------------------------
// Bit scan / count / bswap
// ---------------------------------------------------------------------------

macro_rules! def_bitscan {
    ($rr:ident, $rm:ident, $prefix:expr, $op:expr, $ext:expr) => {
        impl Code {
    #[inline]
            pub fn $rr<R: Gpr>(&mut self, dst: R, src: R) {
                assert!(R::WIDTH >= 2, "bit-scan/count has no 8-bit form");
                emit_pref_gpr(self, R::WIDTH, R::WIDTH == 2, $prefix == 0xF3, $prefix == 0xF2,
                              &$op, dst.rnum(), OpRm::Reg(src.rnum()));
            }
    #[inline]
            pub fn $rm<R: Gpr>(&mut self, dst: R, m: Mem) {
                assert!(R::WIDTH >= 2, "bit-scan/count has no 8-bit form");
                emit_pref_gpr(self, R::WIDTH, R::WIDTH == 2, $prefix == 0xF3, $prefix == 0xF2,
                              &$op, dst.rnum(), OpRm::Mem(m));
            }
        }
    };
}

def_bitscan!(bsf_rr, bsf_rm, 0u8, [0x0F, 0xBC], 0u8);
def_bitscan!(bsr_rr, bsr_rm, 0u8, [0x0F, 0xBD], 0u8);
def_bitscan!(tzcnt_rr, tzcnt_rm, 0xF3u8, [0x0F, 0xBC], 0u8);
def_bitscan!(lzcnt_rr, lzcnt_rm, 0xF3u8, [0x0F, 0xBD], 0u8);
def_bitscan!(popcnt_rr, popcnt_rm, 0xF3u8, [0x0F, 0xB8], 0u8);

impl Code {
    /// `bswap r32/r64`
    #[inline]
    pub fn bswap<R: Gpr>(&mut self, r: R) {
        match R::WIDTH {
            4 => emit_rd(self, 4, &[0x0F], 0xC8, r.rnum(), None),
            8 => emit_rd(self, 8, &[0x0F], 0xC8, r.rnum(), None),
            _ => panic!("bswap is only defined for 32/64-bit registers"),
        }
    }
}

// ---------------------------------------------------------------------------
// imul two/three operand
// ---------------------------------------------------------------------------

impl Code {
    /// `imul dst, src` (16/32/64 only)
    #[inline]
    pub fn imul_rr<R: Gpr>(&mut self, dst: R, src: R) {
        assert!(R::WIDTH >= 2);
        emit_gpr(self, R::WIDTH, &[0x0F, 0xAF], dst.rnum(), OpRm::Reg(src.rnum()), false);
    }
    /// `imul dst, [mem]`
    #[inline]
    pub fn imul_rm<R: Gpr>(&mut self, dst: R, m: Mem) {
        assert!(R::WIDTH >= 2);
        emit_gpr(self, R::WIDTH, &[0x0F, 0xAF], dst.rnum(), OpRm::Mem(m), false);
    }
    /// `imul dst, src, imm`
    #[inline]
    pub fn imul_rr_ri<R: Gpr>(&mut self, dst: R, src: R, imm: i64) {
        assert!(R::WIDTH >= 2);
        let w = R::WIDTH;
        if fits_i8(imm) {
            emit_gpr(self, w, &[0x6B], dst.rnum(), OpRm::Reg(src.rnum()), false);
            self.push_u8(imm as i8 as u8);
        } else {
            if w == 2 { assert!(fits_i16(imm)); } else { assert!(fits_i32(imm)); }
            emit_gpr(self, w, &[0x69], dst.rnum(), OpRm::Reg(src.rnum()), false);
            if w == 2 { self.push_u16(imm as u16); } else { self.push_i32(imm as i32); }
        }
    }
    /// `imul dst, [mem], imm`
    #[inline]
    pub fn imul_rm_ri<R: Gpr>(&mut self, dst: R, m: Mem, imm: i64) {
        assert!(R::WIDTH >= 2);
        let w = R::WIDTH;
        if fits_i8(imm) {
            emit_gpr(self, w, &[0x6B], dst.rnum(), OpRm::Mem(m), false);
            self.push_u8(imm as i8 as u8);
        } else {
            if w == 2 { assert!(fits_i16(imm)); } else { assert!(fits_i32(imm)); }
            emit_gpr(self, w, &[0x69], dst.rnum(), OpRm::Mem(m), false);
            if w == 2 { self.push_u16(imm as u16); } else { self.push_i32(imm as i32); }
        }
    }
}

// ---------------------------------------------------------------------------
// setcc / cmovcc
// ---------------------------------------------------------------------------

impl Code {
    /// `setcc r8`
    #[inline]
    pub fn setcc(&mut self, c: Cond, dst: R8) {
        let op = [0x0F, 0x90 + c.code()];
        let force = byte_needs_rex(dst.rnum());
        self.emit_modrm_raw(ModRmInsn {
            lock: false, p66: false, pF2: false, pF3: false,
            rex_w: false, force_rex: force,
            op: [op[0], op[1], 0], op_len: 2,
            reg: 0, rm: OpRm::Reg(dst.rnum()),
        });
    }
    /// `setcc [mem]`
    #[inline]
    pub fn setcc_m(&mut self, c: Cond, m: Mem) {
        let op = [0x0F, 0x90 + c.code()];
        self.emit_modrm_raw(ModRmInsn {
            lock: false, p66: false, pF2: false, pF3: false,
            rex_w: false, force_rex: false,
            op: [op[0], op[1], 0], op_len: 2,
            reg: 0, rm: OpRm::Mem(m),
        });
    }
    /// `cmovcc dst, src`
    #[inline]
    pub fn cmov_rr<R: Gpr>(&mut self, c: Cond, dst: R, src: R) {
        assert!(R::WIDTH >= 2, "cmov has no 8-bit form");
        let op = [0x0F, 0x40 + c.code()];
        emit_gpr(self, R::WIDTH, &op, dst.rnum(), OpRm::Reg(src.rnum()), false);
    }
    /// `cmovcc dst, [mem]`
    #[inline]
    pub fn cmov_rm<R: Gpr>(&mut self, c: Cond, dst: R, m: Mem) {
        assert!(R::WIDTH >= 2, "cmov has no 8-bit form");
        let op = [0x0F, 0x40 + c.code()];
        emit_gpr(self, R::WIDTH, &op, dst.rnum(), OpRm::Mem(m), false);
    }
}

// ---------------------------------------------------------------------------
// Atomics: xadd, cmpxchg, cmpxchg8b/16b, lock-prefixed helpers
// ---------------------------------------------------------------------------

impl Code {
    /// `xadd dst, src`
    #[inline]
    pub fn xadd_rr<R: Gpr>(&mut self, dst: R, src: R) {
        let op = if R::WIDTH == 1 { [0x0F, 0xC0] } else { [0x0F, 0xC1] };
        emit_gpr(self, R::WIDTH, &op, src.rnum(), OpRm::Reg(dst.rnum()), false);
    }
    /// `xadd [mem], src`
    #[inline]
    pub fn xadd_mr<R: Gpr>(&mut self, m: Mem, src: R) {
        let op = if R::WIDTH == 1 { [0x0F, 0xC0] } else { [0x0F, 0xC1] };
        emit_gpr(self, R::WIDTH, &op, src.rnum(), OpRm::Mem(m), false);
    }
    /// `lock xadd [mem], src`
    #[inline]
    pub fn lock_xadd_mr<R: Gpr>(&mut self, m: Mem, src: R) {
        let op = if R::WIDTH == 1 { [0x0F, 0xC0] } else { [0x0F, 0xC1] };
        emit_gpr(self, R::WIDTH, &op, src.rnum(), OpRm::Mem(m), true);
    }
    /// `cmpxchg dst, src` (compares accumulator with dst)
    #[inline]
    pub fn cmpxchg_rr<R: Gpr>(&mut self, dst: R, src: R) {
        let op = if R::WIDTH == 1 { [0x0F, 0xB0] } else { [0x0F, 0xB1] };
        emit_gpr(self, R::WIDTH, &op, src.rnum(), OpRm::Reg(dst.rnum()), false);
    }
    /// `cmpxchg [mem], src`
    #[inline]
    pub fn cmpxchg_mr<R: Gpr>(&mut self, m: Mem, src: R) {
        let op = if R::WIDTH == 1 { [0x0F, 0xB0] } else { [0x0F, 0xB1] };
        emit_gpr(self, R::WIDTH, &op, src.rnum(), OpRm::Mem(m), false);
    }
    /// `lock cmpxchg [mem], src`
    #[inline]
    pub fn lock_cmpxchg_mr<R: Gpr>(&mut self, m: Mem, src: R) {
        let op = if R::WIDTH == 1 { [0x0F, 0xB0] } else { [0x0F, 0xB1] };
        emit_gpr(self, R::WIDTH, &op, src.rnum(), OpRm::Mem(m), true);
    }
    /// `cmpxchg8b [mem]`
    #[inline]
    pub fn cmpxchg8b(&mut self, m: Mem) {
        let i = ModRmInsn {
            lock: false, p66: false, pF2: false, pF3: false,
            rex_w: false, force_rex: false,
            op: [0x0F, 0xC7, 0], op_len: 2,
            reg: 1, rm: OpRm::Mem(m),
        };
        self.emit_modrm_raw(i);
    }
    /// `lock cmpxchg8b [mem]`
    #[inline]
    pub fn lock_cmpxchg8b(&mut self, m: Mem) {
        let i = ModRmInsn {
            lock: true, p66: false, pF2: false, pF3: false,
            rex_w: false, force_rex: false,
            op: [0x0F, 0xC7, 0], op_len: 2,
            reg: 1, rm: OpRm::Mem(m),
        };
        self.emit_modrm_raw(i);
    }
    /// `cmpxchg16b [mem]`
    #[inline]
    pub fn cmpxchg16b(&mut self, m: Mem) {
        let i = ModRmInsn {
            lock: false, p66: false, pF2: false, pF3: false,
            rex_w: true, force_rex: false,
            op: [0x0F, 0xC7, 0], op_len: 2,
            reg: 1, rm: OpRm::Mem(m),
        };
        self.emit_modrm_raw(i);
    }
    /// `lock cmpxchg16b [mem]`
    #[inline]
    pub fn lock_cmpxchg16b(&mut self, m: Mem) {
        let i = ModRmInsn {
            lock: true, p66: false, pF2: false, pF3: false,
            rex_w: true, force_rex: false,
            op: [0x0F, 0xC7, 0], op_len: 2,
            reg: 1, rm: OpRm::Mem(m),
        };
        self.emit_modrm_raw(i);
    }
}

// Lock-prefixed ALU / unary helpers. Lock is only valid with a memory
// destination.
macro_rules! def_lock_alu {
    ($name:ident, $op_rr:expr, $ext:expr) => {
        impl Code {
            /// lock-prefixed ALU memory-destination op: `lock op [mem], src`
    #[inline]
            pub fn $name<R: Gpr>(&mut self, m: Mem, src: R) {
                let op = if R::WIDTH == 1 { $op_rr } else { $op_rr + 1 };
                emit_gpr(self, R::WIDTH, &[op], src.rnum(), OpRm::Mem(m), true);
            }
        }
    };
}
def_lock_alu!(lock_add_mr, 0x00, 0);
def_lock_alu!(lock_or_mr, 0x08, 1);
def_lock_alu!(lock_adc_mr, 0x10, 2);
def_lock_alu!(lock_sbb_mr, 0x18, 3);
def_lock_alu!(lock_and_mr, 0x20, 4);
def_lock_alu!(lock_sub_mr, 0x28, 5);
def_lock_alu!(lock_xor_mr, 0x30, 6);

macro_rules! def_lock_unary {
    ($name:ident, $ext:expr) => {
        impl Code {
            /// lock-prefixed unary memory op (inc/dec/neg/not)
    #[inline]
            pub fn $name(&mut self, m: Mem, width: Width) {
                let w = width.bytes();
                if w == 1 {
                    emit_ext(self, 1, &[0xF6], $ext, OpRm::Mem(m), true);
                } else {
                    emit_ext(self, w, &[0xF7], $ext, OpRm::Mem(m), true);
                }
            }
        }
    };
}
def_lock_unary!(lock_not_m, 2);
def_lock_unary!(lock_neg_m, 3);

impl Code {
    /// `lock inc [mem]`
    #[inline]
    pub fn lock_inc_m(&mut self, m: Mem, width: Width) {
        let w = width.bytes();
        if w == 1 {
            emit_ext(self, 1, &[0xFE], 0, OpRm::Mem(m), true);
        } else {
            emit_ext(self, w, &[0xFF], 0, OpRm::Mem(m), true);
        }
    }
    /// `lock dec [mem]`
    #[inline]
    pub fn lock_dec_m(&mut self, m: Mem, width: Width) {
        let w = width.bytes();
        if w == 1 {
            emit_ext(self, 1, &[0xFE], 1, OpRm::Mem(m), true);
        } else {
            emit_ext(self, w, &[0xFF], 1, OpRm::Mem(m), true);
        }
    }
    /// `lock add [mem], imm`
    #[inline]
    pub fn lock_add_mi(&mut self, m: Mem, width: Width, imm: i64) {
        let w = width.bytes();
        if w == 1 {
            emit_ext(self, 1, &[0x80], 0, OpRm::Mem(m), true);
            self.push_u8(imm as u8);
        } else if fits_i8(imm) {
            emit_ext(self, w, &[0x83], 0, OpRm::Mem(m), true);
            self.push_u8(imm as i8 as u8);
        } else {
            emit_ext(self, w, &[0x81], 0, OpRm::Mem(m), true);
            if w == 2 { self.push_u16(imm as u16); } else { self.push_i32(imm as i32); }
        }
    }
}
