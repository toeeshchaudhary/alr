mod common;
use common::*;
use tachyon_x86emit::*;

fn ptr(width: u8) -> &'static str {
    match width { 1 => "byte ptr ", 2 => "word ptr ", 4 => "dword ptr ", 8 => "qword ptr ", _ => panic!() }
}

#[test]
fn xchg_and_unary() {
    let mut cases = Vec::new();
    let pairs: [(usize, usize); 8] = [(0,0),(0,1),(1,0),(0,8),(8,0),(3,4),(8,15),(15,8)];
    for &(a,b) in &pairs {
        cases.push(case(format!("xchg {}, {}", R64_NAMES[a], R64_NAMES[b]), |c| c.xchg_rr(r64_n(a as u8), r64_n(b as u8))));
        cases.push(case(format!("xchg {}, {}", R32_NAMES[a], R32_NAMES[b]), |c| c.xchg_rr(r32_n(a as u8), r32_n(b as u8))));
        cases.push(case(format!("xchg {}, {}", R16_NAMES[a], R16_NAMES[b]), |c| c.xchg_rr(r16_n(a as u8), r16_n(b as u8))));
        cases.push(case(format!("xchg {}, {}", R8_NAMES[a], R8_NAMES[b]), |c| c.xchg_rr(r8_n(a as u8), r8_n(b as u8))));
    }
    for (m, mem) in mem_cases() {
        for &ri in &[0usize, 4, 8, 15] {
            cases.push(case(format!("xchg qword ptr {}, {}", m, R64_NAMES[ri]), |c| c.xchg_mr(mem, r64_n(ri as u8))));
            cases.push(case(format!("xchg dword ptr {}, {}", m, R32_NAMES[ri]), |c| c.xchg_mr(mem, r32_n(ri as u8))));
            cases.push(case(format!("xchg word ptr {}, {}", m, R16_NAMES[ri]), |c| c.xchg_mr(mem, r16_n(ri as u8))));
            cases.push(case(format!("xchg byte ptr {}, {}", m, R8_NAMES[ri]), |c| c.xchg_mr(mem, r8_n(ri as u8))));
            cases.push(case(format!("xchg {}, qword ptr {}", R64_NAMES[ri], m), |c| c.xchg_rm(r64_n(ri as u8), mem)));
        }
    }
    macro_rules! unary {
        ($name:literal, $r:ident, $mf:ident) => {
            for &ri in &[0usize, 4, 8, 15] {
                cases.push(case(format!("{} {}", $name, R64_NAMES[ri]), |c| c.$r(r64_n(ri as u8))));
                cases.push(case(format!("{} {}", $name, R32_NAMES[ri]), |c| c.$r(r32_n(ri as u8))));
                cases.push(case(format!("{} {}", $name, R16_NAMES[ri]), |c| c.$r(r16_n(ri as u8))));
                cases.push(case(format!("{} {}", $name, R8_NAMES[ri]), |c| c.$r(r8_n(ri as u8))));
            }
            for (m, mem) in mem_cases() {
                for &(w, p) in &[(8u8,"qword ptr "),(4,"dword ptr "),(2,"word ptr "),(1,"byte ptr ")] {
                    cases.push(case(format!("{} {}{}", $name, p, m), |c| c.$mf(mem, Width::from_bytes(w))));
                }
            }
        };
    }
    // not and neg have _r / _m
    unary!("not", not_r, not_m);
    unary!("neg", neg_r, neg_m);
    unary!("mul", mul_r, mul_m);
    unary!("imul", imul1_r, imul1_m);
    unary!("div", div_r, div_m);
    unary!("idiv", idiv_r, idiv_m);
    // inc/dec names inc_r/inc_m
    for &ri in &[0usize, 4, 8, 15] {
        cases.push(case(format!("inc {}", R64_NAMES[ri]), |c| c.inc_r(r64_n(ri as u8))));
        cases.push(case(format!("inc {}", R32_NAMES[ri]), |c| c.inc_r(r32_n(ri as u8))));
        cases.push(case(format!("inc {}", R16_NAMES[ri]), |c| c.inc_r(r16_n(ri as u8))));
        cases.push(case(format!("inc {}", R8_NAMES[ri]), |c| c.inc_r(r8_n(ri as u8))));
        cases.push(case(format!("dec {}", R64_NAMES[ri]), |c| c.dec_r(r64_n(ri as u8))));
        cases.push(case(format!("dec {}", R32_NAMES[ri]), |c| c.dec_r(r32_n(ri as u8))));
        cases.push(case(format!("dec {}", R16_NAMES[ri]), |c| c.dec_r(r16_n(ri as u8))));
        cases.push(case(format!("dec {}", R8_NAMES[ri]), |c| c.dec_r(r8_n(ri as u8))));
    }
    for (m, mem) in mem_cases() {
        for &(w, p) in &[(8u8,"qword ptr "),(4,"dword ptr "),(2,"word ptr "),(1,"byte ptr ")] {
            cases.push(case(format!("inc {}{}", p, m), |c| c.inc_m(mem, Width::from_bytes(w))));
            cases.push(case(format!("dec {}{}", p, m), |c| c.dec_m(mem, Width::from_bytes(w))));
        }
    }
    verify(&cases);
}

