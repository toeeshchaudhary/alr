#![allow(non_snake_case)]
//! Low-level encoding primitives: REX, ModRM/SIB, VEX.

use crate::code::Code;
use crate::mem::Mem;

#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct Rex {
    pub w: bool,
    pub r: bool,
    pub x: bool,
    pub b: bool,
    pub force: bool,
}

/// True when an 8-bit register number 4..=7 (spl/bpl/sil/dil) requires a REX
/// prefix to avoid being interpreted as ah/ch/dh/bh.
#[inline]
pub(crate) fn byte_needs_rex(r: u8) -> bool {
    (4..=7).contains(&r)
}

#[derive(Copy, Clone, Debug)]
pub(crate) enum OpRm {
    Reg(u8),
    Mem(Mem),
}

impl OpRm {
    #[inline]
    pub(crate) fn rex_xb(&self) -> (bool, bool) {
        match self {
            OpRm::Reg(r) => (false, *r >= 8),
            OpRm::Mem(m) => {
                let x = m.index.map_or(false, |i| i >= 8);
                let b = m.base.map_or(false, |b| b >= 8);
                (x, b)
            }
        }
    }

    #[inline]
    pub(crate) fn byte_needs_rex(&self) -> bool {
        match self {
            OpRm::Reg(r) => byte_needs_rex(*r),
            OpRm::Mem(_) => false,
        }
    }
}

/// One legacy-encoded ModRM instruction.
#[derive(Copy, Clone, Debug)]
pub(crate) struct ModRmInsn {
    pub lock: bool,
    pub p66: bool,
    pub pF2: bool,
    pub pF3: bool,
    pub rex_w: bool,
    pub force_rex: bool,
    pub op: [u8; 3],
    pub op_len: u8,
    /// Full register number 0..=15, or opcode extension 0..=7.
    pub reg: u8,
    pub rm: OpRm,
}

#[inline]
pub(crate) fn emit_rex(code: &mut Code, rex: Rex) {
    if rex.w || rex.r || rex.x || rex.b || rex.force {
        let b = 0x40
            | ((rex.w as u8) << 3)
            | ((rex.r as u8) << 2)
            | ((rex.x as u8) << 1)
            | (rex.b as u8);
        code.push_u8(b);
    }
}

impl Code {
    #[inline]
    pub(crate) fn emit_rex(&mut self, rex: Rex) {
        emit_rex(self, rex);
    }

    /// Emit a legacy ModRM instruction at the current position.
    pub(crate) fn emit_modrm_raw(&mut self, i: ModRmInsn) {
        if i.p66 { self.push_u8(0x66); }
        if i.pF2 { self.push_u8(0xF2); }
        if i.pF3 { self.push_u8(0xF3); }
        if i.lock { self.push_u8(0xF0); }
        let (x, b) = i.rm.rex_xb();
        emit_rex(self, Rex {
            w: i.rex_w,
            r: i.reg >= 8,
            x,
            b,
            force: i.force_rex,
        });
        for k in 0..i.op_len as usize {
            self.push_u8(i.op[k]);
        }
        match i.rm {
            OpRm::Reg(rm) => {
                self.push_u8(0xC0 | ((i.reg & 7) << 3) | (rm & 7));
            }
            OpRm::Mem(m) => {
                self.emit_modrm_mem(i.reg & 7, &m);
            }
        }
    }

    /// Emit ModRM + SIB + displacement for a memory operand.
    /// `reg_low` is the low 3 bits of ModRM.reg.
    pub(crate) fn emit_modrm_mem(&mut self, reg_low: u8, m: &Mem) {
        if m.rip {
            // RIP-relative: mod=00, rm=101
            self.push_u8((reg_low << 3) | 5);
            self.push_i32(m.disp);
            return;
        }
        match (m.base, m.index) {
            (None, None) => {
                // Absolute: mod=00 rm=100, SIB base=101 index=100, disp32
                self.push_u8((reg_low << 3) | 4);
                self.push_u8(0x25);
                self.push_i32(m.disp);
            }
            (None, Some(idx)) => {
                let ss = scale_bits(m.scale);
                self.push_u8((reg_low << 3) | 4);
                self.push_u8((ss << 6) | ((idx & 7) << 3) | 5);
                self.push_i32(m.disp);
            }
            (Some(base), None) => {
                let bl = base & 7;
                if bl == 4 {
                    // rsp / r12 base requires SIB
                    let mod_bits = choose_mod(bl, m.disp);
                    self.push_u8((mod_bits << 6) | (reg_low << 3) | 4);
                    self.push_u8(0x24);
                    emit_disp(self, mod_bits, m.disp);
                } else {
                    let mod_bits = choose_mod(bl, m.disp);
                    self.push_u8((mod_bits << 6) | (reg_low << 3) | bl);
                    emit_disp(self, mod_bits, m.disp);
                }
            }
            (Some(base), Some(idx)) => {
                assert!(idx != 4, "rsp (register 4) cannot be an index register");
                let bl = base & 7;
                let mod_bits = choose_mod(bl, m.disp);
                let ss = scale_bits(m.scale);
                self.push_u8((mod_bits << 6) | (reg_low << 3) | 4);
                self.push_u8((ss << 6) | ((idx & 7) << 3) | bl);
                emit_disp(self, mod_bits, m.disp);
            }
        }
    }
}

