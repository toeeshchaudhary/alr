//! Interpreter semantics for the `simd_b` instruction group: Advanced SIMD
//! data movement, memory (multi/single structure loads and stores) and crypto.
//! Owned by work package `simd_b`.

use crate::cpu::Cpu;
use crate::interp::Fault;
use tachyon_a64::{
    AesOp, CryptoOp, ElemSize, Insn, ShaOp, SimdCopyOp, SimdPermuteOp,
};

/// Execute `insn` if this module handles it. Returns Ok(true) if executed, Ok(false) if not
/// one of ours (the interpreter then tries the next module). Must not touch cpu.pc.
pub fn exec(cpu: &mut Cpu, insn: &Insn, _word: u32, _pc: u64) -> Result<bool, Fault> {
    match insn {
        Insn::SimdLoadStoreMultiple { q, load, post_index, rm, size, structures, nregs, rn, rt } => {
            ls_multiple(cpu, *q, *load, *post_index, *rm, *size, *structures, *nregs, *rn, *rt);
            Ok(true)
        }
        Insn::SimdLoadStoreSingle { load, post_index, rm, nregs, elem, index, replicate, q, rn, rt } => {
            ls_single(cpu, *load, *post_index, *rm, *nregs, *elem, *index, *replicate, *q, *rn, *rt);
            Ok(true)
        }
        Insn::SimdCopy { q, op, elem, index, src_index, rn, rd } => {
            simd_copy(cpu, *q, *op, *elem, *index, *src_index, *rn, *rd);
            Ok(true)
        }
        Insn::SimdExt { q, imm4, rm, rn, rd } => {
            simd_ext(cpu, *q, *imm4, *rm, *rn, *rd);
            Ok(true)
        }
        Insn::SimdTable { q, tbx, len, rm, rn, rd } => {
            simd_table(cpu, *q, *tbx, *len, *rm, *rn, *rd);
            Ok(true)
        }
        Insn::SimdPermute { q, size, op, rm, rn, rd } => {
            simd_permute(cpu, *q, *size, *op, *rm, *rn, *rd);
            Ok(true)
        }
        Insn::SimdModifiedImm { q, op, cmode, o2, imm8, rd } => {
            simd_modified_imm(cpu, *q, *op, *cmode, *o2, *imm8, *rd);
            Ok(true)
        }
        Insn::SimdFmovHigh { to_gpr, rn, rd } => {
            simd_fmov_high(cpu, *to_gpr, *rn, *rd);
            Ok(true)
        }
        Insn::SimdScalarDup { elem, index, rn, rd } => {
            simd_scalar_dup(cpu, *elem, *index, *rn, *rd);
            Ok(true)
        }
        Insn::Aes { op, rn, rd } => {
            aes(cpu, *op, *rn, *rd);
            Ok(true)
        }
        Insn::Sha { op, rm, rn, rd } => {
            sha(cpu, *op, *rm, *rn, *rd);
            Ok(true)
        }
        Insn::SimdCrypto { op, rm, rn, rd, ra, imm } => {
            simd_crypto(cpu, *op, *rm, *rn, *rd, *ra, *imm);
            Ok(true)
        }
        _ => Ok(false),
    }
}

// ---------------------------------------------------------------------------
// Small vector / memory helpers
// ---------------------------------------------------------------------------

#[inline(always)]
fn mask(bits: u32) -> u128 {
    if bits >= 128 { u128::MAX } else { (1u128 << bits) - 1 }
}

#[inline(always)]
fn get_lane(v: u128, idx: u8, bits: u32) -> u128 {
    (v >> (idx as u32 * bits)) & mask(bits)
}

#[inline(always)]
fn set_lane(v: u128, idx: u8, bits: u32, val: u128) -> u128 {
    let sh = idx as u32 * bits;
    let m = mask(bits) << sh;
    (v & !m) | ((val & mask(bits)) << sh)
}

#[inline(always)]
unsafe fn mem_read(addr: u64, bytes: u32) -> u128 {
    let mut v = 0u128;
    let mut i = 0u32;
    while i < bytes {
        v |= (*(addr.wrapping_add(i as u64) as *const u8) as u128) << (8 * i);
        i += 1;
    }
    v
}

#[inline(always)]
unsafe fn mem_write(addr: u64, bytes: u32, val: u128) {
    let mut i = 0u32;
    while i < bytes {
        *(addr.wrapping_add(i as u64) as *mut u8) = (val >> (8 * i)) as u8;
        i += 1;
    }
}

fn replicate(c: u128, elem_bits: u32, q: bool) -> u128 {
    let total = if q { 128 } else { 64 };
    let lanes = total / elem_bits;
    let m = mask(elem_bits);
    let mut out = 0u128;
    for i in 0..lanes {
        out |= (c & m) << (i * elem_bits);
    }
    out
}

