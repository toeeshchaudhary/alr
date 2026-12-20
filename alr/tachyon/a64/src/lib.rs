//! # tachyon-a64
//!
//! AArch64 (A64, ARMv8.0–8.2) instruction representation and decoder for
//! TACHYON, ALR's AArch64 → x86-64 binary translator.
//!
//! The crate is `std`-only, allocation-free, and designed for a hot decode
//! path: [`decode`] is a pure function returning a compact `Copy` [`Insn`]
//! enum with no heap data.
//!
//! ```
//! use tachyon_a64::{decode, Insn, Dp2Op};
//! // 0x9AC20800: udiv x0, x0, x2
//! match decode(0x9AC20800) {
//!     Insn::DataProc2Src { sf: true, op: Dp2Op::Udiv, rd: 0, rn: 0, rm: 2 } => {}
//!     other => panic!("unexpected: {other:?}"),
//! }
//! ```
//!
//! ## Conventions
//!
//! * Registers are stored as raw 5-bit numbers (`u8`, 0..=31). Whether 31
//!   means `XZR`/`WZR` or `SP` is determined by the instruction class (the
//!   variant documentation says which). Register 31 is `SP` for:
//!   `ADD/SUB (immediate)`, `AND/ORR/EOR/ANDS (immediate)`, and the base
//!   register `Rn` of every load/store form.
//! * `sf` = 1 means 64-bit (`X`), `sf` = 0 means 32-bit (`W`).
//! * All immediates in memory operands are **byte offsets** (already scaled)
//!   and signed (`i32`). Branch offsets are signed byte offsets relative to
//!   the branch instruction's own address (`i32`, always a multiple of 4).
//! * Logical immediates are fully decoded by [`decode_logical_imm`]; raw
//!   `N`/`immr`/`imms` encoding is available via [`logical_imm_raw`].
//! * Encodings that are unallocated or not yet implemented decode to
//!   [`Insn::Undefined`] carrying the raw instruction word. `decode` never
//!   panics for any `u32`.
//! * Aliases are decoded to their canonical underlying instruction (e.g.
//!   `MOV Xd, Xm` → `LogicalShifted`, `MUL` → `Madd` with `ra = 31`,
//!   `LSLV` is its own form). The [`Display`](std::fmt::Display) impl prints
//!   the preferred alias where useful.
//!
//! ## Coverage
//!
//! Base integer ISA, branches, PC-relative addressing, all load/store forms
//! (pairs, pre/post-index, register-offset, literal, exclusives, acquire /
//! release, LSE atomics), system instructions (MRS/MSR, SYS, barriers, hints,
//! exceptions), scalar FP, the common Advanced SIMD (NEON) set (including
//! by-element and FP16 forms), AES/SHA1/SHA256/PMULL crypto, ARMv8.2 crypto
//! (`SHA512`, `SHA3`/`EOR3`/`RAX1`/`XAR`/`BCAX`, `SM3`, `SM4`), dot-product,
//! and CRC32. See `REPORT.md` for the exact list and known gaps.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
#![allow(clippy::too_many_arguments)]

extern crate alloc;

mod bitmask;
mod disasm;
mod fp;
mod int;
mod mem;
mod simd;

pub use bitmask::{decode_logical_imm, logical_imm_raw};

use core::fmt;

/// A raw AArch64 register number, 0..=31.
///
/// Register 31 is context dependent: it is `XZR`/`WZR` for most data
/// processing operands and `SP` for some instructions (documented per
/// variant).
pub type Reg = u8;

/// `SP` / zero-register number (`31`).
pub const REG31: Reg = 31;
/// The link register (`30`).
pub const LR: Reg = 30;

// ---------------------------------------------------------------------------
// Small operand enums
// ---------------------------------------------------------------------------

/// Condition code (the 4-bit `cond` field).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[repr(u8)]
pub enum Cond {
    Eq = 0,
    Ne = 1,
    Cs = 2,
    Cc = 3,
    Mi = 4,
    Pl = 5,
    Vs = 6,
    Vc = 7,
    Hi = 8,
    Ls = 9,
    Ge = 10,
    Lt = 11,
    Gt = 12,
    Le = 13,
    Al = 14,
    Nv = 15,
}

impl Cond {
    /// Decode the 4-bit condition field.
    #[inline]
    pub const fn from_bits(b: u8) -> Cond {
        match b & 0xf {
            0 => Cond::Eq,
            1 => Cond::Ne,
            2 => Cond::Cs,
            3 => Cond::Cc,
            4 => Cond::Mi,
            5 => Cond::Pl,
            6 => Cond::Vs,
            7 => Cond::Vc,
            8 => Cond::Hi,
            9 => Cond::Ls,
            10 => Cond::Ge,
            11 => Cond::Lt,
            12 => Cond::Gt,
            13 => Cond::Le,
            14 => Cond::Al,
            _ => Cond::Nv,
        }
    }

    /// The 4-bit encoding of this condition.
    #[inline]
    pub const fn to_bits(self) -> u8 {
        self as u8
    }

    /// Lower-case condition suffix as used in mnemonics (`eq`, `ne`, ...).
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            Cond::Eq => "eq",
            Cond::Ne => "ne",
            Cond::Cs => "cs",
            Cond::Cc => "cc",
            Cond::Mi => "mi",
            Cond::Pl => "pl",
            Cond::Vs => "vs",
            Cond::Vc => "vc",
            Cond::Hi => "hi",
            Cond::Ls => "ls",
            Cond::Ge => "ge",
            Cond::Lt => "lt",
            Cond::Gt => "gt",
            Cond::Le => "le",
            Cond::Al => "al",
            Cond::Nv => "nv",
        }
    }

    /// True if this is the "always" condition (`al` or `nv`): the instruction
    /// is effectively unconditional.
    #[inline]
    pub const fn is_always(self) -> bool {
        matches!(self, Cond::Al | Cond::Nv)
    }
}

/// Shift kind for the 2-bit `shift`/`type` field.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[repr(u8)]
pub enum ShiftKind {
    Lsl = 0,
    Lsr = 1,
    Asr = 2,
    Ror = 3,
}

impl ShiftKind {
    #[inline]
    pub const fn from_bits(b: u8) -> ShiftKind {
        match b & 3 {
            0 => ShiftKind::Lsl,
            1 => ShiftKind::Lsr,
            2 => ShiftKind::Asr,
            _ => ShiftKind::Ror,
        }
    }
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            ShiftKind::Lsl => "lsl",
            ShiftKind::Lsr => "lsr",
            ShiftKind::Asr => "asr",
            ShiftKind::Ror => "ror",
        }
    }
}

/// Extended-register option (the 3-bit `option` field).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[repr(u8)]
pub enum ExtendKind {
    Uxtb = 0,
    Uxth = 1,
    Uxtw = 2,
    Uxtx = 3,
    Sxtb = 4,
    Sxth = 5,
    Sxtw = 6,
    Sxtx = 7,
}

impl ExtendKind {
    #[inline]
    pub const fn from_bits(b: u8) -> ExtendKind {
        match b & 7 {
            0 => ExtendKind::Uxtb,
            1 => ExtendKind::Uxth,
            2 => ExtendKind::Uxtw,
            3 => ExtendKind::Uxtx,
            4 => ExtendKind::Sxtb,
            5 => ExtendKind::Sxth,
            6 => ExtendKind::Sxtw,
            _ => ExtendKind::Sxtx,
        }
    }
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            ExtendKind::Uxtb => "uxtb",
            ExtendKind::Uxth => "uxth",
            ExtendKind::Uxtw => "uxtw",
            ExtendKind::Uxtx => "uxtx",
            ExtendKind::Sxtb => "sxtb",
            ExtendKind::Sxth => "sxth",
            ExtendKind::Sxtw => "sxtw",
            ExtendKind::Sxtx => "sxtx",
        }
    }
    /// True if the source register is treated as 32-bit (`W`).
    #[inline]
    pub const fn is_32bit_source(self) -> bool {
        matches!(self, ExtendKind::Uxtw | ExtendKind::Sxtw)
    }
}

/// Memory access width for loads/stores.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum MemSize {
    /// 8-bit (`B`).
    B,
    /// 16-bit (`H`).
    H,
    /// 32-bit (`W`/`S`).
    W,
    /// 64-bit (`X`/`D`).
    X,
    /// 128-bit (`Q`).
    Q,
}

impl MemSize {
    /// Size in bytes.
    #[inline]
    pub const fn bytes(self) -> u32 {
        match self {
            MemSize::B => 1,
            MemSize::H => 2,
            MemSize::W => 4,
            MemSize::X => 8,
            MemSize::Q => 16,
        }
    }
    /// log2 of the access size: 0, 1, 2, 3, 4.
    #[inline]
    pub const fn log2(self) -> u8 {
        match self {
            MemSize::B => 0,
            MemSize::H => 1,
            MemSize::W => 2,
            MemSize::X => 3,
            MemSize::Q => 4,
        }
    }
    /// Decode from a 2-bit size field (0=B,1=H,2=W,3=X).
    #[inline]
    pub const fn from_size2(s: u8) -> MemSize {
        match s & 3 {
            0 => MemSize::B,
            1 => MemSize::H,
            2 => MemSize::W,
            _ => MemSize::X,
        }
    }
}

/// What a single-register load/store does.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum MemKind {
    /// Store general-purpose/FP register (`STR*`).
    Store,
    /// Zero-extending load (`LDR*`).
    Load,
    /// Sign-extending load into a 32-bit destination (`LDRSB W`, `LDRSH W`).
    LoadS32,
    /// Sign-extending load into a 64-bit destination (`LDRSB X`, `LDRSH X`,
    /// `LDRSW`).
    LoadS64,
    /// Prefetch (`PRFM`). `rt` holds the 5-bit prefetch operation.
    Prefetch,
}

/// Addressing mode for loads/stores.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum AddrMode {
    /// `[Xn, #imm]` — for loads/stores this is the scaled unsigned-immediate
    /// form; for pairs it is the plain signed offset form.
    Offset,
    /// `[Xn, #imm]!`
    PreIndex,
    /// `[Xn], #imm`
    PostIndex,
    /// `[Xn, #simm9]` with no writeback (`LDUR`/`STUR`).
    Unscaled,
    /// `LDNP`/`STNP` (pair with non-temporal hint).
    NonTemporal,
    /// `LDTR`/`STTR` (unprivileged, no writeback).
    Unprivileged,
}

/// Logical operation selector (`opc` field of logical immediate / shifted
/// register forms).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum LogicalOp {
    And,
    Orr,
    Eor,
    Ands,
}

impl LogicalOp {
    #[inline]
    pub const fn from_bits(b: u8) -> LogicalOp {
        match b & 3 {
            0 => LogicalOp::And,
            1 => LogicalOp::Orr,
            2 => LogicalOp::Eor,
            _ => LogicalOp::Ands,
        }
    }
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            LogicalOp::And => "and",
            LogicalOp::Orr => "orr",
            LogicalOp::Eor => "eor",
            LogicalOp::Ands => "ands",
        }
    }
}

/// Conditional-select opcode (`CSEL`/`CSINC`/`CSINV`/`CSNEG`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum SelectOp {
    Csel,
    Csinc,
    Csinv,
    Csneg,
}

