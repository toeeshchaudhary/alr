mod common;
use common::*;
use tachyon_x86emit::*;

#[test]
fn buffer_api_and_labels() {
    let mut c = Code::with_capacity(64);
    assert!(c.is_empty());
    assert_eq!(c.len(), 0);
    assert_eq!(c.offset(), 0);
    c.reserve(16);
    c.raw(&[0x90, 0xC3]);
    assert_eq!(c.len(), 2);
    assert_eq!(c.as_slice(), &[0x90, 0xC3]);
    assert_eq!(c.as_mut_slice()[0], 0x90);
    c.as_mut_slice()[0] = 0xCC;
    assert_eq!(c.bytes(), &[0xCC, 0xC3]);

    let l = c.new_label();
    assert_eq!(c.label_offset(l), None);
    c.bind_label(l);
    assert_eq!(c.label_offset(l), Some(2));
    let l2 = c.new_label();
    c.bind_label_at(l2, 0x77);
    assert_eq!(c.label_offset(l2), Some(0x77));

    // unresolved fixups counted
    let l3 = c.new_label();
    let f = c.call_label(l3);
    assert_eq!(c.unresolved_fixups(), 1);
    assert_eq!(c.fixup_count(), 1);
    c.bind_label(l3);
    assert_eq!(c.resolve_fixups(), 1);
    assert_eq!(c.unresolved_fixups(), 0);
    c.patch_fixup(f, 0); // re-patch already-resolved fixup
    assert_eq!(c.fixup_disp_offset(f), 3); // offset 2 + 1 opcode

    // patch_fixup_to_label re-targets
    let l4 = c.new_label();
    c.bind_label_at(l4, 10);
    c.patch_fixup_to_label(f, l4);
    c.link();

    // clear keeps capacity but resets everything
    let cap = c.as_slice().len();
    c.clear();
    assert!(c.is_empty());
    assert_eq!(c.len(), 0);
    assert_eq!(c.offset(), 0);
    assert_eq!(c.fixup_count(), 0);
    assert!(cap >= 2);

    // clear_code keeps labels but resets offsets
    let l5 = c.new_label();
    c.bind_label(l5);
    c.raw(&[0x90]);
    c.clear_code();
    assert_eq!(c.len(), 0);
    assert_eq!(c.label_offset(l5), None);

    // with_vec / into_vec
    let mut c2 = Code::with_vec(vec![0x90]);
    c2.ret();
    assert_eq!(c2.into_vec(), vec![0x90, 0xC3]);

    // with_disp/with_index constructors compile and encode
    let m = Mem::base(R64::RAX).with_disp(8).with_index(R64::RBX, 4);
    let mut c3 = Code::new();
    c3.mov_rm(R64::RCX, m);
    assert_eq!(c3.as_slice(), &[0x48, 0x8B, 0x4C, 0x98, 0x08]);
    let _ = Mem::base_disp(R64::RAX, 1);
    let _ = Mem::base_index(R64::RAX, R64::RCX, 8);
    let _ = Mem::base_index_disp(R64::RAX, R64::RCX, 2, 4);
    let _ = Mem::index(R64::RCX, 4);
    let _ = Mem::rip(4);
    let _ = Mem::abs(0x1000);
}

#[test]
fn raw_control_flow_and_prefix() {
    let mut c = Code::new();
    c.jmp_rel8(0x10);
    c.jmp_rel32(0x1234);
    c.jcc_rel8(Cond::E, -4);
    c.jcc_rel32(Cond::NE, 0x1000);
    c.call_rel32(-16);
    c.lock_prefix();
    c.add_mr(Mem::base(R64::RAX), R64::RBX);
    assert_eq!(
        c.as_slice(),
        &[
            0xEB, 0x10,
            0xE9, 0x34, 0x12, 0x00, 0x00,
            0x74, 0xFC,
            0x0F, 0x85, 0x00, 0x10, 0x00, 0x00,
            0xE8, 0xF0, 0xFF, 0xFF, 0xFF,
            0xF0, 0x48, 0x01, 0x18,
        ]
    );
}

#[test]
fn sse_gpr_moves_remaining() {
    let mut cases = Vec::new();
    for &x in &[0u8, 1, 8, 15] {
        for &g in &[0usize, 4, 7, 8, 15] {
            cases.push(case(format!("movd {}, {}", R32_NAMES[g], XMM_NAMES[x as usize]), |c| {
                c.movd_r32_xmm(r32_n(g as u8), xmm_n(x));
            }));
            cases.push(case(format!("movq {}, {}", R64_NAMES[g], XMM_NAMES[x as usize]), |c| {
                c.movq_r64_xmm(r64_n(g as u8), xmm_n(x));
            }));
        }
    }
    verify(&cases);
}

#[test]
fn mov_imm_extra_edge_cases() {
    let imms: [i64; 6] = [0xffff_ffff, -0x8000_0000, 0x8000_0000, -1, 0, 0x7fff_ffff];
    let mut cases = Vec::new();
    for &ri in &[0usize, 8, 15] {
        for &imm in &imms {
            let asm = if imm >= 0 {
                format!("mov {}, {:#x}", R64_NAMES[ri], imm as u64)
            } else {
                format!("mov {}, {}", R64_NAMES[ri], imm)
            };
            cases.push(case(asm, |c| c.mov_ri(r64_n(ri as u8), imm)));
        }
    }
    verify(&cases);
}

#[test]
fn psadbw_added_and_verified() {
    let mut cases = Vec::new();
    for &(a, b) in &[(1u8, 2u8), (8, 15), (15, 8)] {
        cases.push(case(format!("psadbw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| {
            c.psadbw_rr(xmm_n(a), xmm_n(b));
        }));
        cases.push(case(format!("vpsadbw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[0]), |c| {
            c.vpsadbw(xmm_n(a), xmm_n(b), xmm_n(0));
        }));
        cases.push(case(format!("vpsadbw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[8]), |c| {
            c.vpsadbw(ymm_n(a), ymm_n(b), ymm_n(8));
        }));
    }
    for (ms, m) in &mem_cases() {
        cases.push(case(format!("psadbw xmm8, {}", ms), |c| c.psadbw_rm(xmm_n(8), *m)));
        cases.push(case(format!("vpsadbw ymm9, ymm10, {}", ms), |c| c.vpsadbw_m(ymm_n(9), ymm_n(10), *m)));
    }
    verify(&cases);
}
