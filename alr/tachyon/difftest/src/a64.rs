//! Hand-written A64 instruction encoders.
//!
//! Only the handful of instructions needed by the generated loader/dumper stub
//! plus a general helper set used by the random instruction generators. Every
//! encoding used here has been verified against clang-23 (`--target=aarch64`).

// ---------------------------------------------------------------------------
// Loader/dumper stub encoders
// ---------------------------------------------------------------------------

/// LDR Xt, <literal> (64-bit). `imm19` is a signed word offset.
#[inline]
pub fn ldr_xt_literal(rt: u32, imm19: i32) -> u32 {
    debug_assert!(rt < 32);
    0x5800_0000 | (((imm19 as u32) & 0x7_ffff) << 5) | rt
}

/// LDR Qt, <literal> (128-bit SIMD&FP). `imm19` is a signed word offset.
#[inline]
pub fn ldr_qt_literal(rt: u32, imm19: i32) -> u32 {
    debug_assert!(rt < 32);
    0x9C00_0000 | (((imm19 as u32) & 0x7_ffff) << 5) | rt
}

/// ADR Xd, <label>: PC-relative byte offset (±1 MiB).
#[inline]
pub fn adr(rd: u32, imm: i32) -> u32 {
    debug_assert!(rd < 32);
    let u = imm as u32;
    let immlo = u & 3;
    let immhi = (u >> 2) & 0x7_ffff;
    0x1000_0000 | (immlo << 29) | (immhi << 5) | rd
}

/// ADD (immediate), 64-bit, no flags: `add Xd, Xn, #imm12` (or SP variants).
#[inline]
pub fn add_imm64(rd: u32, rn: u32, imm12: u32) -> u32 {
    0x9100_0000 | ((imm12 & 0xfff) << 10) | (rn << 5) | rd
}

/// ADD (immediate), 32-bit.
#[inline]
pub fn add_imm32(rd: u32, rn: u32, imm12: u32) -> u32 {
    0x1100_0000 | ((imm12 & 0xfff) << 10) | (rn << 5) | rd
}

/// SUB (immediate), 64-bit.
#[inline]
pub fn sub_imm64(rd: u32, rn: u32, imm12: u32) -> u32 {
    0xD100_0000 | ((imm12 & 0xfff) << 10) | (rn << 5) | rd
}

/// STR Xt, [Xn, #imm] (unsigned scaled offset, imm multiple of 8).
#[inline]
pub fn str_x_imm(rt: u32, rn: u32, imm: u32) -> u32 {
    debug_assert!(imm % 8 == 0 && imm / 8 < 4096);
    0xF900_0000 | ((imm / 8) << 10) | (rn << 5) | rt
}

/// LDR Xt, [Xn, #imm] (unsigned scaled offset, imm multiple of 8).
#[inline]
pub fn ldr_x_imm(rt: u32, rn: u32, imm: u32) -> u32 {
    debug_assert!(imm % 8 == 0 && imm / 8 < 4096);
    0xF940_0000 | ((imm / 8) << 10) | (rn << 5) | rt
}

/// STR Qt, [Xn, #imm] (unsigned scaled offset, imm multiple of 16).
#[inline]
pub fn str_q_imm(rt: u32, rn: u32, imm: u32) -> u32 {
    debug_assert!(imm % 16 == 0 && imm / 16 < 4096);
    0x3D80_0000 | ((imm / 16) << 10) | (rn << 5) | rt
}

/// LDR Qt, [Xn, #imm] (unsigned scaled offset, imm multiple of 16).
#[inline]
pub fn ldr_q_imm(rt: u32, rn: u32, imm: u32) -> u32 {
    debug_assert!(imm % 16 == 0 && imm / 16 < 4096);
    0x3DC0_0000 | ((imm / 16) << 10) | (rn << 5) | rt
}

/// STP Xt, Xt2, [Xn, #imm]! (pre-indexed, 64-bit, imm multiple of 8, -512..504).
#[inline]
pub fn stp_x_pre(rt: u32, rt2: u32, rn: u32, imm: i32) -> u32 {
    debug_assert!(imm % 8 == 0 && (-64..=63).contains(&(imm / 8)));
    let imm7 = ((imm / 8) as u32) & 0x7f;
    0xA980_0000 | (imm7 << 15) | (rt2 << 10) | (rn << 5) | rt
}

/// MOVZ Xd, #imm16, LSL #(16*hw).
#[inline]
pub fn movz(rd: u32, imm16: u16, hw: u32) -> u32 {
    0xD280_0000 | ((hw & 3) << 21) | ((imm16 as u32) << 5) | rd
}

#[inline]
pub fn mrs_nzcv(rt: u32) -> u32 {
    0xD53B_4200 | rt
}
#[inline]
pub fn msr_nzcv(rt: u32) -> u32 {
    0xD51B_4200 | rt
}
#[inline]
pub fn mrs_fpcr(rt: u32) -> u32 {
    0xD53B_4400 | rt
}
#[inline]
pub fn msr_fpcr(rt: u32) -> u32 {
    0xD51B_4400 | rt
}
#[inline]
pub fn mrs_fpsr(rt: u32) -> u32 {
    0xD53B_4420 | rt
}
#[inline]
pub fn msr_fpsr(rt: u32) -> u32 {
    0xD51B_4420 | rt
}
#[inline]
pub fn svc(imm16: u16) -> u32 {
    0xD400_0001 | ((imm16 as u32 & 0xffff) << 5)
}

// ---------------------------------------------------------------------------
// Stub assembler with literal pool and fixups
// ---------------------------------------------------------------------------

