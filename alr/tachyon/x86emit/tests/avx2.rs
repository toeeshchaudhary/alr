mod common;
use common::*;
use tachyon_x86emit::*;

#[test]
fn avx_explicit_ops() {
    let mut cases = Vec::new();
    let mems = mem_cases();
    let xs: [u8; 4] = [0, 1, 8, 15];
    let ys: [u8; 4] = [0, 1, 8, 15];
    let g32: [usize; 5] = [0, 4, 7, 8, 15];
    let g64: [usize; 5] = [0, 4, 7, 8, 15];

    // vphminposuw
    for &(a, b) in &[(1u8, 2u8), (8, 15), (15, 0)] {
        cases.push(case(format!("vphminposuw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vphminposuw(xmm_n(a), xmm_n(b))));
    }
    for (ms, m) in &mems {
        for &a in &xs {
            cases.push(case(format!("vphminposuw {}, {}", XMM_NAMES[a as usize], ms), |co| co.vphminposuw_m(xmm_n(a), *m)));
        }
    }

    // vinsertps
    for &(a, b, c) in &[(1u8, 2u8, 3u8), (8, 15, 9)] {
        for imm in [0u8, 1, 0x7f] {
            cases.push(case(format!("vinsertps {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize], imm), |co| co.vinsertps(xmm_n(a), xmm_n(b), xmm_n(c), imm)));
        }
    }
    for (ms, m) in &mems {
        for &a in &xs {
            cases.push(case(format!("vinsertps {}, xmm2, dword ptr {}, 3", XMM_NAMES[a as usize], ms), |co| co.vinsertps_m(xmm_n(a), xmm_n(2), *m, 3)));
        }
    }

    // Ymm perms and blends
    for &(a, b, c) in &[(1u8, 2u8, 3u8), (8, 15, 9), (15, 0, 8)] {
        cases.push(case(format!("vpermps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpermps(ymm_n(a), ymm_n(b), ymm_n(c))));
        cases.push(case(format!("vpermd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpermd(ymm_n(a), ymm_n(b), ymm_n(c))));
        for imm in [0u8, 1, 3] {
            cases.push(case(format!("vpermq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], imm), |co| co.vpermq(ymm_n(a), ymm_n(b), imm)));
            cases.push(case(format!("vpermpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], imm), |co| co.vpermpd(ymm_n(a), ymm_n(b), imm)));
            cases.push(case(format!("vperm2f128 {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize], imm), |co| co.vperm2f128(ymm_n(a), ymm_n(b), ymm_n(c), imm)));
            cases.push(case(format!("vperm2i128 {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize], imm), |co| co.vperm2i128(ymm_n(a), ymm_n(b), ymm_n(c), imm)));
            cases.push(case(format!("vinsertf128 {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], XMM_NAMES[c as usize], imm), |co| co.vinsertf128(ymm_n(a), ymm_n(b), xmm_n(c), imm)));
            cases.push(case(format!("vinserti128 {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], XMM_NAMES[c as usize], imm), |co| co.vinserti128(ymm_n(a), ymm_n(b), xmm_n(c), imm)));
            cases.push(case(format!("vextractf128 {}, {}, {}", XMM_NAMES[a as usize], YMM_NAMES[b as usize], imm), |co| co.vextractf128(xmm_n(a), ymm_n(b), imm)));
            cases.push(case(format!("vextracti128 {}, {}, {}", XMM_NAMES[a as usize], YMM_NAMES[b as usize], imm), |co| co.vextracti128(xmm_n(a), ymm_n(b), imm)));
        }
    }
    for (ms, m) in &mems {
        for &a in &ys {
            cases.push(case(format!("vpermps ymm1, ymm2, {}", ms), |co| co.vpermps_m(ymm_n(1), ymm_n(2), *m)));
            cases.push(case(format!("vpermd ymm8, ymm9, {}", ms), |co| co.vpermd_m(ymm_n(8), ymm_n(9), *m)));
            cases.push(case(format!("vpermq ymm1, {}, 3", ms), |co| co.vpermq_m(ymm_n(1), *m, 3)));
            cases.push(case(format!("vpermpd ymm1, {}, 3", ms), |co| co.vpermpd_m(ymm_n(1), *m, 3)));
            cases.push(case(format!("vperm2f128 ymm1, ymm2, {}, 3", ms), |co| co.vperm2f128_m(ymm_n(1), ymm_n(2), *m, 3)));
            cases.push(case(format!("vperm2i128 ymm8, ymm9, {}, 3", ms), |co| co.vperm2i128_m(ymm_n(8), ymm_n(9), *m, 3)));
            cases.push(case(format!("vinsertf128 ymm1, ymm2, {}, 1", ms), |co| co.vinsertf128_m(ymm_n(1), ymm_n(2), *m, 1)));
            cases.push(case(format!("vinserti128 ymm8, ymm9, {}, 1", ms), |co| co.vinserti128_m(ymm_n(8), ymm_n(9), *m, 1)));
            cases.push(case(format!("vextractf128 xmmword ptr {}, ymm2, 1", ms), |co| co.vextractf128_m(*m, ymm_n(2), 1)));
            cases.push(case(format!("vextracti128 xmmword ptr {}, ymm9, 1", ms), |co| co.vextracti128_m(*m, ymm_n(9), 1)));
            cases.push(case(format!("vbroadcastsd ymm1, qword ptr {}", ms), |co| co.vbroadcastsd_m(ymm_n(1), *m)));
            cases.push(case(format!("vbroadcastf128 ymm8, xmmword ptr {}", ms), |co| co.vbroadcastf128(ymm_n(8), *m)));
            cases.push(case(format!("vbroadcasti128 ymm9, xmmword ptr {}", ms), |co| co.vbroadcasti128(ymm_n(9), *m)));
        }
    }
    // broadcastsd reg
    for &y in &ys {
        cases.push(case(format!("vbroadcastsd {}, xmm2", YMM_NAMES[y as usize]), |co| co.vbroadcastsd(ymm_n(y), xmm_n(2))));
    }

    // conversions pd -> x / gpr
    for &a in &xs {
        for &b in &xs {
            cases.push(case(format!("vcvtpd2ps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vcvtpd2ps(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vcvtpd2dq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vcvtpd2dq(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vcvttpd2dq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vcvttpd2dq(xmm_n(a), xmm_n(b))));
        }
        for &b in &ys {
            cases.push(case(format!("vcvtpd2ps {}, {}", XMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vcvtpd2ps(xmm_n(a), ymm_n(b))));
            cases.push(case(format!("vcvtpd2dq {}, {}", XMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vcvtpd2dq(xmm_n(a), ymm_n(b))));
            cases.push(case(format!("vcvttpd2dq {}, {}", XMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vcvttpd2dq(xmm_n(a), ymm_n(b))));
        }
    }
    for (ms, m) in &mems {
        for &a in &xs {
            cases.push(case(format!("vcvtpd2ps {}, xmmword ptr {}", XMM_NAMES[a as usize], ms), |co| co.vcvtpd2ps_m(xmm_n(a), *m)));
            cases.push(case(format!("vcvtpd2ps {}, ymmword ptr {}", XMM_NAMES[a as usize], ms), |co| co.vcvtpd2ps_m256(xmm_n(a), *m)));
            cases.push(case(format!("vcvtpd2dq {}, xmmword ptr {}", XMM_NAMES[a as usize], ms), |co| co.vcvtpd2dq_m(xmm_n(a), *m)));
            cases.push(case(format!("vcvtpd2dq {}, ymmword ptr {}", XMM_NAMES[a as usize], ms), |co| co.vcvtpd2dq_m256(xmm_n(a), *m)));
            cases.push(case(format!("vcvttpd2dq {}, xmmword ptr {}", XMM_NAMES[a as usize], ms), |co| co.vcvttpd2dq_m(xmm_n(a), *m)));
            cases.push(case(format!("vcvttpd2dq {}, ymmword ptr {}", XMM_NAMES[a as usize], ms), |co| co.vcvttpd2dq_m256(xmm_n(a), *m)));
        }
    }
    // vcvtsi2ss/sd
    for &a in &xs {
        for &b in &xs {
            for &g in &g32 {
                for imm in [0u8, 1, 3] {
                    let _ = imm;
                    cases.push(case(format!("vcvtsi2ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], R32_NAMES[g]), |co| co.vcvtsi2ss_r32(xmm_n(a), xmm_n(b), r32_n(g as u8))));
                    cases.push(case(format!("vcvtsi2sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], R32_NAMES[g]), |co| co.vcvtsi2sd_r32(xmm_n(a), xmm_n(b), r32_n(g as u8))));
                }
            }
            for &g in &g64 {
                cases.push(case(format!("vcvtsi2ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], R64_NAMES[g]), |co| co.vcvtsi2ss_r64(xmm_n(a), xmm_n(b), r64_n(g as u8))));
                cases.push(case(format!("vcvtsi2sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], R64_NAMES[g]), |co| co.vcvtsi2sd_r64(xmm_n(a), xmm_n(b), r64_n(g as u8))));
            }
        }
    }
    for (ms, m) in &mems {
        for &a in &xs {
            cases.push(case(format!("vcvtsi2ss {}, xmm2, dword ptr {}", XMM_NAMES[a as usize], ms), |co| co.vcvtsi2ss_m32(xmm_n(a), xmm_n(2), *m)));
            cases.push(case(format!("vcvtsi2ss {}, xmm2, qword ptr {}", XMM_NAMES[a as usize], ms), |co| co.vcvtsi2ss_m64(xmm_n(a), xmm_n(2), *m)));
            cases.push(case(format!("vcvtsi2sd {}, xmm2, dword ptr {}", XMM_NAMES[a as usize], ms), |co| co.vcvtsi2sd_m32(xmm_n(a), xmm_n(2), *m)));
            cases.push(case(format!("vcvtsi2sd {}, xmm2, qword ptr {}", XMM_NAMES[a as usize], ms), |co| co.vcvtsi2sd_m64(xmm_n(a), xmm_n(2), *m)));
        }
    }
    // xmm -> gpr conversions
    macro_rules! cvt_gpr {
        ($base:literal, $fx32:ident, $fm32:ident, $fx64:ident, $fm64:ident, $memw:literal) => {
            for &a in &g32 {
                for &b in &xs {
                    cases.push(case(format!("{} {}, {}", $base, R32_NAMES[a], XMM_NAMES[b as usize]), |co| co.$fx32(r32_n(a as u8), xmm_n(b))));
                }
            }
            for &a in &g64 {
                for &b in &xs {
                    cases.push(case(format!("{} {}, {}", $base, R64_NAMES[a], XMM_NAMES[b as usize]), |co| co.$fx64(r64_n(a as u8), xmm_n(b))));
                }
            }
            for (ms, m) in &mems {
                for &a in &g32 {
                    cases.push(case(format!("{} {}, {}{}", $base, R32_NAMES[a], $memw, ms), |co| co.$fm32(r32_n(a as u8), *m)));
                }
                for &a in &g64 {
                    cases.push(case(format!("{} {}, {}{}", $base, R64_NAMES[a], $memw, ms), |co| co.$fm64(r64_n(a as u8), *m)));
                }
            }
        };
    }
    cvt_gpr!("vcvtss2si", vcvtss2si_r32_x, vcvtss2si_r32_m, vcvtss2si_r64_x, vcvtss2si_r64_m, "dword ptr ");
    cvt_gpr!("vcvtsd2si", vcvtsd2si_r32_x, vcvtsd2si_r32_m, vcvtsd2si_r64_x, vcvtsd2si_r64_m, "qword ptr ");
    cvt_gpr!("vcvttss2si", vcvttss2si_r32_x, vcvttss2si_r32_m, vcvttss2si_r64_x, vcvttss2si_r64_m, "dword ptr ");
    cvt_gpr!("vcvttsd2si", vcvttsd2si_r32_x, vcvttsd2si_r32_m, vcvttsd2si_r64_x, vcvttsd2si_r64_m, "qword ptr ");

    // vmovss / vmovsd
    for &(a, b, c) in &[(1u8, 2u8, 3u8), (8, 15, 9)] {
        cases.push(case(format!("vmovss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vmovss_rrr(xmm_n(a), xmm_n(b), xmm_n(c))));
        cases.push(case(format!("vmovsd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vmovsd_rrr(xmm_n(a), xmm_n(b), xmm_n(c))));
        cases.push(case(format!("vmovhlps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vmovhlps(xmm_n(a), xmm_n(b), xmm_n(c))));
        cases.push(case(format!("vmovlhps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vmovlhps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (ms, m) in &mems {
        for &a in &xs {
            cases.push(case(format!("vmovss {}, dword ptr {}", XMM_NAMES[a as usize], ms), |co| co.vmovss_rm(xmm_n(a), *m)));
            cases.push(case(format!("vmovsd {}, qword ptr {}", XMM_NAMES[a as usize], ms), |co| co.vmovsd_rm(xmm_n(a), *m)));
            cases.push(case(format!("vmovss dword ptr {}, {}", ms, XMM_NAMES[a as usize]), |co| co.vmovss_mr(*m, xmm_n(a))));
            cases.push(case(format!("vmovsd qword ptr {}, {}", ms, XMM_NAMES[a as usize]), |co| co.vmovsd_mr(*m, xmm_n(a))));
            cases.push(case(format!("vmovlps {}, xmm2, qword ptr {}", XMM_NAMES[a as usize], ms), |co| co.vmovlps(xmm_n(a), xmm_n(2), *m)));
            cases.push(case(format!("vmovlps qword ptr {}, {}", ms, XMM_NAMES[a as usize]), |co| co.vmovlps_mr(*m, xmm_n(a))));
            cases.push(case(format!("vmovhps {}, xmm2, qword ptr {}", XMM_NAMES[a as usize], ms), |co| co.vmovhps(xmm_n(a), xmm_n(2), *m)));
            cases.push(case(format!("vmovhps qword ptr {}, {}", ms, XMM_NAMES[a as usize]), |co| co.vmovhps_mr(*m, xmm_n(a))));
            cases.push(case(format!("vmovlpd {}, xmm2, qword ptr {}", XMM_NAMES[a as usize], ms), |co| co.vmovlpd(xmm_n(a), xmm_n(2), *m)));
            cases.push(case(format!("vmovlpd qword ptr {}, {}", ms, XMM_NAMES[a as usize]), |co| co.vmovlpd_mr(*m, xmm_n(a))));
            cases.push(case(format!("vmovhpd {}, xmm2, qword ptr {}", XMM_NAMES[a as usize], ms), |co| co.vmovhpd(xmm_n(a), xmm_n(2), *m)));
            cases.push(case(format!("vmovhpd qword ptr {}, {}", ms, XMM_NAMES[a as usize]), |co| co.vmovhpd_mr(*m, xmm_n(a))));
            // generic stores/loads
            cases.push(case(format!("vmovntdq xmmword ptr {}, {}", ms, XMM_NAMES[a as usize]), |co| co.vmovntdq_mr(*m, xmm_n(a))));
            cases.push(case(format!("vmovntdq ymmword ptr {}, {}", ms, YMM_NAMES[a as usize]), |co| co.vmovntdq_mr(*m, ymm_n(a))));
            cases.push(case(format!("vmovntps xmmword ptr {}, {}", ms, XMM_NAMES[a as usize]), |co| co.vmovntps_mr(*m, xmm_n(a))));
            cases.push(case(format!("vmovntps ymmword ptr {}, {}", ms, YMM_NAMES[a as usize]), |co| co.vmovntps_mr(*m, ymm_n(a))));
            cases.push(case(format!("vmovntpd xmmword ptr {}, {}", ms, XMM_NAMES[a as usize]), |co| co.vmovntpd_mr(*m, xmm_n(a))));
            cases.push(case(format!("vmovntpd ymmword ptr {}, {}", ms, YMM_NAMES[a as usize]), |co| co.vmovntpd_mr(*m, ymm_n(a))));
            cases.push(case(format!("vmovntdqa {}, xmmword ptr {}", XMM_NAMES[a as usize], ms), |co| co.vmovntdqa_m(xmm_n(a), *m)));
            cases.push(case(format!("vmovntdqa {}, ymmword ptr {}", YMM_NAMES[a as usize], ms), |co| co.vmovntdqa_m(ymm_n(a), *m)));
        }
    }
    // vmovd / vmovq
    for &g in &g32 {
        for &x in &xs {
            cases.push(case(format!("vmovd {}, {}", XMM_NAMES[x as usize], R32_NAMES[g]), |co| co.vmovd_xmm_r32(xmm_n(x), r32_n(g as u8))));
            cases.push(case(format!("vmovd {}, {}", R32_NAMES[g], XMM_NAMES[x as usize]), |co| co.vmovd_r32_xmm(r32_n(g as u8), xmm_n(x))));
        }
    }
    for &g in &g64 {
        for &x in &xs {
            cases.push(case(format!("vmovq {}, {}", XMM_NAMES[x as usize], R64_NAMES[g]), |co| co.vmovq_xmm_r64(xmm_n(x), r64_n(g as u8))));
            cases.push(case(format!("vmovq {}, {}", R64_NAMES[g], XMM_NAMES[x as usize]), |co| co.vmovq_r64_xmm(r64_n(g as u8), xmm_n(x))));
        }
    }
    for &(a, b) in &[(1u8, 2u8), (8, 15), (9, 0)] {
        cases.push(case(format!("vmovq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vmovq_xmm_xmm(xmm_n(a), xmm_n(b))));
    }
    for (ms, m) in &mems {
        for &a in &xs {
            cases.push(case(format!("vmovd {}, dword ptr {}", XMM_NAMES[a as usize], ms), |co| co.vmovd_xmm_m(xmm_n(a), *m)));
            cases.push(case(format!("vmovd dword ptr {}, {}", ms, XMM_NAMES[a as usize]), |co| co.vmovd_m_xmm(*m, xmm_n(a))));
            cases.push(case(format!("vmovq {}, qword ptr {}", XMM_NAMES[a as usize], ms), |co| co.vmovq_xmm_m(xmm_n(a), *m)));
            cases.push(case(format!("vmovq qword ptr {}, {}", ms, XMM_NAMES[a as usize]), |co| co.vmovq_m_xmm(*m, xmm_n(a))));
        }
    }
    // mask extraction
    for &g in &g32 {
        for &x in &xs {
            cases.push(case(format!("vmovmskps {}, {}", R32_NAMES[g], XMM_NAMES[x as usize]), |co| co.vmovmskps(r32_n(g as u8), xmm_n(x))));
            cases.push(case(format!("vmovmskps {}, {}", R32_NAMES[g], YMM_NAMES[x as usize]), |co| co.vmovmskps(r32_n(g as u8), ymm_n(x))));
            cases.push(case(format!("vmovmskpd {}, {}", R32_NAMES[g], XMM_NAMES[x as usize]), |co| co.vmovmskpd(r32_n(g as u8), xmm_n(x))));
            cases.push(case(format!("vmovmskpd {}, {}", R32_NAMES[g], YMM_NAMES[x as usize]), |co| co.vmovmskpd(r32_n(g as u8), ymm_n(x))));
            cases.push(case(format!("vpmovmskb {}, {}", R32_NAMES[g], XMM_NAMES[x as usize]), |co| co.vpmovmskb(r32_n(g as u8), xmm_n(x))));
            cases.push(case(format!("vpmovmskb {}, {}", R32_NAMES[g], YMM_NAMES[x as usize]), |co| co.vpmovmskb(r32_n(g as u8), ymm_n(x))));
        }
    }

    // element extract/insert
    for &g in &g32 {
        for &x in &xs {
            for imm in [0u8, 1, 7] {
                cases.push(case(format!("vpextrb {}, {}, {}", R32_NAMES[g], XMM_NAMES[x as usize], imm), |co| co.vpextrb_r32_imm(r32_n(g as u8), xmm_n(x), imm)));
                cases.push(case(format!("vpextrw {}, {}, {}", R32_NAMES[g], XMM_NAMES[x as usize], imm), |co| co.vpextrw_r32_imm(r32_n(g as u8), xmm_n(x), imm)));
                cases.push(case(format!("vpextrd {}, {}, {}", R32_NAMES[g], XMM_NAMES[x as usize], imm), |co| co.vpextrd_r32_imm(r32_n(g as u8), xmm_n(x), imm)));
                cases.push(case(format!("vextractps {}, {}, {}", R32_NAMES[g], XMM_NAMES[x as usize], imm), |co| co.vextractps_r32_imm(r32_n(g as u8), xmm_n(x), imm)));
            }
        }
    }
    for &g in &g64 {
        for &x in &xs {
            for imm in [0u8, 1, 7] {
                cases.push(case(format!("vpextrq {}, {}, {}", R64_NAMES[g], XMM_NAMES[x as usize], imm), |co| co.vpextrq_r64_imm(r64_n(g as u8), xmm_n(x), imm)));
            }
        }
    }
    for (ms, m) in &mems {
        for &x in &xs {
            cases.push(case(format!("vpextrb byte ptr {}, {}, 3", ms, XMM_NAMES[x as usize]), |co| co.vpextrb_m_imm(*m, xmm_n(x), 3)));
            cases.push(case(format!("vpextrw word ptr {}, {}, 3", ms, XMM_NAMES[x as usize]), |co| co.vpextrw_m_imm(*m, xmm_n(x), 3)));
            cases.push(case(format!("vpextrd dword ptr {}, {}, 3", ms, XMM_NAMES[x as usize]), |co| co.vpextrd_m_imm(*m, xmm_n(x), 3)));
            cases.push(case(format!("vpextrq qword ptr {}, {}, 3", ms, XMM_NAMES[x as usize]), |co| co.vpextrq_m_imm(*m, xmm_n(x), 3)));
            cases.push(case(format!("vextractps dword ptr {}, {}, 3", ms, XMM_NAMES[x as usize]), |co| co.vextractps_m_imm(*m, xmm_n(x), 3)));
        }
    }
    for &(a, b) in &[(1u8, 2u8), (8, 15), (9, 0)] {
        for &g in &g32 {
            for imm in [0u8, 1, 7] {
                cases.push(case(format!("vpinsrb {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], R32_NAMES[g], imm), |co| co.vpinsrb_r32_imm(xmm_n(a), xmm_n(b), r32_n(g as u8), imm)));
                cases.push(case(format!("vpinsrw {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], R32_NAMES[g], imm), |co| co.vpinsrw_r32_imm(xmm_n(a), xmm_n(b), r32_n(g as u8), imm)));
                cases.push(case(format!("vpinsrd {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], R32_NAMES[g], imm), |co| co.vpinsrd_r32_imm(xmm_n(a), xmm_n(b), r32_n(g as u8), imm)));
            }
        }
        for &g in &g64 {
            for imm in [0u8, 1, 7] {
                cases.push(case(format!("vpinsrq {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], R64_NAMES[g], imm), |co| co.vpinsrq_r64_imm(xmm_n(a), xmm_n(b), r64_n(g as u8), imm)));
            }
        }
    }
    for (ms, m) in &mems {
        for &a in &xs {
            for &b in &xs {
                cases.push(case(format!("vpinsrb {}, {}, byte ptr {}, 3", XMM_NAMES[a as usize], XMM_NAMES[b as usize], ms), |co| co.vpinsrb_m_imm(xmm_n(a), xmm_n(b), *m, 3)));
                cases.push(case(format!("vpinsrw {}, {}, word ptr {}, 3", XMM_NAMES[a as usize], XMM_NAMES[b as usize], ms), |co| co.vpinsrw_m_imm(xmm_n(a), xmm_n(b), *m, 3)));
                cases.push(case(format!("vpinsrd {}, {}, dword ptr {}, 3", XMM_NAMES[a as usize], XMM_NAMES[b as usize], ms), |co| co.vpinsrd_m_imm(xmm_n(a), xmm_n(b), *m, 3)));
                cases.push(case(format!("vpinsrq {}, {}, qword ptr {}, 3", XMM_NAMES[a as usize], XMM_NAMES[b as usize], ms), |co| co.vpinsrq_m_imm(xmm_n(a), xmm_n(b), *m, 3)));
            }
        }
    }

    // AES / PCLMUL
    for &(a, b, c) in &[(1u8, 2u8, 3u8), (8, 15, 9)] {
        for (base, m) in [("vaesenc", 0usize), ("vaesenclast", 0), ("vaesdec", 0), ("vaesdeclast", 0)] {
            let _ = m;
            match base {
                "vaesenc" => cases.push(case(format!("vaesenc {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vaesenc(xmm_n(a), xmm_n(b), xmm_n(c)))),
                "vaesenclast" => cases.push(case(format!("vaesenclast {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vaesenclast(xmm_n(a), xmm_n(b), xmm_n(c)))),
                "vaesdec" => cases.push(case(format!("vaesdec {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vaesdec(xmm_n(a), xmm_n(b), xmm_n(c)))),
                _ => cases.push(case(format!("vaesdeclast {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vaesdeclast(xmm_n(a), xmm_n(b), xmm_n(c)))),
            }
        }
        cases.push(case(format!("vaesimc {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vaesimc(xmm_n(a), xmm_n(b))));
        cases.push(case(format!("vaeskeygenassist {}, {}, 3", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vaeskeygenassist(xmm_n(a), xmm_n(b), 3)));
        cases.push(case(format!("vpclmulqdq {}, {}, {}, 1", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpclmulqdq(xmm_n(a), xmm_n(b), xmm_n(c), 1)));
    }
    for (ms, m) in &mems {
        for &a in &xs {
            cases.push(case(format!("vaesenc {}, xmm2, {}", XMM_NAMES[a as usize], ms), |co| co.vaesenc_m(xmm_n(a), xmm_n(2), *m)));
            cases.push(case(format!("vaesenclast {}, xmm2, {}", XMM_NAMES[a as usize], ms), |co| co.vaesenclast_m(xmm_n(a), xmm_n(2), *m)));
            cases.push(case(format!("vaesdec {}, xmm2, {}", XMM_NAMES[a as usize], ms), |co| co.vaesdec_m(xmm_n(a), xmm_n(2), *m)));
            cases.push(case(format!("vaesdeclast {}, xmm2, {}", XMM_NAMES[a as usize], ms), |co| co.vaesdeclast_m(xmm_n(a), xmm_n(2), *m)));
            cases.push(case(format!("vaesimc {}, {}", XMM_NAMES[a as usize], ms), |co| co.vaesimc_m(xmm_n(a), *m)));
            cases.push(case(format!("vaeskeygenassist {}, {}, 3", XMM_NAMES[a as usize], ms), |co| co.vaeskeygenassist_m(xmm_n(a), *m, 3)));
            cases.push(case(format!("vpclmulqdq {}, xmm2, {}, 1", XMM_NAMES[a as usize], ms), |co| co.vpclmulqdq_m(xmm_n(a), xmm_n(2), *m, 1)));
        }
    }

    // vzeroupper / vzeroall
    cases.push(case("vzeroupper", |co| co.vzeroupper()));
    cases.push(case("vzeroall", |co| co.vzeroall()));

    // mulx
    for &(a, b, cc) in &[(0usize, 3usize, 1usize), (8, 15, 9), (15, 8, 0)] {
        cases.push(case(format!("mulx {}, {}, {}", R32_NAMES[a], R32_NAMES[b], R32_NAMES[cc]), |co| co.mulx(r32_n(a as u8), r32_n(b as u8), r32_n(cc as u8))));
        cases.push(case(format!("mulx {}, {}, {}", R64_NAMES[a], R64_NAMES[b], R64_NAMES[cc]), |co| co.mulx(r64_n(a as u8), r64_n(b as u8), r64_n(cc as u8))));
    }
    for (ms, m) in &mems {
        cases.push(case(format!("mulx r8d, r9d, dword ptr {}", ms), |co| co.mulx_m(r32_n(8), r32_n(9), *m)));
        cases.push(case(format!("mulx r8, r9, qword ptr {}", ms), |co| co.mulx_m(r64_n(8), r64_n(9), *m)));
    }

    verify(&cases);
}
