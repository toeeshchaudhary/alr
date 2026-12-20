//! Random A64 instruction word generators.
//!
//! Every generator is seeded and deterministic, never produces trapping or
//! nondeterministic instructions, and avoids architectural UNPREDICTABLE
//! encodings (same-register load pairs, etc.). Load/store generators mutate the
//! supplied initial `State` to place their base register inside the scratch
//! page, because the harness executes instructions against that state.

use crate::elf::{STACK_BASE, STACK_SIZE};
use crate::rng::{interesting_f64_bits, interesting_u64, Rng};
use crate::state::{State, PAGE_SIZE, SCRATCH_BASE};

// ---------------------------------------------------------------------------
// Instruction categories
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Alu,
    Shift,
    Bitfield,
    MulDiv,
    Csel,
    LdSt,
    FpScalar,
    Neon,
}

pub const ALL_CATEGORIES: [Category; 8] = [
    Category::Alu,
    Category::Shift,
    Category::Bitfield,
    Category::MulDiv,
    Category::Csel,
    Category::LdSt,
    Category::FpScalar,
    Category::Neon,
];

// ---------------------------------------------------------------------------
// Random initial architectural state
// ---------------------------------------------------------------------------

/// Well-formed random initial state with interesting-value bias.
pub fn random_state(rng: &mut Rng) -> State {
    let mut s = State::default();
    for x in s.x.iter_mut() {
        *x = interesting_u64(rng);
    }
    // Keep SP inside the mapped stack region so the harness teardown can use it.
    let off = (rng.below((STACK_SIZE - 0x4000) as u32) as u64) & !0xf;
    s.sp = STACK_BASE + 0x2000 + off;
    // Only architectural NZCV bits are set.
    s.nzcv = ((rng.next_u32() & 0xf) as u64) << 28;
    // Valid FPCR subset: rounding mode (22:23), FZ (24), DN (25); trap enables
    // left clear so no FP operation can trap.
    let mut fpcr = 0u64;
    fpcr |= ((rng.below(4)) as u64) << 22;
    if rng.chance(1, 2) {
        fpcr |= 1 << 24;
    }
    if rng.chance(1, 2) {
        fpcr |= 1 << 25;
    }
    s.fpcr = fpcr;
    // Defined FPSR bits: IOC..IXC (0..4), IDC (7), QC (27).
    s.fpsr = (rng.next_u32() as u64) & 0x0800_009F;

    for v in s.v.iter_mut() {
        let lo = interesting_u64(rng);
        let hi = interesting_u64(rng);
        *v = ((hi as u128) << 64) | lo as u128;
    }
    // Fill scratch memory with pseudo-random bytes, with some structured starts.
    for chunk in s.mem.chunks_mut(8) {
        let val = rng.next_u64();
        for (i, b) in chunk.iter_mut().enumerate() {
            *b = (val >> (8 * i)) as u8;
        }
    }
    // A few FP interesting patterns to make scalar FP tests hit special values.
    for i in 0..8 {
        let bits = interesting_f64_bits(rng);
        s.v[i] = ((bits as u128) << 64) | bits as u128;
    }
    s
}

// ---------------------------------------------------------------------------
// Small encoding helpers
// ---------------------------------------------------------------------------

#[inline]
fn reg(rng: &mut Rng) -> u32 {
    rng.below(31) // 0..=30
}

#[inline]
fn vreg(rng: &mut Rng) -> u32 {
    rng.below(32)
}

#[inline]
fn cond(rng: &mut Rng) -> u32 {
    rng.below(16)
}

#[inline]
fn interesting_shift(rng: &mut Rng, width: u32) -> u32 {
    const SHIFTS: [u32; 10] = [0, 1, 2, 3, 7, 8, 15, 16, 31, 32];
    if rng.chance(7, 10) {
        let v = *rng.pick(&SHIFTS);
        v % width
    } else {
        rng.below(width)
    }
}

/// ADD/SUB (immediate), 32/64-bit.
pub fn enc_addsub_imm(
    sf: bool,
    sub: bool,
    set_flags: bool,
    shift12: bool,
    imm12: u32,
    rn: u32,
    rd: u32,
) -> u32 {
    let sf = (sf as u32) << 31;
    let op = (sub as u32) << 30;
    let s = (set_flags as u32) << 29;
    let sh = (shift12 as u32) << 22;
    0x1100_0000 | sf | op | s | sh | ((imm12 & 0xfff) << 10) | (rn << 5) | rd
}

/// ADD/SUB (shifted register), 32/64-bit. `shift`: 0=LSL, 1=LSR, 2=ASR.
pub fn enc_addsub_reg(
    sf: bool,
    sub: bool,
    set_flags: bool,
    shift: u32,
    imm6: u32,
    rm: u32,
    rn: u32,
    rd: u32,
) -> u32 {
    let sf = (sf as u32) << 31;
    let op = (sub as u32) << 30;
    let s = (set_flags as u32) << 29;
    0x0B00_0000
        | sf
        | op
        | s
        | ((shift & 3) << 22)
        | (rm << 16)
        | ((imm6 & 0x3f) << 10)
        | (rn << 5)
        | rd
}

/// Logical (shifted register): opc 0=AND, 1=ORR, 2=EOR, 3=ANDS.
/// `invert` sets the N bit (BIC/ORN/EON/BICS).
pub fn enc_logical_reg(
    sf: bool,
    opc: u32,
    invert: bool,
    shift: u32,
    imm6: u32,
    rm: u32,
    rn: u32,
    rd: u32,
) -> u32 {
    let sf = (sf as u32) << 31;
    let opc = (opc & 3) << 29;
    let n = (invert as u32) << 21;
    0x0A00_0000
        | sf
        | opc
        | ((shift & 3) << 22)
        | n
        | (rm << 16)
        | ((imm6 & 0x3f) << 10)
        | (rn << 5)
        | rd
}

