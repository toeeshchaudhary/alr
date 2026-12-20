//! tachyon-fp — exact ARMv8 floating-point and NEON semantics helpers.
//!
//! The crate is `std`-only and allocation-free on all hot paths.  Every helper
//! takes raw operand bit patterns plus an [`Fpcr`] value and returns the raw
//! result bit pattern together with the cumulative FPSR flag bits that the
//! instruction raises (`FpResult { value, flags }`).  The translator is expected
//! to OR `flags` into its architectural FPSR.
//!
//! Unless stated otherwise, names mirror the AArch64 instruction names
//! (`fadd_f32`, `fcvt_f32_to_f64`, `sqrdmulh_s16`, ...).
//!
//! # Quick example
//! ```
//! use tachyon_fp::{Fpcr, Fpsr, fadd_f32};
//! let r = fadd_f32(0x3f80_0000, 0x3380_0000, Fpcr::DEFAULT);
//! assert_eq!(r.value, 0x3f80_0000);
//! assert_eq!(r.flags & Fpsr::IXC, Fpsr::IXC);
//! ```

#![cfg_attr(not(test), no_std)]
#![allow(clippy::too_many_arguments)]

mod soft;
mod scalar;
mod convert;
mod compare;
mod estimate;
mod fastpath;
mod neon;

pub use soft::{RMode};
pub use scalar::*;
pub use convert::*;
pub use compare::*;
pub use estimate::*;
pub use fastpath::*;
pub use neon::*;

/// FPSR cumulative exception / QC flag bit masks.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct Fpsr(pub u32);

impl Fpsr {
    pub const IOC: u32 = 1 << 0; // Invalid Operation
    pub const DZC: u32 = 1 << 1; // Divide by Zero
    pub const OFC: u32 = 1 << 2; // Overflow
    pub const UFC: u32 = 1 << 3; // Underflow
    pub const IXC: u32 = 1 << 4; // Inexact
    pub const IDC: u32 = 1 << 7; // Input Denormal
    pub const QC: u32 = 1 << 27; // Cumulative saturation (NEON/Advanced SIMD)

    #[inline]
    pub const fn from_bits(bits: u32) -> Self {
        Fpsr(bits)
    }
    #[inline]
    pub const fn bits(self) -> u32 {
        self.0
    }
    #[inline]
    pub fn apply<T>(&mut self, r: FpResult<T>) -> T {
        self.0 |= r.flags;
        r.value
    }
    #[inline]
    pub fn apply_flags(&mut self, flags: u32) {
        self.0 |= flags;
    }
}

/// FPCR control bits that affect arithmetic.  Stored as raw architectural bits.
///
/// AArch64 FPCR layout (relevant bits):
/// - `RMode`   = bits [23:22]   (0=RN, 1=RP, 2=RM, 3=RZ)
/// - `FZ`      = bit 24         (flush-to-zero for f32/f64)
/// - `DN`      = bit 25         (default NaN mode)
/// - `AHP`     = bit 26         (alternative half-precision; currently not applied)
/// - `FZ16`    = bit 19         (flush-to-zero for f16 arithmetic)
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct Fpcr(pub u32);

impl Fpcr {
    pub const RMODE_SHIFT: u32 = 22;
    pub const RMODE_MASK: u32 = 3 << 22;
    pub const FZ_BIT: u32 = 1 << 24;
    pub const DN_BIT: u32 = 1 << 25;
    pub const AHP_BIT: u32 = 1 << 26;
    pub const FZ16_BIT: u32 = 1 << 19;

    /// Reset value: round-to-nearest-even, no flush, no default NaN, IEEE half.
    pub const DEFAULT: Fpcr = Fpcr(0);

    #[inline]
    pub const fn from_bits(bits: u32) -> Self {
        Fpcr(bits)
    }
    #[inline]
    pub const fn bits(self) -> u32 {
        self.0
    }
    #[inline]
    pub const fn rmode(self) -> RMode {
        RMode::from_bits((self.0 >> 22) & 3)
    }
    #[inline]
    pub const fn fz(self) -> bool {
        (self.0 & Self::FZ_BIT) != 0
    }
    #[inline]
    pub const fn dn(self) -> bool {
        (self.0 & Self::DN_BIT) != 0
    }
    #[inline]
    pub const fn ahp(self) -> bool {
        (self.0 & Self::AHP_BIT) != 0
    }
    #[inline]
    pub const fn fz16(self) -> bool {
        (self.0 & Self::FZ16_BIT) != 0
    }
    /// Construct an FPCR word from fields.
    #[inline]
    pub const fn new(rmode: RMode, fz: bool, dn: bool, ahp: bool, fz16: bool) -> Self {
        let rm = rmode.bits() << 22;
        Fpcr(rm
            | if fz { Self::FZ_BIT } else { 0 }
            | if dn { Self::DN_BIT } else { 0 }
            | if ahp { Self::AHP_BIT } else { 0 }
            | if fz16 { Self::FZ16_BIT } else { 0 })
    }
    #[inline]
    pub const fn with_rmode(self, rmode: RMode) -> Self {
        Fpcr((self.0 & !Self::RMODE_MASK) | (rmode.bits() << 22))
    }
    #[inline]
    pub const fn with_fz(self, fz: bool) -> Self {
        if fz { Fpcr(self.0 | Self::FZ_BIT) } else { Fpcr(self.0 & !Self::FZ_BIT) }
    }
    #[inline]
    pub const fn with_dn(self, dn: bool) -> Self {
        if dn { Fpcr(self.0 | Self::DN_BIT) } else { Fpcr(self.0 & !Self::DN_BIT) }
    }
    #[inline]
    pub const fn with_fz16(self, fz16: bool) -> Self {
        if fz16 { Fpcr(self.0 | Self::FZ16_BIT) } else { Fpcr(self.0 & !Self::FZ16_BIT) }
    }
}

/// Result of an FP helper: raw result bits plus cumulative flag bits to OR
/// into FPSR.  `repr(C)` keeps the return in registers.
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct FpResult<T> {
    pub value: T,
    pub flags: u32,
}

impl<T> FpResult<T> {
    #[inline]
    pub const fn new(value: T, flags: u32) -> Self {
        FpResult { value, flags }
    }
}
