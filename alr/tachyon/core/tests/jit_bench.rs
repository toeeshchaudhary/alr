//! Rough throughput numbers (run with --release -- --nocapture). Not a pass/fail perf gate.
mod common;
use std::time::Instant;
use tachyon_core::{jit::Jit, Cpu};

// x0 = iterations; computes a mix of ALU work per iteration; result in x1.
const LOOP: &[&str] = &[
    "mov x1, #0",
    "mov x2, #7",
    "add x1, x1, x2, lsl #1",
    "eor x1, x1, x0",
    "madd x1, x1, x2, x0",
    "ubfx x3, x1, #3, #9",
    "add x1, x1, x3",
    "subs x0, x0, #1",
    "b.ne #-24",
    "ret",
];

fn prep() -> (Vec<u32>, u64) {
    let w = common::assemble(LOOP);
    let p = w.as_ptr() as u64;
    (w, p)
}

#[test]
fn bench_interp_vs_jit() {
    let (code, base) = prep();
    let end = base + 4 * (code.len() as u64 - 1);
    let n = 5_000_000u64;
    let mut a = Cpu::default();
    a.x[0] = n;
    a.pc = base;
    let t = Instant::now();
    a.run_until(end).unwrap();
    let ti = t.elapsed();
    let mut b = Cpu::default();
    b.x[0] = n;
    b.pc = base;
    let mut jit = Jit::new();
    let t = Instant::now();
    jit.run_until(&mut b, end).unwrap();
    let tj = t.elapsed();
    assert_eq!(a.x[1], b.x[1], "interp/jit result mismatch");
    let insns = n as f64 * 8.0;
    println!("interp: {:?}  ({:.0} MIPS)", ti, insns / ti.as_secs_f64() / 1e6);
    println!("jit:    {:?}  ({:.0} MIPS)  speedup {:.1}x", tj, insns / tj.as_secs_f64() / 1e6, ti.as_secs_f64() / tj.as_secs_f64());
}