/// Encode a legal non-trivial logical immediate. `len` in 1..=6 (element size
/// 2^len), `run` in 1..esize-1, `rot` in 0..esize.
pub fn logical_imm_fields(len: u32, run: u32, rot: u32) -> (bool, u32, u32) {
    let esize = 1u32 << len;
    debug_assert!(len >= 1 && len <= 6);
    debug_assert!(run >= 1 && run < esize);
    debug_assert!(rot < esize);
    let n = len == 6;
    let s = run - 1;
    let imms = if len == 6 {
        s
    } else {
        // 6-bit field: bits [len+1..6] are ones, lower bits hold s.
        let marker = (!((1u32 << (len + 1)) - 1)) & 0x3f;
        (marker | s) & 0x3f
    };
    let immr = ((esize - rot) % esize) & 0x3f;
    (n, immr, imms)
}

/// Logical (immediate). opc 0=AND, 1=ORR, 2=EOR, 3=ANDS.
pub fn enc_logical_imm(
    sf: bool,
    opc: u32,
    n: bool,
    immr: u32,
    imms: u32,
    rn: u32,
    rd: u32,
) -> u32 {
    let sf = (sf as u32) << 31;
    let opc = (opc & 3) << 29;
    let n = (n as u32) << 22;
    0x1200_0000
        | sf
        | opc
        | n
        | ((immr & 0x3f) << 16)
        | ((imms & 0x3f) << 10)
        | (rn << 5)
        | rd
}

/// MOVN/MOVZ/MOVK: `op` 0=MOVN, 1=MOVZ, 2=MOVK.
pub fn enc_move_wide(sf: bool, op: u32, hw: u32, imm16: u32, rd: u32) -> u32 {
    let base = if sf {
        match op {
            0 => 0x9280_0000,
            1 => 0xD280_0000,
            _ => 0xF280_0000,
        }
    } else {
        match op {
            0 => 0x1280_0000,
            1 => 0x5280_0000,
            _ => 0x7280_0000,
        }
    };
    base | ((hw & 3) << 21) | ((imm16 & 0xffff) << 5) | rd
}

/// Bitfield move: kind 0=SBFM, 1=BFM, 2=UBFM (ARM naming).
pub fn enc_bitfield(
    sf: bool,
    kind: u32,
    immr: u32,
    imms: u32,
    rn: u32,
    rd: u32,
) -> u32 {
    let base = if sf {
        match kind {
            0 => 0x9340_0000, // SBFM
            1 => 0xB340_0000, // BFM
            _ => 0xD340_0000, // UBFM
        }
    } else {
        match kind {
            0 => 0x1300_0000,
            1 => 0x3300_0000,
            _ => 0x5300_0000,
        }
    };
    base | ((immr & 0x3f) << 16) | ((imms & 0x3f) << 10) | (rn << 5) | rd
}

/// LSL/LSR/ASR immediate as bitfield aliases. `op`: 0=LSL, 1=LSR, 2=ASR.
pub fn enc_shift_imm(sf: bool, op: u32, shift: u32, rn: u32, rd: u32) -> u32 {
    let width = if sf { 64 } else { 32 };
    let shift = shift % width;
    let (kind, immr, imms) = match op {
        0 => (2, (width - shift) % width, width - 1 - shift), // UBFM (LSL)
        1 => (2, shift, width - 1),                            // UBFM (LSR)
        _ => (0, shift, width - 1),                            // SBFM (ASR)
    };
    enc_bitfield(sf, kind, immr, imms, rn, rd)
}

/// Variable shift: op 0=LSLV, 1=LSRV, 2=ASRV, 3=RORV.
pub fn enc_shift_var(sf: bool, op: u32, rm: u32, rn: u32, rd: u32) -> u32 {
    let base = if sf { 0x9AC0_2000 } else { 0x1AC0_2000 };
    base | (rm << 16) | ((op & 3) << 10) | (rn << 5) | rd
    // op<<10 adds 0x000, 0x400, 0x800, 0xC00 for LSLV..RORV.
}

/// EXTR.
pub fn enc_extr(sf: bool, rm: u32, imms: u32, rn: u32, rd: u32) -> u32 {
    let base = if sf { 0x93C0_0000 } else { 0x1380_0000 };
    base | (rm << 16) | ((imms & 0x3f) << 10) | (rn << 5) | rd
}

/// Unary data-processing ops.
pub fn enc_unary(sf: bool, op: UnaryOp, rn: u32, rd: u32) -> u32 {
    let base = match (sf, op) {
        (true, UnaryOp::Clz) => 0xDAC0_1000,
        (false, UnaryOp::Clz) => 0x5AC0_1000,
        (true, UnaryOp::Rbit) => 0xDAC0_0000,
        (false, UnaryOp::Rbit) => 0x5AC0_0000,
        (true, UnaryOp::Rev) => 0xDAC0_0C00,
        (false, UnaryOp::Rev) => 0x5AC0_0800,
        (true, UnaryOp::Rev16) => 0xDAC0_0400,
        (false, UnaryOp::Rev16) => 0x5AC0_0400,
        (true, UnaryOp::Rev32) => 0xDAC0_0800,
        (false, UnaryOp::Rev32) => 0x5AC0_0800,
    };
    base | (rn << 5) | rd
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Clz,
    Rbit,
    Rev,
    Rev16,
    Rev32,
}

// ---------------------------------------------------------------------------
// ALU (forms covered by the reference interpreter)
// ---------------------------------------------------------------------------

