//! Differential tests for the scalar FPU group: the Tachyon interpreter vs real
//! qemu-aarch64.
//!
//! (a) `fp_scalar_matches_qemu` runs 3000 random `Category::FpScalar` streams
//!     (mixed f32/f64 arithmetic, compares, ftint, conversions, fmov, fcsel).
//! (b) The directed `check_asm` tests below cover each op class for half,
//!     single and double precision across all four FPCR rounding modes, with
//!     flush-to-zero/default-NaN variants and NaN/inf/denormal/zero operands.

mod common;

use tachyon_difftest::backend::{compare_states, Backend, QemuBackend};
use tachyon_difftest::gen::{gen_stream, random_state, Category};
use tachyon_difftest::rng::Rng;

// ---------------------------------------------------------------------------
// (a) Random FpScalar streams
// ---------------------------------------------------------------------------

#[test]
fn fp_scalar_matches_qemu() {
    let _g = common::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let qemu = QemuBackend::new().expect("qemu-aarch64 not found");
    let interp = common::InterpBackend::shared();
    let mut rng = Rng::new(0x5eed_f0);
    let mut bad = 0usize;
    const STREAMS: usize = 3000;
    for i in 0..STREAMS {
        let mut st = random_state(&mut rng);
        let words = gen_stream(&mut rng, Category::FpScalar, &mut st, 8);
        let want = qemu.run(&st, &words);
        let got = interp.run(&st, &words);
        let d = compare_states(&want, &got);
        if !d.is_empty() {
            bad += 1;
            if bad <= 4 {
                let w: Vec<String> = words.iter().map(|w| format!("{w:08x}")).collect();
                eprintln!("FpScalar stream {i} MISMATCH words={w:?}\n  {}", d.join("\n  "));
            }
        }
    }
    assert_eq!(bad, 0, "FpScalar: {bad}/{STREAMS} streams differ from qemu");
}

// ---------------------------------------------------------------------------
// (b) Directed check_asm tests
// ---------------------------------------------------------------------------

const H_SPECIAL: &[u64] = &[
    0x0000, 0x8000, // +0, -0
    0x3c00, 0xbc00, // +1, -1
    0x3800, 0xb800, // +0.5, -0.5
    0x0001, 0x8001, // min subnormal
    0x03ff, // max subnormal
    0x0400, // min normal
    0x7bff, 0xfbff, // max finite
    0x7c00, 0xfc00, // +inf, -inf
    0x7e00, 0xfe00, // qNaN
    0x7c01, 0xfc01, // sNaN
    0x7fff, 0xffff,
    0x6400, // 1024.0
    0x6800, // 2048.0
];

const S_SPECIAL: &[u64] = &[
    0x0000_0000, 0x8000_0000,
    0x3f80_0000, 0xbf80_0000,
    0x3f00_0000, 0xbf00_0000,
    0x0000_0001, 0x8000_0001,
    0x007f_ffff,
    0x0080_0000,
    0x7f7f_ffff, 0xff7f_ffff,
    0x7f80_0000, 0xff80_0000,
    0x7fc0_0000, 0xffc0_0000, // qNaN
    0x7f80_0001, 0xff80_0001, // sNaN
    0x7fff_ffff, 0xffff_ffff,
    0x4b00_0000, // 2^23
    0x3eff_ffff, // ~0.5-
];

const D_SPECIAL: &[u64] = &[
    0x0000_0000_0000_0000, 0x8000_0000_0000_0000,
    0x3ff0_0000_0000_0000, 0xbff0_0000_0000_0000,
    0x3fe0_0000_0000_0000, 0xbfe0_0000_0000_0000,
    0x0000_0000_0000_0001, 0x8000_0000_0000_0001,
    0x000f_ffff_ffff_ffff,
    0x0010_0000_0000_0000,
    0x7fef_ffff_ffff_ffff, 0xffef_ffff_ffff_ffff,
    0x7ff0_0000_0000_0000, 0xfff0_0000_0000_0000,
    0x7ff8_0000_0000_0000, 0xfff8_0000_0000_0000, // qNaN
    0x7ff4_0000_0000_0000, 0xfff4_0000_0000_0000, // sNaN
    0xffff_ffff_ffff_ffff,
    0x41f0_0000_0000_0000, // 2^52
    0x3fdf_ffff_ffff_ffff, // ~0.5-
];

