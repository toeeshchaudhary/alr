mod common;
use common::*;
use tachyon_x86emit::*;

fn ptr(width: u8) -> &'static str {
    match width { 1 => "byte ptr ", 2 => "word ptr ", 4 => "dword ptr ", 8 => "qword ptr ", _ => panic!() }
}

#[test]
fn mov_all_forms() {
    let mut cases = Vec::new();
    // rr across widths and representative reg pairs (all 16 for 64/32, subset others)
    let pairs: [(usize, usize); 8] = [(0,0),(0,1),(1,0),(3,4),(5,4),(7,6),(8,15),(15,8)];
    for &(a, b) in &pairs {
        cases.push(case(format!("mov {}, {}", R64_NAMES[a], R64_NAMES[b]), |c| {
            c.mov_rr(r64_n(a as u8), r64_n(b as u8));
        }));
        cases.push(case(format!("mov {}, {}", R32_NAMES[a], R32_NAMES[b]), |c| {
            c.mov_rr(r32_n(a as u8), r32_n(b as u8));
        }));
        cases.push(case(format!("mov {}, {}", R16_NAMES[a], R16_NAMES[b]), |c| {
            c.mov_rr(r16_n(a as u8), r16_n(b as u8));
        }));
        cases.push(case(format!("mov {}, {}", R8_NAMES[a], R8_NAMES[b]), |c| {
            c.mov_rr(r8_n(a as u8), r8_n(b as u8));
        }));
    }
    for (m, mem) in mem_cases() {
        for (w, names) in [(8, &R64_NAMES[..]), (4, &R32_NAMES[..]), (2, &R16_NAMES[..]), (1, &R8_NAMES[..])] {
            for &ri in &[0usize, 3, 4, 7, 8, 13, 15] {
                let r = names[ri];
                cases.push(case(format!("mov {}, {} {}", r, ptr(w), m), |c| {
                    match w {
                        8 => c.mov_rm(r64_n(ri as u8), mem),
                        4 => c.mov_rm(r32_n(ri as u8), mem),
                        2 => c.mov_rm(r16_n(ri as u8), mem),
                        1 => c.mov_rm(r8_n(ri as u8), mem),
                        _ => unreachable!(),
                    }
                }));
                cases.push(case(format!("mov {} {}, {}", ptr(w), m, r), |c| {
                    match w {
                        8 => c.mov_mr(mem, r64_n(ri as u8)),
                        4 => c.mov_mr(mem, r32_n(ri as u8)),
                        2 => c.mov_mr(mem, r16_n(ri as u8)),
                        1 => c.mov_mr(mem, r8_n(ri as u8)),
                        _ => unreachable!(),
                    }
                }));
            }
        }
    }
    // mov immediates
    let imms64: [i64; 10] = [0, 1, -1, 0x7f, 0x80, -128, 0x7fffffff, -0x80000000, 0x123456789, -0x123456789];
    for &ri in &[0usize, 3, 4, 7, 8, 15] {
        for &imm in &imms64 {
            // gas chooses sign-extended imm32 when possible, movabs otherwise
            let _ = imm;
            let asm = match ri {
                0 => format!("mov {}, {:#x}", R64_NAMES[ri], imm as u64),
                _ if imm >= i32::MIN as i64 && imm <= i32::MAX as i64 =>
                    format!("mov {}, {}", R64_NAMES[ri], imm),
                _ => format!("mov {}, {:#x}", R64_NAMES[ri], imm as u64),
            };
            cases.push(case(asm, |c| c.mov_ri(r64_n(ri as u8), imm)));
        }
    }
    for &imm in &[0i64, 1, -1, 0x7f, 0x80, -128, 0x12345678, -0x12345678, 0x7fffffff, -0x80000000] {
        for &ri in &[0usize, 3, 8, 15] {
            let asm = if imm >= i32::MIN as i64 && imm <= u32::MAX as i64 {
                format!("mov {}, {}", R32_NAMES[ri], imm as u32)
            } else { format!("mov {}, {}", R32_NAMES[ri], imm as u32) };
            cases.push(case(asm, |c| c.mov_ri(r32_n(ri as u8), imm)));
        }
    }
    for imm in [0u16, 1, 0x7fff, 0x8000, 0xffff] {
        for &ri in &[0usize, 4, 8] {
            cases.push(case(format!("mov {}, {}", R16_NAMES[ri], imm), |c| {
                c.mov_ri(r16_n(ri as u8), imm as i64);
            }));
        }
    }
    for imm in [0u8, 1, 0x7f, 0x80, 0xff] {
        for &ri in &[0usize, 4, 7, 8, 15] {
            cases.push(case(format!("mov {}, {}", R8_NAMES[ri], imm), |c| {
                c.mov_ri(r8_n(ri as u8), imm as i64);
            }));
        }
    }
    // movabs explicit
    for &ri in &[0usize, 8, 15] {
        let imm = 0x123456789abcdef0i64;
        cases.push(case(format!("movabs {}, {:#x}", R64_NAMES[ri], imm), |c| {
            c.movabs_r64(r64_n(ri as u8), imm);
        }));
    }
    // mov [mem], imm
    for (m, mem) in mem_cases() {
        for &(w, imm) in &[(1u8, 0x5ai64), (2, 0x1234), (4, 0x12345678), (8, -100)] {
            cases.push(case(format!("mov {} {}, {}", ptr(w), m, imm), |c| {
                c.mov_mi(mem, Width::from_bytes(w), imm);
            }));
        }
        cases.push(case(format!("mov qword ptr {}, 1", m), |c| {
            c.mov_mi(mem, Width::Q, 1);
        }));
    }
    verify(&cases);
}