fn gen_alu(rng: &mut Rng, _st: &mut State) -> u32 {
    match rng.below(7) {
        0 => {
            let sf = rng.chance(1, 2);
            let sub = rng.chance(1, 2);
            let set_flags = rng.chance(1, 2);
            let shift12 = rng.chance(1, 4);
            let imm12 = if rng.chance(7, 10) {
                *rng.pick(&[0u32, 1, 2, 0xff, 0x100, 0x7ff, 0x800, 0xfff, 0x333, 0xaaa])
            } else {
                rng.next_u32() & 0xfff
            };
            enc_addsub_imm(sf, sub, set_flags, shift12, imm12, reg(rng), reg(rng))
        }
        1 => {
            let sf = rng.chance(1, 2);
            let width = if sf { 64 } else { 32 };
            let sub = rng.chance(1, 2);
            let set_flags = rng.chance(1, 2);
            let shift = rng.below(3);
            let imm6 = interesting_shift(rng, width);
            enc_addsub_reg(sf, sub, set_flags, shift, imm6, reg(rng), reg(rng), reg(rng))
        }
        2 => {
            let sf = rng.chance(1, 2);
            let width = if sf { 64 } else { 32 };
            let opc = rng.below(4);
            let invert = rng.chance(1, 3);
            let shift = rng.below(3);
            let imm6 = interesting_shift(rng, width);
            enc_logical_reg(sf, opc, invert, shift, imm6, reg(rng), reg(rng), reg(rng))
        }
        3 => {
            let sf = rng.chance(1, 2);
            let max_len = if sf { 6 } else { 5 };
            let len = 1 + rng.below(max_len);
            let esize = 1u32 << len;
            let run = 1 + rng.below(esize - 1);
            let rot = rng.below(esize);
            let (n, immr, imms) = logical_imm_fields(len, run, rot);
            let opc = rng.below(4);
            enc_logical_imm(sf, opc, n, immr, imms, reg(rng), reg(rng))
        }
        4 => {
            let sf = rng.chance(1, 2);
            let op = rng.below(3);
            let max_hw = if sf { 4 } else { 2 };
            let hw = rng.below(max_hw);
            let imm16 = if rng.chance(7, 10) {
                *rng.pick(&[
                    0u32,
                    1,
                    0x7fff,
                    0x8000,
                    0xffff,
                    0xfffe,
                    0x00ff,
                    0xff00,
                    0x5555,
                    0xaaaa,
                    0x1234,
                ])
            } else {
                rng.next_u32() & 0xffff
            };
            enc_move_wide(sf, op, hw, imm16, reg(rng))
        }
        5 => {
            let sf = rng.chance(1, 2);
            let width = if sf { 64 } else { 32 };
            let kind = if rng.chance(1, 2) { 0 } else { 2 }; // SBFM / UBFM
            let immr = if rng.chance(7, 10) {
                interesting_shift(rng, width)
            } else {
                rng.below(width)
            };
            let imms = if rng.chance(7, 10) {
                interesting_shift(rng, width)
            } else {
                rng.below(width)
            };
            enc_bitfield(sf, kind, immr, imms, reg(rng), reg(rng))
        }
        _ => {
            let sf = rng.chance(1, 2);
            let width = if sf { 64 } else { 32 };
            let op = rng.below(3);
            let shift = interesting_shift(rng, width);
            enc_shift_imm(sf, op, shift, reg(rng), reg(rng))
        }
    }
}

// ---------------------------------------------------------------------------
// Shift / bitfield / unary
// ---------------------------------------------------------------------------

fn gen_shift(rng: &mut Rng, _st: &mut State) -> u32 {
    match rng.below(3) {
        0 => enc_shift_var(
            rng.chance(1, 2),
            rng.below(4),
            reg(rng),
            reg(rng),
            reg(rng),
        ),
        1 => {
            let sf = rng.chance(1, 2);
            let width = if sf { 64 } else { 32 };
            enc_shift_imm(
                sf,
                rng.below(3),
                interesting_shift(rng, width),
                reg(rng),
                reg(rng),
            )
        }
        _ => {
            let sf = rng.chance(1, 2);
            let op = match rng.below(5) {
                0 => UnaryOp::Clz,
                1 => UnaryOp::Rbit,
                2 => UnaryOp::Rev,
                3 => UnaryOp::Rev16,
                _ => UnaryOp::Rev32,
            };
            enc_unary(sf, op, reg(rng), reg(rng))
        }
    }
}

fn gen_bitfield(rng: &mut Rng, _st: &mut State) -> u32 {
    match rng.below(4) {
        0 => {
            let sf = rng.chance(1, 2);
            let width = if sf { 64 } else { 32 };
            enc_extr(
                sf,
                reg(rng),
                rng.below(width),
                reg(rng),
                reg(rng),
            )
        }
        _ => {
            let sf = rng.chance(1, 2);
            let width = if sf { 64 } else { 32 };
            let kind = rng.below(3);
            let immr = if rng.chance(7, 10) {
                interesting_shift(rng, width)
            } else {
                rng.below(width)
            };
            let imms = if rng.chance(7, 10) {
                interesting_shift(rng, width)
            } else {
                rng.below(width)
            };
            enc_bitfield(sf, kind, immr, imms, reg(rng), reg(rng))
        }
    }
}

// ---------------------------------------------------------------------------
// Multiply / divide
// ---------------------------------------------------------------------------