#[inline]
fn scale_bits(scale: u8) -> u8 {
    match scale {
        1 => 0,
        2 => 1,
        4 => 2,
        8 => 3,
        _ => panic!("invalid SIB scale (must be 1, 2, 4 or 8)"),
    }
}

#[inline]
fn fits_i8(v: i32) -> bool {
    v >= i8::MIN as i32 && v <= i8::MAX as i32
}

#[inline]
fn choose_mod(base_low: u8, disp: i32) -> u8 {
    if disp == 0 && base_low != 5 {
        0
    } else if fits_i8(disp) {
        1
    } else {
        2
    }
}

#[inline]
fn emit_disp(code: &mut Code, mod_bits: u8, disp: i32) {
    match mod_bits {
        0 => {}
        1 => code.push_u8(disp as i8 as u8),
        2 => code.push_i32(disp),
        _ => unreachable!(),
    }
}

/// One VEX-encoded instruction (AVX / AVX2 / BMI / FMA / AES).
#[derive(Copy, Clone, Debug)]
pub(crate) struct VexInsn {
    /// Opcode map: 1 = 0F, 2 = 0F38, 3 = 0F3A.
    pub map: u8,
    /// Mandatory prefix: 0 = none, 1 = 66, 2 = F3, 3 = F2.
    pub pp: u8,
    /// L bit: false = 128-bit / scalar, true = 256-bit.
    pub l: bool,
    pub w: bool,
    /// VEX.vvvv source register (0..=15); use 0 when unused (gas encodes the
    /// inverted field as 1111b, which decodes to 0).
    pub vvvv: u8,
    pub opcode: u8,
    pub reg: u8,
    pub rm: OpRm,
}

impl Code {
    /// Emit only the VEX prefix bytes.
    #[inline]
    pub(crate) fn emit_vex_prefix(
        &mut self,
        map: u8,
        pp: u8,
        l: bool,
        w: bool,
        vvvv: u8,
        r: bool,
        x: bool,
        b: bool,
    ) {
        let not_r = if r { 0u8 } else { 1u8 };
        let vvvv_enc = (!vvvv) & 0xF;
        let l_bit = (l as u8) << 2;
        if map == 1 && !w && !x && !b {
            // 2-byte VEX: C5, ~R vvvv L pp
            self.push_u8(0xC5);
            self.push_u8((not_r << 7) | (vvvv_enc << 3) | l_bit | pp);
        } else {
            // 3-byte VEX: C4, ~R ~X ~B mmmmm, W ~vvvv L pp
            let not_x = if x { 0u8 } else { 1u8 };
            let not_b = if b { 0u8 } else { 1u8 };
            self.push_u8(0xC4);
            self.push_u8((not_r << 7) | (not_x << 6) | (not_b << 5) | (map & 0x1F));
            self.push_u8(((w as u8) << 7) | (vvvv_enc << 3) | l_bit | pp);
        }
    }

    /// Emit VEX prefix + opcode + ModRM/SIB + disp (no immediate).
    pub(crate) fn emit_vex_raw(&mut self, i: VexInsn) {
        let (x, b) = i.rm.rex_xb();
        self.emit_vex_prefix(i.map, i.pp, i.l, i.w, i.vvvv, i.reg >= 8, x, b);
        self.push_u8(i.opcode);
        match i.rm {
            OpRm::Reg(rm) => {
                self.push_u8(0xC0 | ((i.reg & 7) << 3) | (rm & 7));
            }
            OpRm::Mem(m) => {
                self.emit_modrm_mem(i.reg & 7, &m);
            }
        }
    }

    /// Emit VEX prefix + opcode with no ModRM byte (vzeroupper/vzeroall).
    pub(crate) fn emit_vex_no_modrm(
        &mut self,
        map: u8,
        pp: u8,
        l: bool,
        w: bool,
        vvvv: u8,
        opcode: u8,
    ) {
        self.emit_vex_prefix(map, pp, l, w, vvvv, false, false, false);
        self.push_u8(opcode);
    }
}
