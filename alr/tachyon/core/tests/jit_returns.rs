//! The return stack: returns end up where x30 says, whatever the calls before them did.
mod common;
use tachyon_core::{cpu::Cpu, jit::Jit};

fn check(src: &[&str], x0: u64, cache: Option<usize>) {
    let w = common::assemble(src);
    let base = w.as_ptr() as u64;
    let end = base + 4 * w.len() as u64;
    let mut stack = vec![0u64; 1 << 15];
    let mut run = |jit: bool| {
        let mut c = Cpu::default();
        c.x[0] = x0;
        c.sp = (stack.as_mut_ptr() as u64 + (8 << 15)) & !15;
        c.pc = base;
        if jit {
            let mut j = cache.map_or_else(Jit::new, Jit::new_with_cache);
            // The second time everything is translated and every call has its return known.
            for _ in 0..2 {
                c.x = [0; 31];
                c.x[0] = x0;
                c.pc = base;
                j.run_until(&mut c, end).unwrap();
            }
        } else {
            c.run_until(end).unwrap();
        }
        (c.x, c.sp)
    };
    assert_eq!(run(false), run(true));
}

// sum(n) = n + sum(n-1), far deeper than the ring; then again through a register.
const RECURSE: &[&str] = &[
    "bl #16", "adr x9, #12", "blr x9", "b #40",
    "stp x29, x30, [sp, #-32]!", "str x0, [sp, #16]", "cbz x0, #12",
    "sub x0, x0, #1", "bl #-16", "ldr x2, [sp, #16]", "add x1, x1, x2",
    "ldp x29, x30, [sp], #32", "ret",
];

#[test]
fn deep_recursion() {
    for n in [0, 1, 15, 16, 17, 40, 500] {
        check(RECURSE, n, None);
    }
}

#[test]
fn returns_that_skip_frames() {
    // An inner function returns straight to the outermost caller, as longjmp does, in a loop.
    check(&[
        "mov x5, #0",
        "bl #20",              // 1: outer
        "add x5, x5, #1",      // 2: lands here from the inner function
        "subs x0, x0, #1",
        "b.ne #-12",
        "b #28",               // 5: end
        "mov x19, x30",        // 6: outer
        "bl #12",              // 7: inner
        "add x5, x5, #1000",   // 8: must never run
        "ret",
        "mov x30, x19",        // 10: inner
        "ret",
    ], 100, None);
}

#[test]
fn returns_elsewhere_than_the_call() {
    // The callee moves its return address past one instruction.
    check(&[
        "mov x5, #0", "bl #20", "add x5, x5, #1000", "add x5, x5, #1", "subs x0, x0, #1", "b #12",
        "add x30, x30, #4", "ret", "b.ne #-28",
    ], 50, None);
}

#[test]
fn code_dropped_between_call_and_return() {
    // `ic ivau` drops every translation while calls are open.
    check(&[
        "mov x19, x30", "adr x9, #0", "mov x5, #0", "bl #16", "subs x0, x0, #1", "b.ne #-8", "b #24",
        "mov x20, x30", "ic ivau, x9", "isb", "add x5, x5, #3", "ret x20",
    ], 50, None);
}
