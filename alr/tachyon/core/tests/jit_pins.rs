//! The JIT against the interpreter where the guest registers that live in host registers overlap:
//! as operands, destinations and addresses of each other, and around instructions it interprets.
use tachyon_core::{cpu::Cpu, jit::Jit};

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 20) % n as u64) as u32
    }
    fn of(&mut self, a: &[u32]) -> u32 { a[self.below(a.len() as u32) as usize] }
}

const REGS: [u32; 11] = [8, 0, 19, 9, 1, 2, 10, 20, 21, 11, 31];

/// One instruction. `ptr[r]`: r still points into the buffer (31 = sp).
fn insn(g: &mut Rng, ptr: &mut [bool; 32]) -> u32 {
    let (d, n, m) = (g.of(&REGS), g.of(&REGS), g.of(&REGS));
    let sf = g.below(2) << 31;
    let kind = g.below(16);
    if kind < 8 {
        let bases: Vec<u32> = (0..32).filter(|&r| ptr[r as usize]).collect();
        let b = g.of(&bases);
        let d2 = g.of(&REGS);
        let size = g.below(4);
        let opc = if size == 3 { g.below(2) } else if size == 2 { g.below(3) } else { g.below(4) };
        let load = opc != 0;
        let simm = (g.below(64) as i32 - 32) as u32;
        // With write-back the base may not be loaded or stored as well.
        let mut away = |r: u32| if r == b && r != 31 { 3 } else { r };
        let (w, dead): (u32, Vec<u32>) = match kind {
            0 | 1 => (0x3900_0000 | size << 30 | opc << 22 | g.below(16) << 10 | b << 5 | d, if load { vec![d] } else { vec![] }),
            2 | 3 => {
                let (d, mode) = (away(d), g.of(&[1, 3]));
                (0x3800_0000 | size << 30 | opc << 22 | (simm & 0x1FF) << 12 | mode << 10 | b << 5 | d, if load { vec![d] } else { vec![] })
            }
            4 | 5 => {
                let load = g.below(2);
                let d2 = if d2 == d { 4 } else { d2 };
                let x = g.of(&[0x2800_0000, 0xA800_0000]);
                (x | 2 << 23 | load << 22 | (simm / 4 & 0x7F) << 15 | d2 << 10 | b << 5 | d, if load == 1 { vec![d, d2] } else { vec![] })
            }
            6 => {
                let (d, d2, mode) = (away(d), away(if d2 == d { 4 } else { d2 }), g.of(&[1, 3]));
                let load = g.below(2);
                (0xA800_0000 | mode << 23 | load << 22 | (simm & 7) << 15 | d2 << 10 | b << 5 | d, if load == 1 { vec![d, d2] } else { vec![] })
            }
            // Register offset: x5 is a small number; any extend; q, d, s or a general register.
            _ => {
                let fp = g.below(2);
                let (size, opc) = if fp == 1 { (g.of(&[2, 3]), g.below(2)) } else { (size, opc) };
                (0x3820_0800 | size << 30 | fp << 26 | opc << 22 | 5 << 16 | g.of(&[2, 3, 6, 7]) << 13 | g.below(2) << 12 | b << 5 | d,
                 if opc != 0 && fp == 0 { vec![d] } else { vec![] })
            }
        };
        for r in dead { if r != 31 { ptr[r as usize] = false; } }
        return w;
    }
    let w = match kind {
        8 | 9 => {
            // add/sub immediate; without flags 31 is sp
            let s = g.below(2);
            let d = if s == 0 && d == 31 { 8 } else { d };
            let w = 0x1100_0000 | sf | g.below(2) << 30 | s << 29 | g.below(2) << 22 | g.of(&[0, 1, 16, 4095]) << 10 | n << 5 | d;
            if d != 31 { ptr[d as usize] = false; }
            return w;
        }
        10 => 0x0B00_0000 | sf | g.below(4) << 29 | g.below(3) << 22 | m << 16 | g.of(&[0, 0, 3, 31]) << 10 | n << 5 | d,
        11 => 0x0A00_0000 | sf | g.below(4) << 29 | g.below(4) << 22 | g.below(2) << 21 | m << 16 | g.of(&[0, 0, 7]) << 10 | g.of(&[n, 31]) << 5 | d,
        12 => {
            let (r, s) = (g.below(32), g.below(32));
            let n64 = sf >> 31;
            0x1300_0000 | sf | g.below(3) << 29 | n64 << 22 | r << 16 | s << 10 | n << 5 | d
        }
        13 => 0x1A80_0000 | sf | g.below(2) << 30 | m << 16 | g.below(14) << 12 | g.below(2) << 10 | n << 5 | d,
        14 => 0x5280_0000 | sf | g.of(&[0, 2, 3]) << 29 | g.below(if sf != 0 { 4 } else { 2 }) << 21 | g.below(65536) << 5 | d,
        _ => match g.below(3) {
            0 => 0x1AC0_4000 | g.below(3) << 10 | m << 16 | n << 5 | d, // crc32
            1 => 0xD53B_4420 | d, // mrs fpsr
            _ => 0x0B20_0000 | sf | g.below(8) << 13 | g.below(5) << 10 | 1 << 29 | m << 16 | n << 5 | d, // adds, extended
        },
    };
    if d != 31 { ptr[d as usize] = false; }
    w
}

