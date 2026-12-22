//! Interpreter semantics for the `simd_a` instruction group. Owned by one work package.

use crate::cpu::Cpu;
use crate::interp::Fault;
use tachyon_a64::{
    Arrangement, ElemSize, FpType, Insn, SimdAcrossFpOp, SimdAcrossOp, SimdByElementOp,
    SimdFpCvtOp, SimdFpTwoOp, SimdScalarPairOp, SimdShiftOp, SimdThreeDiffOp, SimdThreeFpOp,
    SimdThreeOp, SimdTwoOp,
};
use tachyon_fp::{Fpcr, Fpsr, RMode};

#[inline(always)]
fn mask(bits: u32) -> u64 {
    if bits >= 64 { u64::MAX } else { (1u64 << bits) - 1 }
}

#[inline(always)]
fn lane(v: u128, bits: u32, i: u32) -> u64 {
    let sh = bits * i;
    if sh >= 128 { 0 } else { ((v >> sh) as u64) & mask(bits) }
}

#[inline(always)]
fn put(v: &mut u128, bits: u32, i: u32, x: u64) {
    let sh = bits * i;
    if sh >= 128 { return; }
    let m = (mask(bits) as u128) << sh;
    *v = (*v & !m) | (((x & mask(bits)) as u128) << sh);
}

/// Set lane starting from an all-zero vector.
#[inline(always)]
fn set_lane(out: &mut u128, bits: u32, i: u32, x: u64) {
    let sh = bits * i;
    *out |= ((x & mask(bits)) as u128) << sh;
}

#[inline(always)]
fn sext(x: u64, bits: u32) -> i64 {
    if bits >= 64 {
        x as i64
    } else {
        ((x << (64 - bits)) as i64) >> (64 - bits)
    }
}

#[inline(always)]
fn sext_i128(x: u64, bits: u32) -> i128 {
    sext(x, bits) as i128
}

#[inline(always)]
fn sat_s(v: i128, bits: u32) -> (u64, bool) {
    let max = (1i128 << (bits - 1)) - 1;
    let min = -(1i128 << (bits - 1));
    if v > max {
        ((max as u64) & mask(bits), true)
    } else if v < min {
        ((min as u64) & mask(bits), true)
    } else {
        ((v as u64) & mask(bits), false)
    }
}

#[inline(always)]
fn sat_u(v: i128, bits: u32) -> (u64, bool) {
    let max = (1i128 << bits) - 1;
    if v < 0 {
        (0, true)
    } else if v > max {
        (max as u64 & mask(bits), true)
    } else {
        ((v as u64) & mask(bits), false)
    }
}

#[inline(always)]
fn fpcr_of(cpu: &Cpu) -> Fpcr {
    Fpcr::from_bits(cpu.fpcr as u32)
}

#[inline(always)]
fn fpsr_qc(cpu: &mut Cpu, sat: bool) {
    if sat {
        cpu.fpsr |= Fpsr::QC as u64;
    }
}

#[inline(always)]
fn set_flags(cpu: &mut Cpu, flags: u32) {
    cpu.fpsr |= flags as u64;
}

/// Register shift used by SSHL/USHL.
fn reg_shift(a: u64, sh_raw: u64, bits: u32, signed: bool) -> u64 {
    let m = mask(bits);
    // ARM takes the shift amount as a signed 8-bit value.
    let sh = (sh_raw as u8 as i8) as i64;
    if sh >= 0 {
        let s = sh as u32;
        if s >= bits {
            0
        } else {
            (a.wrapping_shl(s)) & m
        }
    } else {
        let s = (-sh).min(bits as i64) as u32;
        if signed {
            ((sext(a, bits) >> s) & m as i64) as u64
        } else if s >= bits {
            0
        } else {
            a >> s
        }
    }
}

/// Rounding register shift (SRSHL/URSHL): left for non-negative shift,
/// rounding right for negative shift.
fn reg_shift_round(a: u64, sh_raw: u64, bits: u32, signed: bool) -> u64 {
    let m = mask(bits);
    let sh = (sh_raw as u8 as i8) as i64;
    if sh >= 0 {
        let s = sh as u32;
        if s >= bits {
            0
        } else {
            (a.wrapping_shl(s)) & m
        }
    } else {
        let s_raw = (-sh) as u32;
        let s = s_raw.min(bits);
        if signed {
            (rshr_s(a, s, bits) as u64) & m
        } else if s_raw > bits {
            0
        } else {
            rshr_u(a, s_raw, bits) & m
        }
    }
}

/// Saturating left shift of a signed lane by an immediate amount.
fn sat_shl_s(a: u64, shift: u32, bits: u32) -> (u64, bool) {
    let v = sext_i128(a, bits) * (1i128 << shift);
    sat_s(v, bits)
}

fn sat_shl_u(a: u64, shift: u32, bits: u32) -> (u64, bool) {
    let v = (a as i128) * (1i128 << shift);
    sat_u(v, bits)
}

/// Rounding right shift (signed) by `s` bits on a `bits`-wide signed lane.
fn rshr_s(a: u64, s: u32, bits: u32) -> i128 {
    if s == 0 {
        return sext_i128(a, bits);
    }
    let x = sext_i128(a, bits);
    if s >= bits {
        // (x + 2^(s-1)) >> s is always 0 for x in [-2^(b-1), 2^(b-1)-1]
        0
    } else {
        (x + (1i128 << (s - 1))) >> s
    }
}

fn rshr_u(a: u64, s: u32, bits: u32) -> u64 {
    if s == 0 {
        return a & mask(bits);
    }
    let x = (a & mask(bits)) as u128;
    if s > bits {
        0
    } else {
        ((x + (1u128 << (s - 1))) >> s) as u64
    }
}

/// Saturating register shift (SQSHL/UQSHL/SQRSHL/UQRSHL).
fn sat_reg_shift(a: u64, sh_raw: u64, bits: u32, signed: bool, round: bool) -> (u64, bool) {
    let m = mask(bits);
    let sh = (sh_raw as u8 as i8) as i64;
    if sh >= 0 {
        let s = sh as u32;
        if s >= bits {
            if signed {
                let x = sext_i128(a, bits);
                if x == 0 {
                    (0, false)
                } else if x > 0 {
                    sat_s(i128::MAX, bits)
                } else {
                    sat_s(i128::MIN, bits)
                }
            } else if (a & m) == 0 {
                (0, false)
            } else {
                sat_u(i128::MAX, bits)
            }
        } else if signed {
            let v = sext_i128(a, bits) * (1i128 << s);
            sat_s(v, bits)
        } else {
            let v = ((a & m) as i128) * (1i128 << s);
            sat_u(v, bits)
        }
    } else {
        let s_raw = (-sh) as u32;
        let s = s_raw.min(bits);
        if signed {
            let val = if round {
                rshr_s(a, s, bits)
            } else {
                sext_i128(a, bits) >> s
            };
            ((val as u64) & m, false)
        } else {
            let val = if round {
                if s_raw > bits {
                    0
                } else {
                    rshr_u(a, s_raw, bits)
                }
            } else if s_raw >= bits {
                0
            } else {
                (a & m) >> s
            };
            (val & m, false)
        }
    }
}

// ---------------------------------------------------------------------------
// Three-same integer
// ---------------------------------------------------------------------------

fn exec_three_same(
    cpu: &mut Cpu,
    arr: Arrangement,
    op: SimdThreeOp,
    rm: u8,
    rn: u8,
    rd: u8,
) {
    let bits = arr.elem_bits();
    let n = arr.lanes() as u32;
    let a = cpu.v[rn as usize];
    let b = cpu.v[rm as usize];
    let d = cpu.v[rd as usize];
    let mut out: u128 = 0;
    let mut qc = false;

    // Bitwise ops operate on the full vector.
    match op {
        SimdThreeOp::And | SimdThreeOp::Bic | SimdThreeOp::Orr | SimdThreeOp::Orn
        | SimdThreeOp::Eor | SimdThreeOp::Bsl | SimdThreeOp::Bit | SimdThreeOp::Bif => {
            let full = if arr.q() { u128::MAX } else { u64::MAX as u128 };
            let res = match op {
                SimdThreeOp::And => a & b,
                SimdThreeOp::Bic => a & !b,
                SimdThreeOp::Orr => a | b,
                SimdThreeOp::Orn => a | !b,
                SimdThreeOp::Eor => a ^ b,
                SimdThreeOp::Bsl => (d & a) | (!d & b),
                SimdThreeOp::Bit => d ^ ((d ^ a) & b),
                SimdThreeOp::Bif => d ^ ((d ^ a) & !b),
                _ => unreachable!(),
            };
            cpu.v[rd as usize] = res & full;
            return;
        }
        _ => {}
    }

    if matches!(op, SimdThreeOp::Smaxp | SimdThreeOp::Umaxp | SimdThreeOp::Sminp | SimdThreeOp::Uminp | SimdThreeOp::Addp) {
        let half = n / 2;
        for i in 0..n {
            let src = if i < half { a } else { b };
            let base = 2 * (i % half);
            let x = lane(src, bits, base);
            let y = lane(src, bits, base + 1);
            let r = match op {
                SimdThreeOp::Addp => x.wrapping_add(y) & mask(bits),
                SimdThreeOp::Smaxp => {
                    if sext(x, bits) >= sext(y, bits) { x } else { y }
                }
                SimdThreeOp::Umaxp => x.max(y),
                SimdThreeOp::Sminp => {
                    if sext(x, bits) <= sext(y, bits) { x } else { y }
                }
                SimdThreeOp::Uminp => x.min(y),
                _ => unreachable!(),
            };
            set_lane(&mut out, bits, i, r);
        }
        cpu.v[rd as usize] = out & if arr.q() { u128::MAX } else { u64::MAX as u128 };
        return;
    }

    for i in 0..n {
        let x = lane(a, bits, i);
        let y = lane(b, bits, i);
        let z = lane(d, bits, i);
        let m = mask(bits);
        let sx = sext(x, bits) as i128;
        let sy = sext(y, bits) as i128;
        let r: u64 = match op {
            SimdThreeOp::Shadd => (((sx + sy) >> 1) as u64) & m,
            SimdThreeOp::Uhadd => ((((x as u128) + (y as u128)) >> 1) as u64) & m,
            SimdThreeOp::Srhadd => (((sx + sy + 1) >> 1) as u64) & m,
            SimdThreeOp::Urhadd => ((((x as u128) + (y as u128) + 1) >> 1) as u64) & m,
            SimdThreeOp::Shsub => (((sx - sy) >> 1) as u64) & m,
            SimdThreeOp::Uhsub => ((((x as i128) - (y as i128)) >> 1) as u64) & m,
            SimdThreeOp::Sqadd => {
                let (v, s) = sat_s(sx + sy, bits);
                qc |= s;
                v
            }
            SimdThreeOp::Uqadd => {
                let (v, s) = sat_u((x as i128) + (y as i128), bits);
                qc |= s;
                v
            }
            SimdThreeOp::Sqsub => {
                let (v, s) = sat_s(sx - sy, bits);
                qc |= s;
                v
            }
            SimdThreeOp::Uqsub => {
                let (v, s) = sat_u((x as i128) - (y as i128), bits);
                qc |= s;
                v
            }
            SimdThreeOp::Cmgt => if sx > sy { m } else { 0 },
            SimdThreeOp::Cmhi => if x > y { m } else { 0 },
            SimdThreeOp::Cmge => if sx >= sy { m } else { 0 },
            SimdThreeOp::Cmhs => if x >= y { m } else { 0 },
            SimdThreeOp::Sshl => reg_shift(x, y, bits, true),
            SimdThreeOp::Ushl => reg_shift(x, y, bits, false),
            SimdThreeOp::Sqshl => {
                let (v, s) = sat_reg_shift(x, y, bits, true, false);
                qc |= s;
                v
            }
            SimdThreeOp::Uqshl => {
                let (v, s) = sat_reg_shift(x, y, bits, false, false);
                qc |= s;
                v
            }
            SimdThreeOp::Srshl => reg_shift_round(x, y, bits, true),
            SimdThreeOp::Urshl => reg_shift_round(x, y, bits, false),
            SimdThreeOp::Sqrshl => {
                let (v, s) = sat_reg_shift(x, y, bits, true, true);
                qc |= s;
                v
            }
            SimdThreeOp::Uqrshl => {
                let (v, s) = sat_reg_shift(x, y, bits, false, true);
                qc |= s;
                v
            }
            SimdThreeOp::Smax => if sx >= sy { x } else { y },
            SimdThreeOp::Umax => x.max(y),
            SimdThreeOp::Smin => if sx <= sy { x } else { y },
            SimdThreeOp::Umin => x.min(y),
            SimdThreeOp::Sabd => ((sx - sy).abs() as u64) & m,
            SimdThreeOp::Uabd => if x >= y { x - y } else { y - x },
            SimdThreeOp::Saba => (z + (((sx - sy).abs() as u64) & m)) & m,
            SimdThreeOp::Uaba => (z + if x >= y { x - y } else { y - x }) & m,
            SimdThreeOp::Add => x.wrapping_add(y) & m,
            SimdThreeOp::Sub => x.wrapping_sub(y) & m,
            SimdThreeOp::Cmtst => if (x & y) != 0 { m } else { 0 },
            SimdThreeOp::Cmeq => if x == y { m } else { 0 },
            SimdThreeOp::Mla => (z.wrapping_add(x.wrapping_mul(y))) & m,
            SimdThreeOp::Mls => (z.wrapping_sub(x.wrapping_mul(y))) & m,
            SimdThreeOp::Mul => x.wrapping_mul(y) & m,
            SimdThreeOp::Pmul => tachyon_fp::pmul_u8(x as u8, y as u8) as u64,
            SimdThreeOp::Sqdmulh => {
                if bits == 16 {
                    let r = tachyon_fp::sqdmulh_s16(x as i16, y as i16);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u16 as u64
                } else {
                    let r = tachyon_fp::sqdmulh_s32(x as i32, y as i32);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u32 as u64
                }
            }
            SimdThreeOp::Sqrdmulh => {
                if bits == 16 {
                    let r = tachyon_fp::sqrdmulh_s16(x as i16, y as i16);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u16 as u64
                } else {
                    let r = tachyon_fp::sqrdmulh_s32(x as i32, y as i32);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u32 as u64
                }
            }
            SimdThreeOp::Sqrdmlah => {
                if bits == 16 {
                    let r = tachyon_fp::sqrdmlah_s16(z as i16, x as i16, y as i16);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u16 as u64
                } else {
                    let r = tachyon_fp::sqrdmlah_s32(z as i32, x as i32, y as i32);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u32 as u64
                }
            }
            SimdThreeOp::Sqrdmlsh => {
                if bits == 16 {
                    let r = tachyon_fp::sqrdmlsh_s16(z as i16, x as i16, y as i16);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u16 as u64
                } else {
                    let r = tachyon_fp::sqrdmlsh_s32(z as i32, x as i32, y as i32);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u32 as u64
                }
            }
            _ => 0,
        };
        set_lane(&mut out, bits, i, r);
    }
    let full = if arr.q() { u128::MAX } else { u64::MAX as u128 };
    cpu.v[rd as usize] = out & full;
    fpsr_qc(cpu, qc);
}