fn gen_muldiv(rng: &mut Rng, _st: &mut State) -> u32 {
    match rng.below(6) {
        0 => {
            // MADD / MSUB
            let sf = rng.chance(1, 2);
            let base = if sf { 0x9B00_0000 } else { 0x1B00_0000 };
            let sub = (rng.chance(1, 2) as u32) << 15;
            base | sub
                | (reg(rng) << 16)
                | (reg(rng) << 10)
                | (reg(rng) << 5)
                | reg(rng)
        }
        1 => {
            // SMADDL / UMADDL / SMULL / UMULL (Rd is 64-bit; Rm/Rn 32-bit W regs)
            let base = if rng.chance(1, 2) {
                0x9B20_0000
            } else {
                0x9BA0_0000
            };
            let ra = if rng.chance(1, 3) { 31 } else { reg(rng) };
            base | (reg(rng) << 16) | (ra << 10) | (reg(rng) << 5) | reg(rng)
        }
        2 => {
            // SDIV / UDIV
            let sf = rng.chance(1, 2);
            let base = if sf {
                if rng.chance(1, 2) { 0x9AC0_0C00 } else { 0x9AC0_0800 }
            } else {
                if rng.chance(1, 2) { 0x1AC0_0C00 } else { 0x1AC0_0800 }
            };
            base | (reg(rng) << 16) | (reg(rng) << 5) | reg(rng)
        }
        3 => {
            // SMULH / UMULH
            let base = if rng.chance(1, 2) {
                0x9B40_0000
            } else {
                0x9BC0_0000
            };
            base | (reg(rng) << 16) | (31 << 10) | (reg(rng) << 5) | reg(rng)
        }
        4 => {
            // SMADDL/UMADDL with random Ra again (same as case 1)
            let base = if rng.chance(1, 2) {
                0x9B20_0000
            } else {
                0x9BA0_0000
            };
            base | (reg(rng) << 16) | (reg(rng) << 10) | (reg(rng) << 5) | reg(rng)
        }
        _ => {
            let sf = rng.chance(1, 2);
            let base = if sf { 0x9B00_0000 } else { 0x1B00_0000 };
            let sub = (rng.chance(1, 2) as u32) << 15;
            base | sub
                | (reg(rng) << 16)
                | (reg(rng) << 10)
                | (reg(rng) << 5)
                | reg(rng)
        }
    }
}

// ---------------------------------------------------------------------------
// Conditional select / compare
// ---------------------------------------------------------------------------

fn gen_csel(rng: &mut Rng, _st: &mut State) -> u32 {
    match rng.below(3) {
        0 => {
            let sf = rng.chance(1, 2);
            // 64-bit bases 0x9a80.., 32-bit 0x1a80..
            let base = match (sf, rng.below(4)) {
                (true, 0) => 0x9A80_0000,
                (true, 1) => 0x9A80_0400,
                (true, 2) => 0xDA80_0000,
                (true, _) => 0xDA80_0400,
                (false, 0) => 0x1A80_0000,
                (false, 1) => 0x1A80_0400,
                (false, 2) => 0x5A80_0000,
                (false, _) => 0x5A80_0400,
            };
            base | (reg(rng) << 16)
                | (cond(rng) << 12)
                | (reg(rng) << 5)
                | reg(rng)
        }
        1 => {
            // CCMP/CCMN register form
            let sf = rng.chance(1, 2);
            let ccmn = rng.chance(1, 2);
            let base = match (sf, ccmn) {
                (true, false) => 0xFA40_0000,
                (true, true) => 0xBA40_0000,
                (false, false) => 0x7A40_0000,
                (false, true) => 0x3A40_0000,
            };
            base | (reg(rng) << 16)
                | (cond(rng) << 12)
                | (rng.below(16)) // nzcv immediate (bits 3:0; bit4 must be 0)
                | (reg(rng) << 5)
        }
        _ => {
            // CCMP/CCMN immediate form
            let sf = rng.chance(1, 2);
            let ccmn = rng.chance(1, 2);
            let base = match (sf, ccmn) {
                (true, false) => 0xFA40_0800,
                (true, true) => 0xBA40_0800,
                (false, false) => 0x7A40_0800,
                (false, true) => 0x3A40_0800,
            };
            base | (rng.below(32) << 16)
                | (cond(rng) << 12)
                | rng.below(16)
                | (reg(rng) << 5)
        }
    }
}

// ---------------------------------------------------------------------------
// Loads and stores on the scratch page
// ---------------------------------------------------------------------------

/// Pick a base register and place it inside the scratch page so that an access
/// at `delta` of `size` bytes stays within the page.
fn set_base_in_scratch(
    rng: &mut Rng,
    st: &mut State,
    base_reg: u32,
    delta: i64,
    size: usize,
) -> u32 {
    debug_assert!(base_reg <= 28);
    let page = PAGE_SIZE as i64;
    let sz = size as i64;
    // Both the base pointer and the accessed range [base+delta, base+delta+size)
    // must lie inside the scratch page (post-index accesses [base] itself).
    let lo = (-delta).max(0);
    let hi = (page - sz).min(page - sz - delta);
    let span = (hi - lo + 1).max(1) as u64;
    let mut off = lo + (rng.next_u64() % span) as i64;
    off &= !7;
    if off < lo {
        off = lo;
    }
    if off > hi {
        off = hi;
    }
    st.x[base_reg as usize] = SCRATCH_BASE + off as u64;
    base_reg
}

/// LdSt GPR destination register pool (0..=19); base registers live in 20..=28
/// so that generated loads/stores in a stream never clobber a base pointer.
#[inline]
fn ldst_reg(rng: &mut Rng) -> u32 {
    rng.below(20)
}