#[test]
fn shifts_all() {
    let mut cases = Vec::new();
    macro_rules! shift_one {
        ($name:literal, $ri:ident, $rcl:ident, $mi:ident, $mcl:ident) => {
            for &ri in &[0usize, 4, 8, 15] {
                for count in [1u8, 3, 63] {
                    cases.push(case(format!("{} {}, {}", $name, R64_NAMES[ri], count), |c| c.$ri(r64_n(ri as u8), count)));
                    cases.push(case(format!("{} {}, {}", $name, R32_NAMES[ri], count), |c| c.$ri(r32_n(ri as u8), count)));
                    cases.push(case(format!("{} {}, {}", $name, R16_NAMES[ri], count), |c| c.$ri(r16_n(ri as u8), count)));
                    cases.push(case(format!("{} {}, {}", $name, R8_NAMES[ri], count), |c| c.$ri(r8_n(ri as u8), count)));
                }
                cases.push(case(format!("{} {}, cl", $name, R64_NAMES[ri]), |c| c.$rcl(r64_n(ri as u8))));
                cases.push(case(format!("{} {}, cl", $name, R32_NAMES[ri]), |c| c.$rcl(r32_n(ri as u8))));
                cases.push(case(format!("{} {}, cl", $name, R16_NAMES[ri]), |c| c.$rcl(r16_n(ri as u8))));
                cases.push(case(format!("{} {}, cl", $name, R8_NAMES[ri]), |c| c.$rcl(r8_n(ri as u8))));
            }
            for (m, mem) in mem_cases() {
                for &(w, p) in &[(8u8,"qword ptr "),(4,"dword ptr "),(2,"word ptr "),(1,"byte ptr ")] {
                    for count in [1u8, 3] {
                        cases.push(case(format!("{} {}{}, {}", $name, p, m, count), |c| c.$mi(mem, Width::from_bytes(w), count)));
                    }
                    cases.push(case(format!("{} {}{}, cl", $name, p, m), |c| c.$mcl(mem, Width::from_bytes(w))));
                }
            }
        };
    }
    shift_one!("rol", rol_ri, rol_rcl, rol_mi, rol_mcl);
    shift_one!("ror", ror_ri, ror_rcl, ror_mi, ror_mcl);
    shift_one!("rcl", rcl_ri, rcl_rcl, rcl_mi, rcl_mcl);
    shift_one!("rcr", rcr_ri, rcr_rcl, rcr_mi, rcr_mcl);
    shift_one!("shl", shl_ri, shl_rcl, shl_mi, shl_mcl);
    shift_one!("shr", shr_ri, shr_rcl, shr_mi, shr_mcl);
    shift_one!("sar", sar_ri, sar_rcl, sar_mi, sar_mcl);

    // shld/shrd
    for &(a,b) in &[(0usize,1usize),(4,5),(8,15),(15,8)] {
        for count in [1u8, 7] {
            cases.push(case(format!("shld {}, {}, {}", R64_NAMES[a], R64_NAMES[b], count), |c| c.shld_rr_ri(r64_n(a as u8), r64_n(b as u8), count)));
            cases.push(case(format!("shld {}, {}, {}", R32_NAMES[a], R32_NAMES[b], count), |c| c.shld_rr_ri(r32_n(a as u8), r32_n(b as u8), count)));
            cases.push(case(format!("shld {}, {}, {}", R16_NAMES[a], R16_NAMES[b], count), |c| c.shld_rr_ri(r16_n(a as u8), r16_n(b as u8), count)));
            cases.push(case(format!("shrd {}, {}, {}", R64_NAMES[a], R64_NAMES[b], count), |c| c.shrd_rr_ri(r64_n(a as u8), r64_n(b as u8), count)));
            cases.push(case(format!("shrd {}, {}, {}", R32_NAMES[a], R32_NAMES[b], count), |c| c.shrd_rr_ri(r32_n(a as u8), r32_n(b as u8), count)));
            cases.push(case(format!("shrd {}, {}, {}", R16_NAMES[a], R16_NAMES[b], count), |c| c.shrd_rr_ri(r16_n(a as u8), r16_n(b as u8), count)));
        }
        cases.push(case(format!("shld {}, {}, cl", R64_NAMES[a], R64_NAMES[b]), |c| c.shld_rr_cl(r64_n(a as u8), r64_n(b as u8))));
        cases.push(case(format!("shld {}, {}, cl", R32_NAMES[a], R32_NAMES[b]), |c| c.shld_rr_cl(r32_n(a as u8), r32_n(b as u8))));
        cases.push(case(format!("shld {}, {}, cl", R16_NAMES[a], R16_NAMES[b]), |c| c.shld_rr_cl(r16_n(a as u8), r16_n(b as u8))));
        cases.push(case(format!("shrd {}, {}, cl", R64_NAMES[a], R64_NAMES[b]), |c| c.shrd_rr_cl(r64_n(a as u8), r64_n(b as u8))));
        cases.push(case(format!("shrd {}, {}, cl", R32_NAMES[a], R32_NAMES[b]), |c| c.shrd_rr_cl(r32_n(a as u8), r32_n(b as u8))));
        cases.push(case(format!("shrd {}, {}, cl", R16_NAMES[a], R16_NAMES[b]), |c| c.shrd_rr_cl(r16_n(a as u8), r16_n(b as u8))));
    }
    // Correct-width memory shld/shrd cases (the loop above reused rbx which
    // creates width mismatches for 32/16-bit variants); add precise ones.
    for (m, mem) in mem_cases() {
        cases.push(case(format!("shld qword ptr {}, rbx, 3", m), |c| c.shld_mr_ri(mem, r64_n(3), 3)));
        cases.push(case(format!("shld dword ptr {}, ebx, 3", m), |c| c.shld_mr_ri(mem, r32_n(3), 3)));
        cases.push(case(format!("shld word ptr {}, bx, 3", m), |c| c.shld_mr_ri(mem, r16_n(3), 3)));
        cases.push(case(format!("shld qword ptr {}, rbx, cl", m), |c| c.shld_mr_cl(mem, r64_n(3))));
        cases.push(case(format!("shld dword ptr {}, ebx, cl", m), |c| c.shld_mr_cl(mem, r32_n(3))));
        cases.push(case(format!("shld word ptr {}, bx, cl", m), |c| c.shld_mr_cl(mem, r16_n(3))));
        cases.push(case(format!("shrd qword ptr {}, rbx, 3", m), |c| c.shrd_mr_ri(mem, r64_n(3), 3)));
        cases.push(case(format!("shrd dword ptr {}, ebx, 3", m), |c| c.shrd_mr_ri(mem, r32_n(3), 3)));
        cases.push(case(format!("shrd word ptr {}, bx, 3", m), |c| c.shrd_mr_ri(mem, r16_n(3), 3)));
        cases.push(case(format!("shrd qword ptr {}, rbx, cl", m), |c| c.shrd_mr_cl(mem, r64_n(3))));
        cases.push(case(format!("shrd dword ptr {}, ebx, cl", m), |c| c.shrd_mr_cl(mem, r32_n(3))));
        cases.push(case(format!("shrd word ptr {}, bx, cl", m), |c| c.shrd_mr_cl(mem, r16_n(3))));
    }
    verify(&cases);
}

