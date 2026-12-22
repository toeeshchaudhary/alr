//! Instructions taken from a real library vs qemu, on the interpreter and the JIT.
//! TACHYON_FORMS=<file with one instruction per line>, optional TACHYON_SHARD=i/n.
//! Memory operands must use x1 as base and x2 as index (scripts/library-forms.py writes them so).
mod common;
use common::{assemble, InterpBackend, JitBackend, SERIAL};
use tachyon_difftest::backend::{compare_states, Backend, QemuBackend};
use tachyon_difftest::gen::random_state;
use tachyon_difftest::rng::Rng;
use tachyon_difftest::state::SCRATCH_BASE;

const PLAIN: [f32; 12] = [0.0, -0.0, 1.0, -1.0, 0.5, 2.0, -3.25, 100.0, 1e-4, -7e3, 0.1, 16777216.0];

#[test]
fn library_forms_match_qemu() {
    let Ok(path) = std::env::var("TACHYON_FORMS") else { return };
    let shard = std::env::var("TACHYON_SHARD").unwrap_or_else(|_| "0/1".into());
    let (i, n) = shard.split_once('/').map(|(a, b)| (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap())).unwrap();
    let text = std::fs::read_to_string(path).unwrap();
    let lines: Vec<&str> = text.lines().skip(i).step_by(n).collect();
    let words = assemble(&lines);
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let interp = InterpBackend::shared();
    let qemu = QemuBackend::new().unwrap();
    let mut rng = Rng::new(4242 + i as u64);
    let mut bad = Vec::new();
    let mut skipped = Vec::new();
    for (line, w) in lines.iter().zip(&words) {
        let mut failed = [false; 2];
        for case in 0..16 {
            let mut st = random_state(&mut rng);
            if case % 2 == 1 {
                // Ordinary numbers in every lane: random bits are almost never near each other.
                st.fpcr = 0;
                for v in st.v.iter_mut() {
                    *v = (0..4).fold(0, |a, _| a << 32 | PLAIN[rng.next_u64() as usize % PLAIN.len()].to_bits() as u128);
                }
            }
            if line.contains('[') {
                st.x[1] = SCRATCH_BASE + 2048;
                st.x[2] = 16;
            }
            let Ok(want) = qemu.try_run(&st, &[*w]) else {
                skipped.push(*line); // faults on the test page's layout
                break;
            };
            for (k, name) in ["interpreter", "jit"].iter().enumerate() {
                if failed[k] { continue }
                let got = std::panic::catch_unwind(|| if k == 0 { interp.run(&st, &[*w]) } else { JitBackend.run(&st, &[*w]) });
                let diff = match got {
                    Ok(got) => compare_states(&want, &got),
                    Err(_) => vec!["not supported".into()],
                };
                if !diff.is_empty() {
                    failed[k] = true;
                    bad.push(format!("{name}: `{line}` ({w:08x}) case {case}: {}", diff.join("; ")));
                }
            }
        }
    }
    println!("{} instructions compared, {} skipped: {skipped:?}", lines.len() - skipped.len(), skipped.len());
    assert!(bad.is_empty(), "{} differ:\n{}", bad.len(), bad.join("\n"));
}