#[test]
fn movzx_movsx_lea() {
    let mut cases = Vec::new();
    for &s in &[0usize, 4, 7, 8, 15] {
        for &d in &[0usize, 3, 8, 15] {
            cases.push(case(format!("movzx {}, {}", R32_NAMES[d], R8_NAMES[s]), |c| {
                c.movzx_r32_r8(r32_n(d as u8), r8_n(s as u8));
            }));
            cases.push(case(format!("movzx {}, {}", R64_NAMES[d], R8_NAMES[s]), |c| {
                c.movzx_r64_r8(r64_n(d as u8), r8_n(s as u8));
            }));
            cases.push(case(format!("movzx {}, {}", R32_NAMES[d], R16_NAMES[s]), |c| {
                c.movzx_r32_r16(r32_n(d as u8), r16_n(s as u8));
            }));
            cases.push(case(format!("movzx {}, {}", R64_NAMES[d], R16_NAMES[s]), |c| {
                c.movzx_r64_r16(r64_n(d as u8), r16_n(s as u8));
            }));
            cases.push(case(format!("movsx {}, {}", R32_NAMES[d], R8_NAMES[s]), |c| {
                c.movsx_r32_r8(r32_n(d as u8), r8_n(s as u8));
            }));
            cases.push(case(format!("movsx {}, {}", R64_NAMES[d], R8_NAMES[s]), |c| {
                c.movsx_r64_r8(r64_n(d as u8), r8_n(s as u8));
            }));
            cases.push(case(format!("movsx {}, {}", R32_NAMES[d], R16_NAMES[s]), |c| {
                c.movsx_r32_r16(r32_n(d as u8), r16_n(s as u8));
            }));
            cases.push(case(format!("movsx {}, {}", R64_NAMES[d], R16_NAMES[s]), |c| {
                c.movsx_r64_r16(r64_n(d as u8), r16_n(s as u8));
            }));
            cases.push(case(format!("movsxd {}, {}", R64_NAMES[d], R32_NAMES[s]), |c| {
                c.movsxd_r64_r32(r64_n(d as u8), r32_n(s as u8));
            }));
        }
    }
    for (m, mem) in mem_cases() {
        for &d in &[0usize, 8, 15] {
            cases.push(case(format!("movzx {}, byte ptr {}", R32_NAMES[d], m), |c| c.movzx_r32_m8(r32_n(d as u8), mem)));
            cases.push(case(format!("movzx {}, byte ptr {}", R64_NAMES[d], m), |c| c.movzx_r64_m8(r64_n(d as u8), mem)));
            cases.push(case(format!("movzx {}, word ptr {}", R32_NAMES[d], m), |c| c.movzx_r32_m16(r32_n(d as u8), mem)));
            cases.push(case(format!("movzx {}, word ptr {}", R64_NAMES[d], m), |c| c.movzx_r64_m16(r64_n(d as u8), mem)));
            cases.push(case(format!("movsx {}, byte ptr {}", R32_NAMES[d], m), |c| c.movsx_r32_m8(r32_n(d as u8), mem)));
            cases.push(case(format!("movsx {}, byte ptr {}", R64_NAMES[d], m), |c| c.movsx_r64_m8(r64_n(d as u8), mem)));
            cases.push(case(format!("movsx {}, word ptr {}", R32_NAMES[d], m), |c| c.movsx_r32_m16(r32_n(d as u8), mem)));
            cases.push(case(format!("movsx {}, word ptr {}", R64_NAMES[d], m), |c| c.movsx_r64_m16(r64_n(d as u8), mem)));
            cases.push(case(format!("movsxd {}, dword ptr {}", R64_NAMES[d], m), |c| c.movsxd_r64_m32(r64_n(d as u8), mem)));
            cases.push(case(format!("lea {}, {}", R64_NAMES[d], m), |c| c.lea_r64(r64_n(d as u8), mem)));
            cases.push(case(format!("lea {}, {}", R32_NAMES[d], m), |c| c.lea_r32(r32_n(d as u8), mem)));
        }
    }
    verify(&cases);
}

