//! JIT-native NEON integer three-same ops vs qemu.
mod common;
use common::{assemble, InterpBackend, JitBackend, SERIAL};
use tachyon_difftest::backend::{compare_states, Backend, QemuBackend};
use tachyon_difftest::gen::random_state;
use tachyon_difftest::rng::Rng;

#[test]
fn neon_three_same_integer_matches_qemu() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    InterpBackend::shared();
    let qemu = QemuBackend::new().unwrap();
    let jit = JitBackend;
    let mut rng = Rng::new(31);
    let mut lines: Vec<String> = Vec::new();
    for arr in ["8b", "16b", "4h", "8h", "2s", "4s", "2d"] {
        let (b, h, s, d) = (arr.ends_with('b'), arr.ends_with('h'), arr.ends_with('s'), arr.ends_with('d'));
        for op in ["add", "sub", "cmeq", "cmgt", "cmge"] {
            if (op == "add" || op == "sub" || op.starts_with("cm")) && !(b || h || s || d) { continue; }
            if arr == "1d" { continue; }
            lines.push(format!("{op} v3.{arr}, v4.{arr}, v5.{arr}"));
        }
        if b || h || s {
            for op in ["smax", "smin", "umax", "umin"] {
                lines.push(format!("{op} v6.{arr}, v7.{arr}, v8.{arr}"));
            }
        }
        if h || s {
            lines.push(format!("mul v9.{arr}, v10.{arr}, v11.{arr}"));
        }
    }
    for arr in ["8b", "16b"] {
        for op in ["and", "bic", "orr", "orn", "eor", "bsl"] {
            lines.push(format!("{op} v12.{arr}, v13.{arr}, v14.{arr}"));
        }
    }
    // destination overlapping a source
    lines.push("add v3.4s, v3.4s, v3.4s".into());
    lines.push("bic v4.16b, v5.16b, v4.16b".into());
    lines.push("bsl v6.16b, v6.16b, v7.16b".into());
    let mut bad = Vec::new();
    for l in &lines {
        let words = assemble(&[l.as_str()]);
        for c in 0..30 {
            let st = random_state(&mut rng);
            let d = compare_states(&qemu.run(&st, &words), &jit.run(&st, &words));
            if !d.is_empty() {
                bad.push(format!("`{l}` case {c}: {}", d.join("; ")));
                break;
            }
        }
    }
    assert!(bad.is_empty(), "{} of {} forms differ:\n{}", bad.len(), lines.len(), bad.join("\n"));
    println!("{} forms verified", lines.len());
}