impl SelectOp {
    /// Decode from the two `op`/`o2` bits: bit1 = op, bit0 = o2.
    #[inline]
    pub const fn from_bits(op: u8, o2: bool) -> SelectOp {
        match ((op & 1) != 0, o2) {
            (false, false) => SelectOp::Csel,
            (false, true) => SelectOp::Csinc,
            (true, false) => SelectOp::Csinv,
            (true, true) => SelectOp::Csneg,
        }
    }
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            SelectOp::Csel => "csel",
            SelectOp::Csinc => "csinc",
            SelectOp::Csinv => "csinv",
            SelectOp::Csneg => "csneg",
        }
    }
}

/// Data-processing (2 source) opcode, including CRC32.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Dp2Op {
    Udiv,
    Sdiv,
    Lslv,
    Lsrv,
    Asrv,
    Rorv,
    /// `CRC32B` (8-bit).
    Crc32b,
    /// `CRC32H` (16-bit).
    Crc32h,
    /// `CRC32W` (32-bit).
    Crc32w,
    /// `CRC32X` (64-bit).
    Crc32x,
    /// `CRC32CB` (8-bit, CRC-32C).
    Crc32cb,
    /// `CRC32CH`.
    Crc32ch,
    /// `CRC32CW`.
    Crc32cw,
    /// `CRC32CX`.
    Crc32cx,
}

impl Dp2Op {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            Dp2Op::Udiv => "udiv",
            Dp2Op::Sdiv => "sdiv",
            Dp2Op::Lslv => "lsl",
            Dp2Op::Lsrv => "lsr",
            Dp2Op::Asrv => "asr",
            Dp2Op::Rorv => "ror",
            Dp2Op::Crc32b => "crc32b",
            Dp2Op::Crc32h => "crc32h",
            Dp2Op::Crc32w => "crc32w",
            Dp2Op::Crc32x => "crc32x",
            Dp2Op::Crc32cb => "crc32cb",
            Dp2Op::Crc32ch => "crc32ch",
            Dp2Op::Crc32cw => "crc32cw",
            Dp2Op::Crc32cx => "crc32cx",
        }
    }
}

/// Data-processing (1 source) opcode.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Dp1Op {
    Rbit,
    Rev16,
    Rev32,
    Rev64,
    Clz,
    Cls,
}

impl Dp1Op {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            Dp1Op::Rbit => "rbit",
            Dp1Op::Rev16 => "rev16",
            Dp1Op::Rev32 => "rev32",
            Dp1Op::Rev64 => "rev",
            Dp1Op::Clz => "clz",
            Dp1Op::Cls => "cls",
        }
    }
    /// Mnemonic for the 32-bit form (`rev` vs `rev32` etc.).
    #[inline]
    pub const fn name_sf(self, sf: bool) -> &'static str {
        match (self, sf) {
            (Dp1Op::Rev64, false) => "rev",
            (Dp1Op::Rev64, true) => "rev",
            (Dp1Op::Rev32, false) => "rev16",
            (Dp1Op::Rev32, true) => "rev32",
            (Dp1Op::Rev16, false) => "rev16",
            (Dp1Op::Rev16, true) => "rev16",
            (other, _) => other.name(),
        }
    }
}

/// Move-wide opcode.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum MoveWideOp {
    Movn,
    Movz,
    Movk,
}

impl MoveWideOp {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            MoveWideOp::Movn => "movn",
            MoveWideOp::Movz => "movz",
            MoveWideOp::Movk => "movk",
        }
    }
}

/// Bitfield opcode.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum BitfieldOp {
    Sbfm,
    Bfm,
    Ubfm,
}

impl BitfieldOp {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            BitfieldOp::Sbfm => "sbfm",
            BitfieldOp::Bfm => "bfm",
            BitfieldOp::Ubfm => "ubfm",
        }
    }
}

/// Register branch kind.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum RegBranchKind {
    Br,
    Blr,
    Ret,
}

impl RegBranchKind {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            RegBranchKind::Br => "br",
            RegBranchKind::Blr => "blr",
            RegBranchKind::Ret => "ret",
        }
    }
}

/// LSE atomic memory operation opcode (`opc` field).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum AtomicOp {
    Ldadd,
    Ldclr,
    Ldeor,
    Ldset,
    Ldsmax,
    Ldsmin,
    Ldumax,
    Ldumin,
    Swp,
}

impl AtomicOp {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            AtomicOp::Ldadd => "ldadd",
            AtomicOp::Ldclr => "ldclr",
            AtomicOp::Ldeor => "ldeor",
            AtomicOp::Ldset => "ldset",
            AtomicOp::Ldsmax => "ldsmax",
            AtomicOp::Ldsmin => "ldsmin",
            AtomicOp::Ldumax => "ldumax",
            AtomicOp::Ldumin => "ldumin",
            AtomicOp::Swp => "swp",
        }
    }
}

/// Barrier kind for `DMB`/`DSB`/`ISB`/`CLREX`/`SB`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum BarrierKind {
    Dmb,
    Dsb,
    Isb,
    Clrex,
    Sb,
}

/// Exception-generating instruction kind.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum ExceptionKind {
    Svc,
    Hvc,
    Smc,
    Brk,
    Hlt,
}

impl ExceptionKind {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            ExceptionKind::Svc => "svc",
            ExceptionKind::Hvc => "hvc",
            ExceptionKind::Smc => "smc",
            ExceptionKind::Brk => "brk",
            ExceptionKind::Hlt => "hlt",
        }
    }
}

/// A 16-bit packed AArch64 system register identifier
/// (`op0<<14 | op1<<11 | CRn<<7 | CRm<<3 | op2`).
///
/// Named constants are provided for the system registers a translator
/// commonly needs.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct SysReg(pub u16);

impl SysReg {
    #[inline]
    pub const fn new(op0: u8, op1: u8, crn: u8, crm: u8, op2: u8) -> SysReg {
        SysReg((((op0 & 3) as u16) << 14)
            | (((op1 & 7) as u16) << 11)
            | (((crn & 15) as u16) << 7)
            | (((crm & 15) as u16) << 3)
            | ((op2 & 7) as u16))
    }
    #[inline]
    pub const fn op0(self) -> u8 {
        ((self.0 >> 14) & 3) as u8
    }
    #[inline]
    pub const fn op1(self) -> u8 {
        ((self.0 >> 11) & 7) as u8
    }
    #[inline]
    pub const fn crn(self) -> u8 {
        ((self.0 >> 7) & 15) as u8
    }
    #[inline]
    pub const fn crm(self) -> u8 {
        ((self.0 >> 3) & 15) as u8
    }
    #[inline]
    pub const fn op2(self) -> u8 {
        (self.0 & 7) as u8
    }

    /// `NZCV` (op0=3, op1=3, CRn=4, CRm=2, op2=0).
    pub const NZCV: SysReg = SysReg::new(3, 3, 4, 2, 0);
    /// `FPCR` (3,3,4,4,0).
    pub const FPCR: SysReg = SysReg::new(3, 3, 4, 4, 0);
    /// `FPSR` (3,3,4,4,1).
    pub const FPSR: SysReg = SysReg::new(3, 3, 4, 4, 1);
    /// `TPIDR_EL0` (3,3,13,0,2).
    pub const TPIDR_EL0: SysReg = SysReg::new(3, 3, 13, 0, 2);
    /// `TPIDRRO_EL0` (3,3,13,0,3).
    pub const TPIDRRO_EL0: SysReg = SysReg::new(3, 3, 13, 0, 3);
    /// `TPIDR_EL1` (3,0,13,0,4).
    pub const TPIDR_EL1: SysReg = SysReg::new(3, 0, 13, 0, 4);
    /// `SP_EL0` (3,0,4,1,0).
    pub const SP_EL0: SysReg = SysReg::new(3, 0, 4, 1, 0);
    /// `CNTVCT_EL0` (3,3,14,0,2).
    pub const CNTVCT_EL0: SysReg = SysReg::new(3, 3, 14, 0, 2);
    /// `CNTFRQ_EL0` (3,3,14,0,0).
    pub const CNTFRQ_EL0: SysReg = SysReg::new(3, 3, 14, 0, 0);
    /// `MIDR_EL1` (3,0,0,0,0).
    pub const MIDR_EL1: SysReg = SysReg::new(3, 0, 0, 0, 0);
    /// `CTR_EL0` (3,3,0,0,1).
    pub const CTR_EL0: SysReg = SysReg::new(3, 3, 0, 0, 1);
    /// `DCZID_EL0` (3,3,0,0,7).
    pub const DCZID_EL0: SysReg = SysReg::new(3, 3, 0, 0, 7);

    /// Disassembly name for common registers, else `s<op0>_<op1>_c<CRn>_c<CRm>_<op2>`.
    pub fn name(self) -> Option<&'static str> {
        Some(match self {
            SysReg::NZCV => "nzcv",
            SysReg::FPCR => "fpcr",
            SysReg::FPSR => "fpsr",
            SysReg::TPIDR_EL0 => "tpidr_el0",
            SysReg::TPIDRRO_EL0 => "tpidrro_el0",
            SysReg::TPIDR_EL1 => "tpidr_el1",
            SysReg::SP_EL0 => "sp_el0",
            SysReg::CNTVCT_EL0 => "cntvct_el0",
            SysReg::CNTFRQ_EL0 => "cntfrq_el0",
            SysReg::MIDR_EL1 => "midr_el1",
            SysReg::CTR_EL0 => "ctr_el0",
            SysReg::DCZID_EL0 => "dczid_el0",
            _ => return None,
        })
    }
}

// ---------------------------------------------------------------------------
// Floating point types
// ---------------------------------------------------------------------------

/// Floating-point precision.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum FpType {
    /// Half precision (16-bit, FEAT_FP16).
    H,
    /// Single precision (32-bit, `S`).
    S,
    /// Double precision (64-bit, `D`).
    D,
}

impl FpType {
    /// Decode a 2-bit FP type field: 00=S, 01=D, 11=H; 10 is reserved.
    #[inline]
    pub const fn from_bits2(b: u8) -> Option<FpType> {
        match b & 3 {
            0 => Some(FpType::S),
            1 => Some(FpType::D),
            3 => Some(FpType::H),
            _ => None,
        }
    }
    /// Decode the scalar FP `ftype` field where 00=S, 01=D, 11=H (10 invalid).
    #[inline]
    pub const fn bits(self) -> u8 {
        match self {
            FpType::S => 0,
            FpType::D => 1,
            FpType::H => 3,
        }
    }
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            FpType::H => "h",
            FpType::S => "s",
            FpType::D => "d",
        }
    }
    #[inline]
    pub const fn bits_width(self) -> u32 {
        match self {
            FpType::H => 16,
            FpType::S => 32,
            FpType::D => 64,
        }
    }
}

/// Rounding mode for FP→integer conversions (`FCVTNS`, `FCVTMS`, ...).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum FpRound {
    /// Round to nearest, ties to even (`N`).
    N,
    /// Round toward +infinity (`P`).
    P,
    /// Round toward -infinity (`M`).
    M,
    /// Round toward zero (`Z`).
    Z,
    /// Round to nearest, ties away from zero (`A`).
    A,
}

impl FpRound {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            FpRound::N => "n",
            FpRound::P => "p",
            FpRound::M => "m",
            FpRound::Z => "z",
            FpRound::A => "a",
        }
    }
}

/// Floating-point unary operation (`FP 1-source` scalar form).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum FpUnaryOp {
    Fmov,
    Fabs,
    Fneg,
    Fsqrt,
    Frintn,
    Frintp,
    Frintm,
    Frintz,
    Frinta,
    Frintx,
    Frinti,
}