fn gen_ldst(rng: &mut Rng, st: &mut State, base_reg: u32) -> u32 {
    match rng.below(5) {
        0 => {
            // Unsigned-offset single integer load/store.
            let op = rng.below(12);
            let (base_op, size): (u32, usize) = match op {
                0 => (0x3900_0000, 1), // STRB
                1 => (0x3940_0000, 1), // LDRB
                2 => (0x7900_0000, 2), // STRH
                3 => (0x7940_0000, 2), // LDRH
                4 => (0xB900_0000, 4), // STR W
                5 => (0xB940_0000, 4), // LDR W
                6 => (0xF900_0000, 8), // STR X
                7 => (0xF940_0000, 8), // LDR X
                8 => (0x3980_0000, 1), // LDRSB X
                9 => (0x39C0_0000, 1), // LDRSB W
                10 => (0x7980_0000, 2), // LDRSH X
                _ => (0xB980_0000, 4), // LDRSW X
            };
            // Extra signed-load forms occasionally.
            let (base_op, size) = if op == 11 && rng.chance(1, 2) {
                (0x79C0_0000, 2) // LDRSH W
            } else {
                (base_op, size)
            };
            let imm_units = rng.below(64);
            let delta = (imm_units as i64) * (size as i64);
            let rn = set_base_in_scratch(rng, st, base_reg, delta, size);
            let rt = ldst_reg(rng);
            base_op | ((imm_units & 0xfff) << 10) | (rn << 5) | rt
        }
        1 => {
            // Unsigned-offset scalar FP load/store (S/D/Q).
            let (base_op, size) = match rng.below(6) {
                0 => (0xBD00_0000u32, 4usize), // STR S
                1 => (0xBD40_0000, 4),         // LDR S
                2 => (0xFD00_0000, 8),         // STR D
                3 => (0xFD40_0000, 8),         // LDR D
                4 => (0x3D80_0000, 16),        // STR Q
                _ => (0x3DC0_0000, 16),        // LDR Q
            };
            let imm_units = rng.below(64);
            let delta = (imm_units as i64) * (size as i64);
            let rn = set_base_in_scratch(rng, st, base_reg, delta, size);
            let rt = vreg(rng);
            base_op | ((imm_units & 0xfff) << 10) | (rn << 5) | rt
        }
        2 => {
            // STP/LDP signed offset (X/W/S/D/Q).
            let (base_op, size, scale, is_fp) = match rng.below(8) {
                0 => (0xA900_0000u32, 8usize, 8u32, false), // STP X
                1 => (0xA940_0000, 8, 8, false),            // LDP X
                2 => (0x2900_0000, 4, 4, false),            // STP W
                3 => (0x2940_0000, 4, 4, false),            // LDP W
                4 => (0x2D00_0000, 4, 4, true),             // STP S
                5 => (0x2D40_0000, 4, 4, true),             // LDP S
                6 => (0x6D00_0000, 8, 8, true),             // STP D
                _ => (0x6D40_0000, 8, 8, true),             // LDP D
            };
            let base_op = if is_fp && rng.chance(1, 4) {
                // Q pair occasionally
                if rng.chance(1, 2) { 0xAD00_0000 } else { 0xAD40_0000 }
            } else {
                base_op
            };
            let (size, _scale) = if base_op & 0xFF00_0000 == 0xAD00_0000 {
                (16usize, 16u32)
            } else {
                (size, scale)
            };
            let imm_units = rng.below(8); // 0..7
            let signed_units = if rng.chance(1, 3) {
                -(rng.below(8) as i64)
            } else {
                imm_units as i64
            };
            let delta = signed_units * size as i64;
            let rn = set_base_in_scratch(rng, st, base_reg, delta, size * 2);
            let rt = if is_fp { vreg(rng) } else { ldst_reg(rng) };
            let mut rt2 = if is_fp { vreg(rng) } else { ldst_reg(rng) };
            if rt2 == rt {
                if is_fp {
                    rt2 = (rt2 + 1) % 32;
                } else {
                    rt2 = (rt2 + 1) % 20;
                }
            }
            let imm7 = (signed_units as u32) & 0x7f;
            base_op | (imm7 << 15) | (rt2 << 10) | (rn << 5) | rt
        }
        3 => {
            // Pre/post-indexed single integer load/store (X/W).
            let is_load = rng.chance(1, 2);
            let sf64 = rng.chance(1, 2);
            let is_pre = rng.chance(1, 2);
            let size = if sf64 { 8 } else { 4 };
            let (base_op, _) = match (sf64, is_load, is_pre) {
                (true, false, true) => (0xF800_0C00u32, 8usize),
                (true, true, true) => (0xF840_0C00, 8),
                (true, false, false) => (0xF800_0400, 8),
                (true, true, false) => (0xF840_0400, 8),
                (false, false, true) => (0xB800_0C00, 4),
                (false, true, true) => (0xB840_0C00, 4),
                (false, false, false) => (0xB800_0400, 4),
                (false, true, false) => (0xB840_0400, 4),
            };
            let units = if rng.chance(1, 3) {
                -(rng.below(8) as i64)
            } else {
                rng.below(8) as i64
            };
            let delta = units * size as i64;
            let rn = set_base_in_scratch(rng, st, base_reg, delta, size);
            let rt = ldst_reg(rng);
            let imm9 = (delta as u32) & 0x1ff;
            base_op | (imm9 << 12) | (rn << 5) | rt
        }
        _ => {
            // Pre/post-indexed scalar FP load/store (S/D/Q).
            let kind = rng.below(3); // 0=S,1=D,2=Q
            let is_load = rng.chance(1, 2);
            let is_pre = rng.chance(1, 2);
            let (size, base_op) = match (kind, is_load, is_pre) {
                (0, false, true) => (4usize, 0xBC00_0C00u32),
                (0, true, true) => (4, 0xBC40_0C00),
                (0, false, false) => (4, 0xBC00_0400),
                (0, true, false) => (4, 0xBC40_0400),
                (1, false, true) => (8, 0xFC00_0C00),
                (1, true, true) => (8, 0xFC40_0C00),
                (1, false, false) => (8, 0xFC00_0400),
                (1, true, false) => (8, 0xFC40_0400),
                (_, false, true) => (16, 0x3C80_0C00),
                (_, true, true) => (16, 0x3CC0_0C00),
                (_, false, false) => (16, 0x3C80_0400),
                (_, true, false) => (16, 0x3CC0_0400),
            };
            let units = if rng.chance(1, 3) {
                -(rng.below(8) as i64)
            } else {
                rng.below(8) as i64
            };
            let delta = units * size as i64;
            let rn = set_base_in_scratch(rng, st, base_reg, delta, size);
            let rt = vreg(rng);
            let imm9 = (delta as u32) & 0x1ff;
            base_op | (imm9 << 12) | (rn << 5) | rt
        }
    }
}