// ---------------------------------------------------------------------------
// Two-register miscellaneous
// ---------------------------------------------------------------------------

fn exec_two_reg(cpu: &mut Cpu, arr: Arrangement, op: SimdTwoOp, rn: u8, rd: u8) {
    let bits = arr.elem_bits();
    let n = arr.lanes() as u32;
    let src = cpu.v[rn as usize];
    let dst = cpu.v[rd as usize];
    let mut out: u128 = 0;
    let mut qc = false;
    let m = mask(bits);

    // Narrowing and widening forms.
    match op {
        SimdTwoOp::Xtn | SimdTwoOp::Sqxtn | SimdTwoOp::Uqxtn | SimdTwoOp::Sqxtun => {
            let q = arr.q();
            let active = if q { n / 2 } else { n };
            let sbits = bits * 2;
            let base_out: u128 = if q { dst & (u64::MAX as u128) } else { 0 };
            let mut res = base_out;
            let dest_off = if q { active } else { 0 };
            for i in 0..active {
                let s = lane(src, sbits, i);
                let v = match op {
                    SimdTwoOp::Xtn => s & m,
                    SimdTwoOp::Sqxtn => {
                        if sbits == 16 {
                            let r = tachyon_fp::sqxtn_s16_to_s8(s as i16);
                            qc |= (r.flags & Fpsr::QC) != 0;
                            r.value as u8 as u64
                        } else if sbits == 32 {
                            let r = tachyon_fp::sqxtn_s32_to_s16(s as i32);
                            qc |= (r.flags & Fpsr::QC) != 0;
                            r.value as u16 as u64
                        } else {
                            let r = tachyon_fp::sqxtn_s64_to_s32(s as i64);
                            qc |= (r.flags & Fpsr::QC) != 0;
                            r.value as u32 as u64
                        }
                    }
                    SimdTwoOp::Uqxtn => {
                        if sbits == 16 {
                            let r = tachyon_fp::uqxtn_u16_to_u8(s as u16);
                            qc |= (r.flags & Fpsr::QC) != 0;
                            r.value as u64
                        } else if sbits == 32 {
                            let r = tachyon_fp::uqxtn_u32_to_u16(s as u32);
                            qc |= (r.flags & Fpsr::QC) != 0;
                            r.value as u64
                        } else {
                            let r = tachyon_fp::uqxtn_u64_to_u32(s as u64);
                            qc |= (r.flags & Fpsr::QC) != 0;
                            r.value as u64
                        }
                    }
                    SimdTwoOp::Sqxtun => {
                        if sbits == 16 {
                            let r = tachyon_fp::sqxtun_s16_to_u8(s as i16);
                            qc |= (r.flags & Fpsr::QC) != 0;
                            r.value as u64
                        } else if sbits == 32 {
                            let r = tachyon_fp::sqxtun_s32_to_u16(s as i32);
                            qc |= (r.flags & Fpsr::QC) != 0;
                            r.value as u64
                        } else {
                            let r = tachyon_fp::sqxtun_s64_to_u32(s as i64);
                            qc |= (r.flags & Fpsr::QC) != 0;
                            r.value as u64
                        }
                    }
                    _ => unreachable!(),
                };
                put(&mut res, bits, dest_off + i, v);
            }
            cpu.v[rd as usize] = res;
            fpsr_qc(cpu, qc);
            return;
        }
        SimdTwoOp::Shll => {
            // `arr` describes the narrow source; destination element width is doubled
            // and the destination is always a full 128-bit vector.
            let sbits = bits;
            let dbits = sbits * 2;
            let lanes = 128 / dbits;
            let upper = if n > lanes { lanes } else { 0 }; // SHLL2 widens the upper half
            for i in 0..lanes {
                let s = lane(src, sbits, upper + i);
                set_lane(&mut out, dbits, i, (s << sbits) & mask(dbits));
            }
            cpu.v[rd as usize] = out;
            return;
        }
        SimdTwoOp::Saddlp | SimdTwoOp::Uaddlp | SimdTwoOp::Sadalp | SimdTwoOp::Uadalp => {
            // `arr` describes the narrow source; pairs of source elements are summed
            // into destination elements of double width.
            let sbits = bits;
            let sn = n;
            let dbits = sbits * 2;
            let dn = sn / 2;
            let dm = mask(dbits);
            for i in 0..dn {
                let a = lane(src, sbits, 2 * i);
                let b = lane(src, sbits, 2 * i + 1);
                let sum: i128 = if matches!(op, SimdTwoOp::Saddlp | SimdTwoOp::Sadalp) {
                    sext_i128(a, sbits) + sext_i128(b, sbits)
                } else {
                    (a as i128) + (b as i128)
                };
                let base: i128 = if matches!(op, SimdTwoOp::Sadalp | SimdTwoOp::Uadalp) {
                    if matches!(op, SimdTwoOp::Sadalp) {
                        sext_i128(lane(dst, dbits, i), dbits)
                    } else {
                        lane(dst, dbits, i) as i128
                    }
                } else {
                    0
                };
                set_lane(&mut out, dbits, i, ((base + sum) as u64) & dm);
            }
            let full = if arr.q() { u128::MAX } else { u64::MAX as u128 };
            cpu.v[rd as usize] = out & full;
            return;
        }
        _ => {}
    }

    for i in 0..n {
        let x = lane(src, bits, i);
        let _z = lane(dst, bits, i);
        let sx = sext(x, bits);
        let r: u64 = match op {
            SimdTwoOp::Rev64 => {
                // handled below
                0
            }
            SimdTwoOp::Clz => {
                let v = x << (64 - bits);
                (v.leading_zeros() as u64).min(bits as u64)
            }
            SimdTwoOp::Cls => {
                let sign = (x >> (bits - 1)) & 1;
                let y = if sign != 0 { (!x) & m } else { x };
                let lz = ((y << (64 - bits)).leading_zeros() as u64).min(bits as u64);
                lz.saturating_sub(1)
            }
            SimdTwoOp::Cnt => (x as u8).count_ones() as u64,
            SimdTwoOp::Mvn => (!x) & m,
            SimdTwoOp::Sqabs => {
                if bits == 8 {
                    let r = tachyon_fp::sqabs_s8(x as i8);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u8 as u64
                } else if bits == 16 {
                    let r = tachyon_fp::sqabs_s16(x as i16);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u16 as u64
                } else if bits == 32 {
                    let r = tachyon_fp::sqabs_s32(x as i32);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u32 as u64
                } else {
                    let r = tachyon_fp::sqabs_s64(x as i64);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u64
                }
            }
            SimdTwoOp::Sqneg => {
                if bits == 8 {
                    let r = tachyon_fp::sqneg_s8(x as i8);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u8 as u64
                } else if bits == 16 {
                    let r = tachyon_fp::sqneg_s16(x as i16);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u16 as u64
                } else if bits == 32 {
                    let r = tachyon_fp::sqneg_s32(x as i32);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u32 as u64
                } else {
                    let r = tachyon_fp::sqneg_s64(x as i64);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u64
                }
            }
            SimdTwoOp::Abs => (sx.wrapping_abs() as u64) & m,
            SimdTwoOp::Neg => (sx.wrapping_neg() as u64) & m,
            SimdTwoOp::Suqadd => {
                // Signed saturating accumulate of unsigned value:
                // Vd = SignedSat(SInt(Vd) + UInt(Vn)).
                let z = lane(dst, bits, i);
                let (v, s) = sat_s(sext_i128(z, bits) + x as i128, bits);
                qc |= s;
                v
            }
            SimdTwoOp::Usqadd => {
                // Unsigned saturating accumulate of signed value:
                // Vd = UnsignedSat(UInt(Vd) + SInt(Vn)).
                let z = lane(dst, bits, i);
                let (v, s) = sat_u((z as i128) + sext_i128(x, bits), bits);
                qc |= s;
                v
            }
            SimdTwoOp::CmgtZero => if sx > 0 { m } else { 0 },
            SimdTwoOp::CmgeZero => if sx >= 0 { m } else { 0 },
            SimdTwoOp::CmeqZero => if x == 0 { m } else { 0 },
            SimdTwoOp::CmleZero => if sx <= 0 { m } else { 0 },
            SimdTwoOp::CmltZero => if sx < 0 { m } else { 0 },
            _ => 0,
        };
        set_lane(&mut out, bits, i, r);
    }
    let full = if arr.q() { u128::MAX } else { u64::MAX as u128 };
    let _ = dst;
    cpu.v[rd as usize] = out & full;
    fpsr_qc(cpu, qc);
}

// individual special two-reg ops needing lane reordering
fn exec_two_reg_perm(cpu: &mut Cpu, arr: Arrangement, op: SimdTwoOp, rn: u8, rd: u8) {
    let bits = arr.elem_bits();
    let n = arr.lanes() as u32;
    let src = cpu.v[rn as usize];
    let mut out: u128 = 0;
    match op {
        SimdTwoOp::Rev64 => {
            // Reverse elements within each 64-bit block.
            let per = (64 / bits) as u32;
            let blocks = if arr.q() { 2 } else { 1 };
            for b in 0..blocks {
                for i in 0..per {
                    let v = lane(src, bits, b * per + (per - 1 - i));
                    set_lane(&mut out, bits, b * per + i, v);
                }
            }
        }
        SimdTwoOp::Rev32 => {
            let per = (32 / bits) as u32;
            let blocks = if arr.q() { 4 } else { 2 };
            for b in 0..blocks {
                for i in 0..per {
                    let v = lane(src, bits, b * per + (per - 1 - i));
                    set_lane(&mut out, bits, b * per + i, v);
                }
            }
        }
        SimdTwoOp::Rev16 => {
            let per = (16 / bits) as u32;
            let blocks = if arr.q() { 8 } else { 4 };
            for b in 0..blocks {
                for i in 0..per {
                    let v = lane(src, bits, b * per + (per - 1 - i));
                    set_lane(&mut out, bits, b * per + i, v);
                }
            }
        }
        SimdTwoOp::Rbit => {
            for i in 0..n {
                let v = lane(src, bits, i);
                set_lane(&mut out, bits, i, (v as u8).reverse_bits() as u64);
            }
        }
        _ => {}
    }
    let full = if arr.q() { u128::MAX } else { u64::MAX as u128 };
    cpu.v[rd as usize] = out & full;
}

// ---------------------------------------------------------------------------
// Three-different
// ---------------------------------------------------------------------------