impl FpUnaryOp {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            FpUnaryOp::Fmov => "fmov",
            FpUnaryOp::Fabs => "fabs",
            FpUnaryOp::Fneg => "fneg",
            FpUnaryOp::Fsqrt => "fsqrt",
            FpUnaryOp::Frintn => "frintn",
            FpUnaryOp::Frintp => "frintp",
            FpUnaryOp::Frintm => "frintm",
            FpUnaryOp::Frintz => "frintz",
            FpUnaryOp::Frinta => "frinta",
            FpUnaryOp::Frintx => "frintx",
            FpUnaryOp::Frinti => "frinti",
        }
    }
}

/// Floating-point binary operation (`FP 2-source` scalar form).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum FpBinaryOp {
    Fmul,
    Fdiv,
    Fadd,
    Fsub,
    Fmax,
    Fmin,
    Fmaxnm,
    Fminnm,
    Fnmul,
}

impl FpBinaryOp {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            FpBinaryOp::Fmul => "fmul",
            FpBinaryOp::Fdiv => "fdiv",
            FpBinaryOp::Fadd => "fadd",
            FpBinaryOp::Fsub => "fsub",
            FpBinaryOp::Fmax => "fmax",
            FpBinaryOp::Fmin => "fmin",
            FpBinaryOp::Fmaxnm => "fmaxnm",
            FpBinaryOp::Fminnm => "fminnm",
            FpBinaryOp::Fnmul => "fnmul",
        }
    }
}

/// Floating-point fused multiply-add variant (`FP 3-source`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum FpFmaOp {
    Fmadd,
    Fmsub,
    Fnmadd,
    Fnmsub,
}

impl FpFmaOp {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            FpFmaOp::Fmadd => "fmadd",
            FpFmaOp::Fmsub => "fmsub",
            FpFmaOp::Fnmadd => "fnmadd",
            FpFmaOp::Fnmsub => "fnmsub",
        }
    }
}

// ---------------------------------------------------------------------------
// Advanced SIMD (NEON) operand enums
// ---------------------------------------------------------------------------

/// Vector arrangement (element size + lane count).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Arrangement {
    /// 8 lanes × 8-bit (64-bit vector).
    B8,
    /// 16 lanes × 8-bit (128-bit vector).
    B16,
    /// 4 lanes × 16-bit (64-bit vector).
    H4,
    /// 8 lanes × 16-bit (128-bit vector).
    H8,
    /// 2 lanes × 32-bit (64-bit vector).
    S2,
    /// 4 lanes × 32-bit (128-bit vector).
    S4,
    /// 1 lane × 64-bit (scalar vector register, `D` only).
    D1,
    /// 2 lanes × 64-bit (128-bit vector).
    D2,
    /// Scalar 8-bit (Advanced SIMD scalar, `B` register).
    B1,
    /// Scalar 16-bit (Advanced SIMD scalar, `H` register).
    H1,
    /// Scalar 32-bit (Advanced SIMD scalar, `S` register).
    S1,
}

impl Arrangement {
    /// Build from `(Q, size)` where `size` is 0=B, 1=H, 2=S, 3=D.
    ///
    /// Note: 64-bit `Q=0` with `size=3` produces the scalar `D1`
    /// arrangement; the other scalar arrangements (`B1`/`H1`/`S1`) are
    /// produced by [`Arrangement::scalar`].
    #[inline]
    pub const fn from_q_size(q: bool, size: u8) -> Arrangement {
        match (q, size & 3) {
            (false, 0) => Arrangement::B8,
            (false, 1) => Arrangement::H4,
            (false, 2) => Arrangement::S2,
            (false, _) => Arrangement::D1,
            (true, 0) => Arrangement::B16,
            (true, 1) => Arrangement::H8,
            (true, 2) => Arrangement::S4,
            (true, _) => Arrangement::D2,
        }
    }
    /// Build a scalar arrangement from the 2-bit element size selector.
    #[inline]
    pub const fn scalar(size: u8) -> Arrangement {
        match size & 3 {
            0 => Arrangement::B1,
            1 => Arrangement::H1,
            2 => Arrangement::S1,
            _ => Arrangement::D1,
        }
    }
    /// `Q` bit (0 = 64-bit vector or scalar, 1 = 128-bit vector).
    #[inline]
    pub const fn q(self) -> bool {
        matches!(
            self,
            Arrangement::B16 | Arrangement::H8 | Arrangement::S4 | Arrangement::D2
        )
    }
    /// The 2-bit element-size field (0=B,1=H,2=S,3=D).
    #[inline]
    pub const fn size_bits(self) -> u8 {
        match self {
            Arrangement::B8 | Arrangement::B16 | Arrangement::B1 => 0,
            Arrangement::H4 | Arrangement::H8 | Arrangement::H1 => 1,
            Arrangement::S2 | Arrangement::S4 | Arrangement::S1 => 2,
            Arrangement::D1 | Arrangement::D2 => 3,
        }
    }
    /// Number of lanes.
    #[inline]
    pub const fn lanes(self) -> u8 {
        match self {
            Arrangement::B8 => 8,
            Arrangement::B16 => 16,
            Arrangement::H4 => 4,
            Arrangement::H8 => 8,
            Arrangement::S2 => 2,
            Arrangement::S4 => 4,
            Arrangement::D1 => 1,
            Arrangement::D2 => 2,
            Arrangement::B1 | Arrangement::H1 | Arrangement::S1 => 1,
        }
    }
    /// Element size in bits.
    #[inline]
    pub const fn elem_bits(self) -> u32 {
        8 << self.size_bits()
    }
    /// Total vector size in bits (64 or 128; scalar `D1` is 64).
    #[inline]
    pub const fn vector_bits(self) -> u32 {
        self.elem_bits() * self.lanes() as u32
    }
    /// True for the scalar `D1` arrangement (64-bit scalar vector form).
    #[inline]
    pub const fn is_scalar(self) -> bool {
        matches!(
            self,
            Arrangement::D1 | Arrangement::B1 | Arrangement::H1 | Arrangement::S1
        )
    }
    /// Disassembly suffix, e.g. `"4s"`, `"16b"`, `"2d"`, `"1d"`.
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            Arrangement::B8 => "8b",
            Arrangement::B16 => "16b",
            Arrangement::H4 => "4h",
            Arrangement::H8 => "8h",
            Arrangement::S2 => "2s",
            Arrangement::S4 => "4s",
            Arrangement::D1 | Arrangement::B1 | Arrangement::H1 | Arrangement::S1 => "1d",
            Arrangement::D2 => "2d",
        }
    }
}

/// Element size used by lane/copy instructions (`B`/`H`/`S`/`D`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum ElemSize {
    B,
    H,
    S,
    D,
}

impl ElemSize {
    #[inline]
    pub const fn bytes(self) -> u32 {
        match self {
            ElemSize::B => 1,
            ElemSize::H => 2,
            ElemSize::S => 4,
            ElemSize::D => 8,
        }
    }
    #[inline]
    pub const fn bits(self) -> u32 {
        self.bytes() * 8
    }
    #[inline]
    pub const fn log2(self) -> u8 {
        match self {
            ElemSize::B => 0,
            ElemSize::H => 1,
            ElemSize::S => 2,
            ElemSize::D => 3,
        }
    }
    /// Alias for [`ElemSize::log2`] (the 2-bit element-size field value).
    #[inline]
    pub const fn size_bits(self) -> u8 {
        self.log2()
    }
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            ElemSize::B => "b",
            ElemSize::H => "h",
            ElemSize::S => "s",
            ElemSize::D => "d",
        }
    }
    /// Decode a NEON `imm5` field: the lowest set bit determines the element
    /// size, the bits above it are the element index.
    ///
    /// Returns `None` if `imm5 == 0`.
    #[inline]
    pub const fn from_imm5(imm5: u8) -> Option<(ElemSize, u8)> {
        if imm5 == 0 || imm5 > 31 {
            return None;
        }
        if imm5 & 1 != 0 {
            Some((ElemSize::B, imm5 >> 1))
        } else if imm5 & 2 != 0 {
            Some((ElemSize::H, imm5 >> 2))
        } else if imm5 & 4 != 0 {
            Some((ElemSize::S, imm5 >> 3))
        } else if imm5 & 8 != 0 {
            Some((ElemSize::D, imm5 >> 4))
        } else {
            None
        }
    }
    /// Encode an element size + index into a NEON `imm5` field.
    #[inline]
    pub const fn to_imm5(self, index: u8) -> u8 {
        ((index << (self.log2() + 1)) | (1 << self.log2())) & 31
    }
    /// Decode an `imm4` field holding an INS-element source lane index.
    #[inline]
    pub const fn imm4_index(self, imm4: u8) -> u8 {
        (imm4 >> self.log2()) & 0xf
    }
}

/// Integer three-same operation (`ADD`, `MUL`, `AND`, ...).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum SimdThreeOp {
    Shadd,
    Uhadd,
    Sqadd,
    Uqadd,
    Srhadd,
    Urhadd,
    Shsub,
    Uhsub,
    Sqsub,
    Uqsub,
    Cmgt,
    Cmhi,
    Cmge,
    Cmhs,
    Sshl,
    Ushl,
    Sqshl,
    Uqshl,
    Srshl,
    Urshl,
    Sqrshl,
    Uqrshl,
    Smax,
    Umax,
    Smin,
    Umin,
    Sabd,
    Uabd,
    Saba,
    Uaba,
    Add,
    Sub,
    Cmtst,
    Cmeq,
    Mla,
    Mls,
    Mul,
    Pmul,
    Smaxp,
    Umaxp,
    Sminp,
    Uminp,
    Sqdmulh,
    Sqrdmulh,
    Addp,
    And,
    Bic,
    Orr,
    Orn,
    Eor,
    Bsl,
    Bit,
    Bif,
    /// `SQRDMLAH` (v8.1, half-precision / int16 / int32).
    Sqrdmlah,
    /// `SQRDMLSH`.
    Sqrdmlsh,
}

