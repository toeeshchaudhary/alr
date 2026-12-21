//! Differential tests for the `simd_b` group (NEON data movement / memory / crypto).
//! Each test assembles the instruction with llvm-mc and compares the interpreter
//! against qemu-aarch64 on random initial states (including the scratch page).

mod common;

use tachyon_difftest::backend::{compare_states, Backend, QemuBackend};
use tachyon_difftest::gen::random_state;
use tachyon_difftest::rng::Rng;
use tachyon_difftest::state::{State, SCRATCH_BASE};

/// Like `common::check_asm`, but lets the caller adjust the initial state (e.g. put a
/// load/store base register inside the scratch page).
pub fn check_asm_prep(
    asm: &[&str],
    cases: usize,
    seed: u64,
    prep: &dyn Fn(&mut State, &mut Rng),
) -> Vec<String> {
    let _g = common::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let words = common::assemble(asm);
    let qemu = QemuBackend::new().expect("qemu-aarch64 not found");
    let interp = common::InterpBackend::shared();
    let mut rng = Rng::new(seed);
    let mut bad = Vec::new();
    for (line, w) in asm.iter().zip(&words) {
        for c in 0..cases {
            let mut st = random_state(&mut rng);
            prep(&mut st, &mut rng);
            let want = qemu.run(&st, &[*w]);
            let got = interp.run(&st, &[*w]);
            let d = compare_states(&want, &got);
            if !d.is_empty() {
                bad.push(format!("`{line}` ({w:08x}) case {c}:\n    {}", d.join("\n    ")));
                break;
            }
        }
    }
    bad
}

/// Put general register `r` (31 = SP) at `off` inside the scratch page, 16-byte aligned.
fn put_base(st: &mut State, r: u8, off: u64) {
    assert!(off < 0x1000, "offset outside scratch page");
    let addr = SCRATCH_BASE + (off & !0xF);
    if r == 31 {
        st.sp = addr;
    } else if r < 31 {
        st.x[r as usize] = addr;
    }
}

#[test]
fn probe_qemu() {
    let _g = common::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let qemu = QemuBackend::new().expect("qemu-aarch64 not found");
    for line in std::env::var("PROBE").unwrap_or_default().lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let words = common::assemble(&[line]);
        let mut st = random_state(&mut Rng::new(1));
        // deterministic vector state: lane i = 0x0102030405060708 * (i+1)
        for (i, v) in st.v.iter_mut().enumerate() {
            let lo: u64 = 0x0102_0304_0506_0708u64.wrapping_mul(i as u64 + 1);
            let hi: u64 = 0x1112_1314_1516_1718u64.wrapping_mul(i as u64 + 1);
            *v = ((hi as u128) << 64) | lo as u128;
        }
        for i in 0..31 {
            st.x[i] = 0x1000_0000_0000_0000u64.wrapping_add(i as u64 * 0x0101_0101_0101_0101);
        }
        for (i, b) in st.mem.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(7).wrapping_add(3);
        }
        let out = qemu.run(&st, &words);
        println!("=== {line} ({:08x})", words[0]);
        for i in 0..32 {
            if out.v[i] != st.v[i] {
                println!("  v{i}: {:032x} -> {:032x}", st.v[i], out.v[i]);
            }
        }
        for i in 0..31 {
            if out.x[i] != st.x[i] {
                println!("  x{i}: {:016x} -> {:016x}", st.x[i], out.x[i]);
            }
        }
        if out.sp != st.sp {
            println!("  sp: {:016x} -> {:016x}", st.sp, out.sp);
        }
        if out.mem != st.mem {
            let mut n = 0;
            for (i, (a, b)) in st.mem.iter().zip(out.mem.iter()).enumerate() {
                if a != b {
                    println!("  mem[{i:#x}]: {a:02x} -> {b:02x}");
                    n += 1;
                    if n > 40 {
                        println!("  ...");
                        break;
                    }
                }
            }
        }
    }
}