fn exec_three_diff(
    cpu: &mut Cpu,
    arr: Arrangement,
    op: SimdThreeDiffOp,
    rm: u8,
    rn: u8,
    rd: u8,
) {
    let a = cpu.v[rn as usize];
    let b = cpu.v[rm as usize];
    let d = cpu.v[rd as usize];
    let mut qc = false;

    // Narrowing forms: arr is the destination arrangement.
    let narrow = matches!(
        op,
        SimdThreeDiffOp::Addhn
            | SimdThreeDiffOp::Raddhn
            | SimdThreeDiffOp::Subhn
            | SimdThreeDiffOp::Rsubhn
    );
    if narrow {
        let bits = arr.elem_bits();
        let n = arr.lanes() as u32;
        let q = arr.q();
        let active = if q { n / 2 } else { n };
        let sbits = bits * 2;
        let m = mask(bits);
        let mut res: u128 = if q { d & (u64::MAX as u128) } else { 0 };
        let dest_off = if q { active } else { 0 };
        for i in 0..active {
            let x = lane(a, sbits, i);
            let y = lane(b, sbits, i);
            let v = match op {
                SimdThreeDiffOp::Addhn => (x.wrapping_add(y) >> bits) & m,
                SimdThreeDiffOp::Subhn => (x.wrapping_sub(y) >> bits) & m,
                SimdThreeDiffOp::Raddhn => {
                    let sum = (x as u128) + (y as u128) + (1u128 << (bits - 1));
                    ((sum >> bits) as u64) & m
                }
                SimdThreeDiffOp::Rsubhn => {
                    // (x - y + round) on signed/unsigned? ARM RSUBHN: unsigned arithmetic with rounding.
                    let sum = (x as i128) - (y as i128) + (1i128 << (bits - 1));
                    ((sum >> bits) as u64) & m
                }
                _ => 0,
            };
            put(&mut res, bits, dest_off + i, v);
        }
        cpu.v[rd as usize] = res;
        return;
    }

    // Widening forms: arr is the narrow source arrangement (lanes/elem bits).
    let sbits = arr.elem_bits();
    let q = arr.q();
    let total = arr.lanes() as u32;
    let active = if q { total / 2 } else { total };
    let src_off = if q { active } else { 0 };
    let dbits = sbits * 2;
    let m = mask(dbits);
    let mut out: u128 = 0;

    // Wide accumulate forms: Rn holds destination-width elements, Rm holds
    // the narrow source (with Q selecting its low/upper half).
    if matches!(op, SimdThreeDiffOp::Saddw | SimdThreeDiffOp::Uaddw | SimdThreeDiffOp::Ssubw | SimdThreeDiffOp::Usubw) {
        for i in 0..active {
            let wide = lane(a, dbits, i);
            let y = lane(b, sbits, src_off + i);
            let r = match op {
                SimdThreeDiffOp::Saddw => ((sext_i128(wide, dbits) + sext_i128(y, sbits)) as u64) & m,
                SimdThreeDiffOp::Uaddw => (((wide as u128) + (y as u128)) as u64) & m,
                SimdThreeDiffOp::Ssubw => ((sext_i128(wide, dbits) - sext_i128(y, sbits)) as u64) & m,
                SimdThreeDiffOp::Usubw => (((wide as u128).wrapping_sub(y as u128)) as u64) & m,
                _ => unreachable!(),
            };
            set_lane(&mut out, dbits, i, r);
        }
        cpu.v[rd as usize] = out;
        return;
    }

    for i in 0..active {
        let x = lane(a, sbits, src_off + i);
        let y = lane(b, sbits, src_off + i);
        let z = lane(d, dbits, i);
        let sx = sext_i128(x, sbits);
        let sy = sext_i128(y, sbits);
        let r: u64 = match op {
            SimdThreeDiffOp::Saddl => ((sx + sy) as u64) & m,
            SimdThreeDiffOp::Uaddl => ((x as u128 + y as u128) as u64) & m,
            SimdThreeDiffOp::Ssubl => ((sx - sy) as u64) & m,
            SimdThreeDiffOp::Usubl => ((x as i128 - y as i128) as u64) & m,
            SimdThreeDiffOp::Saddw => {
                let zs = sext_i128(z, dbits);
                ((zs + sx) as u64) & m
            }
            SimdThreeDiffOp::Uaddw => ((z as u128 + x as u128) as u64) & m,
            SimdThreeDiffOp::Ssubw => {
                let zs = sext_i128(z, dbits);
                ((zs - sx) as u64) & m
            }
            SimdThreeDiffOp::Usubw => ((z as i128 - x as i128) as u64) & m,
            SimdThreeDiffOp::Sabdl => ((sx - sy).abs() as u64) & m,
            SimdThreeDiffOp::Uabdl => {
                if x >= y { ((x - y) as u64) & m } else { ((y - x) as u64) & m }
            }
            SimdThreeDiffOp::Sabal => {
                let zs = sext_i128(z, dbits);
                ((zs + (sx - sy).abs()) as u64) & m
            }
            SimdThreeDiffOp::Uabal => {
                let diff = if x >= y { x - y } else { y - x };
                ((z as u128 + diff as u128) as u64) & m
            }
            SimdThreeDiffOp::Smlal => ((sext_i128(z, dbits) + sx * sy) as u64) & m,
            SimdThreeDiffOp::Umlal => ((z as u128 + (x as u128) * (y as u128)) as u64) & m,
            SimdThreeDiffOp::Smlsl => ((sext_i128(z, dbits) - sx * sy) as u64) & m,
            SimdThreeDiffOp::Umlsl => ((z as i128 - (x as i128) * (y as i128)) as u64) & m,
            SimdThreeDiffOp::Smull => ((sx * sy) as u64) & m,
            SimdThreeDiffOp::Umull => (((x as u128) * (y as u128)) as u64) & m,
            SimdThreeDiffOp::Sqdmlal | SimdThreeDiffOp::Sqdmlsl | SimdThreeDiffOp::Sqdmull => {
                let prod = 2 * sx * sy;
                let (v, s) = if op == SimdThreeDiffOp::Sqdmull {
                    sat_s(prod, dbits)
                } else if op == SimdThreeDiffOp::Sqdmlal {
                    sat_s(sext_i128(z, dbits) + prod, dbits)
                } else {
                    sat_s(sext_i128(z, dbits) - prod, dbits)
                };
                qc |= s;
                v
            }
            SimdThreeDiffOp::Pmull => {
                // 8-bit polynomial multiply
                tachyon_fp::pmull_u8(x as u8, y as u8) as u64
            }
            _ => 0,
        };
        set_lane(&mut out, dbits, i, r);
    }
    // Widening three-diff always writes the full 128-bit destination.
    cpu.v[rd as usize] = out;
    fpsr_qc(cpu, qc);
}

// ---------------------------------------------------------------------------
// Shift by immediate (vector)
// ---------------------------------------------------------------------------

fn exec_shift_imm(
    cpu: &mut Cpu,
    q: bool,
    elem: ElemSize,
    op: SimdShiftOp,
    shift: u8,
    rn: u8,
    rd: u8,
) {
    let bits = elem.bits();
    let src = cpu.v[rn as usize];
    let dst = cpu.v[rd as usize];
    let mut qc = false;
    let mut out: u128 = 0;

    // Narrowing forms (dest element size = elem, q selects dest half).
    let is_narrow = matches!(
        op,
        SimdShiftOp::Shrn
            | SimdShiftOp::Rshrn
            | SimdShiftOp::Sqshrn
            | SimdShiftOp::Sqrshrn
            | SimdShiftOp::Uqshrn
            | SimdShiftOp::Uqrshrn
            | SimdShiftOp::Sqshrun
            | SimdShiftOp::Sqrshrun
    );
    if is_narrow {
        let active = 64 / bits;
        let sbits = bits * 2;
        let m = mask(bits);
        let mut res: u128 = if q { dst & (u64::MAX as u128) } else { 0 };
        let dest_off = if q { active } else { 0 };
        for i in 0..active {
            let s = lane(src, sbits, i);
            let signed_op = matches!(
                op,
                SimdShiftOp::Sqshrn | SimdShiftOp::Sqrshrn | SimdShiftOp::Sqshrun | SimdShiftOp::Sqrshrun
            );
            let rounded = matches!(
                op,
                SimdShiftOp::Rshrn | SimdShiftOp::Sqrshrn | SimdShiftOp::Uqrshrn | SimdShiftOp::Sqrshrun
            );
            let sh = shift as u32;
            let val: i128 = if signed_op {
                let x = sext_i128(s, sbits);
                if rounded {
                    if sh == 0 { x } else if sh >= sbits { 0 } else { (x + (1i128 << (sh - 1))) >> sh }
                } else {
                    x >> sh.min(sbits)
                }
            } else {
                let x = s as u128;
                if rounded {
                    if sh == 0 { x as i128 } else if sh > sbits { 0 } else { ((x + (1u128 << (sh - 1))) >> sh) as i128 }
                } else if sh >= sbits { 0 } else { (x >> sh) as i128 }
            };
            let v = match op {
                SimdShiftOp::Shrn | SimdShiftOp::Rshrn => (val as u64) & m,
                SimdShiftOp::Sqshrn | SimdShiftOp::Sqrshrn => {
                    let (v, sat) = sat_s(val, bits);
                    qc |= sat;
                    v
                }
                SimdShiftOp::Uqshrn | SimdShiftOp::Uqrshrn => {
                    let (v, sat) = sat_u(val, bits);
                    qc |= sat;
                    v
                }
                SimdShiftOp::Sqshrun | SimdShiftOp::Sqrshrun => {
                    let (v, sat) = sat_u(val, bits);
                    qc |= sat;
                    v
                }
                _ => 0,
            };
            put(&mut res, bits, dest_off + i, v);
        }
        cpu.v[rd as usize] = res;
        fpsr_qc(cpu, qc);
        return;
    }

    // Widening shifts (SSHLL/USHLL): q selects source half, writes full 128-bit dest.
    if matches!(op, SimdShiftOp::Sshll | SimdShiftOp::Ushll) {
        let active = 64 / bits;
        let src_off = if q { active } else { 0 };
        let dbits = bits * 2;
        let dm = mask(dbits);
        for i in 0..active {
            let s = lane(src, bits, src_off + i);
            let r = if op == SimdShiftOp::Sshll {
                ((sext_i128(s, bits) << shift) as u64) & dm
            } else {
                ((s as u128) << shift) as u64 & dm
            };
            set_lane(&mut out, dbits, i, r);
        }
        cpu.v[rd as usize] = out;
        return;
    }

    // Fixed-point conversions (Scvtf/Ucvtf/Fcvtzs/Fcvtzu with fractional bits).
    if matches!(
        op,
        SimdShiftOp::Scvtf | SimdShiftOp::Ucvtf | SimdShiftOp::Fcvtzs | SimdShiftOp::Fcvtzu
    ) {
        let n = if q { 128 / bits } else { 64 / bits };
        let fpcr = fpcr_of(cpu);
        let mut flags = 0u32;
        for i in 0..n {
            let s = lane(src, bits, i);
            let r = fixed_cvt_lane(op, s, bits, shift as u32, fpcr, &mut flags);
            set_lane(&mut out, bits, i, r);
        }
        let full = if q { u128::MAX } else { u64::MAX as u128 };
        cpu.v[rd as usize] = out & full;
        set_flags(cpu, flags);
        return;
    }

    // Regular shifts.
    let n = if q { 128 / bits } else { 64 / bits };
    let sh = shift as u32;
    for i in 0..n {
        let x = lane(src, bits, i);
        let z = lane(dst, bits, i);
        let r = shift_lane(op, x, z, bits, sh, &mut qc);
        set_lane(&mut out, bits, i, r);
    }
    let full = if q { u128::MAX } else { u64::MAX as u128 };
    cpu.v[rd as usize] = out & full;
    fpsr_qc(cpu, qc);
}

/// One lane of a vector/scalar shift-by-immediate operation.
fn shift_lane(op: SimdShiftOp, x: u64, z: u64, bits: u32, sh: u32, qc: &mut bool) -> u64 {
    let m = mask(bits);
    match op {
        SimdShiftOp::Sshr => ((sext(x, bits) >> sh.min(63)) as u64) & m,
        SimdShiftOp::Ushr => if sh >= bits { 0 } else { x >> sh },
        SimdShiftOp::Ssra => {
            let shifted = sext(x, bits) >> sh.min(63);
            ((z as i64).wrapping_add(shifted) as u64) & m
        }
        SimdShiftOp::Usra => (z.wrapping_add(if sh >= bits { 0 } else { x >> sh })) & m,
        SimdShiftOp::Srshr => (rshr_s(x, sh, bits) as u64) & m,
        SimdShiftOp::Urshr => rshr_u(x, sh, bits) & m,
        SimdShiftOp::Srsra => {
            let shifted = rshr_s(x, sh, bits);
            ((sext_i128(z, bits) + shifted) as u64) & m
        }
        SimdShiftOp::Ursra => {
            let shifted = rshr_u(x, sh, bits) as u128;
            ((z as u128 + shifted) as u64) & m
        }
        SimdShiftOp::Sri => {
            // Shift right and insert: keep the top `sh` bits of the destination.
            let shifted = if sh >= bits { 0 } else { x >> sh };
            let keep = if sh >= bits {
                m
            } else if sh == 0 {
                0
            } else {
                (m << (bits - sh)) & m
            };
            (shifted & !keep) | (z & keep)
        }
        SimdShiftOp::Shl => if sh >= bits { 0 } else { (x << sh) & m },
        SimdShiftOp::Sli => {
            let shifted = if sh >= bits { 0 } else { (x << sh) & m };
            let keep = if sh >= bits { m } else if sh == 0 { 0 } else { (1u64 << sh) - 1 };
            (shifted & !keep) | (z & keep)
        }
        SimdShiftOp::Sqshl => {
            let (v, sat) = sat_shl_s(x, sh, bits);
            *qc |= sat;
            v
        }
        SimdShiftOp::Uqshl => {
            let (v, sat) = sat_shl_u(x, sh, bits);
            *qc |= sat;
            v
        }
        SimdShiftOp::Sqshlu => {
            let v = sext_i128(x, bits) << sh.min(127);
            let (v, sat) = sat_u(v, bits);
            *qc |= sat;
            v
        }
        _ => 0,
    }
}

