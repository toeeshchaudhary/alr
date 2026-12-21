//! Differential test: the block JIT vs real qemu-aarch64 on random instruction streams.
mod common;
use common::{JitBackend, InterpBackend, SERIAL};
use tachyon_difftest::backend::{compare_states, Backend, QemuBackend};
use tachyon_difftest::gen::{gen_stream, random_state, Category};
use tachyon_difftest::rng::Rng;

fn run_category(cat: Category, streams: usize, len: usize, seed: u64) {
    // FUZZ_SCALE=20 multiplies the stream count; FUZZ_SEED shifts the seed for fresh coverage.
    let scale: usize = std::env::var("FUZZ_SCALE").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let seed = seed + std::env::var("FUZZ_SEED").ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) * 1000;
    let streams = streams * scale;
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    InterpBackend::shared();
    let qemu = QemuBackend::new().expect("qemu-aarch64 not found");
    let jit = JitBackend;
    let mut rng = Rng::new(seed);
    let mut bad = 0;
    for i in 0..streams {
        let mut st = random_state(&mut rng);
        let words = gen_stream(&mut rng, cat, &mut st, len);
        let want = qemu.run(&st, &words);
        let got = jit.run(&st, &words);
        let d = compare_states(&want, &got);
        if !d.is_empty() {
            bad += 1;
            if bad <= 3 {
                let w: Vec<String> = words.iter().map(|w| format!("{w:08x}")).collect();
                eprintln!("{cat:?} stream {i} MISMATCH words={w:?}\n  {}", d.join("\n  "));
            }
        }
    }
    assert_eq!(bad, 0, "{cat:?}: {bad}/{streams} streams differ from qemu");
}

#[test] fn jit_alu() { run_category(Category::Alu, 300, 8, 1); }
#[test] fn jit_shift() { run_category(Category::Shift, 300, 8, 2); }
#[test] fn jit_bitfield() { run_category(Category::Bitfield, 300, 8, 3); }
#[test] fn jit_muldiv() { run_category(Category::MulDiv, 300, 8, 4); }
#[test] fn jit_csel() { run_category(Category::Csel, 300, 8, 5); }
#[test] fn jit_ldst() { run_category(Category::LdSt, 300, 9, 6); }

#[test] fn jit_fp_scalar_streams() { run_category(Category::FpScalar, 400, 8, 7); }
#[test] fn jit_neon_streams() { run_category(Category::Neon, 400, 8, 8); }