// ---------------------------------------------------------------------------
// Scalar FP
// ---------------------------------------------------------------------------

fn gen_fp_scalar(rng: &mut Rng, _st: &mut State) -> u32 {
    let sz = rng.chance(1, 2) as u32; // 0=single, 1=double
    let szbit = sz << 22;
    let rd = vreg(rng);
    let rn = vreg(rng);
    let rm = vreg(rng);
    match rng.below(18) {
        0 => {
            // FADD/FSUB/FMUL/FDIV
            let base = match rng.below(4) {
                0 => 0x1E20_2800,
                1 => 0x1E20_3800,
                2 => 0x1E20_0800,
                _ => 0x1E20_1800,
            } | szbit;
            base | (rm << 16) | (rn << 5) | rd
        }
        1 => {
            // FMAX/FMIN/FMAXNM/FMINNM
            let base = match rng.below(4) {
                0 => 0x1E20_4800,
                1 => 0x1E20_5800,
                2 => 0x1E20_6800,
                _ => 0x1E20_7800,
            } | szbit;
            base | (rm << 16) | (rn << 5) | rd
        }
        2 => {
            // FNEG/FABS/FSQRT
            let base = match rng.below(3) {
                0 => 0x1E21_4000,
                1 => 0x1E20_C000,
                _ => 0x1E21_C000,
            } | szbit;
            base | (rn << 5) | rd
        }
        3 => {
            // FMADD/FMSUB/FNMADD/FNMSUB
            let base = match rng.below(4) {
                0 => 0x1F00_0000,
                1 => 0x1F00_8000,
                2 => 0x1F20_0000,
                _ => 0x1F20_8000,
            } | szbit;
            base | (rm << 16) | (vreg(rng) << 10) | (rn << 5) | rd
        }
        4 => {
            // FCVT between single and double
            if rng.chance(1, 2) {
                0x1E22_C000 | (rn << 5) | rd // d <- s
            } else {
                0x1E62_4000 | (rn << 5) | rd // s <- d
            }
        }
        5 => {
            // FCMP s/d registers
            0x1E20_2000 | szbit | (rm << 16) | (rn << 5)
        }
        6 => {
            // FCMP with zero
            0x1E20_2000 | szbit | (rn << 5) | 8
        }
        7 => {
            // FCSEL
            0x1E20_0C00 | szbit | (rm << 16) | (cond(rng) << 12) | (rn << 5) | rd
        }
        8 => {
            // FMOV reg-reg
            0x1E20_4000 | szbit | (rn << 5) | rd
        }
        9 => {
            // FMOV between FP and general registers
            match rng.below(4) {
                0 => 0x1E27_0000 | (reg(rng) << 5) | rd, // fmov s, w
                1 => 0x1E26_0000 | (rn << 5) | reg(rng), // fmov w, s
                2 => 0x9E67_0000 | (reg(rng) << 5) | rd, // fmov d, x
                _ => 0x9E66_0000 | (rn << 5) | reg(rng), // fmov x, d
            }
        }
        10 => {
            // FRINT*
            let base = match rng.below(7) {
                0 => 0x1E24_4000, // N
                1 => 0x1E24_C000, // P
                2 => 0x1E25_4000, // M
                3 => 0x1E25_C000, // Z
                4 => 0x1E26_4000, // A
                5 => 0x1E27_4000, // X
                _ => 0x1E27_C000, // I
            } | szbit;
            base | (rn << 5) | rd
        }
        11 => {
            // FCVTZS/FCVTZU to GPR
            let sf_int = rng.chance(1, 2);
            let unsigned = rng.chance(1, 2);
            let base = match (sf_int, sz, unsigned) {
                (false, _, false) => 0x1E38_0000,
                (false, _, true) => 0x1E39_0000,
                (true, 0, false) => 0x9E38_0000,
                (true, 0, true) => 0x9E39_0000,
                (true, _, false) => 0x9E78_0000,
                (true, _, true) => 0x9E79_0000,
            };
            base | (rn << 5) | reg(rng)
        }
        12 => {
            // SCVTF/UCVTF from GPR
            let sf_int = rng.chance(1, 2);
            let unsigned = rng.chance(1, 2);
            let base = match (sz, sf_int, unsigned) {
                (0, false, false) => 0x1E22_0000,
                (0, false, true) => 0x1E23_0000,
                (0, true, false) => 0x9E22_0000,
                (0, true, true) => 0x9E23_0000,
                (1, false, false) => 0x1E62_0000,
                (1, false, true) => 0x1E63_0000,
                (1, true, false) => 0x9E62_0000,
                _ => 0x9E63_0000,
            };
            base | (reg(rng) << 5) | rd
        }
        13 => {
            // FADD/FSUB/FMUL/FDIV with same register operands (corners)
            let base = 0x1E20_0800 | szbit;
            base | (rn << 16) | (rn << 5) | rn
        }
        14 => {
            // FMAX/FMIN pair
            let base = 0x1E20_4800 | szbit;
            base | (rm << 16) | (rn << 5) | rd
        }
        15 => {
            // FMOV from zero register style: fmov w, s with Rd=31? keep regs
            0x1E26_0000 | (rn << 5) | reg(rng)
        }
        16 => {
            // FCSEL with condition random
            let base = 0x1E20_0C00 | szbit;
            base | (rm << 16) | (cond(rng) << 12) | (rn << 5) | rd
        }
        _ => {
            // FADD
            0x1E20_2800 | szbit | (rm << 16) | (rn << 5) | rd
        }
    }
}

// ---------------------------------------------------------------------------
// NEON / advanced SIMD
// ---------------------------------------------------------------------------