#[test]
fn bits_imul_setcmov() {
    let mut cases = Vec::new();
    // bitscan
    for &ri in &[0usize, 4, 8, 15] {
        for &(op, rr, rm) in &[
            ("bsf", 0usize, 1usize), ("bsr", 2, 3), ("lzcnt", 4, 5), ("tzcnt", 6, 7), ("popcnt", 8, 15),
        ] {
            cases.push(case(format!("{} {}, {}", op, R64_NAMES[ri], R64_NAMES[rm]), |c| {
                match op {
                    "bsf" => c.bsf_rr(r64_n(ri as u8), r64_n(rm as u8)),
                    "bsr" => c.bsr_rr(r64_n(ri as u8), r64_n(rm as u8)),
                    "lzcnt" => c.lzcnt_rr(r64_n(ri as u8), r64_n(rm as u8)),
                    "tzcnt" => c.tzcnt_rr(r64_n(ri as u8), r64_n(rm as u8)),
                    "popcnt" => c.popcnt_rr(r64_n(ri as u8), r64_n(rm as u8)),
                    _ => unreachable!(),
                }
            }));
            cases.push(case(format!("{} {}, {}", op, R32_NAMES[ri], R32_NAMES[rm]), |c| {
                match op {
                    "bsf" => c.bsf_rr(r32_n(ri as u8), r32_n(rm as u8)),
                    "bsr" => c.bsr_rr(r32_n(ri as u8), r32_n(rm as u8)),
                    "lzcnt" => c.lzcnt_rr(r32_n(ri as u8), r32_n(rm as u8)),
                    "tzcnt" => c.tzcnt_rr(r32_n(ri as u8), r32_n(rm as u8)),
                    "popcnt" => c.popcnt_rr(r32_n(ri as u8), r32_n(rm as u8)),
                    _ => unreachable!(),
                }
            }));
            cases.push(case(format!("{} {}, {}", op, R16_NAMES[ri], R16_NAMES[rm]), |c| {
                match op {
                    "bsf" => c.bsf_rr(r16_n(ri as u8), r16_n(rm as u8)),
                    "bsr" => c.bsr_rr(r16_n(ri as u8), r16_n(rm as u8)),
                    "lzcnt" => c.lzcnt_rr(r16_n(ri as u8), r16_n(rm as u8)),
                    "tzcnt" => c.tzcnt_rr(r16_n(ri as u8), r16_n(rm as u8)),
                    "popcnt" => c.popcnt_rr(r16_n(ri as u8), r16_n(rm as u8)),
                    _ => unreachable!(),
                }
            }));
        }
        if ri == 0 || ri == 8 || ri == 15 {
            cases.push(case(format!("bswap {}", R32_NAMES[ri]), |c| c.bswap(r32_n(ri as u8))));
            cases.push(case(format!("bswap {}", R64_NAMES[ri]), |c| c.bswap(r64_n(ri as u8))));
        }
    }
    for (m, mem) in mem_cases() {
        for &(op, dst) in &[("bsf", 0usize), ("bsr", 8), ("lzcnt", 1), ("tzcnt", 9), ("popcnt", 2)] {
            cases.push(case(format!("{} {}, qword ptr {}", op, R64_NAMES[dst], m), |c| {
                match op {
                    "bsf" => c.bsf_rm(r64_n(dst as u8), mem),
                    "bsr" => c.bsr_rm(r64_n(dst as u8), mem),
                    "lzcnt" => c.lzcnt_rm(r64_n(dst as u8), mem),
                    "tzcnt" => c.tzcnt_rm(r64_n(dst as u8), mem),
                    "popcnt" => c.popcnt_rm(r64_n(dst as u8), mem),
                    _ => unreachable!(),
                }
            }));
            cases.push(case(format!("{} {}, dword ptr {}", op, R32_NAMES[dst], m), |c| {
                match op {
                    "bsf" => c.bsf_rm(r32_n(dst as u8), mem),
                    "bsr" => c.bsr_rm(r32_n(dst as u8), mem),
                    "lzcnt" => c.lzcnt_rm(r32_n(dst as u8), mem),
                    "tzcnt" => c.tzcnt_rm(r32_n(dst as u8), mem),
                    "popcnt" => c.popcnt_rm(r32_n(dst as u8), mem),
                    _ => unreachable!(),
                }
            }));
            cases.push(case(format!("{} {}, word ptr {}", op, R16_NAMES[dst], m), |c| {
                match op {
                    "bsf" => c.bsf_rm(r16_n(dst as u8), mem),
                    "bsr" => c.bsr_rm(r16_n(dst as u8), mem),
                    "lzcnt" => c.lzcnt_rm(r16_n(dst as u8), mem),
                    "tzcnt" => c.tzcnt_rm(r16_n(dst as u8), mem),
                    "popcnt" => c.popcnt_rm(r16_n(dst as u8), mem),
                    _ => unreachable!(),
                }
            }));
        }
    }
    // imul 2/3 operand
    for &(a, b) in &[(0usize,1usize),(3,4),(5,4),(8,15),(15,8)] {
        cases.push(case(format!("imul {}, {}", R64_NAMES[a], R64_NAMES[b]), |c| c.imul_rr(r64_n(a as u8), r64_n(b as u8))));
        cases.push(case(format!("imul {}, {}", R32_NAMES[a], R32_NAMES[b]), |c| c.imul_rr(r32_n(a as u8), r32_n(b as u8))));
        cases.push(case(format!("imul {}, {}", R16_NAMES[a], R16_NAMES[b]), |c| c.imul_rr(r16_n(a as u8), r16_n(b as u8))));
        for &imm in &[5i64, 1000, -5, 30000] {
            if imm >= i16::MIN as i64 && imm <= i16::MAX as i64 {
                cases.push(case(format!("imul {}, {}, {}", R16_NAMES[a], R16_NAMES[b], imm), |c| c.imul_rr_ri(r16_n(a as u8), r16_n(b as u8), imm)));
            }
            cases.push(case(format!("imul {}, {}, {}", R32_NAMES[a], R32_NAMES[b], imm), |c| c.imul_rr_ri(r32_n(a as u8), r32_n(b as u8), imm)));
            cases.push(case(format!("imul {}, {}, {}", R64_NAMES[a], R64_NAMES[b], imm), |c| c.imul_rr_ri(r64_n(a as u8), r64_n(b as u8), imm)));
        }
    }
    for (m, mem) in mem_cases() {
        for &d in &[0usize, 8] {
            cases.push(case(format!("imul {}, qword ptr {}", R64_NAMES[d], m), |c| c.imul_rm(r64_n(d as u8), mem)));
            cases.push(case(format!("imul {}, dword ptr {}", R32_NAMES[d], m), |c| c.imul_rm(r32_n(d as u8), mem)));
            cases.push(case(format!("imul {}, word ptr {}", R16_NAMES[d], m), |c| c.imul_rm(r16_n(d as u8), mem)));
            cases.push(case(format!("imul {}, qword ptr {}, 1000", R64_NAMES[d], m), |c| c.imul_rm_ri(r64_n(d as u8), mem, 1000)));
            cases.push(case(format!("imul {}, qword ptr {}, 5", R64_NAMES[d], m), |c| c.imul_rm_ri(r64_n(d as u8), mem, 5)));
            cases.push(case(format!("imul {}, dword ptr {}, 1000", R32_NAMES[d], m), |c| c.imul_rm_ri(r32_n(d as u8), mem, 1000)));
            cases.push(case(format!("imul {}, word ptr {}, 5", R16_NAMES[d], m), |c| c.imul_rm_ri(r16_n(d as u8), mem, 5)));
        }
    }
    // setcc / cmovcc, all conditions
    let conds: [(Cond, &str, &str); 16] = [
        (Cond::O, "o", "seto"), (Cond::NO, "no", "setno"),
        (Cond::B, "b", "setb"), (Cond::AE, "ae", "setae"),
        (Cond::E, "e", "sete"), (Cond::NE, "ne", "setne"),
        (Cond::BE, "be", "setbe"), (Cond::A, "a", "seta"),
        (Cond::S, "s", "sets"), (Cond::NS, "ns", "setns"),
        (Cond::P, "p", "setp"), (Cond::NP, "np", "setnp"),
        (Cond::L, "l", "setl"), (Cond::GE, "ge", "setge"),
        (Cond::LE, "le", "setle"), (Cond::G, "g", "setg"),
    ];
    for &(cond, _short, setname) in &conds {
        for &ri in &[0usize, 4, 7, 8, 15] {
            cases.push(case(format!("{} {}", setname, R8_NAMES[ri]), |c| c.setcc(cond, r8_n(ri as u8))));
        }
        for (m, mem) in mem_cases() {
            cases.push(case(format!("{} byte ptr {}", setname, m), |c| c.setcc_m(cond, mem)));
        }
        for &(a,b) in &[(0usize,1usize),(4,5),(8,15),(15,8)] {
            cases.push(case(format!("cmov{} {}, {}", _short, R64_NAMES[a], R64_NAMES[b]), |c| c.cmov_rr(cond, r64_n(a as u8), r64_n(b as u8))));
            cases.push(case(format!("cmov{} {}, {}", _short, R32_NAMES[a], R32_NAMES[b]), |c| c.cmov_rr(cond, r32_n(a as u8), r32_n(b as u8))));
            cases.push(case(format!("cmov{} {}, {}", _short, R16_NAMES[a], R16_NAMES[b]), |c| c.cmov_rr(cond, r16_n(a as u8), r16_n(b as u8))));
            // cmov has no 8-bit form
        }
        for (m, mem) in mem_cases() {
            cases.push(case(format!("cmov{} {}, qword ptr {}", _short, R64_NAMES[0], m), |c| c.cmov_rm(cond, r64_n(0), mem)));
            cases.push(case(format!("cmov{} {}, dword ptr {}", _short, R32_NAMES[8], m), |c| c.cmov_rm(cond, r32_n(8), mem)));
            cases.push(case(format!("cmov{} {}, word ptr {}", _short, R16_NAMES[7], m), |c| c.cmov_rm(cond, r16_n(7), mem)));
        }
    }
    verify(&cases);
}