const I_SPECIAL: &[u64] = &[
    0,
    1,
    2,
    3,
    0x7FFF_FFFF,
    0x8000_0000,
    0xFFFF_FFFF,
    0xFFFF_FFFF_FFFF_FFFF,
    0x7FFF_FFFF_FFFF_FFFF,
    0x8000_0000_0000_0000,
    0x0000_0000_8000_0000,
    0xFFFF_FFFF_8000_0000,
    0x0000_0000_FFFF_FFFF,
    12345,
    0x1234_5678_9abc_def0,
    0x0000_0000_0100_0000,
];

fn special_bits(rng: &mut Rng, ft: &str) -> u64 {
    let list = match ft {
        "h" => H_SPECIAL,
        "s" => S_SPECIAL,
        _ => D_SPECIAL,
    };
    *rng.pick(list)
}

/// Run every assembly line against qemu on states that sweep the four FPCR
/// rounding modes, FZ/DN/FZ16 combinations, and special FP/GP operand values.
/// The upper halves of the vector registers are filled with garbage so that
/// scalar-write zeroing of the unused bits is checked too.
fn check_dir(asm: &[&str], ft: &str, seed: u64) {
    let _g = common::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let words = common::assemble(asm);
    let qemu = QemuBackend::new().expect("qemu-aarch64 not found");
    let interp = common::InterpBackend::shared();
    let mut rng = Rng::new(seed);
    let mut bad = Vec::new();
    // (FZ, DN, FZ16) combinations exercised for every line.
    let combos: &[(bool, bool, bool)] = if ft == "h" {
        &[
            (false, false, false),
            (true, false, true),
            (false, true, false),
            (true, true, true),
        ]
    } else {
        &[
            (false, false, false),
            (true, false, false),
            (false, true, false),
            (true, true, false),
        ]
    };
    for (line, &w) in asm.iter().zip(&words) {
        'line: for rm in 0..4u64 {
            for &(fz, dn, fz16) in combos {
                // Two operand draws per configuration for extra coverage.
                for _ in 0..2 {
                    let mut st = random_state(&mut rng);
                    st.fpcr = (rm << 22)
                        | ((fz as u64) << 24)
                        | ((dn as u64) << 25)
                        | ((fz16 as u64) << 19);
                    for i in 0..4 {
                        let bits = special_bits(&mut rng, ft);
                        let hi = rng.next_u64() as u128;
                        st.v[i] = (hi << 64) | bits as u128;
                        st.x[i] = *rng.pick(I_SPECIAL);
                    }
                    let want = qemu.run(&st, &[w]);
                    let got = interp.run(&st, &[w]);
                    let d = compare_states(&want, &got);
                    if !d.is_empty() {
                        bad.push(format!(
                            "`{line}` (rm={rm} fz={fz} dn={dn} fz16={fz16}): {}",
                            d.join("; ")
                        ));
                        break 'line;
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn arithmetic_add_sub_mul_div_match_qemu() {
    let asm = [
        "fadd h0, h1, h2", "fadd s0, s1, s2", "fadd d0, d1, d2",
        "fsub h0, h1, h2", "fsub s0, s1, s2", "fsub d0, d1, d2",
        "fmul h0, h1, h2", "fmul s0, s1, s2", "fmul d0, d1, d2",
        "fdiv h0, h1, h2", "fdiv s0, s1, s2", "fdiv d0, d1, d2",
        "fnmul h0, h1, h2", "fnmul s0, s1, s2", "fnmul d0, d1, d2",
    ];
    check_dir(&asm[..3], "h", 101);
    check_dir(&asm[3..6], "s", 102);
    check_dir(&asm[6..9], "d", 103);
    check_dir(&asm[9..12], "s", 104);
    check_dir(&asm[12..15], "d", 105);
    check_dir(&["fnmul h0, h1, h2"], "h", 106);
}

#[test]
fn sqrt_abs_neg_frint_match_qemu() {
    let asm = [
        "fsqrt h0, h1", "fsqrt s0, s1", "fsqrt d0, d1",
        "fabs h0, h1", "fabs s0, s1", "fabs d0, d1",
        "fneg h0, h1", "fneg s0, s1", "fneg d0, d1",
    ];
    check_dir(&asm[0..3], "h", 201);
    check_dir(&asm[3..6], "s", 202);
    check_dir(&asm[6..9], "d", 203);

    let frint_s = [
        "frintn s0, s1", "frintp s0, s1", "frintm s0, s1", "frintz s0, s1",
        "frinta s0, s1", "frintx s0, s1", "frinti s0, s1",
    ];
    check_dir(&frint_s, "s", 204);
    let frint_d = [
        "frintn d0, d1", "frintp d0, d1", "frintm d0, d1", "frintz d0, d1",
        "frinta d0, d1", "frintx d0, d1", "frinti d0, d1",
    ];
    check_dir(&frint_d, "d", 205);
    let frint_h = [
        "frintn h0, h1", "frintp h0, h1", "frintm h0, h1", "frintz h0, h1",
        "frinta h0, h1", "frintx h0, h1", "frinti h0, h1",
    ];
    check_dir(&frint_h, "h", 206);
}

#[test]
fn min_max_match_qemu() {
    let asm_s = [
        "fmax s0, s1, s2", "fmin s0, s1, s2",
        "fmaxnm s0, s1, s2", "fminnm s0, s1, s2",
    ];
    check_dir(&asm_s, "s", 301);
    let asm_d = [
        "fmax d0, d1, d2", "fmin d0, d1, d2",
        "fmaxnm d0, d1, d2", "fminnm d0, d1, d2",
    ];
    check_dir(&asm_d, "d", 302);
    let asm_h = [
        "fmax h0, h1, h2", "fmin h0, h1, h2",
        "fmaxnm h0, h1, h2", "fminnm h0, h1, h2",
    ];
    check_dir(&asm_h, "h", 303);
}

#[test]
fn fma_match_qemu() {
    let asm = [
        "fmadd h0, h1, h2, h3", "fmsub h0, h1, h2, h3",
        "fnmadd h0, h1, h2, h3", "fnmsub h0, h1, h2, h3",
    ];
    check_dir(&asm, "h", 401);
    let asm = [
        "fmadd s0, s1, s2, s3", "fmsub s0, s1, s2, s3",
        "fnmadd s0, s1, s2, s3", "fnmsub s0, s1, s2, s3",
    ];
    check_dir(&asm, "s", 402);
    let asm = [
        "fmadd d0, d1, d2, d3", "fmsub d0, d1, d2, d3",
        "fnmadd d0, d1, d2, d3", "fnmsub d0, d1, d2, d3",
    ];
    check_dir(&asm, "d", 403);
}

#[test]
fn compare_match_qemu() {
    let asm = [
        "fcmp s0, s1", "fcmp s0, #0.0", "fcmpe s0, s1", "fcmpe s0, #0.0",
    ];
    check_dir(&asm, "s", 501);
    let asm = [
        "fcmp d0, d1", "fcmp d0, #0.0", "fcmpe d0, d1", "fcmpe d0, #0.0",
    ];
    check_dir(&asm, "d", 502);
    let asm = [
        "fcmp h0, h1", "fcmp h0, #0.0", "fcmpe h0, h1", "fcmpe h0, #0.0",
    ];
    check_dir(&asm, "h", 503);
}

#[test]
fn fccmp_fcsel_match_qemu() {
    let asm = [
        "fccmp s0, s1, #0, eq", "fccmp s0, s1, #5, ne",
        "fccmpe s0, s1, #10, gt", "fccmpe s0, s1, #15, vs",
        "fccmp d0, d1, #3, hi", "fccmpe d0, d1, #12, lt",
        "fccmp h0, h1, #7, mi", "fccmpe h0, h1, #9, pl",
        "fcsel s0, s1, s2, eq", "fcsel s0, s1, s2, ne",
        "fcsel d0, d1, d2, ge", "fcsel d0, d1, d2, lt",
        "fcsel h0, h1, h2, hi", "fcsel h0, h1, h2, ls",
    ];
    check_dir(&asm, "s", 601);
    check_dir(&asm[4..6], "d", 602);
    check_dir(&asm[6..8], "h", 603);
    check_dir(&asm[8..10], "s", 604);
    check_dir(&asm[10..12], "d", 605);
    check_dir(&asm[12..14], "h", 606);
}

#[test]
fn fmov_match_qemu() {
    // Immediate encodings: several imm8 patterns including negative and the
    // "exp = all ones/zeros" special encodings; llvm-mc prints the value.
    let asm = [
        "fmov s0, #1.0", "fmov s0, #-1.0", "fmov s0, #2.0", "fmov s0, #0.125",
        "fmov s0, #-0.5", "fmov d0, #1.0", "fmov d0, #-2.0", "fmov d0, #0.5",
        "fmov h0, #1.0", "fmov h0, #-1.5", "fmov h0, #2.0", "fmov h0, #0.25",
        // Register-to-register FMOV.
        "fmov h0, h1", "fmov s0, s1", "fmov d0, d1",
        // FP <-> GP transfers.
        "fmov h0, w1", "fmov w2, h0", "fmov s0, w1", "fmov w2, s0",
        "fmov d0, x1", "fmov x2, d0",
    ];
    check_dir(&asm[0..5], "s", 701);
    check_dir(&asm[5..8], "d", 702);
    check_dir(&asm[8..12], "h", 703);
    check_dir(&asm[12..13], "h", 704);
    check_dir(&asm[13..14], "s", 705);
    check_dir(&asm[14..15], "d", 706);
    check_dir(&asm[15..17], "h", 707);
    check_dir(&asm[17..19], "s", 708);
    check_dir(&asm[19..21], "d", 709);
}

#[test]
fn int_to_fp_match_qemu() {
    let asm = [
        "scvtf h0, w1", "ucvtf h0, w1", "scvtf h0, x1", "ucvtf h0, x1",
        "scvtf s0, w1", "ucvtf s0, w1", "scvtf s0, x1", "ucvtf s0, x1",
        "scvtf d0, w1", "ucvtf d0, w1", "scvtf d0, x1", "ucvtf d0, x1",
        // Fixed-point forms.
        "scvtf h0, w1, #5", "ucvtf h0, w1, #11",
        "scvtf s0, w1, #3", "ucvtf s0, w1, #32",
        "scvtf d0, x1, #17", "ucvtf d0, x1, #63",
        // Extreme fixed-point scales.
        "scvtf h0, x1, #64", "ucvtf h0, x1, #1",
        "scvtf d0, x1, #64", "ucvtf d0, w1, #32",
    ];
    check_dir(&asm[0..4], "h", 801);
    check_dir(&asm[4..8], "s", 802);
    check_dir(&asm[8..12], "d", 803);
    check_dir(&asm[12..13], "h", 804);
    check_dir(&asm[13..14], "h", 805);
    check_dir(&asm[14..16], "s", 806);
    check_dir(&asm[16..18], "d", 807);
    check_dir(&asm[18..20], "h", 808);
    check_dir(&asm[20..22], "d", 809);
}

#[test]
fn fp_to_int_match_qemu() {
    let modes_s = ["fcvtzs", "fcvtzu", "fcvtns", "fcvtnu", "fcvtps", "fcvtpu", "fcvtms", "fcvtmu", "fcvtas", "fcvtau"];
    let mut asm_s = Vec::new();
    let mut asm_d = Vec::new();
    let mut asm_h = Vec::new();
    for m in modes_s {
        asm_s.push(format!("{m} w0, s1"));
        asm_s.push(format!("{m} x0, s1"));
        asm_d.push(format!("{m} w0, d1"));
        asm_d.push(format!("{m} x0, d1"));
        asm_h.push(format!("{m} w0, h1"));
    }
    let lines = |v: &[String]| -> Vec<String> { v.to_vec() };
    let s = lines(&asm_s);
    let sref: Vec<&str> = s.iter().map(|x| x.as_str()).collect();
    check_dir(&sref, "s", 901);
    let d = lines(&asm_d);
    let dref: Vec<&str> = d.iter().map(|x| x.as_str()).collect();
    check_dir(&dref, "d", 902);
    let h = lines(&asm_h);
    let href: Vec<&str> = h.iter().map(|x| x.as_str()).collect();
    check_dir(&href, "h", 903);
    // Fixed-point forms.
    let fixed = [
        "fcvtzs w0, s1, #3", "fcvtzu w0, s1, #32", "fcvtzs x0, s1, #1",
        "fcvtzs w0, d1, #17", "fcvtzu x0, d1, #63", "fcvtzs w0, h1, #5",
        "fcvtzu w0, h1, #11", "fcvtzs x0, h1, #3",
        "fcvtzs x0, h1, #32", "fcvtzu x0, h1, #32",
        "fcvtas x0, h1", "fcvtau x0, h1",
        "fcvtas x0, s1", "fcvtau x0, d1",
    ];
    check_dir(&fixed[0..3], "s", 904);
    check_dir(&fixed[3..5], "d", 905);
    check_dir(&fixed[5..8], "h", 906);
    check_dir(&fixed[8..10], "h", 907);
    check_dir(&fixed[10..12], "h", 908);
    check_dir(&fixed[12..13], "s", 909);
    check_dir(&fixed[13..14], "d", 910);
}

#[test]
fn fcvt_precision_match_qemu() {
    check_dir(&["fcvt s0, h1", "fcvt d0, h1"], "h", 1001);
    check_dir(&["fcvt h0, s1", "fcvt d0, s1"], "s", 1002);
    check_dir(&["fcvt h0, d1", "fcvt s0, d1"], "d", 1003);
}
