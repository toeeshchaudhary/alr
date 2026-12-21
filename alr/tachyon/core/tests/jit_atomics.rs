//! JIT-native acquire/release, exclusives and spin hints vs qemu (x9 = scratch page address).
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
        let mut lines = vec!["movz x9, #0x60, lsl #16", "add x9, x9, #0x100", "add x10, x9, #8"];
        lines.extend_from_slice(seq);
        let words = assemble(&lines);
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
fn acquire_release_match_qemu() {
    check(
        &[
            &["str x2, [x9]", "ldar x0, [x9]", "ldar w1, [x9]", "ldarb w3, [x9]", "ldarh w4, [x9]"],
            &["stlr x2, [x9]", "ldr x0, [x9]", "stlr w3, [x9, #0]", "ldr x1, [x9]"],
            &["stlrb w2, [x9]", "ldr x0, [x9]", "stlrh w3, [x10]", "ldr x1, [x10]"],
            &["stlr xzr, [x9]", "ldr x0, [x9]", "ldar xzr, [x9]"],
            &["isb", "dmb ish", "isb", "mov x0, #7"],
        ],
        40,
        31,
    );
}

#[test]
fn exclusives_match_qemu() {
    check(
        &[
            // success paths, all sizes and acquire/release variants
            &["ldxr x0, [x9]", "stxr w1, x2, [x9]", "ldr x3, [x9]"],
            &["ldaxr x0, [x9]", "stlxr w1, x2, [x9]", "ldr x3, [x9]"],
            &["ldxr w0, [x9]", "stxr w1, w2, [x9]", "ldr x3, [x9]"],
            &["ldaxr w0, [x9]", "stlxr w1, w2, [x9]", "ldr x3, [x9]"],
            &["ldxrb w0, [x9]", "stxrb w1, w2, [x9]", "ldr x3, [x9]"],
            &["ldaxrb w0, [x9]", "stlxrb w1, w2, [x9]", "ldr x3, [x9]"],
            &["ldxrh w0, [x9]", "stxrh w1, w2, [x9]", "ldr x3, [x9]"],
            &["ldaxrh w0, [x9]", "stlxrh w1, w2, [x9]", "ldr x3, [x9]"],
            // failure paths
            &["stxr w1, x2, [x9]", "ldr x3, [x9]"],                          // no monitor armed
            &["ldxr x0, [x9]", "stxr w1, x2, [x10]", "ldr x3, [x10]"],       // different address
            &["ldxr x0, [x9]", "clrex", "stxr w1, x2, [x9]", "ldr x3, [x9]"], // clrex
            &["ldxr w0, [x9]", "stxr w1, w2, [x9]", "stxr w4, w2, [x9]"],    // monitor consumed
            &["ldxr x0, [x9]", "eor x5, x0, #0xff", "str x5, [x9]", "stxr w1, x2, [x9]", "ldr x3, [x9]"],
            &["ldxr w0, [x9]", "stxr w1, wzr, [x9]", "ldr x3, [x9]"],
            // retry loop shape used by atomics: fetch_add
            &["ldaxr x0, [x9]", "add x4, x0, #5", "stlxr w1, x4, [x9]", "cbnz w1, #-12", "ldr x3, [x9]"],
        ],
        40,
        32,
    );
}