#[test]
fn overlapping_registers() {
    let scale: usize = std::env::var("FUZZ_SCALE").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let seed: u64 = std::env::var("FUZZ_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let mut g = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let mut jit = Jit::new();
    let mut code: Vec<u32> = Vec::with_capacity(64 * 20_000 * scale); // never moves: the JIT keeps translations by address
    let mut mem = vec![0u64; 1 << 13];
    for round in 0..20_000 * scale {
        let mut ptr = [false; 32];
        for r in [8, 0, 19, 9, 1, 2, 7, 10, 20, 21, 11, 31] { ptr[r] = true; }
        let len = 4 + g.below(24) as usize;
        let at = code.len();
        for _ in 0..len { let w = insn(&mut g, &mut ptr); code.push(w); }
        code.push(0xD503_201F); // the stop address: a nop never run
        for w in mem.iter_mut() { *w = (g.below(u32::MAX) as u64) << 32 | g.below(u32::MAX) as u64; }
        let start = mem.clone();
        let mut c = Cpu::default();
        for r in 0..31 { c.x[r] = (g.below(u32::MAX) as u64) << 33 ^ g.below(u32::MAX) as u64; }
        let mid = mem.as_ptr() as u64 + (mem.len() * 4) as u64;
        for r in [8, 0, 19, 9, 1, 2, 7, 10, 20, 21, 11] { c.x[r] = mid + 16 * g.below(64) as u64; }
        c.x[5] = g.below(64) as u64;
        c.sp = mid;
        c.nzcv = g.below(16) << 28;
        for v in c.v.iter_mut() { *v = g.below(u32::MAX) as u128 * 0x1_0000_0001_0000_0001; }
        let base = unsafe { code.as_ptr().add(at) } as u64;
        c.pc = base;
        let end = base + 4 * len as u64;
        let mut i = c.clone();
        i.run_until(end).unwrap();
        let want = mem.clone();
        mem.copy_from_slice(&start); // in place: the registers point into it
        jit.run_until(&mut c, end).unwrap();
        let listing = || code[at..at + len].iter().map(|w| format!("{w:08x}")).collect::<Vec<_>>().join(" ");
        assert_eq!((c.x, c.sp, c.nzcv, c.pc), (i.x, i.sp, i.nzcv, i.pc), "round {round}: {}", listing());
        assert!(c.v == i.v, "round {round}, vectors: {}", listing());
        assert!(mem == want, "round {round}, memory: {}", listing());
    }
}