fn exec_scalar_shift(
    cpu: &mut Cpu,
    elem: ElemSize,
    op: SimdShiftOp,
    shift: u8,
    rn: u8,
    rd: u8,
) {
    let bits = elem.bits();
    let src = cpu.v[rn as usize];
    let dst = cpu.v[rd as usize];
    let sh = shift as u32;
    let mut qc = false;
    let res: u64 = match op {
        SimdShiftOp::Shrn
        | SimdShiftOp::Rshrn
        | SimdShiftOp::Sqshrn
        | SimdShiftOp::Sqrshrn
        | SimdShiftOp::Uqshrn
        | SimdShiftOp::Uqrshrn
        | SimdShiftOp::Sqshrun
        | SimdShiftOp::Sqrshrun => {
            let sbits = bits * 2;
            let s = lane(src, sbits, 0);
            let m = mask(bits);
            let signed_op = matches!(
                op,
                SimdShiftOp::Sqshrn | SimdShiftOp::Sqrshrn | SimdShiftOp::Sqshrun | SimdShiftOp::Sqrshrun
            );
            let rounded = matches!(
                op,
                SimdShiftOp::Rshrn | SimdShiftOp::Sqrshrn | SimdShiftOp::Uqrshrn | SimdShiftOp::Sqrshrun
            );
            let val: i128 = if signed_op {
                let x = sext_i128(s, sbits);
                if rounded {
                    if sh == 0 { x } else if sh >= sbits { 0 } else { (x + (1i128 << (sh - 1))) >> sh }
                } else {
                    x >> sh.min(sbits)
                }
            } else {
                let x = s as u128;
                if rounded {
                    if sh == 0 { x as i128 } else if sh > sbits { 0 } else { ((x + (1u128 << (sh - 1))) >> sh) as i128 }
                } else if sh >= sbits { 0 } else { (x >> sh) as i128 }
            };
            match op {
                SimdShiftOp::Shrn | SimdShiftOp::Rshrn => (val as u64) & m,
                SimdShiftOp::Sqshrn | SimdShiftOp::Sqrshrn => {
                    let (v, sat) = sat_s(val, bits);
                    qc |= sat;
                    v
                }
                _ => {
                    let (v, sat) = sat_u(val, bits);
                    qc |= sat;
                    v
                }
            }
        }
        SimdShiftOp::Sshll | SimdShiftOp::Ushll => {
            let sbits = bits / 2;
            let s = lane(src, sbits, 0);
            if op == SimdShiftOp::Sshll {
                ((sext(s, sbits) << sh.min(63)) as u64) & mask(bits)
            } else {
                ((s << sh.min(63)) & mask(bits)) as u64
            }
        }
        SimdShiftOp::Scvtf | SimdShiftOp::Ucvtf | SimdShiftOp::Fcvtzs | SimdShiftOp::Fcvtzu => {
            let fpcr = fpcr_of(cpu);
            let mut flags = 0u32;
            let r = fixed_cvt_lane(op, lane(src, bits, 0), bits, sh, fpcr, &mut flags);
            set_flags(cpu, flags);
            r
        }
        _ => {
            let x = lane(src, bits, 0);
            let z = lane(dst, bits, 0);
            shift_lane(op, x, z, bits, sh, &mut qc)
        }
    };
    cpu.v[rd as usize] = (res & mask(bits)) as u128;
    fpsr_qc(cpu, qc);
}

// ---------------------------------------------------------------------------
// Across lanes and scalar pairwise
// ---------------------------------------------------------------------------

fn exec_across(cpu: &mut Cpu, arr: Arrangement, op: SimdAcrossOp, rn: u8, rd: u8) {
    let bits = arr.elem_bits();
    let n = arr.lanes() as u32;
    let src = cpu.v[rn as usize];
    let m = mask(bits);
    let mut res_bits = bits;
    let res = match op {
        SimdAcrossOp::Saddlv | SimdAcrossOp::Uaddlv => {
            let dbits = bits * 2;
            res_bits = dbits;
            let mut sum: i128 = 0;
            for i in 0..n {
                let x = lane(src, bits, i);
                if op == SimdAcrossOp::Saddlv {
                    sum += sext_i128(x, bits);
                } else {
                    sum += x as i128;
                }
            }
            ((sum as u64) & mask(dbits)) as u64
        }
        SimdAcrossOp::Smaxv => {
            let mut best = sext(lane(src, bits, 0), bits);
            for i in 1..n {
                let x = sext(lane(src, bits, i), bits);
                if x > best { best = x; }
            }
            (best as u64) & m
        }
        SimdAcrossOp::Umaxv => {
            let mut best = lane(src, bits, 0);
            for i in 1..n {
                let x = lane(src, bits, i);
                if x > best { best = x; }
            }
            best
        }
        SimdAcrossOp::Sminv => {
            let mut best = sext(lane(src, bits, 0), bits);
            for i in 1..n {
                let x = sext(lane(src, bits, i), bits);
                if x < best { best = x; }
            }
            (best as u64) & m
        }
        SimdAcrossOp::Uminv => {
            let mut best = lane(src, bits, 0);
            for i in 1..n {
                let x = lane(src, bits, i);
                if x < best { best = x; }
            }
            best
        }
        SimdAcrossOp::Addv => {
            let mut sum = 0u64;
            for i in 0..n {
                sum = sum.wrapping_add(lane(src, bits, i));
            }
            sum & m
        }
    };
    cpu.v[rd as usize] = (res & if res_bits >= 64 { u64::MAX } else { mask(res_bits) }) as u128;
}

fn exec_scalar_addp(cpu: &mut Cpu, rn: u8, rd: u8) {
    let a = cpu.v[rn as usize];
    let x = a as u64;
    let y = (a >> 64) as u64;
    cpu.v[rd as usize] = x.wrapping_add(y) as u128;
}

// ---------------------------------------------------------------------------
// Dot product
// ---------------------------------------------------------------------------

fn exec_dot(cpu: &mut Cpu, q: bool, unsigned: bool, rm: u8, rn: u8, rd: u8) {
    let a = cpu.v[rn as usize];
    let b = cpu.v[rm as usize];
    let d = cpu.v[rd as usize];
    let n = if q { 4u32 } else { 2u32 };
    let mut out: u128 = 0;
    for i in 0..n {
        let acc = lane(d, 32, i) as i64;
        let mut sum = 0i64;
        for k in 0..4 {
            let x = lane(a, 8, 4 * i + k);
            let y = lane(b, 8, 4 * i + k);
            let p = if unsigned {
                (x as i64) * (y as i64)
            } else {
                (x as u8 as i8 as i64) * (y as u8 as i8 as i64)
            };
            sum += p;
        }
        let r = if unsigned {
            ((acc as u64).wrapping_add(sum as u64)) as u32 as u64
        } else {
            (acc.wrapping_add(sum) as u32) as u64
        };
        set_lane(&mut out, 32, i, r);
    }
    let full = if q { u128::MAX } else { u64::MAX as u128 };
    cpu.v[rd as usize] = out & full;
}

// ---------------------------------------------------------------------------
// PMULL
// ---------------------------------------------------------------------------

fn exec_pmull(cpu: &mut Cpu, q: bool, d64: bool, rm: u8, rn: u8, rd: u8) {
    let a = cpu.v[rn as usize];
    let b = cpu.v[rm as usize];
    let mut out: u128 = 0;
    if d64 {
        let x = if q { (a >> 64) as u64 } else { a as u64 };
        let y = if q { (b >> 64) as u64 } else { b as u64 };
        out = tachyon_fp::pmull_u64(x, y);
    } else {
        let off = if q { 8 } else { 0 };
        for i in 0..8u32 {
            let x = ((a >> (8 * (off + i))) & 0xff) as u8;
            let y = ((b >> (8 * (off + i))) & 0xff) as u8;
            set_lane(&mut out, 16, i, tachyon_fp::pmull_u8(x, y) as u64);
        }
    }
    cpu.v[rd as usize] = out;
}


// ---------------------------------------------------------------------------
// Floating-point helpers (per-lane wrappers over tachyon-fp)
// ---------------------------------------------------------------------------

#[inline(always)]
fn fp_bits(t: FpType) -> u32 {
    match t {
        FpType::H => 16,
        FpType::S => 32,
        FpType::D => 64,
    }
}

#[inline(always)]
fn fp_exp_bits(w: u32) -> u32 {
    match w {
        16 => 5,
        32 => 8,
        _ => 11,
    }
}

#[inline(always)]
fn fp_bias(w: u32) -> i32 {
    (1i32 << (fp_exp_bits(w) - 1)) - 1
}

#[inline(always)]
fn fp_frac_bits(w: u32) -> u32 {
    w - 1 - fp_exp_bits(w)
}

#[inline(always)]
fn fp_sign_mask(w: u32) -> u64 {
    1u64 << (w - 1)
}

#[inline(always)]
fn fp_exp_max(w: u32) -> u64 {
    (1u64 << fp_exp_bits(w)) - 1
}

#[inline(always)]
fn fp_frac_mask(w: u32) -> u64 {
    (1u64 << fp_frac_bits(w)) - 1
}

#[inline(always)]
fn fp_is_nan(x: u64, w: u32) -> bool {
    ((x >> fp_frac_bits(w)) & fp_exp_max(w)) == fp_exp_max(w) && (x & fp_frac_mask(w)) != 0
}

#[inline(always)]
fn fp_is_snan(x: u64, w: u32) -> bool {
    if !fp_is_nan(x, w) {
        false
    } else {
        // Quiet bit is the top fraction bit.
        let qbit = 1u64 << (fp_frac_bits(w) - 1);
        (x & qbit) == 0
    }
}

#[inline(always)]
fn fp_is_zero(x: u64, w: u32) -> bool {
    (x & !fp_sign_mask(w)) == 0
}

macro_rules! w2 {
    ($name:ident, $f16:ident, $f32:ident, $f64:ident) => {
        fn $name(a: u64, b: u64, w: u32, fpcr: Fpcr) -> (u64, u32) {
            match w {
                16 => {
                    let r = tachyon_fp::$f16(a as u16, b as u16, fpcr);
                    (r.value as u64, r.flags)
                }
                32 => {
                    let r = tachyon_fp::$f32(a as u32, b as u32, fpcr);
                    (r.value as u64, r.flags)
                }
                _ => {
                    let r = tachyon_fp::$f64(a, b, fpcr);
                    (r.value, r.flags)
                }
            }
        }
    };
}

w2!(fadd_w, fadd_f16, fadd_f32, fadd_f64);
w2!(fsub_w, fsub_f16, fsub_f32, fsub_f64);
w2!(fmul_w, fmul_f16, fmul_f32, fmul_f64);
w2!(fdiv_w, fdiv_f16, fdiv_f32, fdiv_f64);
w2!(fmax_w, fmax_f16, fmax_f32, fmax_f64);
w2!(fmin_w, fmin_f16, fmin_f32, fmin_f64);
w2!(fmaxnm_w, fmaxnm_f16, fmaxnm_f32, fmaxnm_f64);
w2!(fminnm_w, fminnm_f16, fminnm_f32, fminnm_f64);
w2!(frecps_w, frecps_f16, frecps_f32, frecps_f64);
w2!(frsqrts_w, frsqrts_f16, frsqrts_f32, frsqrts_f64);

fn fsqrt_w(a: u64, w: u32, fpcr: Fpcr) -> (u64, u32) {
    match w {
        16 => {
            let r = tachyon_fp::fsqrt_f16(a as u16, fpcr);
            (r.value as u64, r.flags)
        }
        32 => {
            let r = tachyon_fp::fsqrt_f32(a as u32, fpcr);
            (r.value as u64, r.flags)
        }
        _ => {
            let r = tachyon_fp::fsqrt_f64(a, fpcr);
            (r.value, r.flags)
        }
    }
}

fn fmadd_w(a: u64, b: u64, c: u64, w: u32, fpcr: Fpcr) -> (u64, u32) {
    match w {
        16 => {
            let r = tachyon_fp::fmadd_f16(a as u16, b as u16, c as u16, fpcr);
            (r.value as u64, r.flags)
        }
        32 => {
            let r = tachyon_fp::fmadd_f32(a as u32, b as u32, c as u32, fpcr);
            (r.value as u64, r.flags)
        }
        _ => {
            let r = tachyon_fp::fmadd_f64(a, b, c, fpcr);
            (r.value, r.flags)
        }
    }
}

fn fmsub_w(a: u64, b: u64, c: u64, w: u32, fpcr: Fpcr) -> (u64, u32) {
    match w {
        16 => {
            let r = tachyon_fp::fmsub_f16(a as u16, b as u16, c as u16, fpcr);
            (r.value as u64, r.flags)
        }
        32 => {
            let r = tachyon_fp::fmsub_f32(a as u32, b as u32, c as u32, fpcr);
            (r.value as u64, r.flags)
        }
        _ => {
            let r = tachyon_fp::fmsub_f64(a, b, c, fpcr);
            (r.value, r.flags)
        }
    }
}