// ---------------------------------------------------------------------------
// Load/store multiple structures (LD1-LD4 / ST1-ST4)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn ls_multiple(
    cpu: &mut Cpu,
    q: bool,
    load: bool,
    post_index: bool,
    rm: u8,
    size: u8,
    structures: u8,
    nregs: u8,
    rn: u8,
    rt: u8,
) {
    let elem_bytes = 1u32 << size;
    let elem_bits = elem_bytes * 8;
    let reg_bytes = if q { 16u32 } else { 8u32 };
    let lanes = reg_bytes / elem_bytes;
    let base = cpu.rsp(rn);

    unsafe {
        if structures == 1 {
            // LD1/ST1 non-interleaved: consecutive full-width register transfers.
            for r in 0..nregs as u32 {
                let reg = ((rt as u32 + r) & 31) as usize;
                let addr = base.wrapping_add((r * reg_bytes) as u64);
                if load {
                    cpu.v[reg] = mem_read(addr, reg_bytes);
                } else {
                    mem_write(addr, reg_bytes, cpu.v[reg]);
                }
            }
        } else {
            // LD2/LD3/LD4: elements are interleaved between the registers.
            let mut vals = [0u128; 4];
            let mut off = 0u64;
            for lane in 0..lanes {
                for r in 0..nregs as u32 {
                    let reg = ((rt as u32 + r) & 31) as usize;
                    if load {
                        let val = mem_read(base.wrapping_add(off), elem_bytes);
                        vals[r as usize] |= (val & mask(elem_bits)) << (lane * elem_bits);
                    } else {
                        let val = get_lane(cpu.v[reg], lane as u8, elem_bits);
                        mem_write(base.wrapping_add(off), elem_bytes, val);
                    }
                    off += elem_bytes as u64;
                }
            }
            if load {
                for r in 0..nregs as u32 {
                    let reg = ((rt as u32 + r) & 31) as usize;
                    cpu.v[reg] = vals[r as usize];
                }
            }
        }
    }

    if post_index {
        let delta: u64 = if rm == 31 {
            (nregs as u64) * (reg_bytes as u64)
        } else {
            cpu.rx(rm)
        };
        cpu.wsp(rn, base.wrapping_add(delta));
    }
}

// ---------------------------------------------------------------------------
// Load/store single structure (LD1-4 lane / LD1R-LD4R)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn ls_single(
    cpu: &mut Cpu,
    load: bool,
    post_index: bool,
    rm: u8,
    nregs: u8,
    elem: ElemSize,
    index: u8,
    replicate_mode: bool,
    q: bool,
    rn: u8,
    rt: u8,
) {
    let elem_bytes = elem.bytes();
    let bits = elem.bits();
    let base = cpu.rsp(rn);

    unsafe {
        if replicate_mode {
            let reg_bytes = if q { 16u32 } else { 8u32 };
            let lanes = reg_bytes / elem_bytes;
            for r in 0..nregs as u32 {
                let reg = ((rt as u32 + r) & 31) as usize;
                let addr = base.wrapping_add((r * elem_bytes) as u64);
                let val = mem_read(addr, elem_bytes) & mask(bits);
                let mut out = 0u128;
                for l in 0..lanes {
                    out |= val << (l * bits);
                }
                cpu.v[reg] = out;
            }
        } else {
            for r in 0..nregs as u32 {
                let reg = ((rt as u32 + r) & 31) as usize;
                let addr = base.wrapping_add((r * elem_bytes) as u64);
                if load {
                    let val = mem_read(addr, elem_bytes);
                    cpu.v[reg] = set_lane(cpu.v[reg], index, bits, val);
                } else {
                    let val = get_lane(cpu.v[reg], index, bits);
                    mem_write(addr, elem_bytes, val);
                }
            }
        }
    }

    if post_index {
        let delta: u64 = if rm == 31 {
            (nregs as u64) * (elem_bytes as u64)
        } else {
            cpu.rx(rm)
        };
        cpu.wsp(rn, base.wrapping_add(delta));
    }
}

// ---------------------------------------------------------------------------
// Copy: DUP / INS / UMOV / SMOV
// ---------------------------------------------------------------------------

fn sign_ext(v: u128, bits: u32, out_bits: u32) -> u64 {
    let sh = 64 - bits;
    let ext = ((v as u64) << sh) as i64 >> sh; // 64-bit sign extension
    if out_bits == 64 { ext as u64 } else { (ext as u32) as u64 }
}

fn simd_copy(
    cpu: &mut Cpu,
    q: bool,
    op: SimdCopyOp,
    elem: ElemSize,
    index: u8,
    src_index: u8,
    rn: u8,
    rd: u8,
) {
    let bits = elem.bits();
    match op {
        SimdCopyOp::DupGeneral => {
            let val = (cpu.rx(rn) as u128) & mask(bits);
            cpu.v[rd as usize] = replicate(val, bits, q);
        }
        SimdCopyOp::DupElement => {
            let val = get_lane(cpu.v[rn as usize], index, bits);
            cpu.v[rd as usize] = replicate(val, bits, q);
        }
        SimdCopyOp::InsGeneral => {
            let val = (cpu.rx(rn) as u128) & mask(bits);
            cpu.v[rd as usize] = set_lane(cpu.v[rd as usize], index, bits, val);
        }
        SimdCopyOp::InsElement => {
            let val = get_lane(cpu.v[rn as usize], src_index, bits);
            cpu.v[rd as usize] = set_lane(cpu.v[rd as usize], index, bits, val);
        }
        SimdCopyOp::Umov => {
            let val = get_lane(cpu.v[rn as usize], index, bits) as u64;
            cpu.wx(rd, val);
        }
        SimdCopyOp::Smov => {
            let val = get_lane(cpu.v[rn as usize], index, bits);
            let ext = sign_ext(val, bits, if q { 64 } else { 32 });
            cpu.wx(rd, ext);
        }
    }
}

// ---------------------------------------------------------------------------
// EXT / TBL / TBX / permutes
// ---------------------------------------------------------------------------