impl SimdThreeOp {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            SimdThreeOp::Shadd => "shadd",
            SimdThreeOp::Uhadd => "uhadd",
            SimdThreeOp::Sqadd => "sqadd",
            SimdThreeOp::Uqadd => "uqadd",
            SimdThreeOp::Srhadd => "srhadd",
            SimdThreeOp::Urhadd => "urhadd",
            SimdThreeOp::Shsub => "shsub",
            SimdThreeOp::Uhsub => "uhsub",
            SimdThreeOp::Sqsub => "sqsub",
            SimdThreeOp::Uqsub => "uqsub",
            SimdThreeOp::Cmgt => "cmgt",
            SimdThreeOp::Cmhi => "cmhi",
            SimdThreeOp::Cmge => "cmge",
            SimdThreeOp::Cmhs => "cmhs",
            SimdThreeOp::Sshl => "sshl",
            SimdThreeOp::Ushl => "ushl",
            SimdThreeOp::Sqshl => "sqshl",
            SimdThreeOp::Uqshl => "uqshl",
            SimdThreeOp::Srshl => "srshl",
            SimdThreeOp::Urshl => "urshl",
            SimdThreeOp::Sqrshl => "sqrshl",
            SimdThreeOp::Uqrshl => "uqrshl",
            SimdThreeOp::Smax => "smax",
            SimdThreeOp::Umax => "umax",
            SimdThreeOp::Smin => "smin",
            SimdThreeOp::Umin => "umin",
            SimdThreeOp::Sabd => "sabd",
            SimdThreeOp::Uabd => "uabd",
            SimdThreeOp::Saba => "saba",
            SimdThreeOp::Uaba => "uaba",
            SimdThreeOp::Add => "add",
            SimdThreeOp::Sub => "sub",
            SimdThreeOp::Cmtst => "cmtst",
            SimdThreeOp::Cmeq => "cmeq",
            SimdThreeOp::Mla => "mla",
            SimdThreeOp::Mls => "mls",
            SimdThreeOp::Mul => "mul",
            SimdThreeOp::Pmul => "pmul",
            SimdThreeOp::Smaxp => "smaxp",
            SimdThreeOp::Umaxp => "umaxp",
            SimdThreeOp::Sminp => "sminp",
            SimdThreeOp::Uminp => "uminp",
            SimdThreeOp::Sqdmulh => "sqdmulh",
            SimdThreeOp::Sqrdmulh => "sqrdmulh",
            SimdThreeOp::Addp => "addp",
            SimdThreeOp::And => "and",
            SimdThreeOp::Bic => "bic",
            SimdThreeOp::Orr => "orr",
            SimdThreeOp::Orn => "orn",
            SimdThreeOp::Eor => "eor",
            SimdThreeOp::Bsl => "bsl",
            SimdThreeOp::Bit => "bit",
            SimdThreeOp::Bif => "bif",
            SimdThreeOp::Sqrdmlah => "sqrdmlah",
            SimdThreeOp::Sqrdmlsh => "sqrdmlsh",
        }
    }
}

/// Floating-point three-same operation (`FADD`, `FMUL`, ...), scalar or
/// vector arrangement conveyed by [`FpType`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum SimdThreeFpOp {
    Fadd,
    Fsub,
    Fmul,
    Fmla,
    Fmls,
    Fmax,
    Fmin,
    Fmaxnm,
    Fminnm,
    Faddp,
    Fabd,
    Fmaxp,
    Fminp,
    Fmaxnmp,
    Fminnmp,
    Fcmeq,
    Fcmge,
    Fcmgt,
    Facge,
    Facgt,
    Frecps,
    Frsqrts,
    Fmulx,
    Fdiv,
    /// `SQRDMLAH` (v8.1, FP16 form).
    Sqrdmlah,
    /// `SQRDMLSH` (v8.1, FP16 form).
    Sqrdmlsh,
}

impl SimdThreeFpOp {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            SimdThreeFpOp::Fadd => "fadd",
            SimdThreeFpOp::Fsub => "fsub",
            SimdThreeFpOp::Fmul => "fmul",
            SimdThreeFpOp::Fmla => "fmla",
            SimdThreeFpOp::Fmls => "fmls",
            SimdThreeFpOp::Fmax => "fmax",
            SimdThreeFpOp::Fmin => "fmin",
            SimdThreeFpOp::Fmaxnm => "fmaxnm",
            SimdThreeFpOp::Fminnm => "fminnm",
            SimdThreeFpOp::Faddp => "faddp",
            SimdThreeFpOp::Fabd => "fabd",
            SimdThreeFpOp::Fmaxp => "fmaxp",
            SimdThreeFpOp::Fminp => "fminp",
            SimdThreeFpOp::Fmaxnmp => "fmaxnmp",
            SimdThreeFpOp::Fminnmp => "fminnmp",
            SimdThreeFpOp::Fcmeq => "fcmeq",
            SimdThreeFpOp::Fcmge => "fcmge",
            SimdThreeFpOp::Fcmgt => "fcmgt",
            SimdThreeFpOp::Facge => "facge",
            SimdThreeFpOp::Facgt => "facgt",
            SimdThreeFpOp::Frecps => "frecps",
            SimdThreeFpOp::Frsqrts => "frsqrts",
            SimdThreeFpOp::Fmulx => "fmulx",
            SimdThreeFpOp::Fdiv => "fdiv",
            SimdThreeFpOp::Sqrdmlah => "sqrdmlah",
            SimdThreeFpOp::Sqrdmlsh => "sqrdmlsh",
        }
    }
}

/// Integer three-different operation (`SADDL`, `SMULL`, ...).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum SimdThreeDiffOp {
    Saddl,
    Uaddl,
    Ssubl,
    Usubl,
    Saddw,
    Uaddw,
    Ssubw,
    Usubw,
    Addhn,
    Raddhn,
    Subhn,
    Rsubhn,
    Sabal,
    Uabal,
    Sabdl,
    Uabdl,
    Smlal,
    Umlal,
    Smlsl,
    Umlsl,
    Smull,
    Umull,
    Sqdmlal,
    Sqdmlsl,
    Sqdmull,
    /// `PMULL` / `PMULL2` (polynomial multiply, 8-bit elements).
    Pmull,
}

impl SimdThreeDiffOp {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            SimdThreeDiffOp::Saddl => "saddl",
            SimdThreeDiffOp::Uaddl => "uaddl",
            SimdThreeDiffOp::Ssubl => "ssubl",
            SimdThreeDiffOp::Usubl => "usubl",
            SimdThreeDiffOp::Saddw => "saddw",
            SimdThreeDiffOp::Uaddw => "uaddw",
            SimdThreeDiffOp::Ssubw => "ssubw",
            SimdThreeDiffOp::Usubw => "usubw",
            SimdThreeDiffOp::Addhn => "addhn",
            SimdThreeDiffOp::Raddhn => "raddhn",
            SimdThreeDiffOp::Subhn => "subhn",
            SimdThreeDiffOp::Rsubhn => "rsubhn",
            SimdThreeDiffOp::Sabal => "sabal",
            SimdThreeDiffOp::Uabal => "uabal",
            SimdThreeDiffOp::Sabdl => "sabdl",
            SimdThreeDiffOp::Uabdl => "uabdl",
            SimdThreeDiffOp::Smlal => "smlal",
            SimdThreeDiffOp::Umlal => "umlal",
            SimdThreeDiffOp::Smlsl => "smlsl",
            SimdThreeDiffOp::Umlsl => "umlsl",
            SimdThreeDiffOp::Smull => "smull",
            SimdThreeDiffOp::Umull => "umull",
            SimdThreeDiffOp::Sqdmlal => "sqdmlal",
            SimdThreeDiffOp::Sqdmlsl => "sqdmlsl",
            SimdThreeDiffOp::Sqdmull => "sqdmull",
            SimdThreeDiffOp::Pmull => "pmull",
        }
    }
}

/// Integer two-register miscellaneous operation.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum SimdTwoOp {
    Rev64,
    Rev32,
    Rev16,
    Rbit,
    Saddlp,
    Uaddlp,
    Sadalp,
    Uadalp,
    Clz,
    Cls,
    Cnt,
    Mvn,
    Sqabs,
    Sqneg,
    Abs,
    Neg,
    Suqadd,
    Usqadd,
    CmgtZero,
    CmgeZero,
    CmeqZero,
    CmleZero,
    CmltZero,
    Xtn,
    Sqxtn,
    Uqxtn,
    Sqxtun,
    Shll,
}

impl SimdTwoOp {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            SimdTwoOp::Rev64 => "rev64",
            SimdTwoOp::Rev32 => "rev32",
            SimdTwoOp::Rev16 => "rev16",
            SimdTwoOp::Rbit => "rbit",
            SimdTwoOp::Saddlp => "saddlp",
            SimdTwoOp::Uaddlp => "uaddlp",
            SimdTwoOp::Sadalp => "sadalp",
            SimdTwoOp::Uadalp => "uadalp",
            SimdTwoOp::Clz => "clz",
            SimdTwoOp::Cls => "cls",
            SimdTwoOp::Cnt => "cnt",
            SimdTwoOp::Mvn => "mvn",
            SimdTwoOp::Sqabs => "sqabs",
            SimdTwoOp::Sqneg => "sqneg",
            SimdTwoOp::Abs => "abs",
            SimdTwoOp::Neg => "neg",
            SimdTwoOp::Suqadd => "suqadd",
            SimdTwoOp::Usqadd => "usqadd",
            SimdTwoOp::CmgtZero => "cmgt",
            SimdTwoOp::CmgeZero => "cmge",
            SimdTwoOp::CmeqZero => "cmeq",
            SimdTwoOp::CmleZero => "cmle",
            SimdTwoOp::CmltZero => "cmlt",
            SimdTwoOp::Xtn => "xtn",
            SimdTwoOp::Sqxtn => "sqxtn",
            SimdTwoOp::Uqxtn => "uqxtn",
            SimdTwoOp::Sqxtun => "sqxtun",
            SimdTwoOp::Shll => "shll",
        }
    }
}

/// Floating-point two-register miscellaneous operation (vector form).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum SimdFpTwoOp {
    Fabs,
    Fneg,
    Fsqrt,
    Frecpe,
    Frsqrte,
    Urecpe,
    Ursqrte,
    Frintn,
    Frintp,
    Frintm,
    Frintz,
    Frinta,
    Frintx,
    Frinti,
    Fcvtns,
    Fcvtnu,
    Fcvtps,
    Fcvtpu,
    Fcvtms,
    Fcvtmu,
    Fcvtzs,
    Fcvtzu,
    Fcvtas,
    Fcvtau,
    Scvtf,
    Ucvtf,
    FcmgtZero,
    FcmgeZero,
    FcmeqZero,
    FcmleZero,
    FcmltZero,
    /// `FRECPX` (scalar only).
    Frecpx,
}

impl SimdFpTwoOp {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            SimdFpTwoOp::Fabs => "fabs",
            SimdFpTwoOp::Fneg => "fneg",
            SimdFpTwoOp::Fsqrt => "fsqrt",
            SimdFpTwoOp::Frecpe => "frecpe",
            SimdFpTwoOp::Frsqrte => "frsqrte",
            SimdFpTwoOp::Urecpe => "urecpe",
            SimdFpTwoOp::Ursqrte => "ursqrte",
            SimdFpTwoOp::Frintn => "frintn",
            SimdFpTwoOp::Frintp => "frintp",
            SimdFpTwoOp::Frintm => "frintm",
            SimdFpTwoOp::Frintz => "frintz",
            SimdFpTwoOp::Frinta => "frinta",
            SimdFpTwoOp::Frintx => "frintx",
            SimdFpTwoOp::Frinti => "frinti",
            SimdFpTwoOp::Fcvtns => "fcvtns",
            SimdFpTwoOp::Fcvtnu => "fcvtnu",
            SimdFpTwoOp::Fcvtps => "fcvtps",
            SimdFpTwoOp::Fcvtpu => "fcvtpu",
            SimdFpTwoOp::Fcvtms => "fcvtms",
            SimdFpTwoOp::Fcvtmu => "fcvtmu",
            SimdFpTwoOp::Fcvtzs => "fcvtzs",
            SimdFpTwoOp::Fcvtzu => "fcvtzu",
            SimdFpTwoOp::Fcvtas => "fcvtas",
            SimdFpTwoOp::Fcvtau => "fcvtau",
            SimdFpTwoOp::Scvtf => "scvtf",
            SimdFpTwoOp::Ucvtf => "ucvtf",
            SimdFpTwoOp::FcmgtZero => "fcmgt",
            SimdFpTwoOp::FcmgeZero => "fcmge",
            SimdFpTwoOp::FcmeqZero => "fcmeq",
            SimdFpTwoOp::FcmleZero => "fcmle",
            SimdFpTwoOp::FcmltZero => "fcmlt",
            SimdFpTwoOp::Frecpx => "frecpx",
        }
    }
}

