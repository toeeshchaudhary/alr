//! Reference interpreter: executes decoded A64 instructions on a [`Cpu`].
//!
//! Guest memory is identity-mapped into this process, so loads and stores are plain
//! unaligned reads and writes. This is the correctness oracle for the JIT and the way
//! the bridge runs guest code before translation exists.

use crate::cpu::Cpu;
use tachyon_a64::{
    decode, AddrMode, AtomicOp, BarrierKind, BitfieldOp, Cond, Dp1Op, Dp2Op, ExceptionKind,
    ExtendKind, Insn, LogicalOp, MemKind, MemSize, MoveWideOp, RegBranchKind, SelectOp, ShiftKind,
    SysReg,
};

/// Why the interpreter stopped abnormally.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    /// Instruction decoded but its semantics are not implemented yet.
    Unimplemented { word: u32, pc: u64, what: String },
    /// Undefined or reserved encoding.
    Undefined { word: u32, pc: u64 },
    /// BRK / HLT executed.
    Breakpoint { pc: u64, imm: u16 },
}

#[inline(always)]
fn dmask(sf: bool) -> u64 {
    if sf { u64::MAX } else { 0xFFFF_FFFF }
}

/// Add with carry. Returns (result, NZCV in PSTATE bit positions).
#[inline(always)]
pub fn add_with_carry(a: u64, b: u64, cin: u64, sf: bool) -> (u64, u32) {
    if sf {
        let sum = (a as u128) + (b as u128) + (cin as u128);
        let res = sum as u64;
        let n = (res >> 63) as u32;
        let z = (res == 0) as u32;
        let c = ((sum >> 64) != 0) as u32;
        let v = (((!(a ^ b)) & (a ^ res)) >> 63) as u32;
        (res, n << 31 | z << 30 | c << 29 | v << 28)
    } else {
        let a = a & 0xFFFF_FFFF;
        let b = b & 0xFFFF_FFFF;
        let sum = a + b + cin;
        let res = sum & 0xFFFF_FFFF;
        let n = (res >> 31) as u32;
        let z = (res == 0) as u32;
        let c = (sum >> 32) as u32 & 1;
        let v = (((!(a ^ b)) & (a ^ res)) >> 31) as u32 & 1;
        (res, n << 31 | z << 30 | c << 29 | v << 28)
    }
}

#[inline(always)]
pub fn cond_holds(cond: Cond, nzcv: u32) -> bool {
    let n = nzcv >> 31 & 1 != 0;
    let z = nzcv >> 30 & 1 != 0;
    let c = nzcv >> 29 & 1 != 0;
    let v = nzcv >> 28 & 1 != 0;
    match cond {
        Cond::Eq => z,
        Cond::Ne => !z,
        Cond::Cs => c,
        Cond::Cc => !c,
        Cond::Mi => n,
        Cond::Pl => !n,
        Cond::Vs => v,
        Cond::Vc => !v,
        Cond::Hi => c && !z,
        Cond::Ls => !(c && !z),
        Cond::Ge => n == v,
        Cond::Lt => n != v,
        Cond::Gt => !z && n == v,
        Cond::Le => !(!z && n == v),
        Cond::Al | Cond::Nv => true,
    }
}

#[inline(always)]
fn ror(v: u64, amt: u32, size: u32) -> u64 {
    let amt = amt % size;
    let m = if size == 64 { u64::MAX } else { (1u64 << size) - 1 };
    let v = v & m;
    if amt == 0 { v } else { ((v >> amt) | (v << (size - amt))) & m }
}

fn shift_val(v: u64, kind: ShiftKind, amt: u32, sf: bool) -> u64 {
    let size = if sf { 64 } else { 32 };
    let v = v & dmask(sf);
    let amt = amt % size;
    match kind {
        ShiftKind::Lsl => (v << amt) & dmask(sf),
        ShiftKind::Lsr => v >> amt,
        ShiftKind::Asr => {
            if sf { ((v as i64) >> amt) as u64 } else { (((v as u32) as i32) >> amt) as u32 as u64 }
        }
        ShiftKind::Ror => ror(v, amt, size),
    }
}

fn extend_val(v: u64, kind: ExtendKind, shift: u32) -> u64 {
    let e = match kind {
        ExtendKind::Uxtb => v & 0xFF,
        ExtendKind::Uxth => v & 0xFFFF,
        ExtendKind::Uxtw => v & 0xFFFF_FFFF,
        ExtendKind::Uxtx => v,
        ExtendKind::Sxtb => v as u8 as i8 as i64 as u64,
        ExtendKind::Sxth => v as u16 as i16 as i64 as u64,
        ExtendKind::Sxtw => v as u32 as i32 as i64 as u64,
        ExtendKind::Sxtx => v,
    };
    e << shift
}