fn fcmp_w(a: u64, b: u64, w: u32, fpcr: Fpcr) -> (u8, u32) {
    match w {
        16 => {
            let r = tachyon_fp::fcmpe_f16(a as u16, b as u16, fpcr);
            (r.value, r.flags)
        }
        32 => {
            let r = tachyon_fp::fcmpe_f32(a as u32, b as u32, fpcr);
            (r.value, r.flags)
        }
        _ => {
            let r = tachyon_fp::fcmpe_f64(a, b, fpcr);
            (r.value, r.flags)
        }
    }
}

fn fcmp_zero_w(a: u64, w: u32, fpcr: Fpcr) -> (u8, u32) {
    match w {
        16 => {
            let r = tachyon_fp::fcmpe_zero_f16(a as u16, fpcr);
            (r.value, r.flags)
        }
        32 => {
            let r = tachyon_fp::fcmpe_zero_f32(a as u32, fpcr);
            (r.value, r.flags)
        }
        _ => {
            let r = tachyon_fp::fcmpe_zero_f64(a, fpcr);
            (r.value, r.flags)
        }
    }
}

fn fcmp_quiet_w(a: u64, b: u64, w: u32, fpcr: Fpcr) -> (u8, u32) {
    match w {
        16 => { let r = tachyon_fp::fcmp_f16(a as u16, b as u16, fpcr); (r.value, r.flags) }
        32 => { let r = tachyon_fp::fcmp_f32(a as u32, b as u32, fpcr); (r.value, r.flags) }
        _ => { let r = tachyon_fp::fcmp_f64(a, b, fpcr); (r.value, r.flags) }
    }
}

fn fcmp_quiet_zero_w(a: u64, w: u32, fpcr: Fpcr) -> (u8, u32) {
    match w {
        16 => { let r = tachyon_fp::fcmp_zero_f16(a as u16, fpcr); (r.value, r.flags) }
        32 => { let r = tachyon_fp::fcmp_zero_f32(a as u32, fpcr); (r.value, r.flags) }
        _ => { let r = tachyon_fp::fcmp_zero_f64(a, fpcr); (r.value, r.flags) }
    }
}

#[inline(always)]
fn nzcv_eq(nz: u8) -> bool {
    nz == 0b0110
}
#[inline(always)]
fn nzcv_ge(nz: u8) -> bool {
    ((nz >> 3) & 1) == (nz & 1)
}
#[inline(always)]
fn nzcv_gt(nz: u8) -> bool {
    nz == 0b0010
}
#[inline(always)]
fn nzcv_lt(nz: u8) -> bool {
    nz == 0b1000
}
#[inline(always)]
fn nzcv_le(nz: u8) -> bool {
    nz == 0b1000 || nz == 0b0110
}

fn fp_is_inf(x: u64, w: u32) -> bool {
    ((x >> fp_frac_bits(w)) & fp_exp_max(w)) == fp_exp_max(w) && (x & fp_frac_mask(w)) == 0
}

fn fmulx_w(a: u64, b: u64, w: u32, fpcr: Fpcr) -> (u64, u32) {
    if fp_is_nan(a, w) || fp_is_nan(b, w) {
        return fmul_w(a, b, w, fpcr);
    }
    // FMULX: zero times infinity returns 2.0 with the xor sign.
    if (fp_is_zero(a, w) && fp_is_inf(b, w)) || (fp_is_inf(a, w) && fp_is_zero(b, w)) {
        let sign = (((a ^ b) >> (w - 1)) & 1) << (w - 1);
        let two = match w {
            16 => 0x4000u64,
            32 => 0x4000_0000u64,
            _ => 0x4000_0000_0000_0000u64,
        };
        return (sign | two, 0);
    }
    fmul_w(a, b, w, fpcr)
}

fn frint_w(op: SimdFpTwoOp, a: u64, w: u32, fpcr: Fpcr) -> (u64, u32) {
    match (op, w) {
        (SimdFpTwoOp::Frintn, 16) => { let r = tachyon_fp::frintn_f16(a as u16, fpcr); (r.value as u64, r.flags) }
        (SimdFpTwoOp::Frintn, 32) => { let r = tachyon_fp::frintn_f32(a as u32, fpcr); (r.value as u64, r.flags) }
        (SimdFpTwoOp::Frintn, _) => { let r = tachyon_fp::frintn_f64(a, fpcr); (r.value, r.flags) }
        (SimdFpTwoOp::Frintp, 16) => { let r = tachyon_fp::frintp_f16(a as u16, fpcr); (r.value as u64, r.flags) }
        (SimdFpTwoOp::Frintp, 32) => { let r = tachyon_fp::frintp_f32(a as u32, fpcr); (r.value as u64, r.flags) }
        (SimdFpTwoOp::Frintp, _) => { let r = tachyon_fp::frintp_f64(a, fpcr); (r.value, r.flags) }
        (SimdFpTwoOp::Frintm, 16) => { let r = tachyon_fp::frintm_f16(a as u16, fpcr); (r.value as u64, r.flags) }
        (SimdFpTwoOp::Frintm, 32) => { let r = tachyon_fp::frintm_f32(a as u32, fpcr); (r.value as u64, r.flags) }
        (SimdFpTwoOp::Frintm, _) => { let r = tachyon_fp::frintm_f64(a, fpcr); (r.value, r.flags) }
        (SimdFpTwoOp::Frintz, 16) => { let r = tachyon_fp::frintz_f16(a as u16, fpcr); (r.value as u64, r.flags) }
        (SimdFpTwoOp::Frintz, 32) => { let r = tachyon_fp::frintz_f32(a as u32, fpcr); (r.value as u64, r.flags) }
        (SimdFpTwoOp::Frintz, _) => { let r = tachyon_fp::frintz_f64(a, fpcr); (r.value, r.flags) }
        (SimdFpTwoOp::Frinta, 16) => { let r = tachyon_fp::frinta_f16(a as u16, fpcr); (r.value as u64, r.flags) }
        (SimdFpTwoOp::Frinta, 32) => { let r = tachyon_fp::frinta_f32(a as u32, fpcr); (r.value as u64, r.flags) }
        (SimdFpTwoOp::Frinta, _) => { let r = tachyon_fp::frinta_f64(a, fpcr); (r.value, r.flags) }
        (SimdFpTwoOp::Frintx, 16) => { let r = tachyon_fp::frintx_f16(a as u16, fpcr); (r.value as u64, r.flags) }
        (SimdFpTwoOp::Frintx, 32) => { let r = tachyon_fp::frintx_f32(a as u32, fpcr); (r.value as u64, r.flags) }
        (SimdFpTwoOp::Frintx, _) => { let r = tachyon_fp::frintx_f64(a, fpcr); (r.value, r.flags) }
        (SimdFpTwoOp::Frinti, 16) => { let r = tachyon_fp::frinti_f16(a as u16, fpcr); (r.value as u64, r.flags) }
        (SimdFpTwoOp::Frinti, 32) => { let r = tachyon_fp::frinti_f32(a as u32, fpcr); (r.value as u64, r.flags) }
        (SimdFpTwoOp::Frinti, _) => { let r = tachyon_fp::frinti_f64(a, fpcr); (r.value, r.flags) }
        _ => (a, 0),
    }
}

#[inline(always)]
fn fp_zero_bits(sign: bool, w: u32) -> u64 {
    if sign { fp_sign_mask(w) } else { 0 }
}

fn fp_inf_bits(sign: bool, w: u32) -> u64 {
    (if sign { fp_sign_mask(w) } else { 0 }) | (fp_exp_max(w) << fp_frac_bits(w))
}

fn fp_max_finite(sign: bool, w: u32) -> u64 {
    let s = if sign { fp_sign_mask(w) } else { 0 };
    s | ((fp_exp_max(w) - 1) << fp_frac_bits(w)) | fp_frac_mask(w)
}

fn fp_default_nan(w: u32) -> u64 {
    (fp_exp_max(w) << fp_frac_bits(w)) | (1u64 << (fp_frac_bits(w) - 1))
}

/// Round an unsigned magnitude right by `s` bits with the given rounding mode.
fn round_shift_u(sig: u128, s: u32, sign: bool, rmode: RMode) -> (u128, bool) {
    if s == 0 {
        return (sig, false);
    }
    if s >= 128 {
        let inexact = sig != 0;
        let mut k = 0u128;
        match rmode {
            RMode::RP if !sign && inexact => k = 1,
            RMode::RM if sign && inexact => k = 1,
            _ => {}
        }
        return (k, inexact);
    }
    let kept = sig >> s;
    let rem = sig & ((1u128 << s) - 1);
    let guard = s >= 1 && ((rem >> (s - 1)) & 1) != 0;
    let sticky = if s >= 2 { (rem & ((1u128 << (s - 1)) - 1)) != 0 } else { false };
    let inexact = guard || sticky;
    let lsb = (kept & 1) != 0;
    let inc = match rmode {
        RMode::RN => guard && (sticky || lsb),
        RMode::RP => !sign && inexact,
        RMode::RM => sign && inexact,
        RMode::RZ => false,
        RMode::RA => guard,
    };
    (kept + inc as u128, inexact)
}

/// Convert an integer magnitude/sign scaled by 2^-fbits to a float of width w.
fn int_to_fp_scaled(
    mag: u128,
    sign: bool,
    fbits: u32,
    w: u32,
    fpcr: Fpcr,
    flags: &mut u32,
) -> u64 {
    if mag == 0 {
        return fp_zero_bits(false, w);
    }
    let frac_bits = fp_frac_bits(w);
    let bias = fp_bias(w);
    let emin = 1 - bias;
    let emax = bias;
    let rmode = fpcr.rmode();
    let fz = if w == 16 { fpcr.fz16() } else { fpcr.fz() };

    let msb = 127 - mag.leading_zeros() as i32;
    let e = msb - fbits as i32;

    if e < emin {
        // Subnormal destination: grid is 2^(emin - frac_bits).
        // k = mag * 2^(frac_bits - emin - fbits).
        let exp_scale = frac_bits as i32 - emin - fbits as i32;
        let (mut k, inexact) = if exp_scale >= 0 {
            (mag << (exp_scale as u32), false)
        } else {
            round_shift_u(mag, (-exp_scale) as u32, sign, rmode)
        };
        if k >= (1u128 << (frac_bits + 1)) {
            k = 1u128 << frac_bits;
        }
        let mut out_flags = 0u32;
        if inexact {
            out_flags |= Fpsr::UFC | Fpsr::IXC;
        }
        if fz && k < (1u128 << frac_bits) {
            *flags |= Fpsr::UFC;
            return fp_zero_bits(sign, w);
        }
        if k == 0 {
            if inexact {
                *flags |= out_flags;
            }
            return fp_zero_bits(sign, w);
        }
        if k < (1u128 << frac_bits) {
            *flags |= out_flags;
            return (if sign { fp_sign_mask(w) } else { 0 }) | k as u64;
        }
        // Rounded up to the minimum normal value.
        *flags |= out_flags;
        return (if sign { fp_sign_mask(w) } else { 0 })
            | (1u64 << frac_bits)
            | ((k as u64) & fp_frac_mask(w));
    }

    let s = msb - frac_bits as i32;
    let (mut k, inexact) = if s > 0 {
        round_shift_u(mag, s as u32, sign, rmode)
    } else {
        (mag << ((-s) as u32), false)
    };
    let mut e = e;
    if k >= (1u128 << (frac_bits + 1)) {
        k >>= 1;
        e += 1;
    }
    if e > emax {
        *flags |= Fpsr::OFC | Fpsr::IXC;
        let use_inf = match rmode {
            RMode::RN | RMode::RA => true,
            RMode::RZ => false,
            RMode::RP => !sign,
            RMode::RM => sign,
        };
        return if use_inf { fp_inf_bits(sign, w) } else { fp_max_finite(sign, w) };
    }
    if inexact {
        *flags |= Fpsr::IXC;
    }
    let expfield = (e + bias) as u64;
    (if sign { fp_sign_mask(w) } else { 0 })
        | (expfield << frac_bits)
        | ((k as u64) & fp_frac_mask(w))
}

