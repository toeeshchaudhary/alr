//! Register types for the x86-64 assembler.
//!
//! Each width has its own type so that accidentally mixing `rax` and `eax`
//! is a compile error. Register numbers are 0..=15.

macro_rules! reg_type {
    ($name:ident, $doc:literal, $($cname:ident = $cval:expr),* $(,)?) => {
        #[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
        #[doc = $doc]
        pub struct $name(pub u8);

        impl $name {
            $(pub const $cname: $name = $name($cval);)*

            #[inline]
            pub const fn num(self) -> u8 { self.0 }

            #[inline]
            pub const fn new(n: u8) -> $name {
                assert!(n < 16);
                $name(n)
            }
        }

        impl From<u8> for $name {
            #[inline]
            fn from(n: u8) -> $name { $name(n) }
        }
    };
}

reg_type!(
    R64, "64-bit general purpose register (rax..r15).",
    RAX = 0, RCX = 1, RDX = 2, RBX = 3, RSP = 4, RBP = 5, RSI = 6, RDI = 7,
    R8 = 8, R9 = 9, R10 = 10, R11 = 11, R12 = 12, R13 = 13, R14 = 14, R15 = 15
);

reg_type!(
    R32, "32-bit general purpose register (eax..r15d).",
    EAX = 0, ECX = 1, EDX = 2, EBX = 3, ESP = 4, EBP = 5, ESI = 6, EDI = 7,
    R8D = 8, R9D = 9, R10D = 10, R11D = 11, R12D = 12, R13D = 13, R14D = 14, R15D = 15
);

reg_type!(
    R16, "16-bit general purpose register (ax..r15w).",
    AX = 0, CX = 1, DX = 2, BX = 3, SP = 4, BP = 5, SI = 6, DI = 7,
    R8W = 8, R9W = 9, R10W = 10, R11W = 11, R12W = 12, R13W = 13, R14W = 14, R15W = 15
);

reg_type!(
    R8, "8-bit general purpose register (al..r15b; also spl/bpl/sil/dil).",
    AL = 0, CL = 1, DL = 2, BL = 3, SPL = 4, BPL = 5, SIL = 6, DIL = 7,
    R8B = 8, R9B = 9, R10B = 10, R11B = 11, R12B = 12, R13B = 13, R14B = 14, R15B = 15
);

reg_type!(
    Xmm, "128-bit SSE/AVX vector register (xmm0..xmm15).",
    XMM0 = 0, XMM1 = 1, XMM2 = 2, XMM3 = 3, XMM4 = 4, XMM5 = 5, XMM6 = 6, XMM7 = 7,
    XMM8 = 8, XMM9 = 9, XMM10 = 10, XMM11 = 11, XMM12 = 12, XMM13 = 13, XMM14 = 14, XMM15 = 15
);

reg_type!(
    Ymm, "256-bit AVX vector register (ymm0..ymm15).",
    YMM0 = 0, YMM1 = 1, YMM2 = 2, YMM3 = 3, YMM4 = 4, YMM5 = 5, YMM6 = 6, YMM7 = 7,
    YMM8 = 8, YMM9 = 9, YMM10 = 10, YMM11 = 11, YMM12 = 12, YMM13 = 13, YMM14 = 14, YMM15 = 15
);

/// Short aliases matching the usual assembly names.
pub mod r {
    use super::*;

    macro_rules! alias_consts {
        ($ty:ident, $($n:ident),* $(,)?) => {
            $(pub const $n: $ty = $ty::$n;)*
        };
    }

    alias_consts!(R64, RAX, RCX, RDX, RBX, RSP, RBP, RSI, RDI, R8, R9, R10, R11, R12, R13, R14, R15);
    alias_consts!(R32, EAX, ECX, EDX, EBX, ESP, EBP, ESI, EDI, R8D, R9D, R10D, R11D, R12D, R13D, R14D, R15D);
    alias_consts!(R16, AX, CX, DX, BX, SP, BP, SI, DI, R8W, R9W, R10W, R11W, R12W, R13W, R14W, R15W);
    alias_consts!(R8, AL, CL, DL, BL, SPL, BPL, SIL, DIL, R8B, R9B, R10B, R11B, R12B, R13B, R14B, R15B);
    alias_consts!(Xmm, XMM0, XMM1, XMM2, XMM3, XMM4, XMM5, XMM6, XMM7, XMM8, XMM9, XMM10, XMM11, XMM12, XMM13, XMM14, XMM15);
    alias_consts!(Ymm, YMM0, YMM1, YMM2, YMM3, YMM4, YMM5, YMM6, YMM7, YMM8, YMM9, YMM10, YMM11, YMM12, YMM13, YMM14, YMM15);
}

/// Branch conditions (x86 condition-code encoding).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Cond {
    O = 0x0,
    NO = 0x1,
    B = 0x2,
    AE = 0x3,
    E = 0x4,
    NE = 0x5,
    BE = 0x6,
    A = 0x7,
    S = 0x8,
    NS = 0x9,
    P = 0xA,
    NP = 0xB,
    L = 0xC,
    GE = 0xD,
    LE = 0xE,
    G = 0xF,
}

impl Cond {
    #[inline]
    pub const fn code(self) -> u8 { self as u8 }
    /// The opposite condition.
    pub fn invert(self) -> Cond {
        use Cond::*;
        [NO, O, AE, B, NE, E, A, BE, NS, S, NP, P, GE, L, G, LE][self as usize]
    }
}


/// Width of a memory/immediate operand when no register is present.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Width {
    B = 1,
    W = 2,
    D = 4,
    Q = 8,
}

impl Width {
    #[inline]
    pub const fn bytes(self) -> u8 { self as u8 }

    #[inline]
    pub const fn from_bytes(n: u8) -> Width {
        match n {
            1 => Width::B,
            2 => Width::W,
            4 => Width::D,
            8 => Width::Q,
            _ => panic!("invalid width"),
        }
    }
}

/// Common interface over the four GPR widths, used by instruction encoders.
pub trait Gpr: Copy {
    const WIDTH: u8;
    fn rnum(self) -> u8;
    fn width(self) -> Width { Width::from_bytes(Self::WIDTH) }
}

impl Gpr for R64 {
    const WIDTH: u8 = 8;
    #[inline] fn rnum(self) -> u8 { self.0 }
}
impl Gpr for R32 {
    const WIDTH: u8 = 4;
    #[inline] fn rnum(self) -> u8 { self.0 }
}
impl Gpr for R16 {
    const WIDTH: u8 = 2;
    #[inline] fn rnum(self) -> u8 { self.0 }
}
impl Gpr for R8 {
    const WIDTH: u8 = 1;
    #[inline] fn rnum(self) -> u8 { self.0 }
}


/// Common interface over Xmm/Ymm, so packed AVX instructions can be written
/// generically over 128-bit and 256-bit forms.
pub trait VecReg: Copy {
    /// VEX.L bit: false = 128-bit, true = 256-bit.
    const L: bool;
    fn vnum(self) -> u8;
}

impl VecReg for Xmm {
    const L: bool = false;
    #[inline] fn vnum(self) -> u8 { self.0 }
}
impl VecReg for Ymm {
    const L: bool = true;
    #[inline] fn vnum(self) -> u8 { self.0 }
}
