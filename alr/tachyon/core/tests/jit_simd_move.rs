//! JIT-native NEON data movement (dup/ins/umov/smov/movi/scalar dup) vs qemu.
mod common;
use common::{assemble, InterpBackend, JitBackend, SERIAL};
use tachyon_difftest::backend::{compare_states, Backend, QemuBackend};
use tachyon_difftest::gen::random_state;
use tachyon_difftest::rng::Rng;

fn check(seqs: &[&[&str]], cases: usize, seed: u64) {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    InterpBackend::shared();
    let qemu = QemuBackend::new().unwrap();
    let jit = JitBackend;
    let mut rng = Rng::new(seed);
    let mut bad = Vec::new();
    for seq in seqs {
        let words = assemble(seq);
        for c in 0..cases {
            let st = random_state(&mut rng);
            let d = compare_states(&qemu.run(&st, &words), &jit.run(&st, &words));
            if !d.is_empty() {
                bad.push(format!("{seq:?} case {c}: {}", d.join("; ")));
                break;
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn dup_ins_umov_smov() {
    check(
        &[
            &["dup v0.16b, w1", "dup v1.8b, w1", "dup v2.8h, w2", "dup v3.4h, w2", "dup v4.4s, w3", "dup v5.2s, w3", "dup v6.2d, x4", "dup v7.16b, wzr"],
            &["dup v0.16b, v1.b[7]", "dup v2.8b, v1.b[15]", "dup v3.8h, v4.h[3]", "dup v5.4h, v4.h[7]", "dup v6.4s, v7.s[2]", "dup v8.2s, v7.s[3]", "dup v9.2d, v10.d[1]"],
            &["ins v0.b[3], w1", "ins v0.h[5], w1", "ins v0.s[2], w1", "ins v0.d[1], x1", "ins v2.b[0], wzr"],
            &["ins v2.b[4], v3.b[9]", "ins v2.h[1], v3.h[6]", "ins v2.s[3], v3.s[0]", "ins v2.d[0], v3.d[1]", "ins v4.d[1], v4.d[0]"],
            &["umov w0, v1.b[5]", "umov w2, v1.h[3]", "umov w3, v1.s[2]", "umov x4, v1.d[1]", "umov w5, v1.b[15]"],
            &["smov w0, v1.b[3]", "smov x2, v1.b[12]", "smov w3, v1.h[2]", "smov x4, v1.h[5]", "smov x5, v1.s[3]"],
            &["mov b0, v1.b[3]", "mov h2, v1.h[2]", "mov s3, v1.s[1]", "mov d4, v1.d[1]", "mov d5, v5.d[0]"],
        ],
        40,
        51,
    );
}

#[test]
fn modified_immediate() {
    check(
        &[
            &["movi v0.2d, #0", "movi v1.16b, #0x55", "movi v2.8b, #0x80", "movi v3.4s, #0x12, lsl #8", "movi v4.2s, #0x34, lsl #16", "movi v5.8h, #0x7f"],
            &["mvni v0.4s, #0x34", "mvni v1.2s, #0x56, lsl #24", "mvni v2.4h, #0x11", "mvni v3.4s, #0x12, msl #8"],
            &["movi v0.2d, #0xff00ff00ff00ff00", "movi d1, #0xffff0000ffff0000", "movi v2.2d, #0xffffffffffffffff"],
            &["fmov v0.4s, #1.5", "fmov v1.2d, #-2.0", "fmov v2.2s, #0.25"],
            &["orr v0.4s, #0x10", "bic v1.8h, #0x2", "orr v2.2s, #0x1, lsl #16", "bic v3.4s, #0xff, lsl #8"],
        ],
        40,
        52,
    );
}

#[test]
fn zip_2d_permutes_and_scalar_addp() {
    check(
        &[
            &["zip1 v1.16b, v2.16b, v3.16b"],
            &["zip2 v1.16b, v2.16b, v3.16b"],
            &["zip1 v4.8h, v5.8h, v6.8h"],
            &["zip2 v4.8h, v5.8h, v6.8h"],
            &["zip1 v7.4s, v8.4s, v9.4s"],
            &["zip2 v7.4s, v8.4s, v9.4s"],
            &["zip1 v10.2d, v11.2d, v12.2d", "zip2 v13.2d, v10.2d, v10.2d"],
            &["zip1 v2.4s, v2.4s, v3.4s"],
            &["uzp1 v14.2d, v15.2d, v16.2d"],
            &["uzp2 v14.2d, v15.2d, v16.2d"],
            &["trn1 v14.2d, v15.2d, v16.2d"],
            &["trn2 v14.2d, v15.2d, v16.2d"],
            &["uzp1 v14.4s, v15.4s, v16.4s"],
            &["uzp2 v14.4s, v15.4s, v16.4s"],
            &["trn1 v14.4s, v15.4s, v16.4s"],
            &["trn2 v14.4s, v15.4s, v16.4s"],
            &["uzp1 v5.4s, v5.4s, v5.4s", "trn2 v6.4s, v5.4s, v5.4s"],
            &["uzp2 v7.4s, v8.4s, v7.4s"],
            &["trn1 v9.4s, v9.4s, v10.4s"],
            &["addp d1, v2.2d"],
            &["addp d3, v3.2d"],
        ],
        8,
        0x2b3c,
    );
}