/// Convert a float of width w to an integer of width w, scaled by 2^fbits,
/// rounding per `rmode` (RZ for fixed point, fixed mode for FCVT*).
fn fp_to_int_scaled(
    bits: u64,
    w: u32,
    fbits: u32,
    rmode: RMode,
    signed: bool,
    fpcr: Fpcr,
) -> (u64, u32) {
    let frac_bits = fp_frac_bits(w);
    let bias = fp_bias(w);
    let sign_bit = fp_sign_mask(w);
    let sign = (bits & sign_bit) != 0;
    let expfield = ((bits >> frac_bits) & fp_exp_max(w)) as u32;
    let frac = bits & fp_frac_mask(w);
    let mut flags = 0u32;

    if expfield == fp_exp_max(w) as u32 {
        if frac == 0 {
            // Infinity.
            let maxv = if signed {
                (1u64 << (w - 1)) - 1
            } else {
                mask(w)
            };
            let minv = if signed { 1u64 << (w - 1) } else { 0 };
            let val = if sign { minv } else { maxv };
            return (val & mask(w), flags | Fpsr::IOC);
        } else {
            return (0, flags | Fpsr::IOC);
        }
    }

    // Unpack finite values.
    let (sig, exp): (u64, i32);
    if expfield == 0 {
        if frac == 0 {
            return (0, flags);
        }
        let fz = if w == 16 { fpcr.fz16() } else { fpcr.fz() };
        if fz {
            if w != 16 {
                flags |= Fpsr::IDC;
            }
            return (0, flags);
        }
        let k = 63 - frac.leading_zeros() as i32;
        let shift = frac_bits as i32 - k;
        sig = frac << shift;
        exp = 1 - bias - shift;
    } else {
        sig = (1u64 << frac_bits) | frac;
        exp = expfield as i32 - bias;
    }

    let f = frac_bits as i32 - exp - fbits as i32;
    let mut inexact = false;
    let mag: u128;
    if f > 0 {
        let (k, inx) = round_shift_u(sig as u128, f as u32, sign, rmode);
        mag = k;
        inexact = inx;
    } else {
        let sh = -f;
        let sbits = 64 - sig.leading_zeros() as i32;
        if sh >= 128 || sbits + sh > 127 {
            let maxv = if signed { (1u64 << (w - 1)) - 1 } else { mask(w) };
            let minv = if signed { 1u64 << (w - 1) } else { 0 };
            let val = if signed {
                if sign { minv } else { maxv }
            } else if sign {
                0
            } else {
                maxv
            };
            return (val & mask(w), flags | Fpsr::IOC);
        }
        mag = (sig as u128) << (sh as u32);
    }

    if signed {
        let lim_pos = (1u128 << (w - 1)) - 1;
        let lim_neg = 1u128 << (w - 1);
        if sign && mag > 0 {
            if mag > lim_neg {
                return (((-(lim_neg as i128)) as u64) & mask(w), flags | Fpsr::IOC);
            }
            let v = (-(mag as i128)) as u64 & mask(w);
            if inexact {
                flags |= Fpsr::IXC;
            }
            (v, flags)
        } else {
            if mag > lim_pos {
                return (lim_pos as u64 & mask(w), flags | Fpsr::IOC);
            }
            if inexact {
                flags |= Fpsr::IXC;
            }
            ((mag as u64) & mask(w), flags)
        }
    } else {
        if mag == 0 {
            if inexact {
                flags |= Fpsr::IXC;
            }
            return (0, flags);
        }
        if sign {
            return (0, flags | Fpsr::IOC);
        }
        let lim: u128 = mask(w) as u128;
        if mag > lim {
            return (lim as u64, flags | Fpsr::IOC);
        }
        if inexact {
            flags |= Fpsr::IXC;
        }
        ((mag as u64) & mask(w), flags)
    }
}

/// Fixed-point shift-immediate conversions (SCVTF/UCVTF/FCVTZS/FCVTZU with #fbits).
fn fixed_cvt_lane(
    op: SimdShiftOp,
    s: u64,
    bits: u32,
    shift: u32,
    fpcr: Fpcr,
    flags: &mut u32,
) -> u64 {
    match op {
        SimdShiftOp::Scvtf | SimdShiftOp::Ucvtf => {
            let signed = op == SimdShiftOp::Scvtf;
            let (neg, mag): (bool, u128) = if signed {
                let v = sext(s, bits);
                if v < 0 {
                    (true, (v as i128).wrapping_neg() as u128)
                } else {
                    (false, v as u128)
                }
            } else {
                (false, (s & mask(bits)) as u128)
            };
            int_to_fp_scaled(mag, neg, shift, bits, fpcr, flags)
        }
        SimdShiftOp::Fcvtzs => {
            let (v, f) = fp_to_int_scaled(s, bits, shift, RMode::RZ, true, fpcr);
            *flags |= f;
            v
        }
        SimdShiftOp::Fcvtzu => {
            let (v, f) = fp_to_int_scaled(s, bits, shift, RMode::RZ, false, fpcr);
            *flags |= f;
            v
        }
        _ => 0,
    }
}

// ---------------------------------------------------------------------------
// FP three-same
// ---------------------------------------------------------------------------

fn exec_three_same_fp(
    cpu: &mut Cpu,
    scalar: bool,
    q: bool,
    ftype: FpType,
    op: SimdThreeFpOp,
    rm: u8,
    rn: u8,
    rd: u8,
) {
    let w = fp_bits(ftype);
    let lanes = if scalar {
        1u32
    } else {
        ((if q { 128 } else { 64 }) / w) as u32
    };
    let a = cpu.v[rn as usize];
    let b = cpu.v[rm as usize];
    let d = cpu.v[rd as usize];
    let fpcr = fpcr_of(cpu);
    let mut out: u128 = 0;
    let mut flags = 0u32;
    let mut qc = false;
    let m = mask(w);

    // FP16 integer SQRDMLAH/SQRDMLSH encodings in the FP16 space.
    if matches!(op, SimdThreeFpOp::Sqrdmlah | SimdThreeFpOp::Sqrdmlsh) {
        for i in 0..lanes {
            let x = lane(a, 16, i) as i16;
            let y = lane(b, 16, i) as i16;
            let z = lane(d, 16, i) as i16;
            let r = if op == SimdThreeFpOp::Sqrdmlah {
                tachyon_fp::sqrdmlah_s16(z, x, y)
            } else {
                tachyon_fp::sqrdmlsh_s16(z, x, y)
            };
            qc |= (r.flags & Fpsr::QC) != 0;
            set_lane(&mut out, 16, i, r.value as u16 as u64);
        }
        cpu.v[rd as usize] = out;
        fpsr_qc(cpu, qc);
        return;
    }

    if matches!(
        op,
        SimdThreeFpOp::Faddp
            | SimdThreeFpOp::Fmaxp
            | SimdThreeFpOp::Fminp
            | SimdThreeFpOp::Fmaxnmp
            | SimdThreeFpOp::Fminnmp
    ) {
        let half = lanes / 2;
        for i in 0..lanes {
            let src = if i < half { a } else { b };
            let base = 2 * (i % half);
            let x = lane(src, w, base);
            let y = lane(src, w, base + 1);
            let (v, f) = match op {
                SimdThreeFpOp::Faddp => fadd_w(x, y, w, fpcr),
                SimdThreeFpOp::Fmaxp => fmax_w(x, y, w, fpcr),
                SimdThreeFpOp::Fminp => fmin_w(x, y, w, fpcr),
                SimdThreeFpOp::Fmaxnmp => fmaxnm_w(x, y, w, fpcr),
                SimdThreeFpOp::Fminnmp => fminnm_w(x, y, w, fpcr),
                _ => unreachable!(),
            };
            flags |= f;
            set_lane(&mut out, w, i, v);
        }
        cpu.v[rd as usize] = out;
        set_flags(cpu, flags);
        return;
    }

    for i in 0..lanes {
        let x = lane(a, w, i);
        let y = lane(b, w, i);
        let z = lane(d, w, i);
        let r: u64;
        match op {
            SimdThreeFpOp::Fadd => { let (v, f) = fadd_w(x, y, w, fpcr); flags |= f; r = v; }
            SimdThreeFpOp::Fsub => { let (v, f) = fsub_w(x, y, w, fpcr); flags |= f; r = v; }
            SimdThreeFpOp::Fmul => { let (v, f) = fmul_w(x, y, w, fpcr); flags |= f; r = v; }
            SimdThreeFpOp::Fdiv => { let (v, f) = fdiv_w(x, y, w, fpcr); flags |= f; r = v; }
            SimdThreeFpOp::Fmla => { let (v, f) = fmadd_w(x, y, z, w, fpcr); flags |= f; r = v; }
            SimdThreeFpOp::Fmls => { let (v, f) = fmsub_w(x, y, z, w, fpcr); flags |= f; r = v; }
            SimdThreeFpOp::Fmax => { let (v, f) = fmax_w(x, y, w, fpcr); flags |= f; r = v; }
            SimdThreeFpOp::Fmin => { let (v, f) = fmin_w(x, y, w, fpcr); flags |= f; r = v; }
            SimdThreeFpOp::Fmaxnm => { let (v, f) = fmaxnm_w(x, y, w, fpcr); flags |= f; r = v; }
            SimdThreeFpOp::Fminnm => { let (v, f) = fminnm_w(x, y, w, fpcr); flags |= f; r = v; }
            SimdThreeFpOp::Fmulx => { let (v, f) = fmulx_w(x, y, w, fpcr); flags |= f; r = v; }
            SimdThreeFpOp::Fabd => {
                let (v, f) = fsub_w(x, y, w, fpcr);
                flags |= f;
                r = v & !fp_sign_mask(w);
            }
            SimdThreeFpOp::Frecps => { let (v, f) = frecps_w(x, y, w, fpcr); flags |= f; r = v; }
            SimdThreeFpOp::Frsqrts => { let (v, f) = frsqrts_w(x, y, w, fpcr); flags |= f; r = v; }
            SimdThreeFpOp::Fcmeq => {
                let (nz, f) = fcmp_quiet_w(x, y, w, fpcr);
                flags |= f;
                r = if nzcv_eq(nz) { m } else { 0 };
            }
            SimdThreeFpOp::Fcmge => {
                let (nz, f) = fcmp_w(x, y, w, fpcr);
                flags |= f;
                r = if nzcv_ge(nz) { m } else { 0 };
            }
            SimdThreeFpOp::Fcmgt => {
                let (nz, f) = fcmp_w(x, y, w, fpcr);
                flags |= f;
                r = if nzcv_gt(nz) { m } else { 0 };
            }
            SimdThreeFpOp::Facge => {
                let (nz, f) = fcmp_w(x & !fp_sign_mask(w), y & !fp_sign_mask(w), w, fpcr);
                flags |= f;
                r = if nzcv_ge(nz) { m } else { 0 };
            }
            SimdThreeFpOp::Facgt => {
                let (nz, f) = fcmp_w(x & !fp_sign_mask(w), y & !fp_sign_mask(w), w, fpcr);
                flags |= f;
                r = if nzcv_gt(nz) { m } else { 0 };
            }
            SimdThreeFpOp::Faddp | SimdThreeFpOp::Fmaxp | SimdThreeFpOp::Fminp
            | SimdThreeFpOp::Fmaxnmp | SimdThreeFpOp::Fminnmp
            | SimdThreeFpOp::Sqrdmlah | SimdThreeFpOp::Sqrdmlsh => unreachable!(),
        }
        set_lane(&mut out, w, i, r);
    }
    cpu.v[rd as usize] = out;
    set_flags(cpu, flags);
}

// ---------------------------------------------------------------------------
// FP two-register miscellaneous
// ---------------------------------------------------------------------------

fn frecpx_w(a: u64, w: u32, fpcr: Fpcr) -> (u64, u32) {
    if fp_is_nan(a, w) {
        let mut flags = 0u32;
        if fp_is_snan(a, w) {
            flags |= Fpsr::IOC;
        }
        let out = if fpcr.dn() {
            fp_default_nan(w)
        } else {
            let qbit = 1u64 << (fp_frac_bits(w) - 1);
            a | qbit
        };
        return (out, flags);
    }
    let sign = (a & fp_sign_mask(w)) != 0;
    let frac_bits = fp_frac_bits(w);
    let bias = fp_bias(w);
    let expfield = ((a >> frac_bits) & fp_exp_max(w)) as i32;
    let mut flags = 0u32;
    // FZ flush of a subnormal input raises IDC for S/D (not H).
    if expfield == 0 && (a & fp_frac_mask(w)) != 0 && w != 16 && fpcr.fz() {
        flags |= Fpsr::IDC;
    }
    let max_expfield = (2 * bias) as i32;
    let mut out_exp = 2 * bias + 1 - expfield;
    if out_exp > max_expfield {
        out_exp = max_expfield;
    }
    let signbit = if sign { fp_sign_mask(w) } else { 0 };
    if out_exp <= 0 {
        return (signbit, flags);
    }
    (signbit | ((out_exp as u64) << frac_bits), flags)
}

