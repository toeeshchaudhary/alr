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
    let n = std::env::var("BENCH_N").ok().and_then(|v| v.parse().ok()).unwrap_or(5_000_000u64);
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

// Call/return heavy: x0 iterations of `bl f`; f mixes x0 into x1 and returns with `ret`.
#[test]
fn bench_call_ret() {
    let w = common::assemble(&[
        "mov x19, x30",      // 0
        "mov x1, #0",        // 1
        "bl #20",            // 2 -> 7
        "subs x0, x0, #1",   // 3
        "b.ne #-8",          // 4 -> 2
        "mov x30, x19",      // 5
        "ret",               // 6  (exit)
        "add x1, x1, x0",    // 7
        "eor x1, x1, #0xff00ff00ff00ff00", // 8
        "ret",               // 9
    ]);
    let base = w.as_ptr() as u64;
    let end = base + 4 * 6;
    let n = 3_000_000u64;
    let run = |use_jit: bool| {
        let mut c = Cpu::default();
        c.x[0] = n;
        c.pc = base;
        let t = Instant::now();
        if use_jit {
            Jit::new().run_until(&mut c, end).unwrap();
        } else {
            c.run_until(end).unwrap();
        }
        (c.x[1], t.elapsed())
    };
    let (ri, ti) = run(false);
    let (rj, tj) = run(true);
    assert_eq!(ri, rj);
    println!("call/ret interp {:?}, jit {:?} ({:.1}x)", ti, tj, ti.as_secs_f64() / tj.as_secs_f64());
}

// Two callees whose addresses share an indirect-branch table slot, called in turn: the table must
// keep serving both correctly, whichever was looked up last.
#[test]
fn bench_colliding_callees() {
    const APART: usize = 4 * 16384 / 4; // words; one table length
    let mut w = common::assemble(&[
        "mov x19, x30", "mov x1, #0",
        "blr x2", "blr x3", "blr x2", "blr x2", "blr x2", "blr x2",
        "subs x0, x0, #1", "b.ne #-28", "mov x30, x19", "ret",
    ]);
    let f = common::assemble(&["add x1, x1, x0", "ret"]);
    let g = common::assemble(&["eor x1, x1, x0, lsl #3", "ret"]);
    let nop = common::assemble(&["nop"])[0];
    w.resize(16 + APART + 2, nop);
    w[16..18].copy_from_slice(&f);
    w[16 + APART..18 + APART].copy_from_slice(&g);
    let base = w.as_ptr() as u64;
    let end = base + 4 * 11;
    let mut run = |jit: bool| {
        let mut c = Cpu::default();
        c.x[0] = 2_000_000;
        c.x[2] = base + 4 * 16;
        c.x[3] = c.x[2] + 4 * APART as u64;
        c.pc = base;
        let t = Instant::now();
        if jit { Jit::new().run_until(&mut c, end).unwrap() } else { c.run_until(end).unwrap() }
        (c.x[1], t.elapsed())
    };
    let ((ri, _), (rj, tj)) = (run(false), run(true));
    assert_eq!(ri, rj);
    println!("colliding callees jit {tj:?}");
}