/// Check raw instruction words (no assembler) with a state prep hook.
pub fn check_words_prep(
    words: &[(String, u32)],
    cases: usize,
    seed: u64,
    prep: &dyn Fn(&mut State, &mut Rng),
) -> Vec<String> {
    let _g = common::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let qemu = QemuBackend::new().expect("qemu-aarch64 not found");
    let interp = common::InterpBackend::shared();
    let mut rng = Rng::new(seed);
    let mut bad = Vec::new();
    for (name, w) in words {
        for c in 0..cases {
            let mut st = random_state(&mut rng);
            prep(&mut st, &mut rng);
            let want = qemu.run(&st, &[*w]);
            let got = interp.run(&st, &[*w]);
            let d = compare_states(&want, &got);
            if !d.is_empty() {
                bad.push(format!("`{name}` ({w:08x}) case {c}:\n    {}", d.join("\n    ")));
                break;
            }
        }
    }
    bad
}

fn no_prep(_st: &mut State, _rng: &mut Rng) {}

fn mem_prep(st: &mut State, rng: &mut Rng) {
    // Base registers x20..x24 and SP point inside the scratch page, with room
    // for the largest transfer (LD4 {v0..v3}.16B = 64 bytes).
    let off = |rng: &mut Rng| (0x80u64 + (rng.below(0xC00) & !0xFu32) as u64);
    st.x[20] = SCRATCH_BASE + off(rng);
    st.x[21] = SCRATCH_BASE + off(rng);
    st.x[22] = SCRATCH_BASE + off(rng);
    st.x[23] = (rng.below(64) as u64).wrapping_mul(8); // post-index Rm offset
    st.x[24] = (rng.below(64) as u64).wrapping_mul(16);
}