/// Vector FP precision-conversion operation (`FCVTN`/`FCVTL`/`FCVTXN`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum SimdFpCvtOp {
    /// Narrow to half-width (`FCVTN`, `FCVTN2` if `q`).
    Fcvtn,
    /// Widen to double-width (`FCVTL`, `FCVTL2` if `q`).
    Fcvtl,
    /// `FCVTXN` (round-to-odd narrowing); `q` selects `FCVTXN2`.
    Fcvtxn,
}

impl SimdFpCvtOp {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            SimdFpCvtOp::Fcvtn => "fcvtn",
            SimdFpCvtOp::Fcvtl => "fcvtl",
            SimdFpCvtOp::Fcvtxn => "fcvtxn",
        }
    }
}

/// Shift-by-immediate operation (vector and scalar AdvSIMD shifts).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum SimdShiftOp {
    Sshr,
    Ushr,
    Ssra,
    Usra,
    Srshr,
    Urshr,
    Srsra,
    Ursra,
    Sri,
    Shl,
    Sli,
    Sqshl,
    Uqshl,
    Sqshlu,
    Shrn,
    Rshrn,
    Sqshrn,
    Sqrshrn,
    Uqshrn,
    Uqrshrn,
    Sqshrun,
    Sqrshrun,
    Sshll,
    Ushll,
    /// Vector/scalar `SCVTF` with fractional bits (`immh:immb` = scale).
    Scvtf,
    /// Vector/scalar `UCVTF` with fractional bits.
    Ucvtf,
    /// Vector/scalar `FCVTZS` with fractional bits.
    Fcvtzs,
    /// Vector/scalar `FCVTZU` with fractional bits.
    Fcvtzu,
}

impl SimdShiftOp {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            SimdShiftOp::Sshr => "sshr",
            SimdShiftOp::Ushr => "ushr",
            SimdShiftOp::Ssra => "ssra",
            SimdShiftOp::Usra => "usra",
            SimdShiftOp::Srshr => "srshr",
            SimdShiftOp::Urshr => "urshr",
            SimdShiftOp::Srsra => "srsra",
            SimdShiftOp::Ursra => "ursra",
            SimdShiftOp::Sri => "sri",
            SimdShiftOp::Shl => "shl",
            SimdShiftOp::Sli => "sli",
            SimdShiftOp::Sqshl => "sqshl",
            SimdShiftOp::Uqshl => "uqshl",
            SimdShiftOp::Sqshlu => "sqshlu",
            SimdShiftOp::Shrn => "shrn",
            SimdShiftOp::Rshrn => "rshrn",
            SimdShiftOp::Sqshrn => "sqshrn",
            SimdShiftOp::Sqrshrn => "sqrshrn",
            SimdShiftOp::Uqshrn => "uqshrn",
            SimdShiftOp::Uqrshrn => "uqrshrn",
            SimdShiftOp::Sqshrun => "sqshrun",
            SimdShiftOp::Sqrshrun => "sqrshrun",
            SimdShiftOp::Sshll => "sshll",
            SimdShiftOp::Ushll => "ushll",
            SimdShiftOp::Scvtf => "scvtf",
            SimdShiftOp::Ucvtf => "ucvtf",
            SimdShiftOp::Fcvtzs => "fcvtzs",
            SimdShiftOp::Fcvtzu => "fcvtzu",
        }
    }
    /// True for the narrowing/widening forms where `q` selects the
    /// *half* (`2` suffix) rather than vector width.
    #[inline]
    pub const fn is_narrowing_or_widening(self) -> bool {
        matches!(
            self,
            SimdShiftOp::Shrn
                | SimdShiftOp::Rshrn
                | SimdShiftOp::Sqshrn
                | SimdShiftOp::Sqrshrn
                | SimdShiftOp::Uqshrn
                | SimdShiftOp::Uqrshrn
                | SimdShiftOp::Sqshrun
                | SimdShiftOp::Sqrshrun
                | SimdShiftOp::Sshll
                | SimdShiftOp::Ushll
        )
    }
}

/// Across-lanes integer reduction operation (`ADDV`, `SMAXV`, ...).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum SimdAcrossOp {
    Saddlv,
    Uaddlv,
    Smaxv,
    Umaxv,
    Sminv,
    Uminv,
    Addv,
}

impl SimdAcrossOp {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            SimdAcrossOp::Saddlv => "saddlv",
            SimdAcrossOp::Uaddlv => "uaddlv",
            SimdAcrossOp::Smaxv => "smaxv",
            SimdAcrossOp::Umaxv => "umaxv",
            SimdAcrossOp::Sminv => "sminv",
            SimdAcrossOp::Uminv => "uminv",
            SimdAcrossOp::Addv => "addv",
        }
    }
}

/// Across-lanes FP reduction operation.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum SimdAcrossFpOp {
    Fmaxv,
    Fminv,
    Fmaxnmv,
    Fminnmv,
}

impl SimdAcrossFpOp {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            SimdAcrossFpOp::Fmaxv => "fmaxv",
            SimdAcrossFpOp::Fminv => "fminv",
            SimdAcrossFpOp::Fmaxnmv => "fmaxnmv",
            SimdAcrossFpOp::Fminnmv => "fminnmv",
        }
    }
}

/// Scalar pairwise FP operation (`FADDP Sd, Vn.2S`, ...).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum SimdScalarPairOp {
    Faddp,
    Fmaxp,
    Fminp,
    Fmaxnmp,
    Fminnmp,
}

impl SimdScalarPairOp {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            SimdScalarPairOp::Faddp => "faddp",
            SimdScalarPairOp::Fmaxp => "fmaxp",
            SimdScalarPairOp::Fminp => "fminp",
            SimdScalarPairOp::Fmaxnmp => "fmaxnmp",
            SimdScalarPairOp::Fminnmp => "fminnmp",
        }
    }
}

/// Advanced SIMD copy operation (`DUP`, `UMOV`, `SMOV`, `INS`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum SimdCopyOp {
    /// `DUP Vd.<T>, <Rn>` (broadcast general register).
    DupGeneral,
    /// `DUP Vd.<T>, Vn.<Ts>[idx]` (broadcast element).
    DupElement,
    /// `INS Vd.<Ts>[idx], <Rn>` (insert general register).
    InsGeneral,
    /// `INS Vd.<Ts>[idx], Vn.<Ts>[src]` (insert element).
    InsElement,
    /// `UMOV <Rd>, Vn.<Ts>[idx]`.
    Umov,
    /// `SMOV <Rd>, Vn.<Ts>[idx]`.
    Smov,
}

impl SimdCopyOp {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            SimdCopyOp::DupGeneral => "dup",
            SimdCopyOp::DupElement => "dup",
            SimdCopyOp::InsGeneral => "ins",
            SimdCopyOp::InsElement => "ins",
            SimdCopyOp::Umov => "umov",
            SimdCopyOp::Smov => "smov",
        }
    }
}

/// Advanced SIMD permute operation (`UZP1`/`ZIP1`/`TRN1`/...).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum SimdPermuteOp {
    Uzp1,
    Uzp2,
    Zip1,
    Zip2,
    Trn1,
    Trn2,
}

impl SimdPermuteOp {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            SimdPermuteOp::Uzp1 => "uzp1",
            SimdPermuteOp::Uzp2 => "uzp2",
            SimdPermuteOp::Zip1 => "zip1",
            SimdPermuteOp::Zip2 => "zip2",
            SimdPermuteOp::Trn1 => "trn1",
            SimdPermuteOp::Trn2 => "trn2",
        }
    }
}

/// Advanced SIMD vector × indexed-element (by-element) operation.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum SimdByElementOp {
    Fmla,
    Fmls,
    Fmul,
    Fmulx,
    Mla,
    Mls,
    Mul,
    Smlal,
    Umlal,
    Smlsl,
    Umlsl,
    Smull,
    Umull,
    Sqdmlal,
    Sqdmlsl,
    Sqdmull,
    Sqdmulh,
    Sqrdmulh,
    Sqrdmlah,
    Sqrdmlsh,
    Sdot,
    Udot,
}

impl SimdByElementOp {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            SimdByElementOp::Fmla => "fmla",
            SimdByElementOp::Fmls => "fmls",
            SimdByElementOp::Fmul => "fmul",
            SimdByElementOp::Fmulx => "fmulx",
            SimdByElementOp::Mla => "mla",
            SimdByElementOp::Mls => "mls",
            SimdByElementOp::Mul => "mul",
            SimdByElementOp::Smlal => "smlal",
            SimdByElementOp::Umlal => "umlal",
            SimdByElementOp::Smlsl => "smlsl",
            SimdByElementOp::Umlsl => "umlsl",
            SimdByElementOp::Smull => "smull",
            SimdByElementOp::Umull => "umull",
            SimdByElementOp::Sqdmlal => "sqdmlal",
            SimdByElementOp::Sqdmlsl => "sqdmlsl",
            SimdByElementOp::Sqdmull => "sqdmull",
            SimdByElementOp::Sqdmulh => "sqdmulh",
            SimdByElementOp::Sqrdmulh => "sqrdmulh",
            SimdByElementOp::Sqrdmlah => "sqrdmlah",
            SimdByElementOp::Sqrdmlsh => "sqrdmlsh",
            SimdByElementOp::Sdot => "sdot",
            SimdByElementOp::Udot => "udot",
        }
    }
    /// True for floating-point operations.
    #[inline]
    pub const fn is_fp(self) -> bool {
        matches!(
            self,
            SimdByElementOp::Fmla
                | SimdByElementOp::Fmls
                | SimdByElementOp::Fmul
                | SimdByElementOp::Fmulx
        )
    }
    /// True for the widening (long) operations.
    #[inline]
    pub const fn is_long(self) -> bool {
        matches!(
            self,
            SimdByElementOp::Smlal
                | SimdByElementOp::Umlal
                | SimdByElementOp::Smlsl
                | SimdByElementOp::Umlsl
                | SimdByElementOp::Smull
                | SimdByElementOp::Umull
                | SimdByElementOp::Sqdmlal
                | SimdByElementOp::Sqdmlsl
                | SimdByElementOp::Sqdmull
        )
    }
    /// True for the dot-product operations.
    #[inline]
    pub const fn is_dot(self) -> bool {
        matches!(self, SimdByElementOp::Sdot | SimdByElementOp::Udot)
    }
}

/// ARMv8.2 crypto extension operation (SHA512, SHA3, SM3, SM4).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum CryptoOp {
    Eor3,
    Bcax,
    Xar,
    Rax1,
    Sha512h,
    Sha512h2,
    Sha512su0,
    Sha512su1,
    Sm3ss1,
    Sm3tt1a,
    Sm3tt1b,
    Sm3tt2a,
    Sm3tt2b,
    Sm3partw1,
    Sm3partw2,
    Sm4e,
    Sm4ekey,
}

