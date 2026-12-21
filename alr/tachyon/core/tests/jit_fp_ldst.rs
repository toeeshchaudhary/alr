//! JIT-native FP/SIMD loads and stores vs qemu (sequences set x9 to the scratch page first).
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
        let mut lines = vec!["movz x9, #0x60, lsl #16", "add x9, x9, #0x100"];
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
fn fp_loads_and_stores_match_qemu() {
    check(
        &[
            &["ldr b0, [x9]", "ldr h1, [x9, #2]", "ldr s2, [x9, #4]", "ldr d3, [x9, #8]", "ldr q4, [x9, #16]"],
            &["str b0, [x9]", "str h1, [x9, #2]", "str s2, [x9, #4]", "str d3, [x9, #8]", "str q4, [x9, #16]"],
            &["ldr q5, [x9, #32]!", "ldr d6, [x9], #16", "str q5, [x9, #-16]!", "str s6, [x9], #8"],
            &["ldp s0, s1, [x9]", "ldp d2, d3, [x9, #16]", "ldp q4, q5, [x9, #32]"],
            &["stp s0, s1, [x9]", "stp d2, d3, [x9, #16]", "stp q4, q5, [x9, #32]!", "stp q6, q7, [x9], #64"],
            &["ldp q0, q1, [x9, #-32]!", "ldp d2, d3, [x9], #16"],
            &["nop", "nop", "nop", "nop", "ldr q0, #-16", "ldr d1, #-24", "ldr s2, #-20"], // literal loads of earlier code words
            &["mov x10, #3", "ldr q1, [x9, x10, lsl #4]", "str d2, [x9, x10, lsl #3]", "ldr s3, [x9, w10, uxtw #2]"],
        ],
        40,
        21,
    );
}
