//! The JIT against the interpreter on runs of vector and floating-point instructions that share registers:
//! more of them than host registers, in mixes of what is translated, interpreted and given up on half way.
use tachyon_a64::{decode, Insn, SimdThreeFpOp};
use tachyon_core::{cpu::Cpu, jit::Jit};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u32) -> u32 { ((self.next() >> 32) * n as u64 >> 32) as u32 }
    fn of(&mut self, a: &[u32]) -> u32 { a[self.below(a.len() as u32) as usize] }
}

/// One instruction on v0-v13 and x0-x13; x20 is the only address and stays.
fn insn(g: &mut Rng) -> u32 {
    loop {
        let (d, n, m, a) = (g.below(14), g.below(14), g.below(14), g.below(14));
        let word = g.next() as u32;
        let w = match g.below(16) {
            // Loads and stores of 1 to 16 bytes, and of pairs.
            0 | 1 => {
                let (size, q) = g.of(&[0, 1, 2, 3, 4]).checked_sub(4).map_or_else(|| (word >> 8 & 3, 0), |_| (0, 1));
                0x3D00_0000 | size << 30 | q << 23 | (word & 1) << 22 | (word >> 4 & 15) << 10 | 20 << 5 | d
            }
            2 => 0x2D00_0000 | g.below(3) << 30 | (word & 1) << 22 | (word >> 4 & 15) << 15 | (if a == d { 15 } else { a }) << 10 | 20 << 5 | d,
            // Whole and single structures.
            3 => 0x0C00_0000 | (word & 1) << 30 | (word >> 1 & 1) << 22 | g.of(&[0, 2, 4, 6, 7, 8, 10]) << 12 | (word >> 4 & 3) << 10 | 20 << 5 | d,
            4 => 0x0D00_0000 | (word & 1) << 30 | (word >> 1 & 1) << 22 | (word >> 8 & 0xFF) << 10 & 0xFC00 | (word >> 20 & 1) << 21 | 20 << 5 | d,
            // Scalar arithmetic, the most common.
            5..=7 => 0x1E20_0800 | (word & 1) << 22 | m << 16 | g.of(&[0, 1, 2, 3, 4, 5, 6, 7, 8]) << 12 | n << 5 | d,
            8 => 0x1F00_0000 | (word & 1) << 22 | (word >> 1 & 1) << 21 | (word >> 2 & 1) << 15 | m << 16 | a << 10 | n << 5 | d,
            // General registers in between.
            9 => 0x0B00_0000 | (word & 7) << 29 | m << 16 | n << 5 | d,
            // Anything of the vector and floating-point group.
            _ => (word & 0xF1E0_FC00 | 0x0E00_0000) | m << 16 | n << 5 | d,
        };
        match decode(w) {
            Insn::Undefined(_) | Insn::Udf { .. } => continue,
            // The interpreter leaves the exception flags of these two alone.
            Insn::SimdThreeSameFp { op: SimdThreeFpOp::Frecps | SimdThreeFpOp::Frsqrts, .. } => continue,
            _ => return w,
        }
    }
}

fn value(g: &mut Rng) -> u128 {
    let lane = |g: &mut Rng| match g.below(12) {
        0 => 0,
        1 => 0x7FC0_0000,
        2 => 0x7F80_0001,
        3 => 0xFF80_0000,
        4 => 0x0080_0000 + g.below(3),
        5 => g.below(0x0080_0000),
        6 => g.next() as u32,
        _ => ((g.below(2000) as f32 - 1000.0) / 16.0).to_bits(),
    } as u128;
    if g.below(2) == 0 {
        return lane(g) | lane(g) << 32 | lane(g) << 64 | lane(g) << 96;
    }
    let double = |g: &mut Rng| if g.below(6) == 0 { g.next() } else { ((g.below(2000) as f64 - 1000.0) / 16.0).to_bits() } as u128;
    double(g) | double(g) << 64
}