#[test]
fn alu_all_ops() {
    let mut cases = Vec::new();
    macro_rules! alu_one {
        ($name:literal, $rr:ident, $rm:ident, $mr:ident, $ri:ident, $mi:ident) => {
            let pairs: [(usize, usize); 8] = [(0,0),(0,1),(1,0),(3,4),(5,4),(7,6),(8,15),(15,8)];
            for &(a, b) in &pairs {
                cases.push(case(format!("{} {}, {}", $name, R64_NAMES[a], R64_NAMES[b]), |c| c.$rr(r64_n(a as u8), r64_n(b as u8))));
                cases.push(case(format!("{} {}, {}", $name, R32_NAMES[a], R32_NAMES[b]), |c| c.$rr(r32_n(a as u8), r32_n(b as u8))));
                cases.push(case(format!("{} {}, {}", $name, R16_NAMES[a], R16_NAMES[b]), |c| c.$rr(r16_n(a as u8), r16_n(b as u8))));
                cases.push(case(format!("{} {}, {}", $name, R8_NAMES[a], R8_NAMES[b]), |c| c.$rr(r8_n(a as u8), r8_n(b as u8))));
            }
            for (m, mem) in mem_cases() {
                for &ri in &[0usize, 4, 8, 15] {
                    cases.push(case(format!("{} {}, qword ptr {}", $name, R64_NAMES[ri], m), |c| c.$rm(r64_n(ri as u8), mem)));
                    cases.push(case(format!("{} {}, dword ptr {}", $name, R32_NAMES[ri], m), |c| c.$rm(r32_n(ri as u8), mem)));
                    cases.push(case(format!("{} {}, word ptr {}", $name, R16_NAMES[ri], m), |c| c.$rm(r16_n(ri as u8), mem)));
                    cases.push(case(format!("{} {}, byte ptr {}", $name, R8_NAMES[ri], m), |c| c.$rm(r8_n(ri as u8), mem)));
                    cases.push(case(format!("{} qword ptr {}, {}", $name, m, R64_NAMES[ri]), |c| c.$mr(mem, r64_n(ri as u8))));
                    cases.push(case(format!("{} dword ptr {}, {}", $name, m, R32_NAMES[ri]), |c| c.$mr(mem, r32_n(ri as u8))));
                    cases.push(case(format!("{} word ptr {}, {}", $name, m, R16_NAMES[ri]), |c| c.$mr(mem, r16_n(ri as u8))));
                    cases.push(case(format!("{} byte ptr {}, {}", $name, m, R8_NAMES[ri]), |c| c.$mr(mem, r8_n(ri as u8))));
                }
            }
            // immediates
            for &ri in &[0usize, 1, 3, 4, 8, 15] {
                for &imm in &[0i64, 1, 0x7f, -128, 0x80, 0x7fff, 0x12345678, -0x12345678] {
                    if imm >= i32::MIN as i64 && imm <= i32::MAX as i64 {
                        cases.push(case(format!("{} {}, {}", $name, R64_NAMES[ri], imm), |c| c.$ri(r64_n(ri as u8), imm)));
                    }
                    cases.push(case(format!("{} {}, {}", $name, R32_NAMES[ri], imm as i32), |c| c.$ri(r32_n(ri as u8), imm)));
                    if imm >= i16::MIN as i64 && imm <= i16::MAX as i64 {
                        cases.push(case(format!("{} {}, {}", $name, R16_NAMES[ri], imm), |c| c.$ri(r16_n(ri as u8), imm)));
                    }
                    if imm >= -128 && imm <= 255 {
                        cases.push(case(format!("{} {}, {}", $name, R8_NAMES[ri], imm), |c| c.$ri(r8_n(ri as u8), imm)));
                    }
                }
            }
            for (m, mem) in mem_cases() {
                cases.push(case(format!("{} qword ptr {}, 5", $name, m), |c| c.$mi(mem, Width::Q, 5)));
                cases.push(case(format!("{} qword ptr {}, 1000", $name, m), |c| c.$mi(mem, Width::Q, 1000)));
                cases.push(case(format!("{} dword ptr {}, 5", $name, m), |c| c.$mi(mem, Width::D, 5)));
                cases.push(case(format!("{} word ptr {}, 5", $name, m), |c| c.$mi(mem, Width::W, 5)));
                cases.push(case(format!("{} byte ptr {}, 5", $name, m), |c| c.$mi(mem, Width::B, 5)));
            }
        };
    }
    alu_one!("add", add_rr, add_rm, add_mr, add_ri, add_mi);
    alu_one!("or", or_rr, or_rm, or_mr, or_ri, or_mi);
    alu_one!("adc", adc_rr, adc_rm, adc_mr, adc_ri, adc_mi);
    alu_one!("sbb", sbb_rr, sbb_rm, sbb_mr, sbb_ri, sbb_mi);
    alu_one!("and", and_rr, and_rm, and_mr, and_ri, and_mi);
    alu_one!("sub", sub_rr, sub_rm, sub_mr, sub_ri, sub_mi);
    alu_one!("xor", xor_rr, xor_rm, xor_mr, xor_ri, xor_mi);
    alu_one!("cmp", cmp_rr, cmp_rm, cmp_mr, cmp_ri, cmp_mi);
    verify(&cases);
}

