//! Soundness tests for the SSE fast-path predicates: whenever a predicate
//! says the plain x86 SSE result is identical, compare our helper with the
//! host's native IEEE operation.
use std::hint::black_box;
use tachyon_fp::*;

fn host_add_f32(a: u32, b: u32) -> u32 {
    (black_box(f32::from_bits(a)) + black_box(f32::from_bits(b))).to_bits()
}
fn host_sub_f32(a: u32, b: u32) -> u32 {
    (black_box(f32::from_bits(a)) - black_box(f32::from_bits(b))).to_bits()
}
fn host_mul_f32(a: u32, b: u32) -> u32 {
    (black_box(f32::from_bits(a)) * black_box(f32::from_bits(b))).to_bits()
}
fn host_div_f32(a: u32, b: u32) -> u32 {
    (black_box(f32::from_bits(a)) / black_box(f32::from_bits(b))).to_bits()
}
fn host_sqrt_f32(a: u32) -> u32 {
    black_box(f32::from_bits(a)).sqrt().to_bits()
}
fn host_fma_f32(a: u32, b: u32, c: u32) -> u32 {
    black_box(f32::from_bits(a)).mul_add(black_box(f32::from_bits(b)), black_box(f32::from_bits(c))).to_bits()
}
fn host_add_f64(a: u64, b: u64) -> u64 {
    (black_box(f64::from_bits(a)) + black_box(f64::from_bits(b))).to_bits()
}
fn host_sub_f64(a: u64, b: u64) -> u64 {
    (black_box(f64::from_bits(a)) - black_box(f64::from_bits(b))).to_bits()
}
fn host_mul_f64(a: u64, b: u64) -> u64 {
    (black_box(f64::from_bits(a)) * black_box(f64::from_bits(b))).to_bits()
}
fn host_div_f64(a: u64, b: u64) -> u64 {
    (black_box(f64::from_bits(a)) / black_box(f64::from_bits(b))).to_bits()
}
fn host_sqrt_f64(a: u64) -> u64 {
    black_box(f64::from_bits(a)).sqrt().to_bits()
}
fn host_fma_f64(a: u64, b: u64, c: u64) -> u64 {
    black_box(f64::from_bits(a)).mul_add(black_box(f64::from_bits(b)), black_box(f64::from_bits(c))).to_bits()
}