/// DecodeBitMasks (immediate = false) as used by SBFM/BFM/UBFM. Returns (wmask, tmask).
pub(crate) fn bitfield_masks(sf: bool, n: bool, imms: u32, immr: u32) -> (u64, u64) {
    let datasize = if sf { 64u32 } else { 32 };
    let x = ((n as u32) << 6) | ((!imms) & 0x3F);
    let len = 31 - x.leading_zeros().min(31); // highest set bit of 7-bit value
    let len = if x == 0 { 0 } else { len };
    let levels = (1u32 << len) - 1;
    let s = imms & levels;
    let r = immr & levels;
    let diff = s.wrapping_sub(r);
    let esize = 1u32 << len;
    let d = diff & levels;
    let welem = if s + 1 >= 64 { u64::MAX } else { (1u64 << (s + 1)) - 1 };
    let telem = if d + 1 >= 64 { u64::MAX } else { (1u64 << (d + 1)) - 1 };
    let w = ror(welem, r, esize);
    let rep = |e: u64| -> u64 {
        let mut out = 0u64;
        let mut i = 0;
        while i < datasize {
            out |= e << i;
            i += esize;
        }
        out
    };
    let m = dmask(sf);
    (rep(w) & m, rep(telem) & m)
}

#[inline(always)]
unsafe fn rd<T: Copy>(addr: u64) -> T {
    std::ptr::read_unaligned(addr as *const T)
}
#[inline(always)]
unsafe fn wr<T>(addr: u64, v: T) {
    std::ptr::write_unaligned(addr as *mut T, v)
}

fn size_bytes(s: MemSize) -> u32 {
    match s {
        MemSize::B => 1,
        MemSize::H => 2,
        MemSize::W => 4,
        MemSize::X => 8,
        MemSize::Q => 16,
    }
}

/// Load `size` bytes zero-extended into a u128.
unsafe fn load_raw(addr: u64, size: MemSize) -> u128 {
    match size {
        MemSize::B => rd::<u8>(addr) as u128,
        MemSize::H => rd::<u16>(addr) as u128,
        MemSize::W => rd::<u32>(addr) as u128,
        MemSize::X => rd::<u64>(addr) as u128,
        MemSize::Q => rd::<u128>(addr),
    }
}

unsafe fn store_raw(addr: u64, size: MemSize, v: u128) {
    match size {
        MemSize::B => wr::<u8>(addr, v as u8),
        MemSize::H => wr::<u16>(addr, v as u16),
        MemSize::W => wr::<u32>(addr, v as u32),
        MemSize::X => wr::<u64>(addr, v as u64),
        MemSize::Q => wr::<u128>(addr, v),
    }
}

fn sign_extend(v: u64, size: MemSize) -> u64 {
    match size {
        MemSize::B => v as u8 as i8 as i64 as u64,
        MemSize::H => v as u16 as i16 as i64 as u64,
        MemSize::W => v as u32 as i32 as i64 as u64,
        _ => v,
    }
}

impl Cpu {
    /// Execute one instruction at `self.pc`. Branches update `pc`; everything else advances 4.
    pub fn step(&mut self) -> Result<(), Fault> {
        let pc = self.pc;
        let word = unsafe { rd::<u32>(pc) };
        let insn = decode(word);
        self.exec(insn, word, pc)
    }

    fn unimpl(&self, word: u32, pc: u64, what: &str) -> Fault {
        Fault::Unimplemented { word, pc, what: what.to_string() }
    }

