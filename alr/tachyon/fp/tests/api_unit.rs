use tachyon_fp::*;

#[test]
fn fpcr_and_fpsr_layout() {
    assert_eq!(Fpcr::RMODE_SHIFT, 22);
    assert_eq!(Fpcr::FZ_BIT, 1 << 24);
    assert_eq!(Fpcr::DN_BIT, 1 << 25);
    assert_eq!(Fpcr::FZ16_BIT, 1 << 19);
    let p = Fpcr::new(RMode::RP, true, true, false, true);
    assert_eq!(p.rmode(), RMode::RP);
    assert!(p.fz() && p.dn() && p.fz16() && !p.ahp());
    assert_eq!(p.bits(), (1 << 22) | (1 << 24) | (1 << 25) | (1 << 19));
    assert_eq!(Fpcr::from_bits(p.bits()), p);
    assert_eq!(Fpcr::DEFAULT.with_rmode(RMode::RM).rmode(), RMode::RM);
    assert_eq!(Fpsr::QC, 1 << 27);
    assert_eq!(Fpsr::IDC, 1 << 7);
    let mut acc = Fpsr::default();
    let r = fadd_f32(0x3f80_0000, 0x3380_0000, Fpcr::DEFAULT);
    assert_eq!(acc.apply(r), 0x3f80_0000);
    assert_eq!(acc.bits(), Fpsr::IXC);
}

#[test]
fn nan_propagation_and_default_nan() {
    let dn = 0x7fc0_0001u32;
    let dn2 = 0xffc0_0002u32;
    let sn = 0x7f80_0011u32;
    let andn = 0xff80_0022u32;
    // First SNaN in operand order is quieted; sign/payload preserved.
    assert_eq!(fadd_f32(dn, sn, Fpcr::DEFAULT), FpResult::new(0x7fc0_0011, Fpsr::IOC));
    assert_eq!(fadd_f32(sn, dn2, Fpcr::DEFAULT), FpResult::new(0x7fc0_0011, Fpsr::IOC));
    assert_eq!(fadd_f32(andn, sn, Fpcr::DEFAULT).value, 0xffc0_0022);
    // Quiet NaN priority is operand order.
    assert_eq!(fadd_f32(dn, dn2, Fpcr::DEFAULT).value, dn);
    assert_eq!(fadd_f32(dn2, dn, Fpcr::DEFAULT).value, dn2);
    // DN=1 returns the positive canonical default NaN, still signalling SNaN.
    let fpdn = Fpcr::DEFAULT.with_dn(true);
    assert_eq!(fadd_f32(sn, dn, fpdn), FpResult::new(0x7fc0_0000, Fpsr::IOC));
    assert_eq!(fadd_f32(dn2, dn, fpdn), FpResult::new(0x7fc0_0000, 0));
    // FMA NaN priority is addend > op1 > op2.
    let c = 0x7fc0_0003u32;
    assert_eq!(fmadd_f32(0x3f80_0000, 0x3f80_0000, c, Fpcr::DEFAULT).value, c);
    assert_eq!(fmadd_f32(dn, 0x3f80_0000, 0x3f80_0000, Fpcr::DEFAULT).value, dn);
    assert_eq!(fmadd_f32(dn, dn2, 0x3f80_0000, Fpcr::DEFAULT).value, dn);
    // 0*inf is invalid even when a QNaN addend is present (returns default NaN).
    assert_eq!(
        fmadd_f32(0, 0x7f80_0000, dn, Fpcr::DEFAULT),
        FpResult::new(0x7fc0_0000, Fpsr::IOC)
    );
}

#[test]
fn fma_is_truly_fused() {
    // (1+2^-23)^2 - 1 = 2^-22 + 2^-46; rounded to f32 it is 2^-22.
    let a = 0x3f80_0001u32; // 1 + 2^-23
    let r = fmadd_f32(a, a, f32_to_bits(1.0) ^ 0x8000_0000, Fpcr::DEFAULT);
    assert_eq!(r.value, 0x3480_0000); // 2^-22
    // A cancelling FMA where unfused rounding loses the tiny result:
    let b = 0x3f7f_ffffu32; // 1 - 2^-24
    let c = 0xbf80_0000u32; // -1
    let r = fmadd_f32(a, b, c, Fpcr::DEFAULT);
    // product = 1 - 2^-24 + 2^-23 - 2^-47 = 1 + 2^-24 - 2^-47; minus 1 = 2^-24 - 2^-47
    assert_ne!(r.value, 0);
    // The exact value 2^-24 - 2^-47 is representable (two ulps below 2^-24),
    // so the fused result is exact; unfused rounding would have produced 0.
    assert_eq!(r.flags, 0);
    assert_eq!(r.value, 0x337f_fffe); // 2^-24
}