fn simd_ext(cpu: &mut Cpu, q: bool, imm4: u8, rm: u8, rn: u8, rd: u8) {
    let n = if q { 16u32 } else { 8u32 };
    let vn = cpu.v[rn as usize];
    let vm = cpu.v[rm as usize];
    let mut out = 0u128;
    for i in 0..n {
        let idx = imm4 as u32 + i;
        let byte = if idx < n {
            (vn >> (8 * idx)) as u8
        } else {
            (vm >> (8 * (idx - n))) as u8
        };
        out |= (byte as u128) << (8 * i);
    }
    cpu.v[rd as usize] = out;
}

fn simd_table(cpu: &mut Cpu, q: bool, tbx: bool, len: u8, rm: u8, rn: u8, rd: u8) {
    let nregs = len as usize + 1;
    let mut table = [0u8; 64];
    for r in 0..nregs {
        let reg = ((rn as usize + r) & 31) as usize;
        let v = cpu.v[reg];
        for i in 0..16 {
            table[r * 16 + i] = (v >> (8 * i)) as u8;
        }
    }
    let mask_idx = cpu.v[rm as usize];
    let orig = cpu.v[rd as usize];
    let out_bytes = if q { 16u32 } else { 8u32 };
    let mut out = 0u128;
    for i in 0..out_bytes {
        let idx = ((mask_idx >> (8 * i)) & 0xFF) as usize;
        let byte = if idx < nregs * 16 {
            table[idx]
        } else if tbx {
            ((orig >> (8 * i)) & 0xFF) as u8
        } else {
            0
        };
        out |= (byte as u128) << (8 * i);
    }
    cpu.v[rd as usize] = out;
}

fn simd_permute(cpu: &mut Cpu, q: bool, size: u8, op: SimdPermuteOp, rm: u8, rn: u8, rd: u8) {
    let bits = 8u32 << size;
    let total = if q { 128u32 } else { 64u32 };
    let lanes = total / bits;
    let half = lanes / 2;
    let a = cpu.v[rn as usize];
    let b = cpu.v[rm as usize];
    let mut out = 0u128;
    let mut put = |lane: u32, val: u128| {
        out |= (val & mask(bits)) << (lane * bits);
    };
    match op {
        SimdPermuteOp::Zip1 => {
            for i in 0..half {
                put(2 * i, get_lane(a, i as u8, bits));
                put(2 * i + 1, get_lane(b, i as u8, bits));
            }
        }
        SimdPermuteOp::Zip2 => {
            for i in 0..half {
                put(2 * i, get_lane(a, (i + half) as u8, bits));
                put(2 * i + 1, get_lane(b, (i + half) as u8, bits));
            }
        }
        SimdPermuteOp::Uzp1 => {
            for i in 0..half {
                put(i, get_lane(a, (2 * i) as u8, bits));
                put(i + half, get_lane(b, (2 * i) as u8, bits));
            }
        }
        SimdPermuteOp::Uzp2 => {
            for i in 0..half {
                put(i, get_lane(a, (2 * i + 1) as u8, bits));
                put(i + half, get_lane(b, (2 * i + 1) as u8, bits));
            }
        }
        SimdPermuteOp::Trn1 => {
            for i in 0..half {
                put(2 * i, get_lane(a, (2 * i) as u8, bits));
                put(2 * i + 1, get_lane(b, (2 * i) as u8, bits));
            }
        }
        SimdPermuteOp::Trn2 => {
            for i in 0..half {
                put(2 * i, get_lane(a, (2 * i + 1) as u8, bits));
                put(2 * i + 1, get_lane(b, (2 * i + 1) as u8, bits));
            }
        }
    }
    cpu.v[rd as usize] = out;
}

// ---------------------------------------------------------------------------
// Modified immediate
// ---------------------------------------------------------------------------

fn expand_imm8_64(imm8: u8) -> u64 {
    let mut v = 0u64;
    for i in 0..8u32 {
        if (imm8 >> i) & 1 != 0 {
            v |= 0xFFu64 << (8 * i);
        }
    }
    v
}

fn vfp_expand_imm(imm8: u8, bits: u32) -> u64 {
    let sign = ((imm8 >> 7) & 1) as u64;
    let b = ((imm8 >> 6) & 1) as u64;
    let c = ((imm8 >> 5) & 1) as u64;
    let d = ((imm8 >> 4) & 1) as u64;
    let efgh = (imm8 & 0x0F) as u64;
    let (ebits, fbits) = match bits {
        16 => (5u32, 10u32),
        32 => (8, 23),
        _ => (11, 52),
    };
    // exponent = NOT(b) : Replicate(b, ebits-3) : c : d
    let rep = if b != 0 { ((1u64 << (ebits - 3)) - 1) << 2 } else { 0 };
    let exp = ((1 - b) << (ebits - 1)) | rep | (c << 1) | d;
    let frac = efgh << (fbits - 4);
    (sign << (bits - 1)) | (exp << fbits) | frac
}

