// Exhaustive f16 tests against the qemu oracle.
// Each file stores the oracle result for all 65536 f16 bit patterns.
use std::fs;
use tachyon_fp::*;

fn eval(key: &str, v: u64, fpcr: Fpcr, b: u64, c: u64) -> (u64, u32, u8) {
    match key {
        "fadd_f16" => { let r = fadd_f16(v as u16, b as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "fcmp_f16" => { let r = fcmp_f16(v as u16, b as u16, fpcr); return (0, r.flags, r.value); }
        "fcmp_zero_f16" => { let r = fcmp_zero_f16(v as u16, fpcr); return (0, r.flags, r.value); }
        "fcmpe_f16" => { let r = fcmpe_f16(v as u16, b as u16, fpcr); return (0, r.flags, r.value); }
        "fcmpe_zero_f16" => { let r = fcmpe_zero_f16(v as u16, fpcr); return (0, r.flags, r.value); }
        "fcvt_f16_to_f32" => { let r = fcvt_f16_to_f32(v as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "fcvt_f16_to_f64" => { let r = fcvt_f16_to_f64(v as u16, fpcr); return (r.value, r.flags, 0); }
        "fcvtas_f16_i32" => { let r = fcvt_f16_to_i32_s(v as u16, RMode::RA, fpcr); return (r.value as u32 as u64, r.flags, 0); }
        "fcvtas_f16_i64" => { let r = fcvt_f16_to_i64_s(v as u16, RMode::RA, fpcr); return (r.value as u64, r.flags, 0); }
        "fcvtau_f16_u32" => { let r = fcvt_f16_to_u32(v as u16, RMode::RA, fpcr); return (r.value as u64, r.flags, 0); }
        "fcvtms_f16_i32" => { let r = fcvt_f16_to_i32_s(v as u16, RMode::RM, fpcr); return (r.value as u32 as u64, r.flags, 0); }
        "fcvtmu_f16_u32" => { let r = fcvt_f16_to_u32(v as u16, RMode::RM, fpcr); return (r.value as u64, r.flags, 0); }
        "fcvtns_f16_i32" => { let r = fcvt_f16_to_i32_s(v as u16, RMode::RN, fpcr); return (r.value as u32 as u64, r.flags, 0); }
        "fcvtns_f16_i64" => { let r = fcvt_f16_to_i64_s(v as u16, RMode::RN, fpcr); return (r.value as u64, r.flags, 0); }
        "fcvtnu_f16_u32" => { let r = fcvt_f16_to_u32(v as u16, RMode::RN, fpcr); return (r.value as u64, r.flags, 0); }
        "fcvtps_f16_i32" => { let r = fcvt_f16_to_i32_s(v as u16, RMode::RP, fpcr); return (r.value as u32 as u64, r.flags, 0); }
        "fcvtpu_f16_u32" => { let r = fcvt_f16_to_u32(v as u16, RMode::RP, fpcr); return (r.value as u64, r.flags, 0); }
        "fcvtzs_f16_i32" => { let r = fcvt_f16_to_i32_s(v as u16, RMode::RZ, fpcr); return (r.value as u32 as u64, r.flags, 0); }
        "fcvtzs_f16_i64" => { let r = fcvt_f16_to_i64_s(v as u16, RMode::RZ, fpcr); return (r.value as u64, r.flags, 0); }
        "fcvtzu_f16_u32" => { let r = fcvt_f16_to_u32(v as u16, RMode::RZ, fpcr); return (r.value as u64, r.flags, 0); }
        "fcvtzu_f16_u64" => { let r = fcvt_f16_to_u64(v as u16, RMode::RZ, fpcr); return (r.value as u64, r.flags, 0); }
        "fdiv_f16" => { let r = fdiv_f16(v as u16, b as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "fmadd_f16" => { let r = fmadd_f16(v as u16, b as u16, c as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "fmax_f16" => { let r = fmax_f16(v as u16, b as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "fmaxnm_f16" => { let r = fmaxnm_f16(v as u16, b as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "fmin_f16" => { let r = fmin_f16(v as u16, b as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "fminnm_f16" => { let r = fminnm_f16(v as u16, b as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "fmsub_f16" => { let r = fmsub_f16(v as u16, b as u16, c as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "fmul_f16" => { let r = fmul_f16(v as u16, b as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "fnmadd_f16" => { let r = fnmadd_f16(v as u16, b as u16, c as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "fnmsub_f16" => { let r = fnmsub_f16(v as u16, b as u16, c as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "frecpe_f16" => { let r = frecpe_f16(v as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "frecps_f16" => { let r = frecps_f16(v as u16, b as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "frinta_f16" => { let r = frinta_f16(v as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "frinti_f16" => { let r = frinti_f16(v as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "frintm_f16" => { let r = frintm_f16(v as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "frintn_f16" => { let r = frintn_f16(v as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "frintp_f16" => { let r = frintp_f16(v as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "frintx_f16" => { let r = frintx_f16(v as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "frintz_f16" => { let r = frintz_f16(v as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "frsqrte_f16" => { let r = frsqrte_f16(v as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "frsqrts_f16" => { let r = frsqrts_f16(v as u16, b as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "fsqrt_f16" => { let r = fsqrt_f16(v as u16, fpcr); return (r.value as u64, r.flags, 0); }
        "fsub_f16" => { let r = fsub_f16(v as u16, b as u16, fpcr); return (r.value as u64, r.flags, 0); }
        _ => panic!("unknown f16 exhaustive key {}", key),
    }
}

fn path(rel: &str) -> String {
    format!("{}/tests/vectors/f16/{}", env!("CARGO_MANIFEST_DIR"), rel)
}

#[test]
fn f16_exhaustive_oracle() {
    let idx = fs::read_to_string(path("index.txt")).unwrap();
    let mut total = 0usize;
    let mut bad = 0usize;
    for line in idx.lines() {
        if line.trim().is_empty() { continue; }
        let f: Vec<&str> = line.split_whitespace().collect();
        let file = f[0];
        let key = f[1];
        let fpcr_bits = u32::from_str_radix(f[2], 16).unwrap();
        let b = u64::from_str_radix(f[3], 16).unwrap();
        let c = u64::from_str_radix(f[4], 16).unwrap();
        let mode = f[5];
        let data = fs::read(path(&format!("{}.bin", file))).unwrap();
        let is_fcmp = key.starts_with("fcmp");
        let fpcr = Fpcr::from_bits(fpcr_bits);
        if mode == "u16" {
            assert_eq!(data.len(), 65536 * 4);
            for v in 0..65536usize {
                let rec = &data[v*4..v*4+4];
                let want_res = u16::from_le_bytes([rec[0], rec[1]]) as u64;
                let want_flags = rec[2] as u32;
                let want_nz = rec[3] as u8 & 0xf;
                let (res, flags, nz) = eval(key, v as u64, fpcr, b, c);
                total += 1;
                let res_ok = if is_fcmp { nz == want_nz } else { res == want_res };
                if !res_ok || flags != want_flags {
                    bad += 1;
                    if bad <= 30 {
                        eprintln!("F16 MISMATCH {} v={:04x} fpcr={:x} b={:x} c={:x}: got res={:x} fl={:x} nz={:x} want res={:x} fl={:x} nz={:x}",
                            file, v, fpcr_bits, b, c, res, flags, nz, want_res, want_flags, want_nz);
                    }
                }
            }
        } else {
            assert_eq!(data.len(), 65536 * 12);
            for v in 0..65536usize {
                let rec = &data[v*12..v*12+12];
                let want_res = u64::from_le_bytes(rec[0..8].try_into().unwrap());
                let want_flags = u32::from_le_bytes(rec[8..12].try_into().unwrap());
                let (res, flags, _nz) = eval(key, v as u64, fpcr, b, c);
                total += 1;
                let mask = if key.ends_with("f32") || key.ends_with("i32") || key.ends_with("u32") { 0xffff_ffffu64 } else { u64::MAX };
                if (res & mask) != (want_res & mask) || flags != want_flags {
                    bad += 1;
                    if bad <= 30 {
                        eprintln!("F16 WIDE MISMATCH {} v={:04x} fpcr={:x}: got res={:x} fl={:x} want res={:x} fl={:x}",
                            file, v, fpcr_bits, res, flags, want_res, want_flags);
                    }
                }
            }
        }
        eprintln!("checked {}", file);
    }
    eprintln!("f16 exhaustive: {} values checked, {} mismatches", total, bad);
    assert_eq!(bad, 0);
}