static TREC: [u8; 256] = [
    255, 253, 251, 249, 247, 245, 243, 241, 240, 238, 236, 234, 232, 230, 229, 227,
    225, 223, 221, 220, 218, 216, 215, 213, 211, 210, 208, 206, 205, 203, 201, 200,
    198, 197, 195, 194, 192, 191, 189, 188, 186, 185, 183, 182, 180, 179, 177, 176,
    174, 173, 172, 170, 169, 167, 166, 165, 163, 162, 161, 159, 158, 157, 156, 154,
    153, 152, 150, 149, 148, 147, 145, 144, 143, 142, 141, 139, 138, 137, 136, 135,
    134, 132, 131, 130, 129, 128, 127, 126, 124, 123, 122, 121, 120, 119, 118, 117,
    116, 115, 114, 113, 112, 111, 110, 109, 108, 107, 106, 105, 104, 103, 102, 101,
    100, 99, 98, 97, 96, 95, 94, 93, 92, 91, 90, 89, 88, 88, 87, 86,
    85, 84, 83, 82, 81, 81, 80, 79, 78, 77, 76, 75, 75, 74, 73, 72,
    71, 70, 70, 69, 68, 67, 66, 66, 65, 64, 63, 63, 62, 61, 60, 59,
    59, 58, 57, 56, 56, 55, 54, 53, 53, 52, 51, 51, 50, 49, 48, 48,
    47, 46, 46, 45, 44, 44, 43, 42, 42, 41, 40, 40, 39, 38, 38, 37,
    36, 36, 35, 34, 34, 33, 32, 32, 31, 30, 30, 29, 29, 28, 27, 27,
    26, 26, 25, 24, 24, 23, 23, 22, 21, 21, 20, 20, 19, 18, 18, 17,
    17, 16, 16, 15, 15, 14, 13, 13, 12, 12, 11, 11, 10, 10, 9, 9,
    8, 7, 7, 6, 6, 5, 5, 4, 4, 3, 3, 2, 2, 1, 1, 0,
];
static TA: [u8; 128] = [
    255, 253, 251, 249, 247, 245, 243, 242, 240, 238, 236, 234, 233, 231, 229, 228,
    226, 224, 223, 221, 219, 218, 216, 215, 213, 212, 210, 209, 207, 206, 204, 203,
    201, 200, 198, 197, 196, 194, 193, 192, 190, 189, 188, 186, 185, 184, 183, 181,
    180, 179, 178, 176, 175, 174, 173, 172, 170, 169, 168, 167, 166, 165, 164, 163,
    162, 160, 159, 158, 157, 156, 155, 154, 153, 152, 151, 150, 149, 148, 147, 146,
    145, 144, 143, 142, 141, 140, 140, 139, 138, 137, 136, 135, 134, 133, 132, 131,
    131, 130, 129, 128, 127, 126, 126, 125, 124, 123, 122, 121, 121, 120, 119, 118,
    118, 117, 116, 115, 114, 114, 113, 112, 111, 111, 110, 109, 109, 108, 107, 106,
];
static TB: [u8; 128] = [
    105, 104, 103, 101, 100, 99, 97, 96, 95, 93, 92, 91, 90, 88, 87, 86,
    85, 84, 82, 81, 80, 79, 78, 77, 76, 75, 74, 72, 71, 70, 69, 68,
    67, 66, 65, 64, 63, 62, 61, 60, 60, 59, 58, 57, 56, 55, 54, 53,
    52, 51, 51, 50, 49, 48, 47, 46, 46, 45, 44, 43, 42, 42, 41, 40,
    39, 38, 38, 37, 36, 35, 35, 34, 33, 33, 32, 31, 30, 30, 29, 28,
    28, 27, 26, 26, 25, 24, 24, 23, 22, 22, 21, 20, 20, 19, 19, 18,
    17, 17, 16, 16, 15, 14, 14, 13, 13, 12, 11, 11, 10, 10, 9, 9,
    8, 8, 7, 6, 6, 5, 5, 4, 4, 3, 3, 2, 2, 1, 1, 0,
];

fn urecpe_lane(x: u32) -> u32 {
    if x < 0x8000_0000 {
        0xffff_ffff
    } else {
        let idx = ((x >> 23) - 256) as usize;
        ((256 + TREC[idx] as u32) << 23) & 0xffff_ffff
    }
}

fn ursqrte_lane(x: u32) -> u32 {
    if x < 0x4000_0000 {
        0xffff_ffff
    } else if x < 0x8000_0000 {
        let idx = ((x >> 23) - 128) as usize;
        ((256 + TA[idx] as u32) << 23) & 0xffff_ffff
    } else {
        let idx = ((x >> 24) - 128) as usize;
        ((256 + TB[idx] as u32) << 23) & 0xffff_ffff
    }
}

fn exec_fp_two_reg(
    cpu: &mut Cpu,
    scalar: bool,
    q: bool,
    ftype: FpType,
    op: SimdFpTwoOp,
    rn: u8,
    rd: u8,
) {
    let w = fp_bits(ftype);
    let lanes = if scalar {
        1u32
    } else {
        ((if q { 128 } else { 64 }) / w) as u32
    };
    let src = cpu.v[rn as usize];
    let fpcr = fpcr_of(cpu);
    let mut out: u128 = 0;
    let mut flags = 0u32;
    let m = mask(w);

    for i in 0..lanes {
        let x = lane(src, w, i);
        let r: u64 = match op {
            SimdFpTwoOp::Fabs => x & !fp_sign_mask(w),
            SimdFpTwoOp::Fneg => x ^ fp_sign_mask(w),
            SimdFpTwoOp::Fsqrt => {
                let (v, f) = fsqrt_w(x, w, fpcr);
                flags |= f;
                v
            }
            SimdFpTwoOp::Frecpe => {
                let (v, f) = match w {
                    16 => { let r = tachyon_fp::frecpe_f16(x as u16, fpcr); (r.value as u64, r.flags) }
                    32 => { let r = tachyon_fp::frecpe_f32(x as u32, fpcr); (r.value as u64, r.flags) }
                    _ => { let r = tachyon_fp::frecpe_f64(x, fpcr); (r.value, r.flags) }
                };
                flags |= f;
                v
            }
            SimdFpTwoOp::Frsqrte => {
                let (v, f) = match w {
                    16 => { let r = tachyon_fp::frsqrte_f16(x as u16, fpcr); (r.value as u64, r.flags) }
                    32 => { let r = tachyon_fp::frsqrte_f32(x as u32, fpcr); (r.value as u64, r.flags) }
                    _ => { let r = tachyon_fp::frsqrte_f64(x, fpcr); (r.value, r.flags) }
                };
                flags |= f;
                v
            }
            SimdFpTwoOp::Urecpe => {
                if w == 32 { urecpe_lane(x as u32) as u64 } else { 0 }
            }
            SimdFpTwoOp::Ursqrte => {
                if w == 32 { ursqrte_lane(x as u32) as u64 } else { 0 }
            }
            SimdFpTwoOp::Frintn | SimdFpTwoOp::Frintp | SimdFpTwoOp::Frintm
            | SimdFpTwoOp::Frintz | SimdFpTwoOp::Frinta | SimdFpTwoOp::Frintx
            | SimdFpTwoOp::Frinti => {
                let (v, f) = frint_w(op, x, w, fpcr);
                flags |= f;
                v
            }
            SimdFpTwoOp::Fcvtns | SimdFpTwoOp::Fcvtnu | SimdFpTwoOp::Fcvtps
            | SimdFpTwoOp::Fcvtpu | SimdFpTwoOp::Fcvtms | SimdFpTwoOp::Fcvtmu
            | SimdFpTwoOp::Fcvtzs | SimdFpTwoOp::Fcvtzu | SimdFpTwoOp::Fcvtas
            | SimdFpTwoOp::Fcvtau => {
                let (rm, signed) = match op {
                    SimdFpTwoOp::Fcvtns => (RMode::RN, true),
                    SimdFpTwoOp::Fcvtnu => (RMode::RN, false),
                    SimdFpTwoOp::Fcvtps => (RMode::RP, true),
                    SimdFpTwoOp::Fcvtpu => (RMode::RP, false),
                    SimdFpTwoOp::Fcvtms => (RMode::RM, true),
                    SimdFpTwoOp::Fcvtmu => (RMode::RM, false),
                    SimdFpTwoOp::Fcvtzs => (RMode::RZ, true),
                    SimdFpTwoOp::Fcvtzu => (RMode::RZ, false),
                    SimdFpTwoOp::Fcvtas => (RMode::RA, true),
                    _ => (RMode::RA, false),
                };
                let (v, f) = fp_to_int_scaled(x, w, 0, rm, signed, fpcr);
                flags |= f;
                v
            }
            SimdFpTwoOp::Scvtf | SimdFpTwoOp::Ucvtf => {
                let signed = op == SimdFpTwoOp::Scvtf;
                let (neg, mag): (bool, u128) = if signed {
                    let v = sext(x, w);
                    if v < 0 {
                        (true, (v as i128).wrapping_neg() as u128)
                    } else {
                        (false, v as u128)
                    }
                } else {
                    (false, (x & m) as u128)
                };
                let mut f = 0u32;
                let v = int_to_fp_scaled(mag, neg, 0, w, fpcr, &mut f);
                flags |= f;
                v
            }
            SimdFpTwoOp::FcmgtZero | SimdFpTwoOp::FcmgeZero | SimdFpTwoOp::FcmeqZero
            | SimdFpTwoOp::FcmleZero | SimdFpTwoOp::FcmltZero => {
                let (nz, f) = if op == SimdFpTwoOp::FcmeqZero {
                    fcmp_quiet_zero_w(x, w, fpcr)
                } else {
                    fcmp_zero_w(x, w, fpcr)
                };
                flags |= f;
                let cond = match op {
                    SimdFpTwoOp::FcmgtZero => nzcv_gt(nz),
                    SimdFpTwoOp::FcmgeZero => nzcv_ge(nz),
                    SimdFpTwoOp::FcmeqZero => nzcv_eq(nz),
                    SimdFpTwoOp::FcmleZero => nzcv_le(nz),
                    _ => nzcv_lt(nz),
                };
                if cond { m } else { 0 }
            }
            SimdFpTwoOp::Frecpx => {
                let (v, f) = frecpx_w(x, w, fpcr);
                flags |= f;
                v
            }
        };
        set_lane(&mut out, w, i, r);
    }
    cpu.v[rd as usize] = out;
    set_flags(cpu, flags);
}

// ---------------------------------------------------------------------------
// Vector FP precision conversion (FCVTN/FCVTL/FCVTXN)
// ---------------------------------------------------------------------------

fn round_to_odd_narrow(x: u64, src: FpType, dst: FpType, fpcr: Fpcr, flags: &mut u32) -> u64 {
    let ws = fp_bits(src);
    let wd = fp_bits(dst);
    let fcr = fpcr.with_rmode(RMode::RZ);
    let (v, f) = match (src, dst) {
        (FpType::S, FpType::H) => {
            let r = tachyon_fp::fcvt_f32_to_f16(x as u32, fcr);
            (r.value as u64, r.flags)
        }
        (FpType::D, FpType::S) => {
            let r = tachyon_fp::fcvt_f64_to_f32(x, fcr);
            (r.value as u64, r.flags)
        }
        _ => return 0,
    };
    *flags |= f;
    if !fp_is_nan(x, ws) && (f & Fpsr::IXC) != 0 {
        // Round-to-odd: if inexact, force the LSB of the significand to 1.
        v | 1
    } else {
        v
    }
    .min(mask(wd))
}

fn exec_fp_convert(
    cpu: &mut Cpu,
    scalar: bool,
    q: bool,
    op: SimdFpCvtOp,
    src: FpType,
    dst: FpType,
    rn: u8,
    rd: u8,
) {
    let ws = fp_bits(src);
    let wd = fp_bits(dst);
    let srcv = cpu.v[rn as usize];
    let dstv = cpu.v[rd as usize];
    let fpcr = fpcr_of(cpu);
    let mut out: u128 = 0;
    let mut flags = 0u32;

    if scalar {
        let x = lane(srcv, ws, 0);
        let r = if op == SimdFpCvtOp::Fcvtxn {
            round_to_odd_narrow(x, src, dst, fpcr, &mut flags)
        } else {
            let (v, f) = match (src, dst) {
                (FpType::S, FpType::H) => {
                    let r = tachyon_fp::fcvt_f32_to_f16(x as u32, fpcr);
                    (r.value as u64, r.flags)
                }
                (FpType::D, FpType::S) => {
                    let r = tachyon_fp::fcvt_f64_to_f32(x, fpcr);
                    (r.value as u64, r.flags)
                }
                (FpType::H, FpType::S) => {
                    let r = tachyon_fp::fcvt_f16_to_f32(x as u16, fpcr);
                    (r.value as u64, r.flags)
                }
                (FpType::S, FpType::D) => {
                    let r = tachyon_fp::fcvt_f32_to_f64(x as u32, fpcr);
                    (r.value, r.flags)
                }
                _ => (0, 0),
            };
            flags |= f;
            v
        };
        cpu.v[rd as usize] = (r & mask(wd)) as u128;
        set_flags(cpu, flags);
        return;
    }

    match op {
        SimdFpCvtOp::Fcvtn | SimdFpCvtOp::Fcvtxn => {
            let active = (128 / ws) as u32;
            let mut res: u128 = if q { dstv & (u64::MAX as u128) } else { 0 };
            let dest_off = if q { active } else { 0 };
            for i in 0..active {
                let x = lane(srcv, ws, i);
                let r = if op == SimdFpCvtOp::Fcvtxn {
                    round_to_odd_narrow(x, src, dst, fpcr, &mut flags)
                } else {
                    let (v, f) = match (src, dst) {
                        (FpType::S, FpType::H) => {
                            let r = tachyon_fp::fcvt_f32_to_f16(x as u32, fpcr);
                            (r.value as u64, r.flags)
                        }
                        (FpType::D, FpType::S) => {
                            let r = tachyon_fp::fcvt_f64_to_f32(x, fpcr);
                            (r.value as u64, r.flags)
                        }
                        _ => (0, 0),
                    };
                    flags |= f;
                    v
                };
                put(&mut res, wd, dest_off + i, r);
            }
            cpu.v[rd as usize] = res;
        }
        SimdFpCvtOp::Fcvtl => {
            let active = (128 / wd) as u32;
            let src_off = if q { active } else { 0 };
            for i in 0..active {
                let x = lane(srcv, ws, src_off + i);
                let (v, f) = match (src, dst) {
                    (FpType::H, FpType::S) => {
                        let r = tachyon_fp::fcvt_f16_to_f32(x as u16, fpcr);
                        (r.value as u64, r.flags)
                    }
                    (FpType::S, FpType::D) => {
                        let r = tachyon_fp::fcvt_f32_to_f64(x as u32, fpcr);
                        (r.value, r.flags)
                    }
                    _ => (0, 0),
                };
                flags |= f;
                set_lane(&mut out, wd, i, v);
            }
            cpu.v[rd as usize] = out;
        }
    }
    set_flags(cpu, flags);
}