impl CryptoOp {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            CryptoOp::Eor3 => "eor3",
            CryptoOp::Bcax => "bcax",
            CryptoOp::Xar => "xar",
            CryptoOp::Rax1 => "rax1",
            CryptoOp::Sha512h => "sha512h",
            CryptoOp::Sha512h2 => "sha512h2",
            CryptoOp::Sha512su0 => "sha512su0",
            CryptoOp::Sha512su1 => "sha512su1",
            CryptoOp::Sm3ss1 => "sm3ss1",
            CryptoOp::Sm3tt1a => "sm3tt1a",
            CryptoOp::Sm3tt1b => "sm3tt1b",
            CryptoOp::Sm3tt2a => "sm3tt2a",
            CryptoOp::Sm3tt2b => "sm3tt2b",
            CryptoOp::Sm3partw1 => "sm3partw1",
            CryptoOp::Sm3partw2 => "sm3partw2",
            CryptoOp::Sm4e => "sm4e",
            CryptoOp::Sm4ekey => "sm4ekey",
        }
    }
}

/// AES crypto operation.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum AesOp {
    Aese,
    Aesd,
    Aesmc,
    Aesimc,
}

impl AesOp {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            AesOp::Aese => "aese",
            AesOp::Aesd => "aesd",
            AesOp::Aesmc => "aesmc",
            AesOp::Aesimc => "aesimc",
        }
    }
}

/// SHA1/SHA256 crypto operation.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum ShaOp {
    Sha1c,
    Sha1p,
    Sha1m,
    Sha1su0,
    Sha256h,
    Sha256h2,
    Sha256su1,
    Sha1h,
    Sha1su1,
    Sha256su0,
}

impl ShaOp {
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            ShaOp::Sha1c => "sha1c",
            ShaOp::Sha1p => "sha1p",
            ShaOp::Sha1m => "sha1m",
            ShaOp::Sha1su0 => "sha1su0",
            ShaOp::Sha256h => "sha256h",
            ShaOp::Sha256h2 => "sha256h2",
            ShaOp::Sha256su1 => "sha256su1",
            ShaOp::Sha1h => "sha1h",
            ShaOp::Sha1su1 => "sha1su1",
            ShaOp::Sha256su0 => "sha256su0",
        }
    }
    /// True if the operation takes `Rm` (three vector operands).
    #[inline]
    pub const fn is_three_operand(self) -> bool {
        !matches!(self, ShaOp::Sha1h | ShaOp::Sha1su1 | ShaOp::Sha256su0)
    }
}

// ---------------------------------------------------------------------------
// The decoded instruction
// ---------------------------------------------------------------------------