#[test]
fn simd_copy_matches_qemu() {
    let asm = [
        "dup v0.16b, w1", "dup v0.8b, w1",
        "dup v0.8h, w1", "dup v0.4h, w1",
        "dup v0.4s, w1", "dup v0.2s, w1", "dup v0.2d, x1",
        "dup v0.16b, v1.b[0]", "dup v0.16b, v1.b[15]",
        "dup v0.8b, v1.b[7]", "dup v0.8h, v1.h[7]", "dup v0.4h, v1.h[3]",
        "dup v0.4s, v1.s[3]", "dup v0.2s, v1.s[1]", "dup v0.2d, v1.d[1]",
        "ins v0.b[0], w1", "ins v0.b[15], w1", "ins v0.h[0], w1", "ins v0.h[7], w1",
        "ins v0.s[0], w1", "ins v0.s[3], w1", "ins v0.d[1], x1",
        "ins v0.b[1], v1.b[4]", "ins v0.h[2], v1.h[5]", "ins v0.s[1], v1.s[2]",
        "ins v0.d[0], v1.d[1]",
        "umov w0, v1.b[0]", "umov w0, v1.b[15]", "umov w0, v1.h[3]", "umov w0, v1.h[7]",
        "umov w0, v1.s[2]", "umov x0, v1.d[1]",
        "smov w0, v1.b[0]", "smov w0, v1.b[15]", "smov w0, v1.h[3]", "smov w0, v1.h[7]",
        "smov x0, v1.b[0]", "smov x0, v1.h[7]", "smov x0, v1.s[3]",
    ];
    let bad = check_asm_prep(&asm, 8, 0xb1, &no_prep);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn simd_ext_matches_qemu() {
    let mut asm: Vec<String> = Vec::new();
    for imm in 0..8 {
        asm.push(format!("ext v0.8b, v1.8b, v2.8b, #{imm}"));
    }
    for imm in 0..16 {
        asm.push(format!("ext v0.16b, v1.16b, v2.16b, #{imm}"));
    }
    let refs: Vec<&str> = asm.iter().map(|s| s.as_str()).collect();
    let bad = check_asm_prep(&refs, 8, 0xb2, &no_prep);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn simd_table_matches_qemu() {
    let asm = [
        "tbl v0.16b, {v1.16b}, v2.16b",
        "tbl v0.16b, {v1.16b, v2.16b}, v3.16b",
        "tbl v0.16b, {v1.16b, v2.16b, v3.16b}, v4.16b",
        "tbl v0.16b, {v1.16b, v2.16b, v3.16b, v4.16b}, v5.16b",
        "tbl v0.8b, {v1.16b}, v2.8b",
        "tbl v0.8b, {v1.16b, v2.16b, v3.16b, v4.16b}, v5.8b",
        "tbx v0.16b, {v1.16b}, v2.16b",
        "tbx v0.16b, {v1.16b, v2.16b}, v3.16b",
        "tbx v0.16b, {v1.16b, v2.16b, v3.16b, v4.16b}, v5.16b",
        "tbx v0.8b, {v1.16b, v2.16b}, v3.8b",
    ];
    let bad = check_asm_prep(&asm, 16, 0xb3, &no_prep);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn simd_permute_matches_qemu() {
    let asm = [
        "uzp1 v0.16b, v1.16b, v2.16b", "uzp2 v0.16b, v1.16b, v2.16b",
        "zip1 v0.16b, v1.16b, v2.16b", "zip2 v0.16b, v1.16b, v2.16b",
        "trn1 v0.16b, v1.16b, v2.16b", "trn2 v0.16b, v1.16b, v2.16b",
        "uzp1 v0.8b, v1.8b, v2.8b", "uzp2 v0.8b, v1.8b, v2.8b",
        "zip1 v0.8b, v1.8b, v2.8b", "zip2 v0.8b, v1.8b, v2.8b",
        "trn1 v0.8b, v1.8b, v2.8b", "trn2 v0.8b, v1.8b, v2.8b",
        "uzp1 v0.8h, v1.8h, v2.8h", "uzp2 v0.8h, v1.8h, v2.8h",
        "zip1 v0.8h, v1.8h, v2.8h", "zip2 v0.8h, v1.8h, v2.8h",
        "trn1 v0.8h, v1.8h, v2.8h", "trn2 v0.8h, v1.8h, v2.8h",
        "uzp1 v0.4h, v1.4h, v2.4h", "uzp2 v0.4h, v1.4h, v2.4h",
        "zip1 v0.4h, v1.4h, v2.4h", "zip2 v0.4h, v1.4h, v2.4h",
        "trn1 v0.4h, v1.4h, v2.4h", "trn2 v0.4h, v1.4h, v2.4h",
        "uzp1 v0.4s, v1.4s, v2.4s", "uzp2 v0.4s, v1.4s, v2.4s",
        "zip1 v0.4s, v1.4s, v2.4s", "zip2 v0.4s, v1.4s, v2.4s",
        "trn1 v0.4s, v1.4s, v2.4s", "trn2 v0.4s, v1.4s, v2.4s",
        "uzp1 v0.2s, v1.2s, v2.2s", "uzp2 v0.2s, v1.2s, v2.2s",
        "zip1 v0.2s, v1.2s, v2.2s", "zip2 v0.2s, v1.2s, v2.2s",
        "trn1 v0.2s, v1.2s, v2.2s", "trn2 v0.2s, v1.2s, v2.2s",
        "uzp1 v0.2d, v1.2d, v2.2d", "uzp2 v0.2d, v1.2d, v2.2d",
        "zip1 v0.2d, v1.2d, v2.2d", "zip2 v0.2d, v1.2d, v2.2d",
        "trn1 v0.2d, v1.2d, v2.2d", "trn2 v0.2d, v1.2d, v2.2d",
    ];
    let bad = check_asm_prep(&asm, 8, 0xb4, &no_prep);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn simd_modified_imm_matches_qemu() {
    let asm = [
        "movi v0.4s, #0x12", "movi v0.2s, #0x34",
        "movi v0.4s, #0x12, lsl #8", "movi v0.4s, #0x12, lsl #16",
        "movi v0.4s, #0x12, lsl #24",
        "movi v0.8h, #0x12", "movi v0.4h, #0x12, lsl #8",
        "movi v0.16b, #0x5a", "movi v0.8b, #0x5a",
        "movi v0.2d, #0xff", "movi v0.2d, #0xff00ff00ff00ff00",
        "movi v0.4s, #0x12, msl #8", "movi v0.4s, #0x12, msl #16",
        "mvni v0.4s, #0x12", "mvni v0.2s, #0x34",
        "mvni v0.4s, #0x12, lsl #8", "mvni v0.4s, #0x12, lsl #16",
        "mvni v0.4s, #0x12, lsl #24",
        "mvni v0.8h, #0x12", "mvni v0.4h, #0x12, lsl #8",
        "mvni v0.4s, #0x12, msl #8", "mvni v0.4s, #0x12, msl #16",
        "orr v0.4s, #0x12", "orr v0.2s, #0x12, lsl #8",
        "orr v0.4s, #0x12, lsl #16", "orr v0.4s, #0x12, lsl #24",
        "orr v0.8h, #0x12", "orr v0.4h, #0x12, lsl #8",
        "bic v0.4s, #0x12", "bic v0.4s, #0x12, lsl #8",
        "bic v0.2s, #0x12, lsl #16", "bic v0.4s, #0x12, lsl #24",
        "bic v0.8h, #0x12", "bic v0.4h, #0x12, lsl #8",
        "fmov v0.4s, #1.0", "fmov v0.2s, #0.5", "fmov v0.4s, #-2.0",
        "fmov v0.4s, #0.125", "fmov v0.2d, #1.0", "fmov v0.2d, #-0.5",
        "fmov v0.4h, #1.0", "fmov v0.8h, #0.125",
    ];
    let bad = check_asm_prep(&asm, 8, 0xb5, &no_prep);
    assert!(bad.is_empty(), "{}", bad.join("\n"));

    // Exhaustive-ish raw encodings for all cmode/op/o2/q combos and imm8 values.
    let mut words: Vec<(String, u32)> = Vec::new();
    let imms = [0x00u8, 0x01, 0x40, 0x70, 0x80, 0xff, 0x55, 0xaa, 0x7f, 0x3c];
    for cmode in 0..16u32 {
        for op in 0..2u32 {
            for o2 in 0..2u32 {
                for q in 0..2u32 {
                    let valid = if cmode == 0xf {
                        if o2 == 1 { op == 0 } else if op == 1 { q == 1 } else { true }
                    } else {
                        o2 == 0
                    };
                    if !valid {
                        continue;
                    }
                    for &imm in &imms {
                        let w = (q << 30)
                            | (op << 29)
                            | (0x0f << 24)
                            | (((imm >> 5) as u32 & 7) << 16)
                            | (cmode << 12)
                            | (o2 << 11)
                            | (1 << 10)
                            | ((imm as u32 & 0x1f) << 5)
                            | 0;
                        words.push((format!("modimm cmode={cmode} op={op} o2={o2} q={q} imm8={imm:#04x}"), w));
                    }
                }
            }
        }
    }
    let bad = check_words_prep(&words, 3, 0xb5a, &no_prep);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn simd_fmov_high_and_scalar_dup_match_qemu() {
    let asm = [
        "fmov v0.d[1], x1", "fmov x0, v1.d[1]",
        "mov b0, v1.b[0]", "mov b0, v1.b[15]",
        "mov h0, v1.h[0]", "mov h0, v1.h[7]",
        "mov s0, v1.s[2]", "mov d0, v1.d[1]",
        "dup b0, v1.b[3]", "dup h0, v1.h[5]", "dup s0, v1.s[1]", "dup d0, v1.d[1]",
    ];
    let bad = check_asm_prep(&asm, 8, 0xb6, &no_prep);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn aes_matches_qemu() {
    let asm = [
        "aese v0.16b, v1.16b", "aesd v0.16b, v1.16b",
        "aesmc v0.16b, v1.16b", "aesimc v0.16b, v1.16b",
    ];
    let bad = check_asm_prep(&asm, 32, 0xb7, &no_prep);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn sha1_sha256_matches_qemu() {
    let asm = [
        "sha1c q0, s1, v2.4s", "sha1p q0, s1, v2.4s", "sha1m q0, s1, v2.4s",
        "sha1su0 v0.4s, v1.4s, v2.4s", "sha1su1 v0.4s, v1.4s",
        "sha1h s0, s1",
        "sha256h q0, q1, v2.4s", "sha256h2 q0, q1, v2.4s",
        "sha256su0 v0.4s, v1.4s", "sha256su1 v0.4s, v1.4s, v2.4s",
    ];
    let bad = check_asm_prep(&asm, 16, 0xb8, &no_prep);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn simd_ldst_multiple_matches_qemu() {
    let asm = [
        // LD1/ST1 multiple structures (1..4 registers)
        "ld1 {v0.16b}, [x20]", "ld1 {v0.16b}, [x20], #16",
        "ld1 {v0.8b}, [x20], #8",
        "ld1 {v0.4s, v1.4s}, [x20]", "ld1 {v0.4s, v1.4s}, [x20], #32",
        "ld1 {v0.8h, v1.8h, v2.8h}, [x20], #48",
        "ld1 {v0.16b, v1.16b, v2.16b, v3.16b}, [x20], #64",
        "ld1 {v0.8b, v1.8b, v2.8b, v3.8b}, [x20], #32",
        "ld1 {v0.2d}, [x20], x21",
        "st1 {v0.16b}, [x20], #16", "st1 {v0.8b}, [x20], #8",
        "st1 {v0.4s, v1.4s}, [x20]", "st1 {v0.4s, v1.4s}, [x20], #32",
        "st1 {v0.16b, v1.16b, v2.16b, v3.16b}, [x20], #64",
        "st1 {v0.2d}, [x20], x21",
        // LD2/ST2
        "ld2 {v0.16b, v1.16b}, [x20]", "ld2 {v0.16b, v1.16b}, [x20], #32",
        "ld2 {v0.8h, v1.8h}, [x20], #32", "ld2 {v0.4s, v1.4s}, [x20], #32",
        "ld2 {v0.2d, v1.2d}, [x20], #32", "ld2 {v0.8b, v1.8b}, [x20], #16",
        "ld2 {v0.4h, v1.4h}, [x20], x21",
        "st2 {v0.16b, v1.16b}, [x20], #32",
        "st2 {v0.8h, v1.8h}, [x20]", "st2 {v0.2d, v1.2d}, [x20], x21",
        // LD3/ST3
        "ld3 {v0.16b, v1.16b, v2.16b}, [x20]", "ld3 {v0.16b, v1.16b, v2.16b}, [x20], #48",
        "ld3 {v0.8h, v1.8h, v2.8h}, [x20], #48",
        "ld3 {v0.4s, v1.4s, v2.4s}, [x20], #48",
        "ld3 {v0.8b, v1.8b, v2.8b}, [x20], #24",
        "st3 {v0.16b, v1.16b, v2.16b}, [x20], #48",
        "st3 {v0.4s, v1.4s, v2.4s}, [x20], x21",
        // LD4/ST4
        "ld4 {v0.16b, v1.16b, v2.16b, v3.16b}, [x20]",
        "ld4 {v0.16b, v1.16b, v2.16b, v3.16b}, [x20], #64",
        "ld4 {v0.8h, v1.8h, v2.8h, v3.8h}, [x20], #64",
        "ld4 {v0.4s, v1.4s, v2.4s, v3.4s}, [x20], #64",
        "ld4 {v0.2d, v1.2d, v2.2d, v3.2d}, [x20], #64",
        "ld4 {v0.8b, v1.8b, v2.8b, v3.8b}, [x20], #32",
        "ld4 {v0.4h, v1.4h, v2.4h, v3.4h}, [x20], x21",
        "st4 {v0.16b, v1.16b, v2.16b, v3.16b}, [x20], #64",
        "st4 {v0.4s, v1.4s, v2.4s, v3.4s}, [x20]",
    ];
    let bad = check_asm_prep(&asm, 8, 0xb9, &mem_prep);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn simd_ldst_single_matches_qemu() {
    let asm = [
        // single lane
        "ld1 {v0.b}[0], [x20]", "ld1 {v0.b}[15], [x20]",
        "ld1 {v0.h}[0], [x20]", "ld1 {v0.h}[7], [x20]",
        "ld1 {v0.s}[0], [x20]", "ld1 {v0.s}[3], [x20]",
        "ld1 {v0.d}[0], [x20]", "ld1 {v0.d}[1], [x20]",
        "ld1 {v0.s}[1], [x20], #4", "ld1 {v0.b}[3], [x20], #1",
        "st1 {v0.b}[0], [x20]", "st1 {v0.b}[15], [x20]",
        "st1 {v0.h}[3], [x20]", "st1 {v0.s}[2], [x20]", "st1 {v0.d}[1], [x20]",
        "st1 {v0.s}[1], [x20], #4", "st1 {v0.b}[3], [x20], x21",
        "ld2 {v0.b, v1.b}[3], [x20]", "ld2 {v0.h, v1.h}[5], [x20]",
        "ld2 {v0.s, v1.s}[2], [x20], #8", "ld2 {v0.d, v1.d}[1], [x20], #16",
        "st2 {v0.b, v1.b}[3], [x20]", "st2 {v0.s, v1.s}[1], [x20], #8",
        "ld3 {v0.b, v1.b, v2.b}[7], [x20]", "ld3 {v0.h, v1.h, v2.h}[4], [x20], #6",
        "ld3 {v0.s, v1.s, v2.s}[2], [x20], x21",
        "st3 {v0.b, v1.b, v2.b}[15], [x20]", "st3 {v0.s, v1.s, v2.s}[0], [x20], #12",
        "ld4 {v0.b, v1.b, v2.b, v3.b}[0], [x20]", "ld4 {v0.h, v1.h, v2.h, v3.h}[3], [x20], #8",
        "ld4 {v0.s, v1.s, v2.s, v3.s}[3], [x20], #16",
        "ld4 {v0.d, v1.d, v2.d, v3.d}[1], [x20], #32",
        "st4 {v0.b, v1.b, v2.b, v3.b}[7], [x20]", "st4 {v0.s, v1.s, v2.s, v3.s}[1], [x20], #16",
        // replicate
        "ld1r {v0.16b}, [x20]", "ld1r {v0.16b}, [x20], #1",
        "ld1r {v0.8b}, [x20]", "ld1r {v0.8h}, [x20]", "ld1r {v0.4h}, [x20]",
        "ld1r {v0.4s}, [x20]", "ld1r {v0.2s}, [x20]", "ld1r {v0.2d}, [x20]",
        "ld1r {v0.1d}, [x20], #8",
        "ld2r {v0.16b, v1.16b}, [x20]", "ld2r {v0.8b, v1.8b}, [x20], #2",
        "ld2r {v0.8h, v1.8h}, [x20], #4", "ld2r {v0.4s, v1.4s}, [x20], #8",
        "ld2r {v0.2d, v1.2d}, [x20], x21",
        "ld3r {v0.16b, v1.16b, v2.16b}, [x20]", "ld3r {v0.8h, v1.8h, v2.8h}, [x20], #6",
        "ld3r {v0.4s, v1.4s, v2.4s}, [x20], #12",
        "ld4r {v0.16b, v1.16b, v2.16b, v3.16b}, [x20]",
        "ld4r {v0.2d, v1.2d, v2.2d, v3.2d}, [x20], #32",
        "ld4r {v0.8h, v1.8h, v2.8h, v3.8h}, [x20], x21",
    ];
    let bad = check_asm_prep(&asm, 8, 0xba, &mem_prep);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

fn qemu_max() -> QemuBackend {
    let mut r = tachyon_difftest::runner::Runner::new().expect("qemu-aarch64 not found");
    r.cpu = "max".to_string();
    QemuBackend::from_runner(r)
}

#[test]
fn probe_max() {
    let _g = common::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let qemu = qemu_max();
    for line in std::env::var("PROBE").unwrap_or_default().lines() {
        let line = line.trim();
        if line.is_empty() { continue; }
        let words = common::assemble(&[line]);
        let mut st = random_state(&mut Rng::new(1));
        for (i, v) in st.v.iter_mut().enumerate() {
            let lo: u64 = 0x0102_0304_0506_0708u64.wrapping_mul(i as u64 + 1);
            let hi: u64 = 0x1112_1314_1516_1718u64.wrapping_mul(i as u64 + 1);
            *v = ((hi as u128) << 64) | lo as u128;
        }
        let out = qemu.run(&st, &words);
        println!("=== {line} ({:08x})", words[0]);
        for i in 0..32 {
            if out.v[i] != st.v[i] {
                println!("  v{i}: {:032x} -> {:032x}", st.v[i], out.v[i]);
            }
        }
    }
}

#[test]
fn probe_crypto_basis() {
    let _g = common::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let qemu = qemu_max();
    let lines = ["sha512h q0, q1, v2.2d", "sha512h2 q0, q1, v2.2d", "sha512su0 v0.2d, v1.2d", "sha512su1 v0.2d, v1.2d, v2.2d"];
    let words: Vec<Vec<u32>> = lines.iter().map(|l| common::assemble(&[l])).collect();
    // inputs: v0 = [d0,d1], v1 = [n0,n1], v2 = [m0,m1]
    let cases: Vec<[u64; 6]> = vec![
        [0, 0, 0, 0, 0, 0],
        [1, 0, 0, 0, 0, 0],
        [0, 1, 0, 0, 0, 0],
        [0, 0, 1, 0, 0, 0],
        [0, 0, 0, 1, 0, 0],
        [0, 0, 0, 0, 1, 0],
        [0, 0, 0, 0, 0, 1],
        [0x0123456789abcdef, 0x1111111111111111, 0x2222222222222222, 0x3333333333333333, 0x4444444444444444, 0x5555555555555555],
        [0x0123456789abcdef, 0, 0, 0, 0, 0],
        [0, 0x0123456789abcdef, 0, 0, 0, 0],
        [0, 0, 0x0123456789abcdef, 0, 0, 0],
        [0, 0, 0, 0x0123456789abcdef, 0, 0],
        [0, 0, 0, 0, 0x0123456789abcdef, 0],
        [0, 0, 0, 0, 0, 0x0123456789abcdef],
    ];
    for (li, line) in lines.iter().enumerate() {
        println!("### {line}");
        for (ci, c) in cases.iter().enumerate() {
            // For su0 only v0, v1 matter; for others all.
            let mut st = State::default();
            st.sp = tachyon_difftest::elf::DEFAULT_SP;
            st.v[0] = (c[1] as u128) << 64 | c[0] as u128;
            st.v[1] = (c[3] as u128) << 64 | c[2] as u128;
            st.v[2] = (c[5] as u128) << 64 | c[4] as u128;
            let out = qemu.run(&st, &words[li]);
            println!("  case{ci}: v0={:032x}", out.v[0]);
        }
    }
}

#[test]
fn probe_crypto_rand() {
    let _g = common::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let qemu = qemu_max();
    let h_words = common::assemble(&["sha512h q0, q1, v2.2d"])[0];
    let h2_words = common::assemble(&["sha512h2 q0, q1, v2.2d"])[0];
    let mut rng = Rng::new(0x5a5a);
    for i in 0..24 {
        let d0 = rng.next_u64();
        let d1 = rng.next_u64();
        let n0 = rng.next_u64();
        let n1 = rng.next_u64();
        let m0 = rng.next_u64();
        let m1 = rng.next_u64();
        let mut st = State::default();
        st.sp = tachyon_difftest::elf::DEFAULT_SP;
        st.v[0] = ((d1 as u128) << 64) | d0 as u128;
        st.v[1] = ((n1 as u128) << 64) | n0 as u128;
        st.v[2] = ((m1 as u128) << 64) | m0 as u128;
        let ho = qemu.run(&st, &[h_words]);
        let h2o = qemu.run(&st, &[h2_words]);
        println!("CASE {} {:016x} {:016x} {:016x} {:016x} {:016x} {:016x} {:016x} {:016x} {:016x} {:016x}",
            i, d0, d1, n0, n1, m0, m1,
            ho.v[0] as u64, (ho.v[0] >> 64) as u64,
            h2o.v[0] as u64, (h2o.v[0] >> 64) as u64);
    }
}

#[test]
fn probe_h_dep() {
    let _g = common::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let qemu = qemu_max();
    let hw = common::assemble(&["sha512h q0, q1, v2.2d"])[0];
    let h2w = common::assemble(&["sha512h2 q0, q1, v2.2d"])[0];
    let run = |qemu: &QemuBackend, w: u32, v: [u64; 6]| -> (u64, u64) {
        let mut st = State::default();
        st.sp = tachyon_difftest::elf::DEFAULT_SP;
        st.v[0] = ((v[1] as u128) << 64) | v[0] as u128;
        st.v[1] = ((v[3] as u128) << 64) | v[2] as u128;
        st.v[2] = ((v[5] as u128) << 64) | v[4] as u128;
        let o = qemu.run(&st, &[w]);
        (o.v[0] as u64, (o.v[0] >> 64) as u64)
    };
    let base = [0x1111111111111111u64, 0x2222222222222222, 0x3333333333333333, 0x4444444444444444, 0x5555555555555555, 0x6666666666666666];
    let b = run(&qemu, hw, base);
    let b2 = run(&qemu, h2w, base);
    println!("BASE h={:016x} {:016x} h2={:016x} {:016x}", b.0, b.1, b2.0, b2.1);
    for i in 0..6 {
        let mut v = base;
        v[i] ^= 0x00000000deadbeef;
        let o = run(&qemu, hw, v);
        let o2 = run(&qemu, h2w, v);
        println!("var{i}: h diff={:016x} {:016x} h2 diff={:016x} {:016x}",
            o.0 ^ b.0, o.1 ^ b.1, o2.0 ^ b2.0, o2.1 ^ b2.1);
    }
}
