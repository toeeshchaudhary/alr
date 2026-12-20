//! tachyon-x86emit — a fast, allocation-light x86-64 machine-code assembler.
//!
//! Covers integer/GPR instructions, full ModRM/SIB addressing, atomics, and
//! legacy SSE2/SSE4.1 + VEX AVX/AVX2/FMA/AES/PCLMUL encodings (EVEX-free).
//! Targets the TACHYON AArch64 -> x86-64 DBT backend.
//!
//! ```
//! use tachyon_x86emit::*;
//! let mut c = Code::with_capacity(64);
//! c.mov_rr(R64::RAX, R64::RDI);
//! c.add_ri(R64::RAX, 1);
//! c.ret();
//! assert_eq!(c.as_slice(), &[0x48, 0x89, 0xF8, 0x48, 0x83, 0xC0, 0x01, 0xC3]);
//! ```

#![cfg_attr(not(test), no_std)]
extern crate alloc;
#[allow(unused_imports)] use alloc::{vec::Vec, string::String, boxed::Box, vec};

pub mod avx;
pub mod code;
pub mod enc;
pub mod int;
pub mod mem;
pub mod reg;
pub mod sse;

pub use code::{Code, FixupId, FixupKind, Label};
pub use mem::Mem;
pub use reg::*;
