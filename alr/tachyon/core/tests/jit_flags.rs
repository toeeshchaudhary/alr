//! Flags left in the host flags must read exactly like `nzcv` in the interpreter: every condition
//! after every kind of flag setter, through branches, selects, conditional compares and plain code.
mod common;
use tachyon_core::{jit::Jit, Cpu};

const CONDS: [&str; 14] = ["eq", "ne", "cs", "cc", "mi", "pl", "vs", "vc", "hi", "ls", "ge", "lt", "gt", "le"];
const SETTERS: [&str; 14] = [
    "cmp x0, x1", "cmp w0, w1", "cmn x0, x1", "cmn w0, w1", "subs x5, x0, x1, lsl #3", "adds w5, w0, w1, asr #2",
    "subs x0, x0, #1", "adds w0, w0, #4095", "cmp x0, w1, sxtb", "tst x0, x1", "tst w0, w1", "ands x5, x0, #0xff00ff00ff00ff00",
    "bics w5, w0, w1", "cmp x0, #0",
];
const VALUES: [u64; 10] = [0, 1, 2, 0x7fff_ffff, 0x8000_0000, 0xffff_ffff, 0x7fff_ffff_ffff_ffff, 0x8000_0000_0000_0000,
    0xffff_ffff_ffff_ffff, 0x1234_5678_9abc_def0];

/// What follows the setter; `CC` is the condition. Each ends at its last instruction.
const READERS: [&[&str]; 9] = [
    &["b.CC #12", "mov x9, #1", "b #8", "mov x9, #2", "nop"],
    // One side sets the flags again, the other reads them.
    &["b.CC #12", "cmp x1, x0", "b #8", "cset x9, CC", "cset x10, vs", "nop"],
    // Both sides set them again.
    &["b.CC #12", "cmp x1, x0", "b #8", "tst x1, x1", "mov x9, #3", "cset x10, CC", "nop"],
    &["csel x9, x0, x1, CC", "csinc w10, w0, w1, CC", "csinv x11, x0, x1, CC", "csneg w12, w0, w1, CC", "b.CC #8", "mov x13, #1", "nop"],
    &["cset x9, CC", "csetm w10, CC", "csneg x11, x0, x1, CC", "mrs x12, nzcv", "nop"],
    &["ccmp x1, x0, #5, CC", "cset x9, CC", "b.CC #8", "mov x10, #1", "nop"],
    &["ccmn w1, #7, #10, CC", "mrs x9, nzcv", "nop"],
    &["mov x9, #5", "add x9, x9, x0", "cset x10, CC", "nop"],
    &["cbz x1, #12", "cset x9, CC", "b #8", "cmp x1, #3", "adc x10, x0, x1", "nop"],
];

#[test]
fn every_condition_after_every_setter() {
    let mut lines = vec![];
    let mut programs = vec![];
    for setter in SETTERS {
        for cond in CONDS {
            for reader in READERS {
                let from = lines.len();
                lines.push(setter.to_string());
                lines.extend(reader.iter().map(|l| l.replace("CC", cond)));
                programs.push((from, lines.len()));
            }
        }
    }
    let code = common::assemble(&lines.iter().map(|l| l.as_str()).collect::<Vec<_>>());
    let mut jit = Jit::new();
    for (from, to) in programs {
        let at = |i: usize| code.as_ptr() as u64 + 4 * i as u64;
        for a in VALUES {
            for b in VALUES {
                let start = |nzcv| {
                    let mut c = Cpu::default();
                    (c.pc, c.nzcv) = (at(from), nzcv);
                    (c.x[0], c.x[1], c.x[9]) = (a, b, 77);
                    c
                };
                let nzcv = ((a ^ b) as u32) << 28;
                let (mut want, mut got) = (start(nzcv), start(nzcv));
                want.run_until(at(to - 1)).unwrap();
                jit.run_until(&mut got, at(to - 1)).unwrap();
                assert_eq!((want.x, want.nzcv), (got.x, got.nzcv), "{:?} with {a:#x}, {b:#x}", &lines[from..to]);
            }
        }
    }
}