pub(crate) fn simd_modified_imm(cpu: &mut Cpu, q: bool, op: bool, cmode: u8, o2: bool, imm8: u8, rd: u8) {
    let result: u128 = if cmode == 0b1111 {
        if o2 {
            // FMOV (vector, FP16 immediate)
            let h = vfp_expand_imm(imm8, 16) as u128;
            replicate(h, 16, q)
        } else if op {
            // FMOV (vector, 2D immediate)
            let d = vfp_expand_imm(imm8, 64) as u128;
            if q { d | (d << 64) } else { d }
        } else {
            // FMOV (vector, 2S/4S immediate)
            let s = vfp_expand_imm(imm8, 32) as u128;
            replicate(s, 32, q)
        }
    } else if cmode == 0b1110 {
        if op {
            // MOVI (64-bit)
            let c = expand_imm8_64(imm8) as u128;
            if q { c | (c << 64) } else { c }
        } else {
            // MOVI 8-bit
            replicate(imm8 as u128, 8, q)
        }
    } else if (cmode & 1) == 1 && cmode < 0b1100 {
        // ORR / BIC (vector, immediate)
        let (bits, shift) = if cmode < 8 {
            (32u32, ((cmode >> 1) as u32) * 8)
        } else {
            (16u32, (((cmode >> 1) - 4) as u32) * 8)
        };
        let c = ((imm8 as u128) << shift) & mask(bits);
        let r = replicate(c, bits, q);
        let cur = if q { cpu.v[rd as usize] } else { cpu.v[rd as usize] & 0xFFFF_FFFF_FFFF_FFFF };
        if op {
            cur & !r
        } else {
            cur | r
        }
    } else {
        // MOVI / MVNI (including MSL forms)
        let (bits, c): (u32, u64) = match cmode {
            0b0000 | 0b0010 | 0b0100 | 0b0110 => {
                let sh = ((cmode >> 1) as u32) * 8;
                (32, (imm8 as u64) << sh)
            }
            0b1000 | 0b1010 => {
                let sh = if cmode == 0b1010 { 8 } else { 0 };
                (16, (imm8 as u64) << sh)
            }
            0b1100 | 0b1101 => {
                let sh = if cmode == 0b1100 { 8u32 } else { 16u32 };
                (32, ((imm8 as u64) << sh) | ((1u64 << sh) - 1))
            }
            _ => (32, imm8 as u64),
        };
        let c = if op { (!c) & mask(bits) as u64 } else { c };
        replicate(c as u128, bits, q)
    };
    cpu.v[rd as usize] = result;
}

// ---------------------------------------------------------------------------
// FMOV high half / scalar DUP
// ---------------------------------------------------------------------------

fn simd_fmov_high(cpu: &mut Cpu, to_gpr: bool, rn: u8, rd: u8) {
    if to_gpr {
        cpu.wx(rd, (cpu.v[rn as usize] >> 64) as u64);
    } else {
        let v = cpu.v[rd as usize];
        cpu.v[rd as usize] = (v & 0xFFFF_FFFF_FFFF_FFFF) | ((cpu.rx(rn) as u128) << 64);
    }
}

fn simd_scalar_dup(cpu: &mut Cpu, elem: ElemSize, index: u8, rn: u8, rd: u8) {
    let bits = elem.bits();
    let val = get_lane(cpu.v[rn as usize], index, bits);
    cpu.v[rd as usize] = val;
}

// ---------------------------------------------------------------------------
// AES
// ---------------------------------------------------------------------------

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0u8;
    for _ in 0..8 {
        if b & 1 != 0 {
            p ^= a;
        }
        let hi = a & 0x80;
        a <<= 1;
        if hi != 0 {
            a ^= 0x1B;
        }
        b >>= 1;
    }
    p
}

fn aes_sbox(x: u8) -> u8 {
    let b = if x == 0 {
        0
    } else {
        let mut r = 1u8;
        let mut base = x;
        let mut e = 254u32;
        while e > 0 {
            if e & 1 != 0 {
                r = gf_mul(r, base);
            }
            base = gf_mul(base, base);
            e >>= 1;
        }
        r
    };
    b ^ b.rotate_left(1) ^ b.rotate_left(2) ^ b.rotate_left(3) ^ b.rotate_left(4) ^ 0x63
}

fn aes_inv_sbox(x: u8) -> u8 {
    let b = x.rotate_left(1) ^ x.rotate_left(3) ^ x.rotate_left(6) ^ 0x05;
    if b == 0 {
        0
    } else {
        let mut r = 1u8;
        let mut base = b;
        let mut e = 254u32;
        while e > 0 {
            if e & 1 != 0 {
                r = gf_mul(r, base);
            }
            base = gf_mul(base, base);
            e >>= 1;
        }
        r
    }
}