/// A decoded AArch64 instruction.
///
/// `Insn` is `Copy`, heap-free, and small (`size_of::<Insn>() == 16`).
/// Register numbers are raw 5-bit values (0..=31), see the crate docs for
/// the `31` = `SP`/`ZR` rules.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Insn {
    // ======================= Data processing — immediate ==================
    /// `ADD`/`ADDS`/`SUB`/`SUBS` (immediate).
    ///
    /// Encoding: `sf op S 100010 sh imm12 Rn Rd`.
    /// `imm` is the raw 12-bit field; the effective immediate is
    /// `imm << (12 if shift12 else 0)`. `rn`/`rd` are `SP`-capable.
    AddSubImm {
        sf: bool,
        sub: bool,
        set_flags: bool,
        shift12: bool,
        imm: u16,
        rn: u8,
        rd: u8,
    },

    /// `AND`/`ORR`/`EOR`/`ANDS` (immediate).
    ///
    /// Encoding: `sf opc 100100 N immr imms Rn Rd`.
    /// `imm` is the decoded 32/64-bit bitmask value (zero-extended for
    /// `sf = false`).
    LogicalImm {
        sf: bool,
        opc: LogicalOp,
        n: bool,
        immr: u8,
        imms: u8,
        imm: u64,
        rn: u8,
        rd: u8,
    },

    /// `MOVN`/`MOVZ`/`MOVK` (move wide immediate).
    ///
    /// Encoding: `sf opc 100101 hw imm16 Rd`.
    /// `hw` is the 2-bit halfword selector (0..=3, meaning LSL #0/16/32/48).
    MoveWide {
        sf: bool,
        opc: MoveWideOp,
        hw: u8,
        imm16: u16,
        rd: u8,
    },

    /// `SBFM`/`BFM`/`UBFM` (bitfield).
    ///
    /// Encoding: `sf opc 100110 N immr imms Rn Rd`.
    /// Aliases: `LSL`/`LSR`/`ASR` (immediate), `SXTB`/`SXTH`/`SXTW`,
    /// `UXTB`/`UXTH`, `BFI`/`BFXIL`, `SBFX`/`UBFX`.
    Bitfield {
        sf: bool,
        opc: BitfieldOp,
        n: bool,
        immr: u8,
        imms: u8,
        rn: u8,
        rd: u8,
    },

    /// `EXTR` (extract register).
    ///
    /// Encoding: `sf 0 0 100111 N 0 Rm imms Rn Rd`. `lsb` = `imms`.
    Extract {
        sf: bool,
        rm: u8,
        lsb: u8,
        rn: u8,
        rd: u8,
    },

    /// `ADR` (`page = false`) or `ADRP` (`page = true`).
    ///
    /// For `ADR`, `imm` is the signed byte offset from the instruction's PC.
    /// For `ADRP`, `imm` is the signed page-granule offset already shifted
    /// left by 12 (i.e. the addend to `PC & !0xfff`).
    Adr { page: bool, imm: i64, rd: u8 },

    // ======================= Data processing — register ===================
    /// `AND`/`BIC`/`ORR`/`ORN`/`EOR`/`EON`/`ANDS`/`BICS` (shifted register).
    ///
    /// Encoding: `sf opc N shift 0 Rm imm6 Rn Rd` (bit 21 = 0).
    /// `invert = N` (1 means `BIC`/`ORN`/`EON`/`BICS`), `opc` selects the
    /// base operation and `shift`/`amount` the applied shift.
    LogicalShifted {
        sf: bool,
        opc: LogicalOp,
        invert: bool,
        shift: ShiftKind,
        amount: u8,
        rm: u8,
        rn: u8,
        rd: u8,
    },

    /// `ADD`/`ADDS`/`SUB`/`SUBS` (shifted register).
    ///
    /// Encoding: `sf op S 01011 shift 0 Rm imm6 Rn Rd`.
    AddSubShifted {
        sf: bool,
        sub: bool,
        set_flags: bool,
        shift: ShiftKind,
        amount: u8,
        rm: u8,
        rn: u8,
        rd: u8,
    },

    /// `ADD`/`ADDS`/`SUB`/`SUBS` (extended register).
    ///
    /// Encoding: `sf op S 01011 00 1 Rm option imm3 Rn Rd`.
    /// `amount` is the 0..=4 left shift applied *after* extension.
    AddSubExtended {
        sf: bool,
        sub: bool,
        set_flags: bool,
        extend: ExtendKind,
        amount: u8,
        rm: u8,
        rn: u8,
        rd: u8,
    },

    /// `ADC`/`ADCS`/`SBC`/`SBCS` (add/subtract with carry).
    ///
    /// Encoding: `sf op S 11010000 Rm 000000 Rn Rd`.
    AddSubCarry {
        sf: bool,
        sub: bool,
        set_flags: bool,
        rm: u8,
        rn: u8,
        rd: u8,
    },

    /// `CCMP`/`CCMN` (conditional compare, register or 5-bit immediate).
    ///
    /// Encoding: `sf op 1 11010010 Rm/imm5 cond 0 nzcv Rn`.
    /// `imm5` is used when `is_imm` is true (otherwise `rm` is used).
    /// `sub` = true means `CCMP` (compare, subtract), false means `CCMN`
    /// (compare negative, add).
    CondCompare {
        sf: bool,
        sub: bool,
        is_imm: bool,
        imm5: u8,
        rm: u8,
        cond: Cond,
        nzcv: u8,
        rn: u8,
    },

    /// `CSEL`/`CSINC`/`CSINV`/`CSNEG` (conditional select).
    ///
    /// Encoding: `sf op 0 11010100 Rm cond 0 o2 Rn Rd`.
    CondSelect {
        sf: bool,
        op: SelectOp,
        cond: Cond,
        rm: u8,
        rn: u8,
        rd: u8,
    },

    /// Data-processing (2 source): `UDIV`, `SDIV`, `LSLV`, `LSRV`, `ASRV`,
    /// `RORV`, and the `CRC32*` instructions.
    ///
    /// Encoding: `sf 0 opcode 11010110 Rm opcode Rn Rd`.
    /// For CRC32 ops, `sf` is 1 for the `*X` variants (`Rm` is `X`), 0
    /// otherwise; `rd`/`rn` are always `W` registers.
    DataProc2Src {
        sf: bool,
        op: Dp2Op,
        rm: u8,
        rn: u8,
        rd: u8,
    },

    /// Data-processing (1 source): `RBIT`, `REV16`, `REV32`, `REV64` (alias
    /// `REV`), `CLZ`, `CLS`.
    ///
    /// Encoding: `sf 1 0 11010110 00000 opcode 00000 Rn Rd`.
    DataProc1Src {
        sf: bool,
        op: Dp1Op,
        rn: u8,
        rd: u8,
    },

    /// `MADD`/`MSUB` (multiply-add/subtract); `MUL` is `MADD` with `ra = 31`
    /// and `MNEG` is `MSUB` with `ra = 31`.
    ///
    /// Encoding: `sf 00 11011 000 Rm o0 Ra Rn Rd` (`sub` = `o0`).
    Madd {
        sf: bool,
        sub: bool,
        rm: u8,
        ra: u8,
        rn: u8,
        rd: u8,
    },

    /// Long multiply-add/subtract: `SMADDL`/`UMADDL`/`SMSUBL`/`UMSUBL`.
    ///
    /// Encoding: `1 00 11011 001 Rm o0 Ra Rn Rd`.
    /// `SMULL`/`UMULL` are the `ra = 31` aliases.
    MaddLong {
        sub: bool,
        signed: bool,
        rm: u8,
        ra: u8,
        rn: u8,
        rd: u8,
    },

    /// High-half multiply: `SMULH`/`UMULH`.
    ///
    /// Encoding: `1 10 11011 010 Rm 000000 Rn Rd`.
    MulHi {
        signed: bool,
        rm: u8,
        rn: u8,
        rd: u8,
    },

    // ============================ Branches =================================
    /// `B` (`link = false`) / `BL` (`link = true`). `offset` is a signed byte
    /// offset from the branch's own address.
    Branch { link: bool, offset: i32 },

    /// `B.<cond>` (conditional branch, not `CBZ`/`TBZ`). `offset` in bytes.
    BranchCond { cond: Cond, offset: i32 },

    /// `CBZ`/`CBNZ`. `nz = false` for `CBZ`, `true` for `CBNZ`.
    CompareBranch {
        nz: bool,
        sf: bool,
        rt: u8,
        offset: i32,
    },

    /// `TBZ`/`TBNZ`. `nz = false` for `TBZ`, `true` for `TBNZ`; `bit` is the
    /// tested bit (0..=63; for W-form 0..=31).
    TestBranch {
        nz: bool,
        bit: u8,
        rt: u8,
        offset: i32,
    },

    /// `BR`/`BLR`/`RET` (branch to register).
    BranchReg { kind: RegBranchKind, rn: u8 },

    /// `ERET` (exception return).
    Eret,

    // ========================= Loads and stores ============================
    /// Single-register load/store with an offset: unsigned scaled immediate
    /// (`offset` mode), unscaled 9-bit (`Unscaled`), or pre/post-indexed.
    ///
    /// `fp = true` means the transfer register is an FP/SIMD register
    /// (`B`/`H`/`S`/`D`/`Q`); otherwise `size`/`kind` are integer.
    /// `offset` is the final signed byte offset.
    LoadStoreImm {
        fp: bool,
        size: MemSize,
        kind: MemKind,
        mode: AddrMode,
        offset: i32,
        rn: u8,
        rt: u8,
    },

    /// Single-register load/store with register offset and optional shift.
    ///
    /// Encoding: `size 111 V 00 opc 1 Rm option S 10 Rn Rt`.
    /// `extend` is the decoded `option`, `shift` is 0 or `log2(size)`.
    LoadStoreReg {
        fp: bool,
        size: MemSize,
        kind: MemKind,
        rm: u8,
        extend: ExtendKind,
        shift: u8,
        rn: u8,
        rt: u8,
    },

    /// PC-relative load (`LDR`/`LDRSW`/`PRFM` literal). `offset` is a signed
    /// byte offset from the instruction's PC.
    LoadStoreLiteral {
        fp: bool,
        size: MemSize,
        kind: MemKind,
        offset: i32,
        rt: u8,
    },

    /// Load/store pair (`LDP`/`STP`/`LDPSW`/`LDNP`/`STNP`).
    ///
    /// `size` is the element width; `signed` is true for `LDPSW`.
    /// `offset` is the signed scaled byte offset (`imm7 * element_size`).
    LoadStorePair {
        fp: bool,
        size: MemSize,
        load: bool,
        signed: bool,
        mode: AddrMode,
        offset: i32,
        rt: u8,
        rt2: u8,
        rn: u8,
    },

    /// Exclusive load/store: `LDXR`/`STXR`/`LDAXR`/`STLXR` (single) and
    /// `LDXP`/`STXP`/`LDAXP`/`STLXP` (pair, `pair = true`).
    ///
    /// `ordered` is true for the acquire/release (`LDAXR`/`STLXR`/...)
    /// forms. For stores, `rs` is the status result register (`W`); for
    /// loads `rs` is 31. For single forms `rt2` is 31.
    LoadStoreExclusive {
        size: MemSize,
        load: bool,
        ordered: bool,
        pair: bool,
        rs: u8,
        rt2: u8,
        rn: u8,
        rt: u8,
    },

    /// Acquire/release load/store: `LDAR`/`STLR` (`ordered = true`) and the
    /// RCpc `LDLAR`/`STLLR` (`ordered = false`). `load = true` means load.
    LoadStoreAcquireRelease {
        size: MemSize,
        load: bool,
        ordered: bool,
        rt: u8,
        rn: u8,
    },

    /// LSE atomic memory operation: `LDADD`, `LDCLR`, `LDEOR`, `LDSET`,
    /// `LDSMAX`, `LDSMIN`, `LDUMAX`, `LDUMIN`, `SWP` (with optional
    /// acquire/release and size suffix).
    ///
    /// Encoding: `size 111 0 00 A R 1 Rs opc 00 Rn Rt`.
    /// `rs` is the operand register, `rt` the result register. When
    /// `rt == 31` the store-only aliases (`STADD`, ...) apply.
    AtomicMem {
        size: MemSize,
        op: AtomicOp,
        acquire: bool,
        release: bool,
        rs: u8,
        rn: u8,
        rt: u8,
    },

    /// LSE `CAS`/`CASA`/`CASL`/`CASAL` (compare-and-swap, single).
    ///
    /// Encoding: `size 001000 1 A 1 Rs R 11111 Rn Rt`.
    Cas {
        size: MemSize,
        acquire: bool,
        release: bool,
        rs: u8,
        rn: u8,
        rt: u8,
    },

    /// LSE `CASP`/`CASPA`/`CASPL`/`CASPAL` (compare-and-swap pair).
    /// `size` is `W` (two 32-bit regs) or `X` (two 64-bit regs).
    /// The pairs are `(rs, rs+1)` and `(rt, rt+1)`.
    Casp {
        size: MemSize,
        acquire: bool,
        release: bool,
        rs: u8,
        rn: u8,
        rt: u8,
    },

    /// LSE `LDAPR`/`LDAPRB`/`LDAPRH` (RCpc acquire load, no ordering on
    /// stores).
    Ldapr {
        size: MemSize,
        rt: u8,
        rn: u8,
    },

    // ============================= System ==================================
    /// `MRS Xt, <sysreg>` (move system register to general register).
    Mrs { sysreg: SysReg, rt: u8 },

    /// `MSR <sysreg>, Xt` (move general register to system register).
    MsrReg { sysreg: SysReg, rt: u8 },

    /// `MSR <pstate_field>, #imm` (e.g. `DAIFSet`, `DAIFClr`, `SPSel`,
    /// `PAN`, `UAO`).
    ///
    /// `op1`/`op2` identify the PSTATE field; `imm` is the 4-bit immediate
    /// (carried in `CRm` of the encoding).
    MsrImm { op1: u8, op2: u8, imm: u8 },

    /// `SYS #op1, c<CRn>, c<CRm>, #op2[, Xt]` — used for cache maintenance
    /// (`DC CVAC`/`CVAU`/`CIVAC`/`IVAC`/`ZVA`, `IC IVAU`/`IALLU`/`IALLUIS`)
    /// and TLB maintenance operations.
    Sys {
        op1: u8,
        crn: u8,
        crm: u8,
        op2: u8,
        rt: u8,
    },

    /// Memory barrier / clrex / speculation barrier: `DMB`, `DSB`, `ISB`,
    /// `CLREX`, `SB`. `option` is the CRm option field (e.g. 0xF for `sy`,
    /// 0xB for `ish`, 0xA for `ishst`, 0x9 for `ishld`).
    Barrier { kind: BarrierKind, option: u8 },

    /// `SVC`/`HVC`/`SMC`/`BRK`/`HLT`.
    Exception { kind: ExceptionKind, imm: u16 },

    /// Hint instruction space: `NOP` (0), `YIELD` (1), `WFE` (2), `WFI` (3),
    /// `SEV` (4), `SEVL` (5), `CSDB` (20), `BTI` (32..=35), `PAC*`/`AUT*`
    /// (25..=31, 12..=19) and other hints, with `imm` = the 8-bit hint code.
    Hints { imm: u8 },

    // ========================== Scalar FP ==================================
    /// FP 1-source operations: `FMOV`, `FABS`, `FNEG`, `FSQRT`, `FRINT*`.
    FpUnary {
        ftype: FpType,
        op: FpUnaryOp,
        rn: u8,
        rd: u8,
    },

    /// FP 2-source operations: `FMUL`, `FDIV`, `FADD`, `FSUB`, `FMAX`,
    /// `FMIN`, `FMAXNM`, `FMINNM`, `FNMUL`.
    FpBinary {
        ftype: FpType,
        op: FpBinaryOp,
        rm: u8,
        rn: u8,
        rd: u8,
    },

    /// FP 3-source fused multiply-add: `FMADD`, `FMSUB`, `FNMADD`, `FNMSUB`.
    FpFma {
        ftype: FpType,
        op: FpFmaOp,
        rm: u8,
        ra: u8,
        rn: u8,
        rd: u8,
    },

    /// `FCMP`/`FCMPE` (register or `#0.0`). `with_zero = true` means the
    /// second operand is `#0.0`; otherwise `rm` is used.
    FpCompare {
        ftype: FpType,
        signal: bool,
        with_zero: bool,
        rm: u8,
        rn: u8,
    },

    /// `FCCMP`/`FCCMPE` (FP conditional compare).
    FpCompareCond {
        ftype: FpType,
        signal: bool,
        rm: u8,
        cond: Cond,
        nzcv: u8,
        rn: u8,
    },

    /// `FCSEL` (FP conditional select).
    FpSelect {
        ftype: FpType,
        cond: Cond,
        rm: u8,
        rn: u8,
        rd: u8,
    },

    /// `FMOV <Fd>, #imm8` (8-bit FP immediate).
    FpMovImm { ftype: FpType, imm8: u8, rd: u8 },

    /// `FMOV` between an FP register and a general-purpose register.
    /// `to_gpr = true` means `FMOV Wd/Xd, Fn`; false means `FMOV Fd, Wn/Xn`.
    FpMovGpr {
        ftype: FpType,
        to_gpr: bool,
        rn: u8,
        rd: u8,
    },

    /// Integer → FP conversion: `SCVTF`/`UCVTF`, including the fixed-point
    /// forms (`frac_bits > 0`). `int64` selects the source GP width.
    FpFromInt {
        ftype: FpType,
        unsigned: bool,
        int64: bool,
        frac_bits: u8,
        rn: u8,
        rd: u8,
    },

    /// FP → integer conversion (`FCVTNS`/`NU`/`PS`/`PU`/`MS`/`MU`/`ZS`/`ZU`/
    /// `AS`/`AU`) including fixed-point (`frac_bits > 0`). `int64` selects
    /// the destination GP width; `rmode` selects the rounding behaviour.
    FpToInt {
        ftype: FpType,
        unsigned: bool,
        int64: bool,
        rmode: FpRound,
        frac_bits: u8,
        rn: u8,
        rd: u8,
    },

    /// `FCVT` between FP precisions (half/single/double).
    FpCvt {
        src: FpType,
        dst: FpType,
        rn: u8,
        rd: u8,
    },

    // ====================== Advanced SIMD (NEON) ==========================
    /// Advanced SIMD multiple-structures load/store (`LD1`/`LD2`/`LD3`/`LD4`
    /// and `ST1`..`ST4`).
    ///
    /// `q` selects 64-bit (`false`) or 128-bit (`true`) elements per
    /// register; `size` is 0=B,1=H,2=S,3=D. `nregs` is the number of
    /// consecutive vector registers (1..=4); `structures` is the LD/ST
    /// interleave factor (1 for `LD1`, 2 for `LD2`, 3 for `LD3`, 4 for
    /// `LD4`). If `post_index` is true, `rm` is the post-index register;
    /// `rm == 31` means the implicit immediate (`nregs * (q ? 16 : 8)`
    /// bytes). `rt` is the first register of the list.
    SimdLoadStoreMultiple {
        q: bool,
        load: bool,
        post_index: bool,
        rm: u8,
        size: u8,
        structures: u8,
        nregs: u8,
        rn: u8,
        rt: u8,
    },

    /// Advanced SIMD single-structure load/store: lane transfer
    /// (`LD1 {Vt.T}[idx]`) or replicate (`LD1R {Vt.T}`), also LD2/LD3/LD4
    /// single-structure and LD2R..LD4R.
    ///
    /// `elem` is the element size, `index` the lane index (0 when
    /// `replicate` is true), `q` is the vector width bit (used for replicate
    /// arrangements and for B-lane index bit 3), `nregs` is 1..=4. If
    /// `post_index` is true, `rm == 31` denotes the implicit immediate
    /// (`nregs * elem.bytes()`).
    SimdLoadStoreSingle {
        load: bool,
        post_index: bool,
        rm: u8,
        nregs: u8,
        elem: ElemSize,
        index: u8,
        replicate: bool,
        q: bool,
        rn: u8,
        rt: u8,
    },

    /// Integer three-same vector operation (`ADD`, `SUB`, `MUL`, `MLA`,
    /// `AND`, `SMAX`, ...). `arr` is the operand arrangement.
    ///
    /// Bitwise ops (`AND`/`BIC`/`ORR`/`ORN`/`EOR`/`BSL`/`BIT`/`BIF`) always
    /// use `arr = B8` (Q=0) or `B16` (Q=1).
    SimdThreeSame {
        arr: Arrangement,
        op: SimdThreeOp,
        rm: u8,
        rn: u8,
        rd: u8,
    },

    /// FP three-same vector operation (`FADD`, `FMUL`, `FMLA`, `FMAX`, ...).
    /// `ftype` is `S`, `D`, or `H` (FP16 vector form). `scalar = true`
    /// selects the scalar AdvSIMD form (`FCMGE Dd, Dn, Dm`, `FABD Hd, ...`);
    /// `q` is the raw Q bit (vector width).
    SimdThreeSameFp {
        scalar: bool,
        q: bool,
        ftype: FpType,
        op: SimdThreeFpOp,
        rm: u8,
        rn: u8,
        rd: u8,
    },

    /// Integer two-register miscellaneous operation (`REV64`, `CLZ`, `ABS`,
    /// `XTN`, `SQXTN`, `SQSHL`-conversions, compare-to-zero, ...).
    ///
    /// For narrowing ops (`XTN`, `SQXTN`, `UQXTN`, `SQXTUN`, `Shll`), `arr`
    /// gives the *destination* arrangement (and its `q()` selects the `2`
    /// variant).
    SimdTwoReg {
        arr: Arrangement,
        op: SimdTwoOp,
        rn: u8,
        rd: u8,
    },

    /// Floating-point two-register miscellaneous operation (`FABS`, `FSQRT`,
    /// `FRINT*`, `FCVT*`, `SCVTF`, `FRECPX`, compare-to-zero, `FRECPE`, ...).
    /// `scalar = true` selects the scalar AdvSIMD form (S/D registers);
    /// `q` is the raw Q bit (vector width) and `ftype` the precision.
    SimdFpTwoReg {
        scalar: bool,
        q: bool,
        ftype: FpType,
        op: SimdFpTwoOp,
        rn: u8,
        rd: u8,
    },

    /// Vector FP precision conversion (`FCVTN`/`FCVTL`/`FCVTXN`), including
    /// the `2` half variants selected by `q`.
    SimdFpConvert {
        scalar: bool,
        q: bool,
        op: SimdFpCvtOp,
        src: FpType,
        dst: FpType,
        rn: u8,
        rd: u8,
    },

    /// Vector three-different operation (`SADDL`, `SMULL`, `ADDHN`, ...).
    SimdThreeDiff {
        arr: Arrangement,
        op: SimdThreeDiffOp,
        rm: u8,
        rn: u8,
        rd: u8,
    },

    /// Vector shift by immediate (`SSHR`, `USHR`, `SHL`, `SHLI`, `SSHLL`,
    /// `SHRN`, `SQSHRN`, ...).
    ///
    /// `q` is the raw Q bit (vector width for most ops, or the `2` half
    /// selector for narrowing/widening). `elem` is the size encoded by
    /// `immh` (the shifted element size; for narrowing ops this is the
    /// *destination* element size, for widening ops the *source* element
    /// size). `shift` is the decoded shift amount.
    SimdShiftImm {
        q: bool,
        elem: ElemSize,
        op: SimdShiftOp,
        shift: u8,
        rn: u8,
        rd: u8,
    },

    /// Scalar Advanced SIMD shift by immediate (`SHL Dd, Dn, #imm`,
    /// `SSHR Dd, Dn, #imm`, `SQSHL Bd, Bn, #imm`, `SQSHRUN`, ...). `elem` is
    /// the element size encoded by `immh` (for narrowing ops this is the
    /// destination element size).
    SimdScalarShiftImm {
        elem: ElemSize,
        op: SimdShiftOp,
        shift: u8,
        rn: u8,
        rd: u8,
    },

    /// Integer across-lanes reduction (`ADDV`, `SMAXV`, `UMINV`,
    /// `SADDLV`, ...).
    SimdAcross {
        arr: Arrangement,
        op: SimdAcrossOp,
        rn: u8,
        rd: u8,
    },

    /// Floating-point across-lanes reduction (`FMAXV`, `FMINV`,
    /// `FMAXNMV`, `FMINNMV`).
    SimdAcrossFp {
        q: bool,
        ftype: FpType,
        op: SimdAcrossFpOp,
        rn: u8,
        rd: u8,
    },

    /// Scalar pairwise integer add: `ADDP Dd, Vn.2D`.
    SimdScalarAddp { rn: u8, rd: u8 },

    /// Scalar pairwise FP reduction: `FADDP`/`FMAXP`/`FMINP`/`FMAXNMP`/
    /// `FMINNMP Sd/Dd/Hd, Vn.2T`.
    SimdScalarPair {
        ftype: FpType,
        op: SimdScalarPairOp,
        rn: u8,
        rd: u8,
    },

    /// Advanced SIMD copy: `DUP` (general/element), `UMOV`, `SMOV`,
    /// `INS` (general/element).
    ///
    /// `q` selects the destination vector width (or `X` destination for
    /// `SMOV`). `elem`/`index` identify the element and lane; `src_index`
    /// is the source lane for `InsElement`. `rn`/`rd` are GP or vector
    /// registers according to `op`.
    SimdCopy {
        q: bool,
        op: SimdCopyOp,
        elem: ElemSize,
        index: u8,
        src_index: u8,
        rn: u8,
        rd: u8,
    },

    /// Advanced SIMD `EXT` (extract bytes from a register pair).
    SimdExt {
        q: bool,
        imm4: u8,
        rm: u8,
        rn: u8,
        rd: u8,
    },

    /// Advanced SIMD `TBL`/`TBX` (table lookup). `len` is 0..=3 meaning
    /// 1..=4 table registers starting at `rn`.
    SimdTable {
        q: bool,
        tbx: bool,
        len: u8,
        rm: u8,
        rn: u8,
        rd: u8,
    },

    /// Advanced SIMD permute: `UZP1`/`UZP2`/`ZIP1`/`ZIP2`/`TRN1`/`TRN2`.
    /// `size` is the 2-bit element size field.
    SimdPermute {
        q: bool,
        size: u8,
        op: SimdPermuteOp,
        rm: u8,
        rn: u8,
        rd: u8,
    },

    /// Advanced SIMD modified immediate (`MOVI`, `MVNI`, `ORR`/`BIC` imm,
    /// `FMOV` vector imm).
    ///
    /// Raw fields: `q` = Q, `op` = bit 29, `cmode` = bits 15:12, `o2` =
    /// bit 11, `imm8` = `abc:defgh` (bits 18:16 + 9:5). See the Display impl / `REPORT.md` for the cmode table.
    SimdModifiedImm {
        q: bool,
        op: bool,
        cmode: u8,
        o2: bool,
        imm8: u8,
        rd: u8,
    },

    /// `SDOT`/`UDOT` (v8.2 dot product, 8-bit elements → 32-bit lanes).
    /// `q = false` gives 2S from 8B; `q = true` gives 4S from 16B.
    SimdDot {
        q: bool,
        unsigned: bool,
        rm: u8,
        rn: u8,
        rd: u8,
    },

    /// Advanced SIMD vector × indexed element (`FMLA Vd.T, Vn.T, Vm.Ts[i]`,
    /// `MLA`, `SMULL`, `SQDMULH`, `SDOT`, ...).
    ///
    /// `scalar` distinguishes the scalar forms (e.g. `FMLA Sd, Sn, Vm.S[i]`).
    /// `elem` is the size of the indexed element; `rm` is the 4-bit vector
    /// register number (`0..15`), `index` is the decoded lane index.
    SimdByElement {
        q: bool,
        scalar: bool,
        elem: ElemSize,
        op: SimdByElementOp,
        rm: u8,
        index: u8,
        rn: u8,
        rd: u8,
    },

    /// `PMULL`/`PMULL2` (polynomial multiply, `d64 = false` for 8-bit
    /// elements, `true` for 64-bit elements; `q` selects the `2`/upper-half
    /// form).
    SimdPmull {
        q: bool,
        d64: bool,
        rm: u8,
        rn: u8,
        rd: u8,
    },

    /// ARMv8.2 crypto extension instructions (`EOR3`, `BCAX`, `XAR`, `RAX1`,
    /// `SHA512*`, `SM3*`, `SM4*`) encoded in the `0xCE……` space.
    /// (FEAT_SHA3 / FEAT_SM3 / FEAT_SM4.)
    ///
    /// `ra` holds the `Ra` register for the four-operand instructions;
    /// `imm` holds the `XAR` shift amount or the `SM3TT*` lane index.
    SimdCrypto {
        op: CryptoOp,
        rm: u8,
        rn: u8,
        rd: u8,
        ra: u8,
        imm: u8,
    },

    /// AES crypto: `AESE`, `AESD`, `AESMC`, `AESIMC` (128-bit `V` registers).
    Aes { op: AesOp, rn: u8, rd: u8 },

    /// SHA1/SHA256 crypto.
    Sha {
        op: ShaOp,
        rm: u8,
        rn: u8,
        rd: u8,
    },

    /// `UDF #imm16` — permanently undefined instruction in the 0x0000 group.
    Udf { imm: u16 },

    /// `FMOV Vd.D[1], Xn` (to_gpr = false) or `FMOV Xd, Vn.D[1]`
    /// (to_gpr = true): 64-bit high-half vector/GPR transfers using the
    /// scalar-FP ftype=10 encoding.
    SimdFmovHigh { to_gpr: bool, rn: u8, rd: u8 },

    /// Scalar `DUP (element)` / `MOV <scalar>, Vn.<T>[idx]` (AdvSIMD scalar
    /// register, `0x5E`/`0x7E` copy space). `rd` is a scalar FP/SIMD
    /// register (b/h/s/d).
    SimdScalarDup {
        elem: ElemSize,
        index: u8,
        rn: u8,
        rd: u8,
    },

    // =========================== Fallback ==================================
    /// Unallocated, reserved, or not-yet-implemented encoding (raw word).
    Undefined(u32),
}