#[test]
fn test_ops() {
    let mut cases = Vec::new();
    for &(a, b) in &[(0usize,0usize),(0,1),(3,4),(7,6),(8,15),(15,8)] {
        cases.push(case(format!("test {}, {}", R64_NAMES[a], R64_NAMES[b]), |c| c.test_rr(r64_n(a as u8), r64_n(b as u8))));
        cases.push(case(format!("test {}, {}", R32_NAMES[a], R32_NAMES[b]), |c| c.test_rr(r32_n(a as u8), r32_n(b as u8))));
        cases.push(case(format!("test {}, {}", R16_NAMES[a], R16_NAMES[b]), |c| c.test_rr(r16_n(a as u8), r16_n(b as u8))));
        cases.push(case(format!("test {}, {}", R8_NAMES[a], R8_NAMES[b]), |c| c.test_rr(r8_n(a as u8), r8_n(b as u8))));
    }
    for (m, mem) in mem_cases() {
        for &ri in &[0usize, 4, 8, 15] {
            cases.push(case(format!("test qword ptr {}, {}", m, R64_NAMES[ri]), |c| c.test_mr(mem, r64_n(ri as u8))));
            cases.push(case(format!("test dword ptr {}, {}", m, R32_NAMES[ri]), |c| c.test_mr(mem, r32_n(ri as u8))));
            cases.push(case(format!("test word ptr {}, {}", m, R16_NAMES[ri]), |c| c.test_mr(mem, r16_n(ri as u8))));
            cases.push(case(format!("test byte ptr {}, {}", m, R8_NAMES[ri]), |c| c.test_mr(mem, r8_n(ri as u8))));
            cases.push(case(format!("test {}, qword ptr {}", R64_NAMES[ri], m), |c| c.test_rm(r64_n(ri as u8), mem)));
            cases.push(case(format!("test {}, dword ptr {}", R32_NAMES[ri], m), |c| c.test_rm(r32_n(ri as u8), mem)));
            cases.push(case(format!("test {}, word ptr {}", R16_NAMES[ri], m), |c| c.test_rm(r16_n(ri as u8), mem)));
            cases.push(case(format!("test {}, byte ptr {}", R8_NAMES[ri], m), |c| c.test_rm(r8_n(ri as u8), mem)));
        }
        cases.push(case(format!("test qword ptr {}, 5", m), |c| c.test_mi(mem, Width::Q, 5)));
        cases.push(case(format!("test qword ptr {}, 1000", m), |c| c.test_mi(mem, Width::Q, 1000)));
        cases.push(case(format!("test dword ptr {}, 1000", m), |c| c.test_mi(mem, Width::D, 1000)));
        cases.push(case(format!("test word ptr {}, 1000", m), |c| c.test_mi(mem, Width::W, 1000)));
        cases.push(case(format!("test byte ptr {}, 5", m), |c| c.test_mi(mem, Width::B, 5)));
    }
    for &ri in &[0usize, 1, 4, 8, 15] {
        for &imm in &[0i64, 1, 0x7f, 0x80, 0x12345678, -1] {
            cases.push(case(format!("test {}, {}", R64_NAMES[ri], imm), |c| c.test_ri(r64_n(ri as u8), imm)));
            cases.push(case(format!("test {}, {}", R32_NAMES[ri], imm), |c| c.test_ri(r32_n(ri as u8), imm)));
            if imm >= i16::MIN as i64 && imm <= i16::MAX as i64 {
                cases.push(case(format!("test {}, {}", R16_NAMES[ri], imm), |c| c.test_ri(r16_n(ri as u8), imm)));
            }
            if imm >= -128 && imm <= 255 {
                cases.push(case(format!("test {}, {}", R8_NAMES[ri], imm), |c| c.test_ri(r8_n(ri as u8), imm)));
            }
        }
    }
    verify(&cases);
}