fn gen_neon(rng: &mut Rng, _st: &mut State) -> u32 {
    let rd = vreg(rng);
    let rn = vreg(rng);
    let rm = vreg(rng);
    match rng.below(11) {
        0 => {
            // Integer add/sub, sizes B/H/S/D with Q.
            let is_sub = rng.chance(1, 2);
            let size = rng.below(4);
            let q = if size == 3 { 1 } else { rng.below(2) };
            let base = (if is_sub { 0x2E20_8400 } else { 0x0E20_8400 })
                | (q << 30)
                | (size << 22);
            base | (rm << 16) | (rn << 5) | rd
        }
        1 => {
            // Bitwise AND/ORR/EOR/BIC/ORN (8b/16b).
            let base = match rng.below(5) {
                0 => 0x0E20_1C00,
                1 => 0x0EA0_1C00,
                2 => 0x2E20_1C00,
                3 => 0x0E60_1C00,
                _ => 0x0EE0_1C00,
            };
            let q = rng.below(2) << 30;
            base | q | (rm << 16) | (rn << 5) | rd
        }
        2 => {
            // MUL/MLA vector (8b/4h/2s)
            let is_mla = rng.chance(1, 2);
            let size = rng.below(3);
            let q = rng.below(2);
            let base = (if is_mla { 0x0E20_9400 } else { 0x0E20_9C00 })
                | (q << 30)
                | (size << 22);
            base | (rm << 16) | (rn << 5) | rd
        }
        3 => {
            // MOVI vectors: 8b/16b or 2s/4s
            let is_4s = rng.chance(1, 2);
            let q = rng.below(2);
            let imm8 = if rng.chance(7, 10) {
                *rng.pick(&[0u32, 1, 0xff, 0x80, 0x7f, 0x55, 0xaa, 0x0f, 0xf0])
            } else {
                rng.below(256)
            };
            let base = if is_4s { 0x0F00_0400 } else { 0x0F00_E400 };
            base | (q << 30)
                | ((imm8 >> 5) << 16)
                | ((imm8 & 0x1f) << 5)
                | rd
        }
        4 => {
            // DUP from general register.
            let esize = match rng.below(4) {
                0 => 8,
                1 => 16,
                2 => 32,
                _ => 64,
            };
            let q = if esize == 64 { 1 } else { rng.below(2) };
            let imm5 = match esize {
                8 => 1,
                16 => 2,
                32 => 4,
                _ => 8,
            };
            let base = 0x0E00_0C00 | (q << 30);
            base | (imm5 << 16) | (reg(rng) << 5) | rd
        }
        5 => {
            // Vector shift by immediate: SHL/USHR/SSHR.
            let kind = rng.below(3);
            let esize = match rng.below(4) {
                0 => 8,
                1 => 16,
                2 => 32,
                _ => 64,
            };
            let q = if esize == 64 { 1 } else { rng.below(2) };
            let shift = match kind {
                0 => rng.below(esize),
                _ => 1 + rng.below(esize),
            };
            let imm7 = match kind {
                0 => esize + shift,       // SHL
                _ => 2 * esize - shift,   // USHR/SSHR
            };
            let base = match kind {
                0 => 0x0F00_5400, // SHL
                1 => 0x2F00_0400, // USHR
                _ => 0x0F00_0400, // SSHR
            };
            base | (q << 30) | ((imm7 & 0x7f) << 16) | (rn << 5) | rd
        }
        6 => {
            // EXT
            let imm4 = rng.below(16);
            0x6E00_0000 | (rm << 16) | (imm4 << 11) | (rn << 5) | rd
        }
        7 => {
            // ZIP/UZP/TRN
            let base = match rng.below(6) {
                0 => 0x0E00_3800, // ZIP1
                1 => 0x0E00_7800, // ZIP2
                2 => 0x0E00_1800, // UZP1
                3 => 0x0E00_5800, // UZP2
                4 => 0x0E00_2800, // TRN1
                _ => 0x0E00_6800, // TRN2
            };
            let size = rng.below(4);
            let q = if size == 3 { 1 } else { rng.below(2) };
            base | (q << 30) | (size << 22) | (rm << 16) | (rn << 5) | rd
        }
        8 => {
            // Vector FP add/sub/mul/div/max/min/etc.
            // Choose single(2s/4s) or double(2d).
            let (q, sz) = if rng.chance(1, 2) {
                (rng.below(2), 0u32)
            } else {
                (1, 1u32)
            };
            let base = match rng.below(8) {
                0 => 0x0E20_D400, // FADD
                1 => 0x0E20_D400 | 0x0080_0000, // FSUB
                2 => 0x2E20_DC00, // FMUL
                3 => 0x2E20_FC00, // FDIV
                4 => 0x0E20_F400, // FMAX
                5 => 0x0E20_F400 | 0x0080_0000, // FMIN
                6 => 0x0E20_C400, // FMAXNM
                _ => 0x0E20_C400 | 0x0080_0000, // FMINNM
            };
            base | (q << 30) | (sz << 22) | (rm << 16) | (rn << 5) | rd
        }
        9 => {
            // Vector FP unary: FNEG/FABS/FSQRT.
            let (q, sz) = if rng.chance(1, 2) {
                (rng.below(2), 0u32)
            } else {
                (1, 1u32)
            };
            let base = match rng.below(3) {
                0 => 0x2EA0_F800, // FNEG
                1 => 0x0EA0_F800, // FABS
                _ => 0x2EA1_F800, // FSQRT
            };
            base | (q << 30) | (sz << 22) | (rn << 5) | rd
        }
        _ => {
            // Same-register / corner NEON add to hit aliasing.
            let size = rng.below(3);
            let q = rng.below(2);
            0x0E20_8400 | (q << 30) | (size << 22) | (rn << 16) | (rn << 5) | rn
        }
    }
}