impl Insn {
    /// Size in bytes of the encoded instruction (always 4 for A64).
    #[inline]
    pub const fn size(&self) -> u32 {
        4
    }

    /// True if this is [`Insn::Undefined`].
    #[inline]
    pub const fn is_undefined(&self) -> bool {
        matches!(self, Insn::Undefined(_))
    }
}

/// Decode a single AArch64 instruction word.
///
/// This function never panics; unrecognised / unallocated encodings return
/// [`Insn::Undefined`].
#[inline]
pub fn decode(word: u32) -> Insn {
    if word >> 16 == 0 {
        return Insn::Udf {
            imm: word as u16,
        };
    }
    match (word >> 25) & 0xf {
        // 0b0000: reserved (SME/SVE outside the scope) — fall through.
        0b0100 => mem::decode_ldst_exclusive(word),
        0b0101 => int::decode_dp_reg(word),
        0b0110 => simd::decode_simd_ldst(word),
        0b0111 => simd::decode_simd_vec(word),
        0b1000 => int::decode_dp_imm_low(word),
        0b1001 => int::decode_dp_imm_high(word),
        0b1010 => int::decode_branch_any(word, false),
        0b1011 => int::decode_branch_any(word, true),
        0b1100 => mem::decode_ldst(word, false),
        0b1101 => int::decode_dp_reg(word),
        0b1110 => mem::decode_ldst_fp(word),
        0b1111 => fp::decode_fp_simd_scalar(word),
        _ => Insn::Undefined(word),
    }
}

impl fmt::Display for Insn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        disasm::fmt_insn(*self, f)
    }
}