    fn exec(&mut self, insn: Insn, word: u32, pc: u64) -> Result<(), Fault> {
        let mut next = pc.wrapping_add(4);
        match insn {
            Insn::AddSubImm { sf, sub, set_flags, shift12, imm, rn, rd } => {
                let a = self.rsp(rn);
                let b = (imm as u64) << if shift12 { 12 } else { 0 };
                let (res, fl) = if sub {
                    add_with_carry(a, !b, 1, sf)
                } else {
                    add_with_carry(a, b, 0, sf)
                };
                if set_flags {
                    self.nzcv = fl;
                    self.wx(rd, res);
                } else {
                    self.wsp(rd, res & dmask(sf));
                }
            }
            Insn::LogicalImm { sf, opc, imm, rn, rd, .. } => {
                let a = self.rx(rn) & dmask(sf);
                let res = match opc {
                    LogicalOp::And | LogicalOp::Ands => a & imm,
                    LogicalOp::Orr => a | imm,
                    LogicalOp::Eor => a ^ imm,
                } & dmask(sf);
                if opc == LogicalOp::Ands {
                    self.nzcv = logic_flags(res, sf);
                    self.wx(rd, res);
                } else {
                    self.wsp(rd, res);
                }
            }
            Insn::MoveWide { sf, opc, hw, imm16, rd } => {
                let sh = (hw as u32) * 16;
                let v = (imm16 as u64) << sh;
                let res = match opc {
                    MoveWideOp::Movz => v,
                    MoveWideOp::Movn => !v & dmask(sf),
                    MoveWideOp::Movk => (self.rx(rd) & !(0xFFFFu64 << sh)) | v,
                };
                self.wx(rd, res & dmask(sf));
            }
            Insn::Bitfield { sf, opc, n, immr, imms, rn, rd } => {
                let size = if sf { 64 } else { 32 };
                let (wmask, tmask) = bitfield_masks(sf, n, imms as u32, immr as u32);
                let src = self.rx(rn) & dmask(sf);
                let bot_src = ror(src, immr as u32, size);
                let res = match opc {
                    BitfieldOp::Ubfm => bot_src & wmask & tmask,
                    BitfieldOp::Sbfm => {
                        let bit = (src >> imms) & 1;
                        let top = if bit != 0 { dmask(sf) } else { 0 };
                        ((top & !tmask) | (bot_src & wmask & tmask)) & dmask(sf)
                    }
                    BitfieldOp::Bfm => {
                        let dst = self.rx(rd) & dmask(sf);
                        let bot = (dst & !wmask) | (bot_src & wmask);
                        ((dst & !tmask) | (bot & tmask)) & dmask(sf)
                    }
                };
                self.wx(rd, res);
            }
            Insn::Extract { sf, rm, lsb, rn, rd } => {
                let size = if sf { 64u32 } else { 32 };
                let hi = (self.rx(rn) & dmask(sf)) as u128;
                let lo = (self.rx(rm) & dmask(sf)) as u128;
                let cat = (hi << size) | lo;
                let res = ((cat >> lsb) as u64) & dmask(sf);
                self.wx(rd, res);
            }
            Insn::Adr { page, imm, rd } => {
                let base = if page { pc & !0xFFF } else { pc };
                self.wx(rd, base.wrapping_add(imm as u64));
            }
            Insn::LogicalShifted { sf, opc, invert, shift, amount, rm, rn, rd } => {
                let a = self.rx(rn) & dmask(sf);
                let mut b = shift_val(self.rx(rm), shift, amount as u32, sf);
                if invert {
                    b = !b & dmask(sf);
                }
                let res = match opc {
                    LogicalOp::And | LogicalOp::Ands => a & b,
                    LogicalOp::Orr => a | b,
                    LogicalOp::Eor => a ^ b,
                } & dmask(sf);
                if opc == LogicalOp::Ands {
                    self.nzcv = logic_flags(res, sf);
                }
                self.wx(rd, res);
            }
            Insn::AddSubShifted { sf, sub, set_flags, shift, amount, rm, rn, rd } => {
                let a = self.rx(rn);
                let b = shift_val(self.rx(rm), shift, amount as u32, sf);
                let (res, fl) = if sub { add_with_carry(a, !b, 1, sf) } else { add_with_carry(a, b, 0, sf) };
                if set_flags {
                    self.nzcv = fl;
                }
                self.wx(rd, res);
            }
            Insn::AddSubExtended { sf, sub, set_flags, extend, amount, rm, rn, rd } => {
                let a = self.rsp(rn);
                let b = extend_val(self.rx(rm), extend, amount as u32) & dmask(sf);
                let (res, fl) = if sub { add_with_carry(a, !b, 1, sf) } else { add_with_carry(a, b, 0, sf) };
                if set_flags {
                    self.nzcv = fl;
                    self.wx(rd, res);
                } else {
                    self.wsp(rd, res & dmask(sf));
                }
            }
            Insn::AddSubCarry { sf, sub, set_flags, rm, rn, rd } => {
                let a = self.rx(rn);
                let b = self.rx(rm);
                let c = ((self.nzcv >> 29) & 1) as u64;
                let (res, fl) = if sub { add_with_carry(a, !b, c, sf) } else { add_with_carry(a, b, c, sf) };
                if set_flags {
                    self.nzcv = fl;
                }
                self.wx(rd, res);
            }
            Insn::CondCompare { sf, sub, is_imm, imm5, rm, cond, nzcv, rn } => {
                if cond_holds(cond, self.nzcv) {
                    let a = self.rx(rn);
                    let b = if is_imm { imm5 as u64 } else { self.rx(rm) };
                    let (_, fl) = if sub { add_with_carry(a, !b, 1, sf) } else { add_with_carry(a, b, 0, sf) };
                    self.nzcv = fl;
                } else {
                    self.nzcv = (nzcv as u32 & 0xF) << 28;
                }
            }
            Insn::CondSelect { sf, op, cond, rm, rn, rd } => {
                let a = self.rx(rn);
                let b = self.rx(rm);
                let res = if cond_holds(cond, self.nzcv) {
                    a
                } else {
                    match op {
                        SelectOp::Csel => b,
                        SelectOp::Csinc => b.wrapping_add(1),
                        SelectOp::Csinv => !b,
                        SelectOp::Csneg => b.wrapping_neg(),
                    }
                };
                self.wx(rd, res & dmask(sf));
            }
            Insn::DataProc2Src { sf, op, rm, rn, rd } => {
                let a = self.rx(rn) & dmask(sf);
                let b = self.rx(rm) & dmask(sf);
                let size = if sf { 64u32 } else { 32 };
                let res = match op {
                    Dp2Op::Udiv => if b == 0 { 0 } else { a / b },
                    Dp2Op::Sdiv => {
                        if b == 0 {
                            0
                        } else if sf {
                            (a as i64).wrapping_div(b as i64) as u64
                        } else {
                            ((a as u32 as i32).wrapping_div(b as u32 as i32)) as u32 as u64
                        }
                    }
                    Dp2Op::Lslv => shift_val(a, ShiftKind::Lsl, (b % size as u64) as u32, sf),
                    Dp2Op::Lsrv => shift_val(a, ShiftKind::Lsr, (b % size as u64) as u32, sf),
                    Dp2Op::Asrv => shift_val(a, ShiftKind::Asr, (b % size as u64) as u32, sf),
                    Dp2Op::Rorv => shift_val(a, ShiftKind::Ror, (b % size as u64) as u32, sf),
                    // CRC32/CRC32C: accumulator is Wn, data is the low 1/2/4/8 bytes of Rm. No pre/post inversion.
                    Dp2Op::Crc32b | Dp2Op::Crc32h | Dp2Op::Crc32w | Dp2Op::Crc32x
                    | Dp2Op::Crc32cb | Dp2Op::Crc32ch | Dp2Op::Crc32cw | Dp2Op::Crc32cx => {
                        let (nbytes, poly) = match op {
                            Dp2Op::Crc32b => (1, 0xEDB8_8320u32),
                            Dp2Op::Crc32h => (2, 0xEDB8_8320),
                            Dp2Op::Crc32w => (4, 0xEDB8_8320),
                            Dp2Op::Crc32x => (8, 0xEDB8_8320),
                            Dp2Op::Crc32cb => (1, 0x82F6_3B78),
                            Dp2Op::Crc32ch => (2, 0x82F6_3B78),
                            Dp2Op::Crc32cw => (4, 0x82F6_3B78),
                            _ => (8, 0x82F6_3B78),
                        };
                        let mut c = a as u32;
                        for i in 0..nbytes {
                            c ^= ((b >> (8 * i)) & 0xFF) as u32;
                            for _ in 0..8 {
                                c = if c & 1 != 0 { (c >> 1) ^ poly } else { c >> 1 };
                            }
                        }
                        c as u64
                    }
                };
                self.wx(rd, res & dmask(sf));
            }
            Insn::DataProc1Src { sf, op, rn, rd } => {
                let a = self.rx(rn) & dmask(sf);
                let res = match op {
                    Dp1Op::Rbit => if sf { a.reverse_bits() } else { (a as u32).reverse_bits() as u64 },
                    Dp1Op::Rev16 => {
                        let mut r = 0u64;
                        let n = if sf { 4 } else { 2 };
                        for i in 0..n {
                            let h = ((a >> (16 * i)) & 0xFFFF) as u16;
                            r |= (h.swap_bytes() as u64) << (16 * i);
                        }
                        r
                    }
                    Dp1Op::Rev32 => {
                        if sf {
                            let lo = (a as u32).swap_bytes() as u64;
                            let hi = ((a >> 32) as u32).swap_bytes() as u64;
                            lo | (hi << 32)
                        } else {
                            (a as u32).swap_bytes() as u64
                        }
                    }
                    Dp1Op::Rev64 => a.swap_bytes(),
                    Dp1Op::Clz => if sf { a.leading_zeros() as u64 } else { (a as u32).leading_zeros() as u64 },
                    Dp1Op::Cls => {
                        if sf {
                            ((a ^ (((a as i64) >> 1) as u64)).leading_zeros() as u64) - 1
                        } else {
                            let x = a as u32;
                            ((x ^ (((x as i32) >> 1) as u32)).leading_zeros() as u64) - 1
                        }
                    }
                };
                self.wx(rd, res & dmask(sf));
            }
            Insn::Madd { sf, sub, rm, ra, rn, rd } => {
                let p = self.rx(rn).wrapping_mul(self.rx(rm));
                let a = self.rx(ra);
                let res = if sub { a.wrapping_sub(p) } else { a.wrapping_add(p) };
                self.wx(rd, res & dmask(sf));
            }
            Insn::MaddLong { sub, signed, rm, ra, rn, rd } => {
                let (a, b) = (self.rx(rn), self.rx(rm));
                let p = if signed {
                    (a as u32 as i32 as i64).wrapping_mul(b as u32 as i32 as i64) as u64
                } else {
                    (a as u32 as u64).wrapping_mul(b as u32 as u64)
                };
                let acc = self.rx(ra);
                self.wx(rd, if sub { acc.wrapping_sub(p) } else { acc.wrapping_add(p) });
            }
            Insn::MulHi { signed, rm, rn, rd } => {
                let (a, b) = (self.rx(rn), self.rx(rm));
                let hi = if signed {
                    (((a as i64 as i128) * (b as i64 as i128)) >> 64) as u64
                } else {
                    (((a as u128) * (b as u128)) >> 64) as u64
                };
                self.wx(rd, hi);
            }
            Insn::Branch { link, offset } => {
                if link {
                    self.x[30] = pc.wrapping_add(4);
                }
                next = pc.wrapping_add(offset as i64 as u64);
            }
            Insn::BranchCond { cond, offset } => {
                if cond_holds(cond, self.nzcv) {
                    next = pc.wrapping_add(offset as i64 as u64);
                }
            }
            Insn::CompareBranch { nz, sf, rt, offset } => {
                let v = self.rx(rt) & dmask(sf);
                if (v != 0) == nz {
                    next = pc.wrapping_add(offset as i64 as u64);
                }
            }
            Insn::TestBranch { nz, bit, rt, offset } => {
                let b = (self.rx(rt) >> bit) & 1;
                if (b != 0) == nz {
                    next = pc.wrapping_add(offset as i64 as u64);
                }
            }
            Insn::BranchReg { kind, rn } => {
                let target = self.rx(rn);
                if kind == RegBranchKind::Blr {
                    self.x[30] = pc.wrapping_add(4);
                }
                next = target;
            }
            Insn::LoadStoreImm { fp, size, kind, mode, offset, rn, rt } => {
                let base = self.rsp(rn);
                let off = offset as i64 as u64;
                let (addr, wb) = match mode {
                    AddrMode::PreIndex => (base.wrapping_add(off), Some(base.wrapping_add(off))),
                    AddrMode::PostIndex => (base, Some(base.wrapping_add(off))),
                    _ => (base.wrapping_add(off), None),
                };
                self.mem_xfer(fp, size, kind, addr, rt, word, pc)?;
                if let Some(w) = wb {
                    self.wsp(rn, w);
                }
            }
            Insn::LoadStoreReg { fp, size, kind, rm, extend, shift, rn, rt } => {
                let base = self.rsp(rn);
                let idx = extend_val(self.rx(rm), extend, shift as u32);
                let addr = base.wrapping_add(idx);
                self.mem_xfer(fp, size, kind, addr, rt, word, pc)?;
            }
            Insn::LoadStoreLiteral { fp, size, kind, offset, rt } => {
                let addr = pc.wrapping_add(offset as i64 as u64);
                self.mem_xfer(fp, size, kind, addr, rt, word, pc)?;
            }
            Insn::LoadStorePair { fp, size, load, signed, mode, offset, rt, rt2, rn } => {
                let base = self.rsp(rn);
                let off = offset as i64 as u64;
                let (addr, wb) = match mode {
                    AddrMode::PreIndex => (base.wrapping_add(off), Some(base.wrapping_add(off))),
                    AddrMode::PostIndex => (base, Some(base.wrapping_add(off))),
                    _ => (base.wrapping_add(off), None),
                };
                let sz = size_bytes(size) as u64;
                unsafe {
                    if load {
                        let a = load_raw(addr, size);
                        let b = load_raw(addr + sz, size);
                        if fp {
                            self.v[rt as usize] = a;
                            self.v[rt2 as usize] = b;
                        } else if signed {
                            self.wx(rt, sign_extend(a as u64, size));
                            self.wx(rt2, sign_extend(b as u64, size));
                        } else {
                            self.wx(rt, a as u64);
                            self.wx(rt2, b as u64);
                        }
                    } else {
                        let (a, b) = if fp {
                            (self.v[rt as usize], self.v[rt2 as usize])
                        } else {
                            (self.rx(rt) as u128, self.rx(rt2) as u128)
                        };
                        store_raw(addr, size, a);
                        store_raw(addr + sz, size, b);
                    }
                }
                if let Some(w) = wb {
                    self.wsp(rn, w);
                }
            }
            Insn::LoadStoreAcquireRelease { size, load, rt, rn, .. } => {
                let addr = self.rsp(rn);
                unsafe {
                    if load {
                        self.wx(rt, load_raw(addr, size) as u64);
                    } else {
                        store_raw(addr, size, self.rx(rt) as u128);
                    }
                }
            }
            Insn::LoadStoreExclusive { size, load, pair, rs, rt2, rn, rt, .. } => {
                let addr = self.rsp(rn);
                let sz = size_bytes(size) as u8;
                unsafe {
                    if load {
                        if pair {
                            let a = load_raw(addr, size);
                            let b = load_raw(addr + sz as u64, size);
                            self.wx(rt, a as u64);
                            self.wx(rt2, b as u64);
                            self.excl_arm(addr, sz * 2, a | (b << (8 * sz as u32)));
                        } else {
                            let v = load_raw(addr, size);
                            self.wx(rt, v as u64);
                            self.excl_arm(addr, sz, v);
                        }
                    } else {
                        // Store-exclusive succeeds only if the monitor is armed for this
                        // address and memory still holds the value the load observed.
                        let ok = match self.excl_take() {
                            Some((a, s, old)) if a == addr && !pair && s == sz => {
                                let new = self.rx(rt) as u128 & mask_of(sz);
                                cas_raw(addr, sz, old & mask_of(sz), new)
                            }
                            Some((a, s, old)) if a == addr && pair && s == sz * 2 => {
                                let new_lo = self.rx(rt) as u128 & mask_of(sz);
                                let new_hi = self.rx(rt2) as u128 & mask_of(sz);
                                if sz == 8 {
                                    let old = (old as u64, (old >> 64) as u64);
                                    cmpxchg16b(addr, old, (new_lo as u64, new_hi as u64)) == old
                                } else {
                                    cas_raw(addr, sz * 2, old, new_lo | (new_hi << (8 * sz as u32)))
                                }
                            }
                            _ => false,
                        };
                        self.wx(rs, if ok { 0 } else { 1 });
                    }
                }
            }
            Insn::AtomicMem { size, op, rs, rn, rt, .. } => {
                let addr = self.rsp(rn);
                let sz = size_bytes(size) as u8;
                let m = mask_of(sz);
                let operand = (self.rx(rs) as u128) & m;
                unsafe {
                    loop {
                        let old = load_raw(addr, size);
                        let new = match op {
                            AtomicOp::Ldadd => old.wrapping_add(operand) & m,
                            AtomicOp::Ldclr => old & !operand & m,
                            AtomicOp::Ldeor => old ^ operand,
                            AtomicOp::Ldset => old | operand,
                            AtomicOp::Swp => operand,
                            AtomicOp::Ldsmax | AtomicOp::Ldsmin => {
                                let (a, b) = (sext(old, sz), sext(operand, sz));
                                (if (op == AtomicOp::Ldsmax) == (a > b) { old } else { operand }) & m
                            }
                            AtomicOp::Ldumax => old.max(operand),
                            AtomicOp::Ldumin => old.min(operand),
                        };
                        if cas_raw(addr, sz, old, new) {
                            self.wx(rt, old as u64);
                            break;
                        }
                    }
                }
            }
            Insn::Cas { size, rs, rn, rt, .. } => {
                let addr = self.rsp(rn);
                let sz = size_bytes(size) as u8;
                let m = mask_of(sz);
                let expected = (self.rx(rs) as u128) & m;
                let new = (self.rx(rt) as u128) & m;
                let old = unsafe {
                    loop {
                        let cur = load_raw(addr, size);
                        if cur != expected {
                            // x86 CAS failure would give the same value; a plain load is a fine observation.
                            break cur;
                        }
                        if cas_raw(addr, sz, expected, new) {
                            break cur;
                        }
                    }
                };
                self.wx(rs, old as u64);
            }
            Insn::Casp { size, rs, rn, rt, .. } => {
                let addr = self.rsp(rn);
                if size == MemSize::W {
                    // Two 32-bit registers form one naturally aligned 64-bit word (Rs low, Rs+1 high).
                    let exp = (self.rx(rs) & 0xFFFF_FFFF) | (self.rx(rs + 1 & 31) & 0xFFFF_FFFF) << 32;
                    let new = (self.rx(rt) & 0xFFFF_FFFF) | (self.rx(rt + 1 & 31) & 0xFFFF_FFFF) << 32;
                    let old = unsafe {
                        loop {
                            let cur = rd::<u64>(addr);
                            if cur != exp || cas_raw(addr, 8, exp as u128, new as u128) {
                                break cur;
                            }
                        }
                    };
                    self.wx(rs, old & 0xFFFF_FFFF);
                    self.wx(rs + 1 & 31, old >> 32);
                } else {
                    let exp = (self.rx(rs), self.rx(rs + 1 & 31));
                    let new = (self.rx(rt), self.rx(rt + 1 & 31));
                    let old = unsafe { cmpxchg16b(addr, exp, new) };
                    self.wx(rs, old.0);
                    self.wx(rs + 1 & 31, old.1);
                }
            }
            Insn::Ldapr { size, rt, rn } => {
                // x86 loads are already acquire-ordered.
                let addr = self.rsp(rn);
                let v = unsafe { load_raw(addr, size) } as u64;
                self.wx(rt, v);
            }
            Insn::Mrs { sysreg, rt } => {
                let v = self.read_sysreg(sysreg).ok_or_else(|| self.unimpl(word, pc, "mrs"))?;
                self.wx(rt, v);
            }
            Insn::MsrReg { sysreg, rt } => {
                let v = self.rx(rt);
                if sysreg == SysReg::NZCV {
                    self.nzcv = (v as u32) & 0xF000_0000;
                } else if sysreg == SysReg::FPCR {
                    self.fpcr = v & 0xFFFF_FFFF;
                } else if sysreg == SysReg::FPSR {
                    self.fpsr = v & 0xFFFF_FFFF;
                } else if sysreg == SysReg::TPIDR_EL0 {
                    self.tpidr_el0 = v;
                } else {
                    return Err(self.unimpl(word, pc, "msr"));
                }
            }
            Insn::Sys { op1: 3, crn: 7, crm: 5, op2: 1, rt } => {
                // IC IVAU: this line of guest code was (re)written. Loaders do this for every line of
                // code they unpack, millions of them, none of it translated yet.
                let addr = self.rx(rt);
                crate::jit::invalidate_line(self, addr);
            }
            Insn::Sys { crn: 7, crm: 5, .. } => {
                crate::jit::invalidate_code();
                self.flush_jit = true;
            }
            Insn::MsrImm { .. } | Insn::Sys { .. } | Insn::Hints { .. } => {}
            Insn::Barrier { kind, .. } => {
                if kind == BarrierKind::Clrex {
                    self.excl_clear();
                }
                // x86 TSO already orders everything except store->load; DMB/DSB need a fence.
                std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
            }
            Insn::Exception { kind, imm } => match kind {
                ExceptionKind::Svc => {
                    match crate::syscalls::svc(self) {
                        crate::syscalls::SvcOutcome::Continue => {}
                        crate::syscalls::SvcOutcome::Exit(code) => {
                            self.exit = Some(code);
                        }
                    }
                }
                _ => return Err(Fault::Breakpoint { pc, imm }),
            },
            Insn::Undefined(w) => return Err(Fault::Undefined { word: w, pc }),
            other => {
                // Extension modules handle FP and Advanced SIMD; each returns Ok(true) if it
                // executed the instruction (never a branch, so pc simply advances).
                if crate::fpu::exec(self, &other, word, pc)? {
                } else if crate::simd_a::exec(self, &other, word, pc)? {
                } else if crate::simd_b::exec(self, &other, word, pc)? {
                } else {
                    return Err(self.unimpl(word, pc, &format!("{}", other)));
                }
            }
        }
        self.pc = next;
        Ok(())
    }