/// Run both from `c`; what is not the same at `end`.
fn differs(jit: &mut Jit, c: &Cpu, end: u64, mem: *mut u64, start: &[u64]) -> Option<String> {
    let (mut i, mut c) = (c.clone(), c.clone());
    // Through the pointer: x20 leads there too.
    let fill = || unsafe { std::ptr::copy_nonoverlapping(start.as_ptr(), mem, start.len()) };
    let read = || (0..start.len()).map(|k| unsafe { mem.add(k).read_volatile() }).collect::<Vec<_>>();
    fill();
    i.run_until(end).unwrap();
    let want = read();
    fill();
    jit.run_until(&mut c, end).unwrap();
    if let Some(r) = (0..32).find(|&r| c.v[r] != i.v[r]) {
        return Some(format!("v{r} {:032x}, not {:032x}", c.v[r], i.v[r]));
    }
    // Not UFC: a result that rounding makes the smallest normal number is tiny to ARM, not to x86.
    if (c.x, c.nzcv, c.pc, c.fpsr & !8) != (i.x, i.nzcv, i.pc, i.fpsr & !8) {
        return Some(format!("nzcv {:x} fpsr {:x} x {:x?}, not {:x} {:x} {:x?}", c.nzcv, c.fpsr, &c.x[..14], i.nzcv, i.fpsr, &i.x[..14]));
    }
    (read() != want).then(|| "memory".to_string())
}

#[test]
fn shared_registers() {
    let scale: usize = std::env::var("FUZZ_SCALE").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let seed: u64 = std::env::var("FUZZ_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let mut g = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let mut jit = Jit::new();
    let mut code: Vec<u32> = Vec::with_capacity(50 * 40_000 * scale); // never moves: the JIT keeps translations by address
    let mut store = vec![0u64; 256];
    let mem = store.as_mut_ptr();
    let mut ran = 0;
    for round in 0..40_000 * scale {
        let len = 4 + g.below(40) as usize;
        let start: Vec<u64> = (0..256).map(|_| value(&mut g) as u64).collect();
        unsafe { std::ptr::copy_nonoverlapping(start.as_ptr(), mem, 256) };
        let mut c = Cpu::default();
        for r in 0..14 { c.x[r] = if g.below(2) == 0 { g.next() } else { g.below(100) as u64 }; }
        c.x[20] = mem as u64 + 64;
        c.nzcv = g.below(16) << 28;
        c.fpcr = if g.below(16) == 0 { 1 << 25 } else { 0 };
        for v in c.v.iter_mut() { *v = value(&mut g); }
        let at = code.len();
        let base = unsafe { code.as_ptr().add(at) } as u64;
        // The interpreter runs each as it is made: one that it refuses is made again.
        let mut i = c.clone();
        i.pc = base;
        while code.len() < at + len {
            let w = insn(&mut g);
            code.push(w);
            let before = i.clone();
            if i.step().is_err() || i.pc != before.pc + 4 || i.fpcr != c.fpcr {
                i = before;
                code.pop();
            }
        }
        code.push(0xD503_201F); // the stop address: a nop never run
        ran += len;
        c.pc = base;
        let end = base + 4 * len as u64;
        if let Some(what) = differs(&mut jit, &c, end, mem, &start) {
            // Leave out what it happens without.
            let mut short: Vec<u32> = code[at..at + len].to_vec();
            let mut what = what;
            let mut k = 0;
            while k < short.len() {
                let mut less = short.clone();
                less.remove(k);
                less.push(0xD503_201F);
                c.pc = less.as_ptr() as u64;
                match differs(&mut Jit::new(), &c, c.pc + 4 * (less.len() as u64 - 1), mem, &start) {
                    Some(w) => { less.pop(); short = less; what = w; }
                    None => k += 1,
                }
            }
            panic!("round {round}: {what} after {}", short.iter().map(|w| format!("{w:08x} {:?}", decode(*w))).collect::<Vec<_>>().join("\n"));
        }
    }
    println!("{ran} instructions");
}