fn aes(cpu: &mut Cpu, op: AesOp, rn: u8, rd: u8) {
    let mut s = cpu.v[rd as usize];
    let k = cpu.v[rn as usize];
    let mut b = [0u8; 16];
    for i in 0..16 {
        b[i] = (s >> (8 * i)) as u8;
    }
    match op {
        AesOp::Aese | AesOp::Aesd => {
            // ARM's AESE/AESD add the round key first, then apply
            // (Inverse)SubBytes and (Inverse)ShiftRows.
            for i in 0..16 {
                b[i] ^= (k >> (8 * i)) as u8;
            }
            if op == AesOp::Aese {
                for x in b.iter_mut() {
                    *x = aes_sbox(*x);
                }
                // ShiftRows
                let mut t = [0u8; 16];
                for r in 0..4 {
                    for c in 0..4 {
                        t[r + 4 * c] = b[r + 4 * ((c + r) % 4)];
                    }
                }
                b = t;
            } else {
                // InvShiftRows
                let mut t = [0u8; 16];
                for r in 0..4 {
                    for c in 0..4 {
                        t[r + 4 * c] = b[r + 4 * ((c + 4 - r) % 4)];
                    }
                }
                b = t;
                for x in b.iter_mut() {
                    *x = aes_inv_sbox(*x);
                }
            }
        }
        AesOp::Aesmc | AesOp::Aesimc => {
            // AESMC/AESIMC only use Vn (the source vector) and ignore Vd.
            for i in 0..16 {
                b[i] = (k >> (8 * i)) as u8;
            }
            let mut col = [0u8; 4];
            for c in 0..4 {
                for r in 0..4 {
                    col[r] = b[4 * c + r];
                }
                let o = if op == AesOp::Aesmc {
                    let a0 = col[0];
                    let a1 = col[1];
                    let a2 = col[2];
                    let a3 = col[3];
                    [
                        gf_mul(a0, 2) ^ gf_mul(a1, 3) ^ a2 ^ a3,
                        a0 ^ gf_mul(a1, 2) ^ gf_mul(a2, 3) ^ a3,
                        a0 ^ a1 ^ gf_mul(a2, 2) ^ gf_mul(a3, 3),
                        gf_mul(a0, 3) ^ a1 ^ a2 ^ gf_mul(a3, 2),
                    ]
                } else {
                    let a0 = col[0];
                    let a1 = col[1];
                    let a2 = col[2];
                    let a3 = col[3];
                    [
                        gf_mul(a0, 0x0e) ^ gf_mul(a1, 0x0b) ^ gf_mul(a2, 0x0d) ^ gf_mul(a3, 0x09),
                        gf_mul(a0, 0x09) ^ gf_mul(a1, 0x0e) ^ gf_mul(a2, 0x0b) ^ gf_mul(a3, 0x0d),
                        gf_mul(a0, 0x0d) ^ gf_mul(a1, 0x09) ^ gf_mul(a2, 0x0e) ^ gf_mul(a3, 0x0b),
                        gf_mul(a0, 0x0b) ^ gf_mul(a1, 0x0d) ^ gf_mul(a2, 0x09) ^ gf_mul(a3, 0x0e),
                    ]
                };
                for r in 0..4 {
                    b[4 * c + r] = o[r];
                }
            }
        }
    }
    s = 0;
    for i in 0..16 {
        s |= (b[i] as u128) << (8 * i);
    }
    cpu.v[rd as usize] = s;
}

// ---------------------------------------------------------------------------
// SHA1 / SHA256
// ---------------------------------------------------------------------------

#[inline(always)]
fn ror32(x: u32, n: u32) -> u32 {
    x.rotate_right(n)
}
#[inline(always)]
fn rol32(x: u32, n: u32) -> u32 {
    x.rotate_left(n)
}
#[inline(always)]
fn ror64(x: u64, n: u32) -> u64 {
    x.rotate_right(n)
}

fn words4(v: u128) -> [u32; 4] {
    [
        v as u32,
        (v >> 32) as u32,
        (v >> 64) as u32,
        (v >> 96) as u32,
    ]
}
fn from_words4(w: [u32; 4]) -> u128 {
    (w[0] as u128) | ((w[1] as u128) << 32) | ((w[2] as u128) << 64) | ((w[3] as u128) << 96)
}

fn sha1_round<F: Fn(u32, u32, u32) -> u32>(
    d: &mut [u32; 4],
    n: u32,
    m: &[u32; 4],
    f: F,
) {
    let [mut a, mut b, mut c, mut dd] = *d;
    let mut e = n;
    for i in 0..4 {
        let t = rol32(a, 5).wrapping_add(f(b, c, dd)).wrapping_add(e).wrapping_add(m[i]);
        e = dd;
        dd = c;
        c = rol32(b, 30);
        b = a;
        a = t;
    }
    *d = [a, b, c, dd];
}

fn sha(cpu: &mut Cpu, op: ShaOp, rm: u8, rn: u8, rd: u8) {
    match op {
        ShaOp::Sha1c | ShaOp::Sha1p | ShaOp::Sha1m => {
            let mut d = words4(cpu.v[rd as usize]);
            let n = cpu.v[rn as usize] as u32;
            let m = words4(cpu.v[rm as usize]);
            match op {
                ShaOp::Sha1c => sha1_round(&mut d, n, &m, |x, y, z| (x & y) ^ (!x & z)),
                ShaOp::Sha1p => sha1_round(&mut d, n, &m, |x, y, z| x ^ y ^ z),
                _ => sha1_round(&mut d, n, &m, |x, y, z| (x & y) ^ (x & z) ^ (y & z)),
            }
            cpu.v[rd as usize] = from_words4(d);
        }
        ShaOp::Sha1su0 => {
            let d = words4(cpu.v[rd as usize]);
            let n = words4(cpu.v[rn as usize]);
            let m = words4(cpu.v[rm as usize]);
            let out = [
                d[0] ^ d[2] ^ m[0],
                d[1] ^ d[3] ^ m[1],
                d[2] ^ n[0] ^ m[2],
                d[3] ^ n[1] ^ m[3],
            ];
            cpu.v[rd as usize] = from_words4(out);
        }
        ShaOp::Sha1su1 => {
            let d = words4(cpu.v[rd as usize]);
            let n = words4(cpu.v[rn as usize]);
            let w0 = rol32(d[0] ^ n[1], 1);
            let w1 = rol32(d[1] ^ n[2], 1);
            let w2 = rol32(d[2] ^ n[3], 1);
            let w3 = rol32(d[3] ^ w0, 1);
            cpu.v[rd as usize] = from_words4([w0, w1, w2, w3]);
        }
        ShaOp::Sha1h => {
            let v = cpu.v[rn as usize] as u32;
            cpu.v[rd as usize] = ror32(v, 2) as u128;
        }
        ShaOp::Sha256h | ShaOp::Sha256h2 => {
            let (abcd, efgh) = if op == ShaOp::Sha256h {
                (words4(cpu.v[rd as usize]), words4(cpu.v[rn as usize]))
            } else {
                (words4(cpu.v[rn as usize]), words4(cpu.v[rd as usize]))
            };
            let m = words4(cpu.v[rm as usize]);
            let mut a = abcd[0];
            let mut b = abcd[1];
            let mut c = abcd[2];
            let mut d = abcd[3];
            let mut e = efgh[0];
            let mut f = efgh[1];
            let mut g = efgh[2];
            let mut h = efgh[3];
            for i in 0..4 {
                let s1 = ror32(e, 6) ^ ror32(e, 11) ^ ror32(e, 25);
                let ch = (e & f) ^ (!e & g);
                let t1 = h.wrapping_add(s1).wrapping_add(ch).wrapping_add(m[i]);
                let s0 = ror32(a, 2) ^ ror32(a, 13) ^ ror32(a, 22);
                let maj = (a & b) ^ (a & c) ^ (b & c);
                let t2 = s0.wrapping_add(maj);
                h = g;
                g = f;
                f = e;
                e = d.wrapping_add(t1);
                d = c;
                c = b;
                b = a;
                a = t1.wrapping_add(t2);
            }
            let out = if op == ShaOp::Sha256h {
                [a, b, c, d]
            } else {
                [e, f, g, h]
            };
            cpu.v[rd as usize] = from_words4(out);
        }
        ShaOp::Sha256su0 => {
            let d = words4(cpu.v[rd as usize]);
            let n = words4(cpu.v[rn as usize]);
            let s = |x: u32| ror32(x, 7) ^ ror32(x, 18) ^ (x >> 3);
            let out = [
                d[0].wrapping_add(s(d[1])),
                d[1].wrapping_add(s(d[2])),
                d[2].wrapping_add(s(d[3])),
                d[3].wrapping_add(s(n[0])),
            ];
            cpu.v[rd as usize] = from_words4(out);
        }
        ShaOp::Sha256su1 => {
            let d = words4(cpu.v[rd as usize]);
            let n = words4(cpu.v[rn as usize]);
            let m = words4(cpu.v[rm as usize]);
            let s1 = |x: u32| ror32(x, 17) ^ ror32(x, 19) ^ (x >> 10);
            let w0 = d[0].wrapping_add(n[1]).wrapping_add(s1(m[2]));
            let w1 = d[1].wrapping_add(n[2]).wrapping_add(s1(m[3]));
            let w2 = d[2].wrapping_add(n[3]).wrapping_add(s1(w0));
            let w3 = d[3].wrapping_add(m[0]).wrapping_add(s1(w1));
            cpu.v[rd as usize] = from_words4([w0, w1, w2, w3]);
        }
    }
}