    /// Shared single-register load/store.
    fn mem_xfer(&mut self, fp: bool, size: MemSize, kind: MemKind, addr: u64, rt: u8, word: u32, pc: u64) -> Result<(), Fault> {
        unsafe {
            match kind {
                MemKind::Prefetch => {}
                MemKind::Store => {
                    let v = if fp { self.v[rt as usize] } else { self.rx(rt) as u128 };
                    store_raw(addr, size, v);
                }
                MemKind::Load => {
                    let v = load_raw(addr, size);
                    if fp {
                        self.v[rt as usize] = v;
                    } else {
                        self.wx(rt, v as u64);
                    }
                }
                MemKind::LoadS32 => {
                    let v = sign_extend(load_raw(addr, size) as u64, size) & 0xFFFF_FFFF;
                    self.wx(rt, v);
                }
                MemKind::LoadS64 => {
                    let v = sign_extend(load_raw(addr, size) as u64, size);
                    self.wx(rt, v);
                }
            }
        }
        let _ = (word, pc);
        Ok(())
    }

    fn read_sysreg(&self, r: SysReg) -> Option<u64> {
        Some(if r == SysReg::NZCV {
            self.nzcv as u64
        } else if r == SysReg::FPCR {
            self.fpcr
        } else if r == SysReg::FPSR {
            self.fpsr
        } else if r == SysReg::TPIDR_EL0 {
            self.tpidr_el0
        } else if r == SysReg::CNTVCT_EL0 {
            let mut ts = [0i64; 2];
            tachyon_sys::translate_and_call(113, [1, ts.as_mut_ptr() as u64, 0, 0, 0, 0]); // clock_gettime(MONOTONIC)
            (ts[0] as u64).wrapping_mul(1_000_000_000).wrapping_add(ts[1] as u64)
        } else if r == SysReg::new(3, 3, 14, 0, 0) {
            1_000_000_000 // CNTFRQ_EL0
        } else if r == SysReg::new(3, 3, 0, 0, 7) {
            0x10 // DCZID_EL0: DC ZVA prohibited
        } else if r == SysReg::new(3, 3, 0, 0, 1) {
            // CTR_EL0: 64-byte I and D lines, CWG/ERG 16 words, DIC/IDC clear. __clear_cache steps by these.
            0x8444_C004
        } else if r == SysReg::new(3, 0, 0, 0, 0) {
            0x414F_D0B1 // MIDR_EL1: Arm Cortex-A76 r4p1
        } else if r == SysReg::new(3, 0, 0, 0, 5) {
            0x8000_0000 // MPIDR_EL1
        } else if r == SysReg::new(3, 0, 0, 0, 6) {
            0 // REVIDR_EL1
        } else if r == SysReg::new(3, 0, 0, 4, 0) {
            0x11 // ID_AA64PFR0_EL1: EL0/EL1 AArch64-only, FP and AdvSIMD implemented
        } else if r == SysReg::new(3, 0, 0, 6, 0) {
            // ID_AA64ISAR0_EL1: exactly what getauxval reports: AES+PMULL, SHA1, SHA2, CRC32, LSE, RDM, DP.
            0x1000_1021_1120
        } else if r == SysReg::new(3, 0, 0, 4, 1) || r == SysReg::new(3, 0, 0, 6, 1) || r == SysReg::new(3, 0, 0, 6, 2) {
            0 // ID_AA64PFR1/ISAR1/ISAR2: no optional features advertised
        } else {
            return None;
        })
    }

