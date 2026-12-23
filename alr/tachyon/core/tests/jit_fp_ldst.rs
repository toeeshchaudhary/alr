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

/// LD1-4/ST1-4 in every form: compared with qemu, and none may reach the interpreter.
#[test]
fn structure_loads_and_stores_match_qemu_and_are_native() {
    let arr = ["8b", "16b", "4h", "8h", "2s", "4s", "1d", "2d"];
    let list = |n: usize, a: &str| format!("{{ {} }}", (0..n).map(|i| format!("v{}.{a}", (30 + i) % 32)).collect::<Vec<_>>().join(", "));
    // Something to load: 64 random bytes, twice.
    let fill = ["st1 { v1.16b, v2.16b, v3.16b, v4.16b }, [x9]", "add x11, x9, #64", "st1 { v5.16b, v6.16b, v7.16b, v8.16b }, [x11]", "mov x12, #24"];
    let mut seqs: Vec<Vec<String>> = Vec::new();
    let mut add = |ops: Vec<String>| seqs.push(fill.iter().map(|s| s.to_string()).chain(ops).collect());
    for a in arr {
        let bytes = if matches!(a, "16b" | "8h" | "4s" | "2d") { 16 } else { 8 };
        for n in 1..=4 {
            let ops: &[&str] = if n == 1 { &["1"] } else if a == "1d" { &["1"] } else { &["1", "n"] };
            for k in ops {
                let k = if *k == "n" { n.to_string() } else { k.to_string() };
                add(vec![format!("ld{k} {}, [x9]", list(n, a)), format!("ld{k} {}, [x9], #{}", list(n, a), n * bytes), format!("st{k} {}, [x9], x12", list(n, a))]);
                add(vec![format!("st{k} {}, [x9], #{}", list(n, a), n * bytes), format!("ld{k} {}, [x9], x12", list(n, a))]);
            }
            let step = n * match &a[a.len() - 1..] { "b" => 1, "h" => 2, "s" => 4, _ => 8 };
            add(vec![format!("ld{n}r {}, [x9], #{step}", list(n, a)), format!("ld{n}r {}, [x9], x12", list(n, a))]);
        }
    }
    for (e, size) in [("b", 1), ("h", 2), ("s", 4), ("d", 8)] {
        for i in [0, 16 / size - 1, 8 / size] {
            for n in 1..=4 {
                add(vec![format!("ld{n} {}[{i}], [x9], #{}", list(n, e), n * size), format!("st{n} {}[{i}], [x9], x12", list(n, e)), format!("st{n} {}[{i}], [x9]", list(n, e))]);
            }
        }
    }
    let refs: Vec<Vec<&str>> = seqs.iter().map(|s| s.iter().map(|l| l.as_str()).collect()).collect();
    let refs: Vec<&[&str]> = refs.iter().map(|s| s.as_slice()).collect();
    tachyon_core::jit::set_fallback_stats(true);
    check(&refs, 3, 22);
    tachyon_core::jit::set_fallback_stats(false);
    // As words in the 0x0c/0x0d (0x4c/0x4d) opcode space.
    let slow: Vec<String> = tachyon_core::jit::fallback_report(usize::MAX).iter().filter(|e| e.1 >> 25 & 0x1f == 6)
        .map(|e| format!("{:08x}", e.1)).collect();
    assert!(slow.is_empty(), "interpreted: {slow:?}");
}