// ---------------------------------------------------------------------------
// Across-lanes FP reductions and scalar pairwise FP
// ---------------------------------------------------------------------------

fn exec_across_fp(
    cpu: &mut Cpu,
    q: bool,
    ftype: FpType,
    op: SimdAcrossFpOp,
    rn: u8,
    rd: u8,
) {
    let w = fp_bits(ftype);
    let lanes = if ftype == FpType::H {
        if q { 8u32 } else { 4u32 }
    } else {
        4u32
    };
    let src = cpu.v[rn as usize];
    let fpcr = fpcr_of(cpu);
    let mut acc = lane(src, w, 0);
    let mut flags = 0u32;
    for i in 1..lanes {
        let x = lane(src, w, i);
        let (v, f) = match op {
            SimdAcrossFpOp::Fmaxv => fmax_w(acc, x, w, fpcr),
            SimdAcrossFpOp::Fminv => fmin_w(acc, x, w, fpcr),
            SimdAcrossFpOp::Fmaxnmv => fmaxnm_w(acc, x, w, fpcr),
            SimdAcrossFpOp::Fminnmv => fminnm_w(acc, x, w, fpcr),
        };
        flags |= f;
        acc = v;
    }
    cpu.v[rd as usize] = (acc & mask(w)) as u128;
    set_flags(cpu, flags);
}

fn exec_scalar_pair(
    cpu: &mut Cpu,
    ftype: FpType,
    op: SimdScalarPairOp,
    rn: u8,
    rd: u8,
) {
    let w = fp_bits(ftype);
    let src = cpu.v[rn as usize];
    let x = lane(src, w, 0);
    let y = lane(src, w, 1);
    let fpcr = fpcr_of(cpu);
    let (v, f) = match op {
        SimdScalarPairOp::Faddp => fadd_w(x, y, w, fpcr),
        SimdScalarPairOp::Fmaxp => fmax_w(x, y, w, fpcr),
        SimdScalarPairOp::Fminp => fmin_w(x, y, w, fpcr),
        SimdScalarPairOp::Fmaxnmp => fmaxnm_w(x, y, w, fpcr),
        SimdScalarPairOp::Fminnmp => fminnm_w(x, y, w, fpcr),
    };
    cpu.v[rd as usize] = (v & mask(w)) as u128;
    set_flags(cpu, f);
}

// ---------------------------------------------------------------------------
// By-element (vector x scalar lane)
// ---------------------------------------------------------------------------

fn exec_by_element(
    cpu: &mut Cpu,
    q: bool,
    scalar: bool,
    elem: ElemSize,
    op: SimdByElementOp,
    rm: u8,
    index: u8,
    rn: u8,
    rd: u8,
) {
    let eb = elem.bits();
    let a = cpu.v[rn as usize];
    let b = cpu.v[rm as usize];
    let d = cpu.v[rd as usize];
    let idx_val = lane(b, eb, index as u32);
    let fpcr = fpcr_of(cpu);
    let mut flags = 0u32;
    let mut qc = false;

    // Dot product by element (elem is B, indexed element is 4-byte group).
    if op.is_dot() {
        let lanes = if q { 4u32 } else { 2u32 };
        let mut out: u128 = 0;
        let group = (index as u32) * 4;
        for i in 0..lanes {
            let acc = lane(d, 32, i) as i64;
            let mut sum = 0i64;
            for k in 0..4u32 {
                let x = lane(a, 8, 4 * i + k);
                let y = lane(b, 8, group + k);
                let p = if op == SimdByElementOp::Udot {
                    (x as i64) * (y as i64)
                } else {
                    (x as u8 as i8 as i64) * (y as u8 as i8 as i64)
                };
                sum += p;
            }
            let r = if op == SimdByElementOp::Udot {
                ((acc as u64).wrapping_add(sum as u64)) as u32 as u64
            } else {
                (acc.wrapping_add(sum) as u32) as u64
            };
            set_lane(&mut out, 32, i, r);
        }
        let full = if q { u128::MAX } else { u64::MAX as u128 };
        cpu.v[rd as usize] = out & full;
        return;
    }

    if op.is_fp() {
        let w = eb;
        let lanes = if scalar { 1u32 } else if q { (128 / w) as u32 } else { (64 / w) as u32 };
        let mut out: u128 = 0;
        for i in 0..lanes {
            let x = lane(a, w, i);
            let acc = lane(d, w, i);
            let (v, f) = match op {
                SimdByElementOp::Fmla => fmadd_w(x, idx_val, acc, w, fpcr),
                SimdByElementOp::Fmls => fmsub_w(x, idx_val, acc, w, fpcr),
                SimdByElementOp::Fmul => fmul_w(x, idx_val, w, fpcr),
                SimdByElementOp::Fmulx => fmulx_w(x, idx_val, w, fpcr),
                _ => (0, 0),
            };
            flags |= f;
            set_lane(&mut out, w, i, v);
        }
        cpu.v[rd as usize] = out;
        set_flags(cpu, flags);
        return;
    }

    let long = op.is_long();
    if long {
        let dbits = eb * 2;
        let dm = mask(dbits);
        let lanes = if scalar { 1u32 } else { 64 / eb };
        let src_off = if scalar || !q { 0u32 } else { lanes };
        let mut out: u128 = 0;
        for i in 0..lanes {
            let x = lane(a, eb, src_off + i);
            let z = lane(d, dbits, i);
            let sx = sext_i128(x, eb);
            let sy = sext_i128(idx_val, eb);
            let r: u64 = match op {
                SimdByElementOp::Smull => ((sx * sy) as u64) & dm,
                SimdByElementOp::Umull => (((x as u128) * (idx_val as u128)) as u64) & dm,
                SimdByElementOp::Smlal => ((sext_i128(z, dbits) + sx * sy) as u64) & dm,
                SimdByElementOp::Umlal => ((z as u128 + (x as u128) * (idx_val as u128)) as u64) & dm,
                SimdByElementOp::Smlsl => ((sext_i128(z, dbits) - sx * sy) as u64) & dm,
                SimdByElementOp::Umlsl => ((z as i128 - (x as i128) * (idx_val as i128)) as u64) & dm,
                SimdByElementOp::Sqdmull | SimdByElementOp::Sqdmlal | SimdByElementOp::Sqdmlsl => {
                    let prod = 2 * sx * sy;
                    let (v, sat) = if op == SimdByElementOp::Sqdmull {
                        sat_s(prod, dbits)
                    } else if op == SimdByElementOp::Sqdmlal {
                        sat_s(sext_i128(z, dbits) + prod, dbits)
                    } else {
                        sat_s(sext_i128(z, dbits) - prod, dbits)
                    };
                    qc |= sat;
                    v
                }
                _ => 0,
            };
            set_lane(&mut out, dbits, i, r);
        }
        cpu.v[rd as usize] = out;
        fpsr_qc(cpu, qc);
        return;
    }

    // Non-long integer by-element operations.
    let lanes = if scalar { 1u32 } else if q { (128 / eb) as u32 } else { (64 / eb) as u32 };
    let m = mask(eb);
    let mut out: u128 = 0;
    for i in 0..lanes {
        let x = lane(a, eb, i);
        let z = lane(d, eb, i);
        let r = match op {
            SimdByElementOp::Mul => x.wrapping_mul(idx_val) & m,
            SimdByElementOp::Mla => z.wrapping_add(x.wrapping_mul(idx_val)) & m,
            SimdByElementOp::Mls => z.wrapping_sub(x.wrapping_mul(idx_val)) & m,
            SimdByElementOp::Sqdmulh => {
                if eb == 16 {
                    let r = tachyon_fp::sqdmulh_s16(x as i16, idx_val as i16);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u16 as u64
                } else {
                    let r = tachyon_fp::sqdmulh_s32(x as i32, idx_val as i32);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u32 as u64
                }
            }
            SimdByElementOp::Sqrdmulh => {
                if eb == 16 {
                    let r = tachyon_fp::sqrdmulh_s16(x as i16, idx_val as i16);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u16 as u64
                } else {
                    let r = tachyon_fp::sqrdmulh_s32(x as i32, idx_val as i32);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u32 as u64
                }
            }
            SimdByElementOp::Sqrdmlah => {
                if eb == 16 {
                    let r = tachyon_fp::sqrdmlah_s16(z as i16, x as i16, idx_val as i16);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u16 as u64
                } else {
                    let r = tachyon_fp::sqrdmlah_s32(z as i32, x as i32, idx_val as i32);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u32 as u64
                }
            }
            SimdByElementOp::Sqrdmlsh => {
                if eb == 16 {
                    let r = tachyon_fp::sqrdmlsh_s16(z as i16, x as i16, idx_val as i16);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u16 as u64
                } else {
                    let r = tachyon_fp::sqrdmlsh_s32(z as i32, x as i32, idx_val as i32);
                    qc |= (r.flags & Fpsr::QC) != 0;
                    r.value as u32 as u64
                }
            }
            _ => 0,
        };
        set_lane(&mut out, eb, i, r);
    }
    let full = if scalar {
        mask(eb) as u128
    } else if q {
        0xffff_ffff_ffff_ffff_ffff_ffff_ffff_ffffu128
    } else {
        u64::MAX as u128
    };
    cpu.v[rd as usize] = out & full;
    fpsr_qc(cpu, qc);
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

pub fn exec(cpu: &mut Cpu, insn: &Insn, _word: u32, _pc: u64) -> Result<bool, Fault> {
    match *insn {
        Insn::SimdThreeSame { arr, op, rm, rn, rd } => {
            exec_three_same(cpu, arr, op, rm, rn, rd);
            Ok(true)
        }
        Insn::SimdTwoReg { arr, op, rn, rd } => {
            match op {
                SimdTwoOp::Rev64 | SimdTwoOp::Rev32 | SimdTwoOp::Rev16 | SimdTwoOp::Rbit => {
                    exec_two_reg_perm(cpu, arr, op, rn, rd);
                }
                _ => exec_two_reg(cpu, arr, op, rn, rd),
            }
            Ok(true)
        }
        Insn::SimdThreeDiff { arr, op, rm, rn, rd } => {
            exec_three_diff(cpu, arr, op, rm, rn, rd);
            Ok(true)
        }
        Insn::SimdShiftImm { q, elem, op, shift, rn, rd } => {
            exec_shift_imm(cpu, q, elem, op, shift, rn, rd);
            Ok(true)
        }
        Insn::SimdScalarShiftImm { elem, op, shift, rn, rd } => {
            exec_scalar_shift(cpu, elem, op, shift, rn, rd);
            Ok(true)
        }
        Insn::SimdAcross { arr, op, rn, rd } => {
            exec_across(cpu, arr, op, rn, rd);
            Ok(true)
        }
        Insn::SimdScalarAddp { rn, rd } => {
            exec_scalar_addp(cpu, rn, rd);
            Ok(true)
        }
        Insn::SimdDot { q, unsigned, rm, rn, rd } => {
            exec_dot(cpu, q, unsigned, rm, rn, rd);
            Ok(true)
        }
        Insn::SimdPmull { q, d64, rm, rn, rd } => {
            exec_pmull(cpu, q, d64, rm, rn, rd);
            Ok(true)
        }
        Insn::SimdThreeSameFp { scalar, q, ftype, op, rm, rn, rd } => {
            exec_three_same_fp(cpu, scalar, q, ftype, op, rm, rn, rd);
            Ok(true)
        }
        Insn::SimdFpTwoReg { scalar, q, ftype, op, rn, rd } => {
            exec_fp_two_reg(cpu, scalar, q, ftype, op, rn, rd);
            Ok(true)
        }
        Insn::SimdFpConvert { scalar, q, op, src, dst, rn, rd } => {
            exec_fp_convert(cpu, scalar, q, op, src, dst, rn, rd);
            Ok(true)
        }
        Insn::SimdAcrossFp { q, ftype, op, rn, rd } => {
            exec_across_fp(cpu, q, ftype, op, rn, rd);
            Ok(true)
        }
        Insn::SimdScalarPair { ftype, op, rn, rd } => {
            exec_scalar_pair(cpu, ftype, op, rn, rd);
            Ok(true)
        }
        Insn::SimdByElement { q, scalar, elem, op, rm, index, rn, rd } => {
            exec_by_element(cpu, q, scalar, elem, op, rm, index, rn, rd);
            Ok(true)
        }
        _ => Ok(false),
    }
}