struct Literal {
    data: Vec<u8>,
    align: usize,
}

enum FixupKind {
    X,
    Q,
}

struct Fixup {
    word_index: usize,
    lit_index: usize,
    kind: FixupKind,
}

/// Accumulates stub instruction words and a literal pool. `base_offset` is the
/// segment offset at which the emitted code will be placed; it is used to patch
/// PC-relative literal load offsets once the pool layout is known.
pub struct StubAsm {
    pub words: Vec<u32>,
    lits: Vec<Literal>,
    fixups: Vec<Fixup>,
}

impl StubAsm {
    pub fn new() -> Self {
        Self {
            words: Vec::with_capacity(256),
            lits: Vec::new(),
            fixups: Vec::new(),
        }
    }

    #[inline]
    pub fn push(&mut self, w: u32) {
        self.words.push(w);
    }

    fn add_literal(&mut self, data: Vec<u8>, align: usize) -> usize {
        let idx = self.lits.len();
        self.lits.push(Literal { data, align });
        idx
    }

    /// Emit `ldr xRt, =value` (64-bit literal load).
    pub fn ldr_x_lit(&mut self, rt: u32, value: u64) {
        let lit = self.add_literal(value.to_le_bytes().to_vec(), 8);
        let widx = self.words.len();
        self.fixups.push(Fixup {
            word_index: widx,
            lit_index: lit,
            kind: FixupKind::X,
        });
        self.words.push(rt & 0x1f); // rt kept in low bits; patched in finish()
    }

    /// Emit `ldr qRt, =value` (128-bit literal load).
    pub fn ldr_q_lit(&mut self, rt: u32, value: u128) {
        let lit = self.add_literal(value.to_le_bytes().to_vec(), 16);
        let widx = self.words.len();
        self.fixups.push(Fixup {
            word_index: widx,
            lit_index: lit,
            kind: FixupKind::Q,
        });
        self.words.push(rt & 0x1f);
    }

    /// Layout the literal pool after the code and patch literal-load fixups.
    ///
    /// `code_offset` is the segment-relative offset of word 0. Returns
    /// `(code_bytes, pool_offset, pool_bytes)` where `pool_offset` is relative
    /// to the same segment base.
    pub fn finish(mut self, code_offset: usize) -> (Vec<u8>, usize, Vec<u8>) {
        let code_end = code_offset + self.words.len() * 4;
        let pool_off = (code_end + 15) & !15;
        // Compute each literal's pool offset.
        let mut rel = 0usize;
        let mut lit_offs = Vec::with_capacity(self.lits.len());
        for lit in &self.lits {
            rel = (rel + lit.align - 1) & !(lit.align - 1);
            lit_offs.push(rel);
            rel += lit.data.len();
        }
        let mut pool = Vec::with_capacity(rel);
        for (lit, &off) in self.lits.iter().zip(lit_offs.iter()) {
            while pool.len() < off {
                pool.push(0);
            }
            pool.extend_from_slice(&lit.data);
        }
        for f in &self.fixups {
            let instr_off = code_offset + f.word_index * 4;
            let target_off = pool_off + lit_offs[f.lit_index];
            let imm19 = ((target_off as isize - instr_off as isize) / 4) as i32;
            debug_assert!((-262144..=262143).contains(&imm19));
            let base = match f.kind {
                FixupKind::X => 0x5800_0000u32,
                FixupKind::Q => 0x9C00_0000u32,
            };
            // Recover Rt: we stored it in the low 5 bits of the placeholder word.
            self.words[f.word_index] =
                base | (((imm19 as u32) & 0x7_ffff) << 5) | (self.words[f.word_index] & 0x1f);
        }
        let mut code = Vec::with_capacity(self.words.len() * 4);
        for w in &self.words {
            code.extend_from_slice(&w.to_le_bytes());
        }
        (code, pool_off, pool)
    }

}

impl Default for StubAsm {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_encoder_words_match_clang() {
        assert_eq!(ldr_xt_literal(0, 0), 0x5800_0000);
        assert_eq!(ldr_xt_literal(0, 1), 0x5800_0020);
        assert_eq!(ldr_qt_literal(0, 2), 0x9C00_0040);
        assert_eq!(str_q_imm(0, 1, 32), 0x3D80_0820);
        assert_eq!(str_q_imm(3, 1, 288), 0x3D80_4823);
        assert_eq!(str_x_imm(5, 1, 248), 0xF900_7C25);
        assert_eq!(ldr_x_imm(5, 1, 16), 0xF940_0825);
        assert_eq!(stp_x_pre(0, 1, 31, -16), 0xA9BF_07E0);
        assert_eq!(adr(2, 0), 0x1000_0002);
        assert_eq!(add_imm64(31, 30, 0), 0x9100_03DF);
        assert_eq!(mrs_nzcv(3), 0xD53B_4203);
        assert_eq!(msr_nzcv(3), 0xD51B_4203);
        assert_eq!(mrs_fpcr(3), 0xD53B_4403);
        assert_eq!(msr_fpcr(3), 0xD51B_4403);
        assert_eq!(mrs_fpsr(3), 0xD53B_4423);
        assert_eq!(msr_fpsr(3), 0xD51B_4423);
        assert_eq!(movz(0, 231, 0), 0xD280_1CE0);
        assert_eq!(movz(8, 94, 0), 0xD280_0BC8);
        assert_eq!(svc(0), 0xD400_0001);
        assert_eq!(ldr_q_imm(0, 1, 16), 0x3DC0_0420);
        assert_eq!(str_q_imm(0, 1, 32), 0x3D80_0820);
    }
}