// ---------------------------------------------------------------------------
// ARMv8.2 crypto (SHA512 / SHA3 / SM3 / SM4)
// ---------------------------------------------------------------------------

fn simd_crypto(cpu: &mut Cpu, op: CryptoOp, rm: u8, rn: u8, rd: u8, ra: u8, imm: u8) {
    let d = cpu.v[rd as usize];
    let n = cpu.v[rn as usize];
    let m = cpu.v[rm as usize];
    let a = cpu.v[ra as usize];
    let out: u128 = match op {
        CryptoOp::Eor3 => n ^ m ^ a,
        CryptoOp::Bcax => n ^ (m & !a),
        CryptoOp::Xar => {
            let x = n ^ m;
            let amt = (imm as u32) & 63;
            if amt == 0 {
                x
            } else {
                let lo = x as u64;
                let hi = (x >> 64) as u64;
                let rlo = lo.rotate_right(amt);
                let rhi = hi.rotate_right(amt);
                (rlo as u128) | ((rhi as u128) << 64)
            }
        }
        CryptoOp::Rax1 => {
            let lo = n as u64;
            let hi = (n >> 64) as u64;
            let mlo = m as u64;
            let mhi = (m >> 64) as u64;
            let rlo = lo ^ mlo.rotate_left(1);
            let rhi = hi ^ mhi.rotate_left(1);
            (rlo as u128) | ((rhi as u128) << 64)
        }
        CryptoOp::Sha512h => sha512h(d, n, m),
        CryptoOp::Sha512h2 => sha512h2(d, n, m),
        CryptoOp::Sha512su0 => sha512su0(d, n),
        CryptoOp::Sha512su1 => sha512su1(d, n, m),
        CryptoOp::Sm3ss1 => sm3ss1(n, m, a),
        CryptoOp::Sm3tt1a => sm3tt1(d, n, lane_of(cpu.v[rm as usize], imm), false),
        CryptoOp::Sm3tt1b => sm3tt1(d, n, lane_of(cpu.v[rm as usize], imm), true),
        CryptoOp::Sm3tt2a => sm3tt2(d, n, lane_of(cpu.v[rm as usize], imm), false),
        CryptoOp::Sm3tt2b => sm3tt2(d, n, lane_of(cpu.v[rm as usize], imm), true),
        CryptoOp::Sm3partw1 => sm3partw1(d, n, m),
        CryptoOp::Sm3partw2 => sm3partw2(d, n, m),
        CryptoOp::Sm4e => sm4e(d, n),
        CryptoOp::Sm4ekey => sm4ekey(n, m),
    };
    cpu.v[rd as usize] = out;
}

#[inline]
fn lane_of(v: u128, idx: u8) -> u32 {
    (v >> ((idx as u32 & 3) * 32)) as u32
}

// --- SHA512 ---------------------------------------------------------------