    /// Run until `pc == stop_pc` (exclusive).
    pub fn run_until(&mut self, stop_pc: u64) -> Result<(), Fault> {
        while self.pc != stop_pc && self.exit.is_none() {
            self.step()?;
        }
        Ok(())
    }
}

fn logic_flags(res: u64, sf: bool) -> u32 {
    let n = if sf { (res >> 63) as u32 } else { (res >> 31) as u32 & 1 };
    let z = (res & dmask(sf) == 0) as u32;
    n << 31 | z << 30
}

fn mask_of(sz: u8) -> u128 {
    if sz >= 16 { u128::MAX } else { (1u128 << (8 * sz as u32)) - 1 }
}

fn sext(v: u128, sz: u8) -> i128 {
    let bits = 8 * sz as u32;
    ((v << (128 - bits)) as i128) >> (128 - bits)
}

/// 16-byte compare-and-swap (`lock cmpxchg16b`): returns the value observed at `addr`
/// (equal to `expected` iff the swap happened). `addr` must be 16-byte aligned.
unsafe fn cmpxchg16b(addr: u64, expected: (u64, u64), new: (u64, u64)) -> (u64, u64) {
    let (mut lo, mut hi) = expected;
    // rbx is reserved by LLVM: swap the new low half in and out around the instruction. Fixed
    // registers for the operands, because the `reg` class could pick rbx itself.
    std::arch::asm!(
        "xchg rsi, rbx",
        "lock cmpxchg16b [rdi]",
        "mov rbx, rsi",
        in("rdi") addr,
        inout("rsi") new.0 => _,
        in("rcx") new.1,
        inout("rax") lo,
        inout("rdx") hi,
        options(nostack),
    );
    (lo, hi)
}

/// Atomic compare-and-swap of 1/2/4/8 bytes at `addr`.
unsafe fn cas_raw(addr: u64, sz: u8, old: u128, new: u128) -> bool {
    use std::sync::atomic::*;
    match sz {
        1 => (*(addr as *const AtomicU8)).compare_exchange(old as u8, new as u8, Ordering::SeqCst, Ordering::SeqCst).is_ok(),
        2 => (*(addr as *const AtomicU16)).compare_exchange(old as u16, new as u16, Ordering::SeqCst, Ordering::SeqCst).is_ok(),
        4 => (*(addr as *const AtomicU32)).compare_exchange(old as u32, new as u32, Ordering::SeqCst, Ordering::SeqCst).is_ok(),
        8 => (*(addr as *const AtomicU64)).compare_exchange(old as u64, new as u64, Ordering::SeqCst, Ordering::SeqCst).is_ok(),
        _ => false,
    }
}