/// Generate one random instruction of the requested category, possibly mutating
/// `state` to establish required preconditions (scratch base pointers).
pub fn gen_one(rng: &mut Rng, cat: Category, state: &mut State) -> u32 {
    match cat {
        Category::Alu => gen_alu(rng, state),
        Category::Shift => gen_shift(rng, state),
        Category::Bitfield => gen_bitfield(rng, state),
        Category::MulDiv => gen_muldiv(rng, state),
        Category::Csel => gen_csel(rng, state),
        Category::LdSt => {
            let b = 20 + rng.below(9);
            gen_ldst(rng, state, b)
        }
        Category::FpScalar => gen_fp_scalar(rng, state),
        Category::Neon => gen_neon(rng, state),
    }
}

/// Generate `count` random instructions of `cat`. `state` is mutated by the
/// generators and should be used as the initial state for the resulting stream.
pub fn gen_stream(rng: &mut Rng, cat: Category, state: &mut State, count: usize) -> Vec<u32> {
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        if cat == Category::LdSt {
            // Unique base register per instruction (up to 9); LdSt destinations
            // stay in x0..x19 and can never clobber these base pointers.
            let base_reg = 20 + (i as u32 % 9);
            out.push(gen_ldst(rng, state, base_reg));
        } else {
            out.push(gen_one(rng, cat, state));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_immediate_roundtrip_formula() {
        // Check a few encodings against clang-known words.
        // AND x0, x1, #0xff => 0x92401c20
        let (n, immr, imms) = logical_imm_fields(6, 8, 0);
        assert_eq!(
            enc_logical_imm(true, 0, n, immr, imms, 1, 0),
            0x9240_1c20
        );
        // AND x0, x1, #0xff00 => 0x92781c20
        let (n, immr, imms) = logical_imm_fields(6, 8, 8);
        assert_eq!(
            enc_logical_imm(true, 0, n, immr, imms, 1, 0),
            0x9278_1c20
        );
        // AND x0, x1, #0x5555555555555555 => 0x9200f020
        let (n, immr, imms) = logical_imm_fields(1, 1, 0);
        assert_eq!(
            enc_logical_imm(true, 0, n, immr, imms, 1, 0),
            0x9200_f020
        );
        // AND x0, x1, #0x0f0f0f0f0f0f0f0f => 0x9200cc20
        let (n, immr, imms) = logical_imm_fields(3, 4, 0);
        assert_eq!(
            enc_logical_imm(true, 0, n, immr, imms, 1, 0),
            0x9200_cc20
        );
        // AND w0, w1, #0xff => 0x12001c20
        let (n, immr, imms) = logical_imm_fields(5, 8, 0);
        assert_eq!(
            enc_logical_imm(false, 0, n, immr, imms, 1, 0),
            0x1200_1c20
        );
    }

    #[test]
    fn encodings_match_clang_samples() {
        assert_eq!(enc_addsub_imm(true, false, false, false, 0x123, 1, 0), 0x9104_8c20);
        assert_eq!(enc_addsub_imm(false, true, false, true, 0x123, 1, 0), 0x5144_8c20);
        assert_eq!(enc_addsub_imm(false, false, true, false, 7, 1, 0), 0x3100_1c20);
        assert_eq!(enc_addsub_reg(true, false, true, 0, 3, 2, 1, 0), 0xAB02_0c20);
        assert_eq!(enc_addsub_reg(true, true, true, 2, 5, 2, 1, 0), 0xEB82_1420);
        assert_eq!(enc_logical_reg(true, 0, false, 0, 0, 2, 1, 0), 0x8A02_0020);
        assert_eq!(enc_logical_reg(true, 1, false, 1, 4, 2, 1, 0), 0xAA42_1020);
        assert_eq!(enc_logical_reg(true, 0, true, 0, 0, 2, 1, 0), 0x8A22_0020);
        assert_eq!(enc_move_wide(true, 1, 0, 0x1234, 0), 0xD282_4680);
        assert_eq!(enc_move_wide(false, 2, 1, 0x1234, 0), 0x72A2_4680);
        assert_eq!(enc_shift_imm(true, 0, 5, 1, 0), 0xD37B_E820); // LSL x0,x1,#5
        assert_eq!(enc_shift_imm(true, 1, 5, 1, 0), 0xD345_FC20); // LSR x0,x1,#5
        assert_eq!(enc_shift_imm(true, 2, 5, 1, 0), 0x9345_FC20); // ASR x0,x1,#5
        assert_eq!(enc_shift_var(true, 0, 2, 1, 0), 0x9AC2_2020);
        assert_eq!(enc_shift_var(false, 3, 2, 1, 0), 0x1AC2_2C20);
        assert_eq!(enc_extr(true, 2, 7, 1, 0), 0x93C2_1C20);
        assert_eq!(enc_unary(true, UnaryOp::Clz, 1, 0), 0xDAC0_1020);
        assert_eq!(enc_unary(false, UnaryOp::Rev, 1, 0), 0x5AC0_0820);
    }

    #[test]
    fn all_categories_generate_without_panicking() {
        let mut rng = Rng::new(0x1234);
        for cat in ALL_CATEGORIES {
            let mut st = random_state(&mut rng);
            for _ in 0..500 {
                let w = gen_one(&mut rng, cat, &mut st);
                assert_ne!(w, 0, "category {:?} generated zero word", cat);
            }
        }
    }

    #[test]
    fn random_state_is_well_formed() {
        let mut rng = Rng::new(7);
        for _ in 0..100 {
            let s = random_state(&mut rng);
            assert!(s.sp >= STACK_BASE && s.sp + 16 <= STACK_BASE + STACK_SIZE as u64);
            assert_eq!(s.nzcv & !0xF000_0000, 0);
            assert_eq!(s.fpcr & 0x0000_0000_0000_1f00, 0);
            assert_eq!(s.fpsr & !0x0800_009F, 0);
        }
    }
}
