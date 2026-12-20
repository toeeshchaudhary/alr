//! Small deterministic RNG (SplitMix64) and interesting-value helpers.

#[derive(Clone, Debug)]
pub struct Rng {
    state: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }

    #[inline]
    pub fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    /// Uniform-ish in [0, n).
    #[inline]
    pub fn below(&mut self, n: u32) -> u32 {
        if n <= 1 {
            return 0;
        }
        // Rejection sampling for exactness (n is tiny here).
        let n64 = n as u64;
        let zone = (u64::MAX / n64) * n64;
        loop {
            let v = self.next_u64();
            if v < zone {
                return (v % n64) as u32;
            }
        }
    }

    #[inline]
    pub fn range(&mut self, lo: i64, hi: i64) -> i64 {
        let span = (hi - lo + 1) as u64;
        lo + (self.next_u64() % span) as i64
    }

    #[inline]
    pub fn chance(&mut self, num: u32, den: u32) -> bool {
        self.below(den) < num
    }

    #[inline]
    pub fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.below(xs.len() as u32) as usize]
    }
}

pub const INTERESTING_64: &[u64] = &[
    0,
    1,
    2,
    3,
    7,
    8,
    15,
    16,
    31,
    32,
    63,
    64,
    0xffff,
    0x1_0000,
    0x7fff_ffff,
    0x8000_0000,
    0xffff_ffff,
    0x0000_0001_0000_0000,
    0x7fff_ffff_ffff_ffff,
    0x8000_0000_0000_0000,
    0xffff_ffff_ffff_ffff,
    0xffff_ffff_ffff_fffe,
    0xaaaa_aaaa_aaaa_aaaa,
    0x5555_5555_5555_5555,
    0x0f0f_0f0f_0f0f_0f0f,
    0x00ff_00ff_00ff_00ff,
    0xffff_0000_ffff_0000,
    0x0123_4567_89ab_cdef,
    0x1111_1111_1111_1111,
    0x0000_0000_ffff_ffff,
    0xffff_ffff_0000_0000,
];

/// 32-bit patterns biased toward things that break arithmetic/FP.
pub const INTERESTING_32: &[u32] = &[
    0x0000_0000,
    0x0000_0001,
    0xffff_ffff,
    0x8000_0000,
    0x7fff_ffff,
    0x0000_00ff,
    0x0000_ffff,
    0x00ff_0000,
    0x0001_0000,
    31,
    32,
    63,
    0xffff_fffe,
    0x5555_5555,
    0xaaaa_aaaa,
    0x0f0f_0f0f,
    0x3f80_0000, // 1.0f
    0xbf80_0000, // -1.0f
    0x0000_0001, // min subnormal f32
    0x007f_ffff, // max subnormal f32
    0x0080_0000, // min normal f32
    0x7f7f_ffff, // max finite f32
    0x7f80_0000, // +inf f32
    0xff80_0000, // -inf f32
    0x7fc0_0000, // qNaN f32
    0x7fa0_0000, // sNaN f32
    0x4000_0000, // 2.0f
    0x3f00_0000, // 0.5f
    0x8000_0000, // -0.0f
];

pub const INTERESTING_F64: &[u64] = &[
    0x0000_0000_0000_0000,
    0x8000_0000_0000_0000,
    0x3ff0_0000_0000_0000, // 1.0
    0xbff0_0000_0000_0000, // -1.0
    0x4000_0000_0000_0000, // 2.0
    0x3fe0_0000_0000_0000, // 0.5
    0x0000_0000_0000_0001, // min subnormal
    0x000f_ffff_ffff_ffff, // max subnormal
    0x0010_0000_0000_0000, // min normal
    0x7fef_ffff_ffff_ffff, // max finite
    0x7ff0_0000_0000_0000, // +inf
    0xfff0_0000_0000_0000, // -inf
    0x7ff8_0000_0000_0000, // qNaN
    0x7ff4_0000_0000_0000, // sNaN
    0xffff_ffff_ffff_ffff,
    0x8000_0000_0000_0000,
];

pub fn interesting_u64(rng: &mut Rng) -> u64 {
    if rng.chance(7, 10) {
        *rng.pick(INTERESTING_64)
    } else {
        rng.next_u64()
    }
}

pub fn interesting_u32(rng: &mut Rng) -> u32 {
    if rng.chance(7, 10) {
        *rng.pick(INTERESTING_32)
    } else {
        rng.next_u32()
    }
}

pub fn interesting_f64_bits(rng: &mut Rng) -> u64 {
    if rng.chance(8, 10) {
        *rng.pick(INTERESTING_F64)
    } else {
        rng.next_u64()
    }
}