fn f32_to_bits(x: f32) -> u32 { x.to_bits() }

#[test]
fn rounding_modes_and_flags() {
    let rn = Fpcr::DEFAULT;
    let rp = Fpcr::new(RMode::RP, false, false, false, false);
    let rm = Fpcr::new(RMode::RM, false, false, false, false);
    let rz = Fpcr::new(RMode::RZ, false, false, false, false);
    let one = 0x3f80_0000u32;
    let half_ulp = 0x3380_0000u32; // 2^-24, exact halfway at ULP of 1.0
    assert_eq!(fadd_f32(one, half_ulp, rn).value, one); // ties to even
    assert_eq!(fadd_f32(one, half_ulp, rp).value, 0x3f80_0001);
    assert_eq!(fadd_f32(0x3f80_0001u32, half_ulp, rn).value, 0x3f80_0002); // ties to even
    assert_eq!(fadd_f32(one, one, rm).value, 0x4000_0000);
    // Overflow result selection by rounding mode.
    let max = 0x7f7f_ffffu32;
    assert_eq!(fmul_f32(max, 0x4000_0000, rn).value, 0x7f80_0000);
    assert_eq!(fmul_f32(max, 0x4000_0000, rz).value, max);
    assert_eq!(fmul_f32(max, 0x4000_0000, rm).value, max);
    assert_eq!(fmul_f32(max ^ 0x8000_0000, 0x4000_0000, rp).value, 0xff7f_ffff);
    // Flush-to-zero: exact subnormal result is flushed and raises UFC only.
    let fz = rn.with_fz(true);
    let r = fmul_f32(0x0080_0000, 0x3f00_0000, fz); // 2^-126 * 0.5
    assert_eq!(r, FpResult::new(0, Fpsr::UFC));
    // Without FZ it is exact subnormal with no flags.
    let r = fmul_f32(0x0080_0000, 0x3f00_0000, rn);
    assert_eq!(r, FpResult::new(0x0040_0000, 0));
}

#[test]
fn conversions_saturation() {
    // NaN -> 0 + IOC
    assert_eq!(fcvt_f32_to_i32_s(0x7fc0_0001, RMode::RZ, Fpcr::DEFAULT), FpResult::new(0, Fpsr::IOC));
    // +inf / -inf saturation
    assert_eq!(fcvt_f32_to_i32_s(0x7f80_0000, RMode::RZ, Fpcr::DEFAULT).value, i32::MAX);
    assert_eq!(fcvt_f32_to_i32_s(0xff80_0000, RMode::RZ, Fpcr::DEFAULT).value, i32::MIN);
    assert_eq!(fcvt_f32_to_u32(0x7f80_0000, RMode::RZ, Fpcr::DEFAULT).value, u32::MAX);
    assert_eq!(fcvt_f32_to_u32(0xff80_0000, RMode::RZ, Fpcr::DEFAULT).value, 0);
    // Unsigned negative rounding: -0.5 ties-to-even is 0 (valid, IXC);
    // ties-away is -1 (out of range, IOC only).
    assert_eq!(fcvt_f32_to_u32(0xbf00_0000, RMode::RN, Fpcr::DEFAULT), FpResult::new(0, Fpsr::IXC));
    assert_eq!(fcvt_f32_to_u32(0xbf00_0000, RMode::RA, Fpcr::DEFAULT), FpResult::new(0, Fpsr::IOC));
    assert_eq!(fcvt_f32_to_u32(0xbf00_0000, RMode::RZ, Fpcr::DEFAULT), FpResult::new(0, Fpsr::IXC));
    // f32 -> f16 NaN payload truncation is MSB aligned.
    assert_eq!(fcvt_f32_to_f16(0x7fe0_0000, Fpcr::DEFAULT).value, 0x7f00);
    assert_eq!(fcvt_f16_to_f32(0x7e01, Fpcr::DEFAULT).value, 0x7fc0_2000);
    // f16 alternative conversion flags: sNaN -> IOC and quiet bit in dest.
    assert_eq!(fcvt_f16_to_f32(0x7c01, Fpcr::DEFAULT), FpResult::new(0x7fc0_2000, Fpsr::IOC));
}

