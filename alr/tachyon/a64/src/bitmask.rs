//! AArch64 logical immediate (bitmask immediate) decoding.
//!
//! Implements `DecodeBitMasks` from the Arm ARM for the form used by
//! `AND`/`ORR`/`EOR`/`ANDS` (immediate).

/// Raw logical-immediate fields (useful when the caller wants the encoding
/// rather than the decoded value).
#[inline]
pub const fn logical_imm_raw(word: u32) -> (bool, u8, u8) {
    // N = bit 22, immr = bits 21:16, imms = bits 15:10
    (
        (word >> 22) & 1 != 0,
        ((word >> 16) & 0x3f) as u8,
        ((word >> 10) & 0x3f) as u8,
    )
}

#[inline]
const fn ones(n: u32) -> u64 {
    if n >= 64 {
        u64::MAX
    } else {
        (1u64 << n) - 1
    }
}

/// Rotate the low `esize` bits of `v` right by `r` within an `esize`-bit
/// field.
#[inline]
const fn ror_within(v: u64, r: u32, esize: u32) -> u64 {
    let mask = if esize >= 64 { u64::MAX } else { (1u64 << esize) - 1 };
    let v = v & mask;
    let r = r % esize;
    if r == 0 {
        v
    } else {
        ((v >> r) | (v << (esize - r))) & mask
    }
}

/// Replicate the low `esize` bits of `v` to fill `total` bits.
#[inline]
const fn replicate(v: u64, esize: u32, total: u32) -> u64 {
    if esize >= 64 {
        return v;
    }
    let elem = v & ((1u64 << esize) - 1);
    let mut out = 0u64;
    let mut shift = 0u32;
    while shift < total {
        out |= elem << shift;
        shift += esize;
    }
    out
}

/// Decode an AArch64 logical bitmask immediate.
///
/// `n`, `immr`, `imms` are the raw encoding fields (`n` is the 1-bit `N`
/// field, `immr`/`imms` are 6-bit). `sf` selects 64-bit (`true`) or 32-bit
/// (`false`) width.
///
/// Returns `None` if the encoding is reserved/unallocated (which includes
/// the all-ones pattern, not representable as a logical immediate).
#[inline]
pub const fn decode_logical_imm(n: bool, imms: u8, immr: u8, sf: bool) -> Option<u64> {
    let imms = imms & 0x3f;
    let immr = immr & 0x3f;

    // len = HighestSetBit(N : NOT(imms)) over a 7-bit string.
    let not_imms = (!imms) & 0x3f;
    let probe = ((n as u32) << 6) | (not_imms as u32);
    if probe == 0 {
        return None;
    }
    let len = 31 - probe.leading_zeros(); // 0..=6
    if !sf && len == 6 {
        // 64-bit element size is not encodable in a 32-bit logical immediate.
        return None;
    }

    let levels = (1u32 << len) - 1;
    // All-ones within the element size is not encodable.
    if ((imms as u32) & levels) == levels {
        return None;
    }

    let s = (imms as u32) & levels;
    let r = (immr as u32) & levels;
    let esize = 1u32 << len;
    let d = (s ^ r) & levels;

    let welem = ones(s + 1) & ones(esize);
    let telem = ones(d + 1) & ones(esize);
    let _ = telem; // tmask is not needed for the logical-immediate value.

    let rotated = ror_within(welem, r, esize);
    let total = if sf { 64 } else { 32 };
    let wmask = replicate(rotated, esize, total);
    Some(if sf { wmask } else { wmask & 0xffff_ffff })
}