#[inline]
fn sha512_sum0(x: u64) -> u64 {
    ror64(x, 28) ^ ror64(x, 34) ^ ror64(x, 39)
}
#[inline]
fn sha512_sum1(x: u64) -> u64 {
    ror64(x, 14) ^ ror64(x, 18) ^ ror64(x, 41)
}
#[inline]
fn sha512_sigma0(x: u64) -> u64 {
    ror64(x, 1) ^ ror64(x, 8) ^ (x >> 7)
}
#[inline]
fn sha512_sigma1(x: u64) -> u64 {
    ror64(x, 19) ^ ror64(x, 61) ^ (x >> 6)
}
#[inline]
fn ch64(x: u64, y: u64, z: u64) -> u64 {
    (x & y) ^ (!x & z)
}
#[inline]
fn maj64(x: u64, y: u64, z: u64) -> u64 {
    (x & y) ^ (x & z) ^ (y & z)
}

fn sha512h(d: u128, n: u128, m: u128) -> u128 {
    let d0 = d as u64;
    let d1 = (d >> 64) as u64;
    let n0 = n as u64;
    let n1 = (n >> 64) as u64;
    let m0 = m as u64;
    let m1 = (m >> 64) as u64;
    let t1_1 = d1.wrapping_add(sha512_sum1(m1)).wrapping_add(ch64(m1, n0, n1));
    let e1 = t1_1.wrapping_add(m0);
    let t1_2 = d0.wrapping_add(sha512_sum1(e1)).wrapping_add(ch64(e1, m1, n0));
    (t1_2 as u128) | ((t1_1 as u128) << 64)
}

fn sha512h2(d: u128, n: u128, m: u128) -> u128 {
    let d0 = d as u64;
    let d1 = (d >> 64) as u64;
    let n0 = n as u64;
    let m0 = m as u64;
    let m1 = (m >> 64) as u64;
    let a1 = d1.wrapping_add(sha512_sum0(m0)).wrapping_add(maj64(m0, m1, n0));
    let a2 = d0.wrapping_add(sha512_sum0(a1)).wrapping_add(maj64(a1, m0, m1));
    (a2 as u128) | ((a1 as u128) << 64)
}

fn sha512su0(d: u128, n: u128) -> u128 {
    let d0 = d as u64;
    let d1 = (d >> 64) as u64;
    let n0 = n as u64;
    let o0 = d0.wrapping_add(sha512_sigma0(d1));
    let o1 = d1.wrapping_add(sha512_sigma0(n0));
    (o0 as u128) | ((o1 as u128) << 64)
}

fn sha512su1(d: u128, n: u128, m: u128) -> u128 {
    let d0 = d as u64;
    let d1 = (d >> 64) as u64;
    let n0 = n as u64;
    let n1 = (n >> 64) as u64;
    let m0 = m as u64;
    let m1 = (m >> 64) as u64;
    let o0 = d0.wrapping_add(m0).wrapping_add(sha512_sigma1(n0));
    let o1 = d1.wrapping_add(m1).wrapping_add(sha512_sigma1(n1));
    (o0 as u128) | ((o1 as u128) << 64)
}

// --- SM3 ------------------------------------------------------------------

fn sm3ss1(n: u128, m: u128, a: u128) -> u128 {
    let nw = words4(n);
    let mw = words4(m);
    let aw = words4(a);
    let t = rol32(nw[3], 12)
        .wrapping_add(mw[3])
        .wrapping_add(aw[3]);
    let r = rol32(t, 7);
    (r as u128) << 96
}

fn sm3tt1(d: u128, n: u128, m: u32, use_maj: bool) -> u128 {
    let dw = words4(d);
    let nw = words4(n);
    let a = dw[3];
    let b = dw[2];
    let c = dw[1];
    let dd = dw[0];
    let ff = if use_maj {
        (a & b) | (a & c) | (b & c)
    } else {
        a ^ b ^ c
    };
    let ss2 = nw[3] ^ rol32(a, 12);
    let tt1 = ff.wrapping_add(dd).wrapping_add(ss2).wrapping_add(m);
    from_words4([c, rol32(b, 9), a, tt1])
}

fn sm3tt2(d: u128, n: u128, m: u32, use_ch: bool) -> u128 {
    let dw = words4(d);
    let nw = words4(n);
    let h = dw[0];
    let g = dw[1];
    let f = dw[2];
    let e = dw[3];
    let gg = if use_ch {
        (e & f) | (!e & g)
    } else {
        e ^ f ^ g
    };
    let tt2 = gg.wrapping_add(h).wrapping_add(nw[3]).wrapping_add(m);
    let p0 = tt2 ^ rol32(tt2, 9) ^ rol32(tt2, 17);
    from_words4([g, rol32(f, 19), e, p0])
}

fn sm3partw1(d: u128, n: u128, m: u128) -> u128 {
    let dw = words4(d);
    let nw = words4(n);
    let mw = words4(m);
    let p1 = |x: u32| x ^ rol32(x, 15) ^ rol32(x, 23);
    let c0 = dw[0] ^ nw[0] ^ rol32(mw[1], 15);
    let c1 = dw[1] ^ nw[1] ^ rol32(mw[2], 15);
    let c2 = dw[2] ^ nw[2] ^ rol32(mw[3], 15);
    let o0 = p1(c0);
    let o1 = p1(c1);
    let o2 = p1(c2);
    let o3 = p1(dw[3] ^ nw[3]) ^ rol32(c0, 13) ^ rol32(c0, 15) ^ rol32(c0, 29);
    from_words4([o0, o1, o2, o3])
}