#[test]
fn estimate_known_values() {
    // Exact ARM table results verified against qemu.
    assert_eq!(frecpe_f32(0x3f80_0000, Fpcr::DEFAULT).value, 0x3f7f_8000);
    assert_eq!(frecpe_f64(0x3ff0_0000_0000_0000, Fpcr::DEFAULT).value, 0x3fef_f000_0000_0000);
    assert_eq!(frsqrte_f32(0x4000_0000, Fpcr::DEFAULT).value, 0x3f34_8000);
    assert_eq!(frecpe_f32(0, Fpcr::DEFAULT), FpResult::new(0x7f80_0000, Fpsr::DZC));
    assert_eq!(frsqrte_f32(0, Fpcr::DEFAULT), FpResult::new(0x7f80_0000, Fpsr::DZC));
    // FRECPS / FRSQRTS are fused steps and avoid 0*inf invalid.
    assert_eq!(frecps_f32(0x3f80_0000, 0x3f80_0000, Fpcr::DEFAULT).value, 0x3f80_0000);
    assert_eq!(frecps_f32(0, 0x7f80_0000, Fpcr::DEFAULT), FpResult::new(0x4000_0000, 0));
    assert_eq!(frsqrts_f32(0x4040_0000, 0x4040_0000, Fpcr::DEFAULT).value, 0xc040_0000);
    assert_eq!(frsqrts_f32(0, 0x7f80_0000, Fpcr::DEFAULT), FpResult::new(0x3fc0_0000, 0));
}

#[test]
fn neon_saturating_exhaustive_8bit() {
    for a in 0..=255u8 {
        for b in 0..=255u8 {
            let sa = a as i8;
            let sb = b as i8;
            let s = sa as i16 + sb as i16;
            let (want, sat) = if s > i8::MAX as i16 { (i8::MAX, true) } else if s < i8::MIN as i16 { (i8::MIN, true) } else { (s as i8, false) };
            let r = sqadd_s8(sa, sb);
            assert_eq!(r.value, want);
            assert_eq!(r.flags != 0, sat);
            let u = a as u16 + b as u16;
            let (wu, satu) = if u > 255 { (255u8, true) } else { (u as u8, false) };
            let r = uqadd_u8(a, b);
            assert_eq!(r.value, wu);
            assert_eq!(r.flags != 0, satu);
            let d = sa as i16 - sb as i16;
            let (wd, satd) = if d > i8::MAX as i16 { (i8::MAX, true) } else if d < i8::MIN as i16 { (i8::MIN, true) } else { (d as i8, false) };
            let r = sqsub_s8(sa, sb);
            assert_eq!(r.value, wd);
            assert_eq!(r.flags != 0, satd);
            let (wdu, satdu) = if a >= b { (a - b, false) } else { (0, true) };
            let r = uqsub_u8(a, b);
            assert_eq!(r.value, wdu);
            assert_eq!(r.flags != 0, satdu);
        }
        // Exhaustive SQNEG/SQABS over all 8-bit values.
        let sa = a as i8;
        let neg = -(sa as i16);
        let wneg = if neg > 127 { 127 } else { neg as i8 };
        let r = sqneg_s8(sa);
        assert_eq!(r.value, wneg);
        assert_eq!(r.flags != 0, neg > 127);
        let ab = (sa as i16).abs();
        let wab = if ab > 127 { 127 } else { ab as i8 };
        let r = sqabs_s8(sa);
        assert_eq!(r.value, wab);
        assert_eq!(r.flags != 0, ab > 127);
    }
    // Spot-check wider lanes and narrowing.
    assert_eq!(sqadd_s64(i64::MAX, 1), FpResult::new(i64::MAX, Fpsr::QC));
    assert_eq!(uqsub_u64(0, 1), FpResult::new(0, Fpsr::QC));
    assert_eq!(uqxtn_u16_to_u8(0x1234), FpResult::new(0xff, Fpsr::QC));
    assert_eq!(sqxtn_s16_to_s8(-200), FpResult::new(-128, Fpsr::QC));
    assert_eq!(sqxtun_s16_to_u8(-1), FpResult::new(0, Fpsr::QC));
}

#[test]
fn neon_multiply_and_saturating_rounding() {
    assert_eq!(sqrdmulh_s16(0x7fff, 0x7fff), FpResult::new(0x7ffe, 0));
    assert_eq!(sqrdmulh_s16(i16::MIN, i16::MIN), FpResult::new(i16::MAX, Fpsr::QC));
    assert_eq!(sqrdmulh_s16(1, i16::MIN), FpResult::new(-1, 0));
    assert_eq!(sqrdmulh_s32(0x4000_0000, 0x4000_0000), FpResult::new(0x2000_0000, 0));
    // SQRDMLSH rounds the negated product, so exact ties differ from
    // subtracting a rounded positive product.
    assert_eq!(sqrdmlsh_s16(32385, -32640, -32640), FpResult::new(-127, 0));
    assert_eq!(sqrdmlah_s16(0x7000, 0x7fff, 0x7fff), FpResult::new(0x7fff, Fpsr::QC));
}

