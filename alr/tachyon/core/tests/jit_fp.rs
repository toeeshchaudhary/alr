//! JIT-native scalar FP vs qemu on adversarial operands (NaNs, infinities, denormals, +-0,
//! values straddling MIN_NORMAL), with FPCR = 0 (fast path) and random FPCR (guard path).
mod common;
use common::{assemble, InterpBackend, JitBackend, SERIAL};
use tachyon_difftest::backend::{compare_states, Backend, QemuBackend};
use tachyon_difftest::gen::random_state;
use tachyon_difftest::rng::Rng;

const D: &[u64] = &[
    0, 1 << 63, 0x3FF0_0000_0000_0000, 0xBFF0_0000_0000_0000, 0x3FF8_0000_0000_0000, 0x4000_0000_0000_0000,
    0x0000_0000_0000_0001, 0x000F_FFFF_FFFF_FFFF, 0x0010_0000_0000_0000, 0x0010_0000_0000_0001,
    0x8010_0000_0000_0000, 0x0020_0000_0000_0000, 0x7FEF_FFFF_FFFF_FFFF, 0xFFEF_FFFF_FFFF_FFFF,
    0x7FF0_0000_0000_0000, 0xFFF0_0000_0000_0000, 0x7FF8_0000_0000_0000, 0x7FF0_0000_0000_0001,
    0xFFF8_0000_0000_1234, 0x3CA0_0000_0000_0000, 0x4330_0000_0000_0000, 0x43E0_0000_0000_0000,
    0x3FEF_FFFF_FFFF_FFFF, 0x380F_FFFF_FFFF_FFFF, 0x3810_0000_0000_0000, 0xB80F_FFFF_FFFF_FFFF, 0x47EF_FFFF_E000_0000, 0x47EF_FFFF_F000_0000, 0xC3E0_0000_0000_0000, 0x41DF_FFFF_FFC0_0000, 0xC1E0_0000_0000_0000, 0x3FE0_0000_0000_0000,
];
const S: &[u64] = &[
    0, 0x8000_0000, 0x3F80_0000, 0xBF80_0000, 0x3FC0_0000, 0x4000_0000, 1, 0x007F_FFFF, 0x0080_0000,
    0x0080_0001, 0x8080_0000, 0x0100_0000, 0x7F7F_FFFF, 0xFF7F_FFFF, 0x7F80_0000, 0xFF80_0000,
    0x3F7F_FFFF, 0x7FC0_0000, 0x7F80_0001, 0xFFC0_1234, 0x4B00_0000, 0x4F00_0000, 0xCF00_0000, 0x3F00_0000,
    0x3380_0000,
];

fn run(lines: &[&str], pairs: &[(u64, u64)], seed: u64, extra_gpr: bool) -> Vec<String> {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    InterpBackend::shared();
    let qemu = QemuBackend::new().unwrap();
    let jit = JitBackend;
    let words = assemble(lines);
    let mut rng = Rng::new(seed);
    let mut bad = Vec::new();
    for &(a, b) in pairs {
        for fpcr_zero in [true, false] {
            let mut st = random_state(&mut rng);
            st.v[1] = (st.v[1] & !u128::from(u64::MAX)) | a as u128;
            st.v[2] = (st.v[2] & !u128::from(u64::MAX)) | b as u128;
            if extra_gpr {
                st.x[3] = a;
                st.x[4] = b;
            }
            st.fpsr = 0;
            if fpcr_zero {
                st.fpcr = 0;
            }
            let d = compare_states(&qemu.run(&st, &words), &jit.run(&st, &words));
            if !d.is_empty() {
                bad.push(format!("{lines:?} a={a:#x} b={b:#x} fpcr0={fpcr_zero}: {}", d.join("; ")));
                if bad.len() > 6 { return bad; }
            }
        }
    }
    bad
}

fn all_pairs(v: &[u64]) -> Vec<(u64, u64)> {
    v.iter().flat_map(|&a| v.iter().map(move |&b| (a, b))).collect()
}

fn check(lines: &[&str], vals: &[u64], seed: u64, gpr: bool) {
    let bad = run(lines, &all_pairs(vals), seed, gpr);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn double_arithmetic() {
    for op in ["fadd", "fsub", "fmul", "fdiv"] {
        check(&[&format!("{op} d0, d1, d2")], D, 1, false);
    }
    check(&["fsqrt d0, d1"], D, 2, false);
}

#[test]
fn single_arithmetic() {
    for op in ["fadd", "fsub", "fmul", "fdiv"] {
        check(&[&format!("{op} s0, s1, s2")], S, 3, false);
    }
    check(&["fsqrt s0, s1"], S, 4, false);
}

#[test]
fn bit_ops_and_moves() {
    check(&["fabs d0, d1", "fneg d3, d2", "fmov d4, d1"], D, 5, false);
    check(&["fabs s0, s1", "fneg s3, s2", "fmov s4, s1"], S, 6, false);
}

#[test]
fn compares() {
    check(&["fcmp d1, d2"], D, 7, false);
    check(&["fcmpe d1, d2"], D, 8, false);
    check(&["fcmp d1, #0.0"], D, 9, false);
    check(&["fcmp s1, s2"], S, 10, false);
    check(&["fcmpe s1, #0.0"], S, 11, false);
}

#[test]
fn conversions() {
    check(&["fcvt s0, d1"], D, 12, false);
    check(&["fcvt d0, s1"], S, 13, false);
    check(&["fcvtzs w0, d1", "fcvtzs x5, d2"], D, 14, false);
    check(&["fcvtzs w0, s1", "fcvtzs x5, s2"], S, 15, false);
    check(&["scvtf d0, x3", "scvtf s5, x4", "scvtf d6, w3", "scvtf s7, w4"], D, 16, true);
    check(&["ucvtf d0, w3", "ucvtf s5, w4"], D, 17, true);
}

#[test]
fn flags_survive_across_ops_and_fpsr_reads() {
    // flags from the first op must be visible to an explicit FPSR read after a second op
    check(&["fdiv d0, d1, d2", "fadd d3, d1, d1", "mrs x7, fpsr", "fmul d4, d2, d2"], D, 18, false);
}

#[test]
fn flags_survive_a_taken_branch() {
    check(&["fmul d0, d1, d2", "cbz x9, #8", "nop", "fadd d3, d0, d0"], D, 19, false);
}