fn rng(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

#[test]
fn sse_predicates_sound_f32() {
    let mut st = 0x1234_5678_9abc_def0u64;
    let fpcr = Fpcr::DEFAULT;
    let mut checked = [0usize; 8];
    for _ in 0..200_000 {
        let a = rng(&mut st) as u32;
        let b = rng(&mut st) as u32;
        let c = rng(&mut st) as u32;
        // Avoid purely random NaNs dominating; still include some.
        if sse_same_add_f32(a, b, fpcr) {
            checked[0] += 1;
            assert_eq!(fadd_f32(a, b, fpcr).value, host_add_f32(a, b));
        }
        if sse_same_sub_f32(a, b, fpcr) {
            checked[1] += 1;
            assert_eq!(fsub_f32(a, b, fpcr).value, host_sub_f32(a, b));
        }
        if sse_same_mul_f32(a, b, fpcr) {
            checked[2] += 1;
            assert_eq!(fmul_f32(a, b, fpcr).value, host_mul_f32(a, b));
        }
        if sse_same_div_f32(a, b, fpcr) {
            checked[3] += 1;
            assert_eq!(fdiv_f32(a, b, fpcr).value, host_div_f32(a, b));
        }
        if sse_same_sqrt_f32(a, fpcr) {
            checked[4] += 1;
            assert_eq!(fsqrt_f32(a, fpcr).value, host_sqrt_f32(a));
        }
        if sse_same_fma_f32(a, b, c, fpcr) {
            checked[5] += 1;
            assert_eq!(fmadd_f32(a, b, c, fpcr).value, host_fma_f32(a, b, c));
        }
        if sse_same_fmin_f32(a, b, fpcr) {
            checked[6] += 1;
            let sse = if f32::from_bits(a) < f32::from_bits(b) { a } else { b };
            assert_eq!(fmin_f32(a, b, fpcr).value, sse);
        }
        if sse_same_fmax_f32(a, b, fpcr) {
            checked[7] += 1;
            let sse = if f32::from_bits(a) > f32::from_bits(b) { a } else { b };
            assert_eq!(fmax_f32(a, b, fpcr).value, sse);
        }
    }
    for (i, n) in checked.iter().enumerate() {
        assert!(*n > 1000, "predicate {} fired too rarely: {}", i, n);
    }
}

#[test]
fn sse_predicates_sound_f64() {
    let mut st = 0xfeed_face_dead_beefu64;
    let fpcr = Fpcr::DEFAULT;
    let mut checked = [0usize; 8];
    for _ in 0..200_000 {
        let a = rng(&mut st);
        let b = rng(&mut st);
        let c = rng(&mut st);
        if sse_same_add_f64(a, b, fpcr) {
            checked[0] += 1;
            assert_eq!(fadd_f64(a, b, fpcr).value, host_add_f64(a, b));
        }
        if sse_same_sub_f64(a, b, fpcr) {
            checked[1] += 1;
            assert_eq!(fsub_f64(a, b, fpcr).value, host_sub_f64(a, b));
        }
        if sse_same_mul_f64(a, b, fpcr) {
            checked[2] += 1;
            assert_eq!(fmul_f64(a, b, fpcr).value, host_mul_f64(a, b));
        }
        if sse_same_div_f64(a, b, fpcr) {
            checked[3] += 1;
            assert_eq!(fdiv_f64(a, b, fpcr).value, host_div_f64(a, b));
        }
        if sse_same_sqrt_f64(a, fpcr) {
            checked[4] += 1;
            assert_eq!(fsqrt_f64(a, fpcr).value, host_sqrt_f64(a));
        }
        if sse_same_fma_f64(a, b, c, fpcr) {
            checked[5] += 1;
            assert_eq!(fmadd_f64(a, b, c, fpcr).value, host_fma_f64(a, b, c));
        }
        if sse_same_fmin_f64(a, b, fpcr) {
            checked[6] += 1;
            let sse = if f64::from_bits(a) < f64::from_bits(b) { a } else { b };
            assert_eq!(fmin_f64(a, b, fpcr).value, sse);
        }
        if sse_same_fmax_f64(a, b, fpcr) {
            checked[7] += 1;
            let sse = if f64::from_bits(a) > f64::from_bits(b) { a } else { b };
            assert_eq!(fmax_f64(a, b, fpcr).value, sse);
        }
    }
    for (i, n) in checked.iter().enumerate() {
        assert!(*n > 1000, "predicate {} fired too rarely: {}", i, n);
    }
}

#[test]
fn predicates_reject_unsafe_cases() {
    let rn = Fpcr::DEFAULT;
    let rp = Fpcr::new(RMode::RP, false, false, false, false);
    let fz = Fpcr::DEFAULT.with_fz(true);
    let qnan = 0x7fc0_0001u32;
    assert!(!sse_same_add_f32(qnan, 0x3f80_0000, rn));
    assert!(!sse_same_add_f32(0x3f80_0000, 0x3f80_0000, rp));
    assert!(!sse_same_add_f32(0x3f80_0000, 0x3f80_0000, fz));
    assert!(!sse_same_mul_f32(0, 0x7f80_0000, rn)); // 0*inf invalid
    assert!(!sse_same_sqrt_f32(0xbf80_0000, rn)); // sqrt(-1) invalid
    assert!(!sse_same_div_f32(0, 0, rn));
    assert!(!sse_same_fmin_f32(0, 0x8000_0000, rn));
    assert!(!sse_same_fcmp_f32(qnan, 0x3f80_0000, rn));
    assert!(!sse_same_add_f16(0x3c00, 0x3c00, rn));
}

#[test]
fn compare_and_rint_fastpaths() {
    let mut st = 0x0bad_0dad_1234_5678u64;
    let fpcr = Fpcr::DEFAULT;
    let mut n = 0;
    for _ in 0..100_000 {
        let a = rng(&mut st) as u32;
        let b = rng(&mut st) as u32;
        if sse_same_fcmp_f32(a, b, fpcr) {
            n += 1;
            let fa = f32::from_bits(a);
            let fb = f32::from_bits(b);
            let want = if fa == fb { NZCV_EQUAL } else if fa < fb { NZCV_LESS } else { NZCV_GREATER };
            assert_eq!(fcmp_f32(a, b, fpcr).value, want);
        }
        if sse_same_frint_f32(a, fpcr) {
            // Compare each fixed FRINT mode against host floor/ceil/trunc/round.
            let fa = f32::from_bits(a);
            if fa.is_finite() {
                assert_eq!(frintz_f32(a, fpcr).value, fa.trunc().to_bits());
                assert_eq!(frintp_f32(a, fpcr).value, fa.ceil().to_bits());
                assert_eq!(frintm_f32(a, fpcr).value, fa.floor().to_bits());
                assert_eq!(frinta_f32(a, fpcr).value, fa.round().to_bits());
            }
        }
    }
    assert!(n > 1000);
}