#[test]
fn neon_tbl_tbx_and_polynomial() {
    let mut table = [0u8; 64];
    for i in 0..64 { table[i] = i as u8; }
    let idx = [0u8, 15, 16, 31, 32, 47, 48, 63, 64, 200, 255, 1, 2, 3, 4, 5];
    let out = tbl16(&table[..64], &idx);
    assert_eq!(&out[..8], &[0, 15, 16, 31, 32, 47, 48, 63]);
    assert_eq!(&out[8..], &[0, 0, 0, 1, 2, 3, 4, 5]);
    let dest = [0xAAu8; 16];
    let out = tbx16(&table[..16], &idx, &dest);
    assert_eq!(out[0], 0);
    assert_eq!(out[1], 15);
    assert_eq!(out[2], 0xAA); // 16 out of range for a 1-register table
    assert_eq!(out[9], 0xAA);
    // Vector TBL/TBX over slices
    let mut vout = dest;
    tbx(&table[..32], &idx, &mut vout);
    assert_eq!(vout[2], 16);
    assert_eq!(vout[4], 0xAA); // 32 out of range
    // PMUL/PMULL semantics
    assert_eq!(pmul_u8(0x03, 0x05), 0x0f);
    assert_eq!(pmul_u8(0xff, 0x02), 0xfe);
    assert_eq!(pmul_u8(0x80, 0x80), 0x00);
    assert_eq!(pmull_u8(0x80, 0x80), 0x4000);
    assert_eq!(pmull_u8(0xff, 0x02), 0x01fe);
    assert_eq!(
        pmull_u64(0x1234_5678_9abc_def0, 0x0fed_cba9_8765_4321),
        0x00e038d8688850b040a0789828c810f0u128
    );
}

#[test]
fn fccmp_conditional_and_zero_signs() {
    let one = f32_to_bits(1.0);
    let two = f32_to_bits(2.0);
    let r = fccmp_f32(one, two, true, 0x5, Fpcr::DEFAULT);
    assert_eq!(r, FpResult::new(NZCV_LESS, 0));
    let r = fccmp_f32(one, two, false, 0x5, Fpcr::DEFAULT);
    assert_eq!(r, FpResult::new(0x5, 0));
    // FCMPE sets IOC for a quiet NaN; FCMP does not.
    let qnan = 0x7fc0_0001u32;
    assert_eq!(fcmp_f32(qnan, one, Fpcr::DEFAULT).flags, 0);
    assert_eq!(fcmpe_f32(qnan, one, Fpcr::DEFAULT).flags, Fpsr::IOC);
    // FMAX/FMIN signed-zero rules are independent of operand order.
    let pz = 0u32;
    let nz = 0x8000_0000u32;
    assert_eq!(fmax_f32(pz, nz, Fpcr::DEFAULT).value, pz);
    assert_eq!(fmax_f32(nz, pz, Fpcr::DEFAULT).value, pz);
    assert_eq!(fmin_f32(pz, nz, Fpcr::DEFAULT).value, nz);
    assert_eq!(fmin_f32(nz, pz, Fpcr::DEFAULT).value, nz);
    // FMAXNM ignores a single quiet NaN but propagates SNaN.
    assert_eq!(fmaxnm_f32(qnan, one, Fpcr::DEFAULT).value, one);
    assert_eq!(fmaxnm_f32(0x7f80_0011, one, Fpcr::DEFAULT), FpResult::new(0x7fc0_0011, Fpsr::IOC));
    // FCVTAS / FCVTAU ties away.
    assert_eq!(fcvt_f32_to_i32_s(0x3fc0_0000, RMode::RA, Fpcr::DEFAULT).value, 2); // 1.5 -> 2
    assert_eq!(fcvt_f32_to_i32_s(0xbfc0_0000, RMode::RA, Fpcr::DEFAULT).value, -2); // -1.5 -> -2
    assert_eq!(frinta_f32(0x3fc0_0000, Fpcr::DEFAULT).value, 0x4000_0000);
    assert_eq!(frintx_f32(0x3fc0_0000, Fpcr::DEFAULT).flags, Fpsr::IXC);
    assert_eq!(frinti_f32(0x3fc0_0000, Fpcr::DEFAULT).flags, 0);
}
