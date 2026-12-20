// Vector-file differential test (generated against the qemu oracle).
use tachyon_fp::*;

fn eval(op: &str, a: u64, b: u64, c: u64, fpcr_bits: u32) -> (u64, u32, u8) {
    let fpcr = Fpcr::from_bits(fpcr_bits);
    match op {
        "cvt_f16_to_f32" => { let r = fcvt_f16_to_f32(a as u16, fpcr); (r.value as u64, r.flags, 0) },
        "cvt_f16_to_f64" => { let r = fcvt_f16_to_f64(a as u16, fpcr); (r.value as u64, r.flags, 0) },
        "cvt_f32_to_f16" => { let r = fcvt_f32_to_f16(a as u32, fpcr); (r.value as u64, r.flags, 0) },
        "cvt_f32_to_f64" => { let r = fcvt_f32_to_f64(a as u32, fpcr); (r.value as u64, r.flags, 0) },
        "cvt_f64_to_f16" => { let r = fcvt_f64_to_f16(a as u64, fpcr); (r.value as u64, r.flags, 0) },
        "cvt_f64_to_f32" => { let r = fcvt_f64_to_f32(a as u64, fpcr); (r.value as u64, r.flags, 0) },
        "fadd_f16" => { let r = fadd_f16(a as u16, b as u16, fpcr); (r.value as u64, r.flags, 0) },
        "fadd_f32" => { let r = fadd_f32(a as u32, b as u32, fpcr); (r.value as u64, r.flags, 0) },
        "fadd_f64" => { let r = fadd_f64(a as u64, b as u64, fpcr); (r.value as u64, r.flags, 0) },
        "fcmp_f16" => { let r = fcmp_f16(a as u16, b as u16, fpcr); (0, r.flags, r.value) },
        "fcmp_f32" => { let r = fcmp_f32(a as u32, b as u32, fpcr); (0, r.flags, r.value) },
        "fcmp_f64" => { let r = fcmp_f64(a as u64, b as u64, fpcr); (0, r.flags, r.value) },
        "fcmp_zero_f16" => { let r = fcmp_zero_f16(a as u16, fpcr); (0, r.flags, r.value) },
        "fcmp_zero_f32" => { let r = fcmp_zero_f32(a as u32, fpcr); (0, r.flags, r.value) },
        "fcmp_zero_f64" => { let r = fcmp_zero_f64(a as u64, fpcr); (0, r.flags, r.value) },
        "fcmpe_f16" => { let r = fcmpe_f16(a as u16, b as u16, fpcr); (0, r.flags, r.value) },
        "fcmpe_f32" => { let r = fcmpe_f32(a as u32, b as u32, fpcr); (0, r.flags, r.value) },
        "fcmpe_f64" => { let r = fcmpe_f64(a as u64, b as u64, fpcr); (0, r.flags, r.value) },
        "fcmpe_zero_f16" => { let r = fcmpe_zero_f16(a as u16, fpcr); (0, r.flags, r.value) },
        "fcmpe_zero_f32" => { let r = fcmpe_zero_f32(a as u32, fpcr); (0, r.flags, r.value) },
        "fcmpe_zero_f64" => { let r = fcmpe_zero_f64(a as u64, fpcr); (0, r.flags, r.value) },
        "fcvtas_f16_32_s" => { let r = fcvt_f16_to_i32_s(a as u16, RMode::RA, fpcr); (r.value as i64 as u64, r.flags, 0) },
        "fcvtas_f16_64_s" => { let r = fcvt_f16_to_i64_s(a as u16, RMode::RA, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtas_f32_32_s" => { let r = fcvt_f32_to_i32_s(a as u32, RMode::RA, fpcr); (r.value as i64 as u64, r.flags, 0) },
        "fcvtas_f32_64_s" => { let r = fcvt_f32_to_i64_s(a as u32, RMode::RA, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtas_f64_32_s" => { let r = fcvt_f64_to_i32_s(a as u64, RMode::RA, fpcr); (r.value as i64 as u64, r.flags, 0) },
        "fcvtas_f64_64_s" => { let r = fcvt_f64_to_i64_s(a as u64, RMode::RA, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtau_f16_32_u" => { let r = fcvt_f16_to_u32(a as u16, RMode::RA, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtau_f16_64_u" => { let r = fcvt_f16_to_u64(a as u16, RMode::RA, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtau_f32_32_u" => { let r = fcvt_f32_to_u32(a as u32, RMode::RA, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtau_f32_64_u" => { let r = fcvt_f32_to_u64(a as u32, RMode::RA, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtau_f64_32_u" => { let r = fcvt_f64_to_u32(a as u64, RMode::RA, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtau_f64_64_u" => { let r = fcvt_f64_to_u64(a as u64, RMode::RA, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtms_f16_32_s" => { let r = fcvt_f16_to_i32_s(a as u16, RMode::RM, fpcr); (r.value as i64 as u64, r.flags, 0) },
        "fcvtms_f16_64_s" => { let r = fcvt_f16_to_i64_s(a as u16, RMode::RM, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtms_f32_32_s" => { let r = fcvt_f32_to_i32_s(a as u32, RMode::RM, fpcr); (r.value as i64 as u64, r.flags, 0) },
        "fcvtms_f32_64_s" => { let r = fcvt_f32_to_i64_s(a as u32, RMode::RM, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtms_f64_32_s" => { let r = fcvt_f64_to_i32_s(a as u64, RMode::RM, fpcr); (r.value as i64 as u64, r.flags, 0) },
        "fcvtms_f64_64_s" => { let r = fcvt_f64_to_i64_s(a as u64, RMode::RM, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtmu_f16_32_u" => { let r = fcvt_f16_to_u32(a as u16, RMode::RM, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtmu_f16_64_u" => { let r = fcvt_f16_to_u64(a as u16, RMode::RM, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtmu_f32_32_u" => { let r = fcvt_f32_to_u32(a as u32, RMode::RM, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtmu_f32_64_u" => { let r = fcvt_f32_to_u64(a as u32, RMode::RM, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtmu_f64_32_u" => { let r = fcvt_f64_to_u32(a as u64, RMode::RM, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtmu_f64_64_u" => { let r = fcvt_f64_to_u64(a as u64, RMode::RM, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtns_f16_32_s" => { let r = fcvt_f16_to_i32_s(a as u16, RMode::RN, fpcr); (r.value as i64 as u64, r.flags, 0) },
        "fcvtns_f16_64_s" => { let r = fcvt_f16_to_i64_s(a as u16, RMode::RN, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtns_f32_32_s" => { let r = fcvt_f32_to_i32_s(a as u32, RMode::RN, fpcr); (r.value as i64 as u64, r.flags, 0) },
        "fcvtns_f32_64_s" => { let r = fcvt_f32_to_i64_s(a as u32, RMode::RN, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtns_f64_32_s" => { let r = fcvt_f64_to_i32_s(a as u64, RMode::RN, fpcr); (r.value as i64 as u64, r.flags, 0) },
        "fcvtns_f64_64_s" => { let r = fcvt_f64_to_i64_s(a as u64, RMode::RN, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtnu_f16_32_u" => { let r = fcvt_f16_to_u32(a as u16, RMode::RN, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtnu_f16_64_u" => { let r = fcvt_f16_to_u64(a as u16, RMode::RN, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtnu_f32_32_u" => { let r = fcvt_f32_to_u32(a as u32, RMode::RN, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtnu_f32_64_u" => { let r = fcvt_f32_to_u64(a as u32, RMode::RN, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtnu_f64_32_u" => { let r = fcvt_f64_to_u32(a as u64, RMode::RN, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtnu_f64_64_u" => { let r = fcvt_f64_to_u64(a as u64, RMode::RN, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtps_f16_32_s" => { let r = fcvt_f16_to_i32_s(a as u16, RMode::RP, fpcr); (r.value as i64 as u64, r.flags, 0) },
        "fcvtps_f16_64_s" => { let r = fcvt_f16_to_i64_s(a as u16, RMode::RP, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtps_f32_32_s" => { let r = fcvt_f32_to_i32_s(a as u32, RMode::RP, fpcr); (r.value as i64 as u64, r.flags, 0) },
        "fcvtps_f32_64_s" => { let r = fcvt_f32_to_i64_s(a as u32, RMode::RP, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtps_f64_32_s" => { let r = fcvt_f64_to_i32_s(a as u64, RMode::RP, fpcr); (r.value as i64 as u64, r.flags, 0) },
        "fcvtps_f64_64_s" => { let r = fcvt_f64_to_i64_s(a as u64, RMode::RP, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtpu_f16_32_u" => { let r = fcvt_f16_to_u32(a as u16, RMode::RP, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtpu_f16_64_u" => { let r = fcvt_f16_to_u64(a as u16, RMode::RP, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtpu_f32_32_u" => { let r = fcvt_f32_to_u32(a as u32, RMode::RP, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtpu_f32_64_u" => { let r = fcvt_f32_to_u64(a as u32, RMode::RP, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtpu_f64_32_u" => { let r = fcvt_f64_to_u32(a as u64, RMode::RP, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtpu_f64_64_u" => { let r = fcvt_f64_to_u64(a as u64, RMode::RP, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtzs_f16_32_s" => { let r = fcvt_f16_to_i32_s(a as u16, RMode::RZ, fpcr); (r.value as i64 as u64, r.flags, 0) },
        "fcvtzs_f16_64_s" => { let r = fcvt_f16_to_i64_s(a as u16, RMode::RZ, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtzs_f32_32_s" => { let r = fcvt_f32_to_i32_s(a as u32, RMode::RZ, fpcr); (r.value as i64 as u64, r.flags, 0) },
        "fcvtzs_f32_64_s" => { let r = fcvt_f32_to_i64_s(a as u32, RMode::RZ, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtzs_f64_32_s" => { let r = fcvt_f64_to_i32_s(a as u64, RMode::RZ, fpcr); (r.value as i64 as u64, r.flags, 0) },
        "fcvtzs_f64_64_s" => { let r = fcvt_f64_to_i64_s(a as u64, RMode::RZ, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtzu_f16_32_u" => { let r = fcvt_f16_to_u32(a as u16, RMode::RZ, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtzu_f16_64_u" => { let r = fcvt_f16_to_u64(a as u16, RMode::RZ, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtzu_f32_32_u" => { let r = fcvt_f32_to_u32(a as u32, RMode::RZ, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtzu_f32_64_u" => { let r = fcvt_f32_to_u64(a as u32, RMode::RZ, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtzu_f64_32_u" => { let r = fcvt_f64_to_u32(a as u64, RMode::RZ, fpcr); (r.value as u64, r.flags, 0) },
        "fcvtzu_f64_64_u" => { let r = fcvt_f64_to_u64(a as u64, RMode::RZ, fpcr); (r.value as u64, r.flags, 0) },
        "fdiv_f16" => { let r = fdiv_f16(a as u16, b as u16, fpcr); (r.value as u64, r.flags, 0) },
        "fdiv_f32" => { let r = fdiv_f32(a as u32, b as u32, fpcr); (r.value as u64, r.flags, 0) },
        "fdiv_f64" => { let r = fdiv_f64(a as u64, b as u64, fpcr); (r.value as u64, r.flags, 0) },
        "fmadd_f16" => { let r = fmadd_f16(a as u16, b as u16, c as u16, fpcr); (r.value as u64, r.flags, 0) },
        "fmadd_f32" => { let r = fmadd_f32(a as u32, b as u32, c as u32, fpcr); (r.value as u64, r.flags, 0) },
        "fmadd_f64" => { let r = fmadd_f64(a as u64, b as u64, c as u64, fpcr); (r.value as u64, r.flags, 0) },
        "fmax_f16" => { let r = fmax_f16(a as u16, b as u16, fpcr); (r.value as u64, r.flags, 0) },
        "fmax_f32" => { let r = fmax_f32(a as u32, b as u32, fpcr); (r.value as u64, r.flags, 0) },
        "fmax_f64" => { let r = fmax_f64(a as u64, b as u64, fpcr); (r.value as u64, r.flags, 0) },
        "fmaxnm_f16" => { let r = fmaxnm_f16(a as u16, b as u16, fpcr); (r.value as u64, r.flags, 0) },
        "fmaxnm_f32" => { let r = fmaxnm_f32(a as u32, b as u32, fpcr); (r.value as u64, r.flags, 0) },
        "fmaxnm_f64" => { let r = fmaxnm_f64(a as u64, b as u64, fpcr); (r.value as u64, r.flags, 0) },
        "fmin_f16" => { let r = fmin_f16(a as u16, b as u16, fpcr); (r.value as u64, r.flags, 0) },
        "fmin_f32" => { let r = fmin_f32(a as u32, b as u32, fpcr); (r.value as u64, r.flags, 0) },
        "fmin_f64" => { let r = fmin_f64(a as u64, b as u64, fpcr); (r.value as u64, r.flags, 0) },
        "fminnm_f16" => { let r = fminnm_f16(a as u16, b as u16, fpcr); (r.value as u64, r.flags, 0) },
        "fminnm_f32" => { let r = fminnm_f32(a as u32, b as u32, fpcr); (r.value as u64, r.flags, 0) },
        "fminnm_f64" => { let r = fminnm_f64(a as u64, b as u64, fpcr); (r.value as u64, r.flags, 0) },
        "fmsub_f16" => { let r = fmsub_f16(a as u16, b as u16, c as u16, fpcr); (r.value as u64, r.flags, 0) },
        "fmsub_f32" => { let r = fmsub_f32(a as u32, b as u32, c as u32, fpcr); (r.value as u64, r.flags, 0) },
        "fmsub_f64" => { let r = fmsub_f64(a as u64, b as u64, c as u64, fpcr); (r.value as u64, r.flags, 0) },
        "fmul_f16" => { let r = fmul_f16(a as u16, b as u16, fpcr); (r.value as u64, r.flags, 0) },
        "fmul_f32" => { let r = fmul_f32(a as u32, b as u32, fpcr); (r.value as u64, r.flags, 0) },
        "fmul_f64" => { let r = fmul_f64(a as u64, b as u64, fpcr); (r.value as u64, r.flags, 0) },
        "fnmadd_f16" => { let r = fnmadd_f16(a as u16, b as u16, c as u16, fpcr); (r.value as u64, r.flags, 0) },
        "fnmadd_f32" => { let r = fnmadd_f32(a as u32, b as u32, c as u32, fpcr); (r.value as u64, r.flags, 0) },
        "fnmadd_f64" => { let r = fnmadd_f64(a as u64, b as u64, c as u64, fpcr); (r.value as u64, r.flags, 0) },
        "fnmsub_f16" => { let r = fnmsub_f16(a as u16, b as u16, c as u16, fpcr); (r.value as u64, r.flags, 0) },
        "fnmsub_f32" => { let r = fnmsub_f32(a as u32, b as u32, c as u32, fpcr); (r.value as u64, r.flags, 0) },
        "fnmsub_f64" => { let r = fnmsub_f64(a as u64, b as u64, c as u64, fpcr); (r.value as u64, r.flags, 0) },
        "frecpe_f16" => { let r = frecpe_f16(a as u16, fpcr); (r.value as u64, r.flags, 0) },
        "frecpe_f32" => { let r = frecpe_f32(a as u32, fpcr); (r.value as u64, r.flags, 0) },
        "frecpe_f64" => { let r = frecpe_f64(a as u64, fpcr); (r.value as u64, r.flags, 0) },
        "frecps_f16" => { let r = frecps_f16(a as u16, b as u16, fpcr); (r.value as u64, r.flags, 0) },
        "frecps_f32" => { let r = frecps_f32(a as u32, b as u32, fpcr); (r.value as u64, r.flags, 0) },
        "frecps_f64" => { let r = frecps_f64(a as u64, b as u64, fpcr); (r.value as u64, r.flags, 0) },
        "frinta_f16" => { let r = frinta_f16(a as u16, fpcr); (r.value as u64, r.flags, 0) },
        "frinta_f32" => { let r = frinta_f32(a as u32, fpcr); (r.value as u64, r.flags, 0) },
        "frinta_f64" => { let r = frinta_f64(a as u64, fpcr); (r.value as u64, r.flags, 0) },
        "frinti_f16" => { let r = frinti_f16(a as u16, fpcr); (r.value as u64, r.flags, 0) },
        "frinti_f32" => { let r = frinti_f32(a as u32, fpcr); (r.value as u64, r.flags, 0) },
        "frinti_f64" => { let r = frinti_f64(a as u64, fpcr); (r.value as u64, r.flags, 0) },
        "frintm_f16" => { let r = frintm_f16(a as u16, fpcr); (r.value as u64, r.flags, 0) },
        "frintm_f32" => { let r = frintm_f32(a as u32, fpcr); (r.value as u64, r.flags, 0) },
        "frintm_f64" => { let r = frintm_f64(a as u64, fpcr); (r.value as u64, r.flags, 0) },
        "frintn_f16" => { let r = frintn_f16(a as u16, fpcr); (r.value as u64, r.flags, 0) },
        "frintn_f32" => { let r = frintn_f32(a as u32, fpcr); (r.value as u64, r.flags, 0) },
        "frintn_f64" => { let r = frintn_f64(a as u64, fpcr); (r.value as u64, r.flags, 0) },
        "frintp_f16" => { let r = frintp_f16(a as u16, fpcr); (r.value as u64, r.flags, 0) },
        "frintp_f32" => { let r = frintp_f32(a as u32, fpcr); (r.value as u64, r.flags, 0) },
        "frintp_f64" => { let r = frintp_f64(a as u64, fpcr); (r.value as u64, r.flags, 0) },
        "frintx_f16" => { let r = frintx_f16(a as u16, fpcr); (r.value as u64, r.flags, 0) },
        "frintx_f32" => { let r = frintx_f32(a as u32, fpcr); (r.value as u64, r.flags, 0) },
        "frintx_f64" => { let r = frintx_f64(a as u64, fpcr); (r.value as u64, r.flags, 0) },
        "frintz_f16" => { let r = frintz_f16(a as u16, fpcr); (r.value as u64, r.flags, 0) },
        "frintz_f32" => { let r = frintz_f32(a as u32, fpcr); (r.value as u64, r.flags, 0) },
        "frintz_f64" => { let r = frintz_f64(a as u64, fpcr); (r.value as u64, r.flags, 0) },
        "frsqrte_f16" => { let r = frsqrte_f16(a as u16, fpcr); (r.value as u64, r.flags, 0) },
        "frsqrte_f32" => { let r = frsqrte_f32(a as u32, fpcr); (r.value as u64, r.flags, 0) },
        "frsqrte_f64" => { let r = frsqrte_f64(a as u64, fpcr); (r.value as u64, r.flags, 0) },
        "frsqrts_f16" => { let r = frsqrts_f16(a as u16, b as u16, fpcr); (r.value as u64, r.flags, 0) },
        "frsqrts_f32" => { let r = frsqrts_f32(a as u32, b as u32, fpcr); (r.value as u64, r.flags, 0) },
        "frsqrts_f64" => { let r = frsqrts_f64(a as u64, b as u64, fpcr); (r.value as u64, r.flags, 0) },
        "fsqrt_f16" => { let r = fsqrt_f16(a as u16, fpcr); (r.value as u64, r.flags, 0) },
        "fsqrt_f32" => { let r = fsqrt_f32(a as u32, fpcr); (r.value as u64, r.flags, 0) },
        "fsqrt_f64" => { let r = fsqrt_f64(a as u64, fpcr); (r.value as u64, r.flags, 0) },
        "fsub_f16" => { let r = fsub_f16(a as u16, b as u16, fpcr); (r.value as u64, r.flags, 0) },
        "fsub_f32" => { let r = fsub_f32(a as u32, b as u32, fpcr); (r.value as u64, r.flags, 0) },
        "fsub_f64" => { let r = fsub_f64(a as u64, b as u64, fpcr); (r.value as u64, r.flags, 0) },
        "scvtf_i32_to_f16" => { let r = scvtf_i32_f16(a as u32 as i32, fpcr); (r.value as u64, r.flags, 0) },
        "scvtf_i32_to_f32" => { let r = scvtf_i32_f32(a as u32 as i32, fpcr); (r.value as u64, r.flags, 0) },
        "scvtf_i32_to_f64" => { let r = scvtf_i32_f64(a as u32 as i32, fpcr); (r.value as u64, r.flags, 0) },
        "scvtf_i64_to_f16" => { let r = scvtf_i64_f16(a as i64, fpcr); (r.value as u64, r.flags, 0) },
        "scvtf_i64_to_f32" => { let r = scvtf_i64_f32(a as i64, fpcr); (r.value as u64, r.flags, 0) },
        "scvtf_i64_to_f64" => { let r = scvtf_i64_f64(a as i64, fpcr); (r.value as u64, r.flags, 0) },
        "ucvtf_u32_to_f16" => { let r = ucvtf_u32_f16(a as u32, fpcr); (r.value as u64, r.flags, 0) },
        "ucvtf_u32_to_f32" => { let r = ucvtf_u32_f32(a as u32, fpcr); (r.value as u64, r.flags, 0) },
        "ucvtf_u32_to_f64" => { let r = ucvtf_u32_f64(a as u32, fpcr); (r.value as u64, r.flags, 0) },
        "ucvtf_u64_to_f16" => { let r = ucvtf_u64_f16(a, fpcr); (r.value as u64, r.flags, 0) },
        "ucvtf_u64_to_f32" => { let r = ucvtf_u64_f32(a, fpcr); (r.value as u64, r.flags, 0) },
        "ucvtf_u64_to_f64" => { let r = ucvtf_u64_f64(a, fpcr); (r.value as u64, r.flags, 0) },
        _ => panic!("unknown op {}", op),
    }
}

fn check_file(name: &str, text: &str) -> (usize, usize) {
    let mut total = 0usize;
    let mut bad = 0usize;
    for (lineno, line) in text.lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') { continue; }
        let f: Vec<&str> = line.split_whitespace().collect();
        assert_eq!(f.len(), 8, "bad line {}:{}", name, lineno + 1);
        let op = f[0];
        let a = u64::from_str_radix(f[1], 16).unwrap();
        let b = u64::from_str_radix(f[2], 16).unwrap();
        let c = u64::from_str_radix(f[3], 16).unwrap();
        let fpcr = u32::from_str_radix(f[4], 16).unwrap();
        let want_res = u64::from_str_radix(f[5], 16).unwrap();
        let want_flags = u32::from_str_radix(f[6], 16).unwrap();
        let want_nz = u8::from_str_radix(f[7], 16).unwrap();
        let (res, flags, nz) = eval(op, a, b, c, fpcr);
        total += 1;
        let res_ok = if op.starts_with("fcmp") { nz == want_nz }
            else if op.starts_with("fcvt") && op.ends_with("_32_s") || op.starts_with("fcvt") && op.ends_with("_32_u") {
                (res & 0xffff_ffff) == (want_res & 0xffff_ffff)
            } else { res == want_res };
        if !res_ok || flags != want_flags {
            bad += 1;
            if bad <= 40 {
                eprintln!("MISMATCH {}:{} {}: a={:x} b={:x} c={:x} fpcr={:x} got res={:x} fl={:x} nz={:x} want res={:x} fl={:x} nz={:x}",
                    name, lineno + 1, op, a, b, c, fpcr, res, flags, nz, want_res, want_flags, want_nz);
            }
        }
    }
    (total, bad)
}

#[test]
fn scalar_oracle_vectors() {
    let (t1, b1) = check_file("scalar.vec", include_str!("vectors/scalar.vec"));
    let (t2, b2) = check_file("stress.vec", include_str!("vectors/stress.vec"));
    eprintln!("scalar vectors: {} + {} checked, {} + {} mismatches", t1, t2, b1, b2);
    assert_eq!(b1 + b2, 0);
    assert_eq!(t1 + t2, 83214 + 76768);
}