fn sm3partw2(d: u128, n: u128, m: u128) -> u128 {
    let dw = words4(d);
    let nw = words4(n);
    let mw = words4(m);
    let y0 = nw[0] ^ rol32(mw[0], 7);
    let o0 = dw[0] ^ y0;
    let o1 = dw[1] ^ nw[1] ^ rol32(mw[1], 7);
    let o2 = dw[2] ^ nw[2] ^ rol32(mw[2], 7);
    let o3 = dw[3] ^ nw[3] ^ rol32(mw[3], 7) ^ rol32(y0, 6) ^ rol32(y0, 15) ^ rol32(y0, 30);
    from_words4([o0, o1, o2, o3])
}

// --- SM4 ------------------------------------------------------------------

const SM4_SBOX: [u8; 256] = [
    0xd6, 0x90, 0xe9, 0xfe, 0xcc, 0xe1, 0x3d, 0xb7, 0x16, 0xb6, 0x14, 0xc2, 0x28, 0xfb, 0x2c, 0x05,
    0x2b, 0x67, 0x9a, 0x76, 0x2a, 0xbe, 0x04, 0xc3, 0xaa, 0x44, 0x13, 0x26, 0x49, 0x86, 0x06, 0x99,
    0x9c, 0x42, 0x50, 0xf4, 0x91, 0xef, 0x98, 0x7a, 0x33, 0x54, 0x0b, 0x43, 0xed, 0xcf, 0xac, 0x62,
    0xe4, 0xb3, 0x1c, 0xa9, 0xc9, 0x08, 0xe8, 0x95, 0x80, 0xdf, 0x94, 0xfa, 0x75, 0x8f, 0x3f, 0xa6,
    0x47, 0x07, 0xa7, 0xfc, 0xf3, 0x73, 0x17, 0xba, 0x83, 0x59, 0x3c, 0x19, 0xe6, 0x85, 0x4f, 0xa8,
    0x68, 0x6b, 0x81, 0xb2, 0x71, 0x64, 0xda, 0x8b, 0xf8, 0xeb, 0x0f, 0x4b, 0x70, 0x56, 0x9d, 0x35,
    0x1e, 0x24, 0x0e, 0x5e, 0x63, 0x58, 0xd1, 0xa2, 0x25, 0x22, 0x7c, 0x3b, 0x01, 0x21, 0x78, 0x87,
    0xd4, 0x00, 0x46, 0x57, 0x9f, 0xd3, 0x27, 0x52, 0x4c, 0x36, 0x02, 0xe7, 0xa0, 0xc4, 0xc8, 0x9e,
    0xea, 0xbf, 0x8a, 0xd2, 0x40, 0xc7, 0x38, 0xb5, 0xa3, 0xf7, 0xf2, 0xce, 0xf9, 0x61, 0x15, 0xa1,
    0xe0, 0xae, 0x5d, 0xa4, 0x9b, 0x34, 0x1a, 0x55, 0xad, 0x93, 0x32, 0x30, 0xf5, 0x8c, 0xb1, 0xe3,
    0x1d, 0xf6, 0xe2, 0x2e, 0x82, 0x66, 0xca, 0x60, 0xc0, 0x29, 0x23, 0xab, 0x0d, 0x53, 0x4e, 0x6f,
    0xd5, 0xdb, 0x37, 0x45, 0xde, 0xfd, 0x8e, 0x2f, 0x03, 0xff, 0x6a, 0x72, 0x6d, 0x6c, 0x5b, 0x51,
    0x8d, 0x1b, 0xaf, 0x92, 0xbb, 0xdd, 0xbc, 0x7f, 0x11, 0xd9, 0x5c, 0x41, 0x1f, 0x10, 0x5a, 0xd8,
    0x0a, 0xc1, 0x31, 0x88, 0xa5, 0xcd, 0x7b, 0xbd, 0x2d, 0x74, 0xd0, 0x12, 0xb8, 0xe5, 0xb4, 0xb0,
    0x89, 0x69, 0x97, 0x4a, 0x0c, 0x96, 0x77, 0x7e, 0x65, 0xb9, 0xf1, 0x09, 0xc5, 0x6e, 0xc6, 0x84,
    0x18, 0xf0, 0x7d, 0xec, 0x3a, 0xdc, 0x4d, 0x20, 0x79, 0xee, 0x5f, 0x3e, 0xd7, 0xcb, 0x39, 0x48,
];

fn sm4_tau(b: u32) -> u32 {
    (SM4_SBOX[(b & 0xFF) as usize] as u32)
        | ((SM4_SBOX[((b >> 8) & 0xFF) as usize] as u32) << 8)
        | ((SM4_SBOX[((b >> 16) & 0xFF) as usize] as u32) << 16)
        | ((SM4_SBOX[((b >> 24) & 0xFF) as usize] as u32) << 24)
}

fn sm4_t(b: u32) -> u32 {
    let t = sm4_tau(b);
    t ^ rol32(t, 2) ^ rol32(t, 10) ^ rol32(t, 18) ^ rol32(t, 24)
}

fn sm4_tp(b: u32) -> u32 {
    let t = sm4_tau(b);
    t ^ rol32(t, 13) ^ rol32(t, 23)
}

fn sm4e(d: u128, n: u128) -> u128 {
    let mut x = words4(d);
    let k = words4(n);
    for i in 0..4 {
        let t = x[0] ^ sm4_t(x[1] ^ x[2] ^ x[3] ^ k[i]);
        x = [x[1], x[2], x[3], t];
    }
    from_words4(x)
}

fn sm4ekey(n: u128, m: u128) -> u128 {
    let mut k = words4(n);
    let c = words4(m);
    for i in 0..4 {
        let t = k[0] ^ sm4_tp(k[1] ^ k[2] ^ k[3] ^ c[i]);
        k = [k[1], k[2], k[3], t];
    }
    from_words4(k)
}
