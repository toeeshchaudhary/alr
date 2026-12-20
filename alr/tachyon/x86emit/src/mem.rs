//! Memory operands and ModRM/SIB addressing.

use crate::reg::R64;

/// A memory operand. Supports full x86-64 ModRM/SIB addressing:
/// `[base + index*scale + disp]`, RIP-relative, and absolute `[disp32]`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Mem {
    pub(crate) base: Option<u8>,
    pub(crate) index: Option<u8>,
    pub(crate) scale: u8,
    pub(crate) disp: i32,
    pub(crate) rip: bool,
}

impl Mem {
    /// `[base]`
    #[inline]
    pub fn base(r: R64) -> Mem {
        Mem { base: Some(r.0), index: None, scale: 1, disp: 0, rip: false }
    }

    /// `[base + disp]`
    #[inline]
    pub fn base_disp(r: R64, disp: i32) -> Mem {
        Mem { base: Some(r.0), index: None, scale: 1, disp, rip: false }
    }

    /// `[index*scale]` (no base register; disp32 absolute offset)
    #[inline]
    pub fn index(r: R64, scale: u8) -> Mem {
        assert!(r.0 != 4, "rsp (register 4) cannot be an index register");
        assert!(matches!(scale, 1 | 2 | 4 | 8), "scale must be 1, 2, 4 or 8");
        Mem { base: None, index: Some(r.0), scale, disp: 0, rip: false }
    }

    /// `[base + index*scale]`
    #[inline]
    pub fn base_index(base: R64, index: R64, scale: u8) -> Mem {
        assert!(index.0 != 4, "rsp (register 4) cannot be an index register");
        assert!(matches!(scale, 1 | 2 | 4 | 8), "scale must be 1, 2, 4 or 8");
        Mem { base: Some(base.0), index: Some(index.0), scale, disp: 0, rip: false }
    }

    /// `[base + index*scale + disp]`
    #[inline]
    pub fn base_index_disp(base: R64, index: R64, scale: u8, disp: i32) -> Mem {
        assert!(index.0 != 4, "rsp (register 4) cannot be an index register");
        assert!(matches!(scale, 1 | 2 | 4 | 8), "scale must be 1, 2, 4 or 8");
        Mem { base: Some(base.0), index: Some(index.0), scale, disp, rip: false }
    }

    /// RIP-relative `[rip + disp]`.
    #[inline]
    pub fn rip(disp: i32) -> Mem {
        Mem { base: None, index: None, scale: 1, disp, rip: true }
    }

    /// Absolute `[disp32]` (encoded using the SIB no-base form).
    #[inline]
    pub fn abs(disp: i32) -> Mem {
        Mem { base: None, index: None, scale: 1, disp, rip: false }
    }

    /// Add a displacement to this operand.
    #[inline]
    pub fn with_disp(mut self, disp: i32) -> Mem {
        self.disp = disp;
        self
    }

    /// Attach an index register and scale.
    #[inline]
    pub fn with_index(mut self, index: R64, scale: u8) -> Mem {
        assert!(index.0 != 4, "rsp (register 4) cannot be an index register");
        assert!(matches!(scale, 1 | 2 | 4 | 8), "scale must be 1, 2, 4 or 8");
        self.index = Some(index.0);
        self.scale = scale;
        self
    }
}
