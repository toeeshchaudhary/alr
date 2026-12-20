mod common;
use common::*;
use tachyon_x86emit::*;

#[test]
fn push_pop_indirect_misc() {
    let mut cases = Vec::new();
    for ri in [0usize, 1, 4, 5, 8, 15] {
        cases.push(case(format!("push {}", R64_NAMES[ri]), |c| c.push_r64(r64_n(ri as u8))));
        cases.push(case(format!("pop {}", R64_NAMES[ri]), |c| c.pop_r64(r64_n(ri as u8))));
        cases.push(case(format!("jmp {}", R64_NAMES[ri]), |c| c.jmp_r64(r64_n(ri as u8))));
        cases.push(case(format!("call {}", R64_NAMES[ri]), |c| c.call_r64(r64_n(ri as u8))));
    }
    for (m, mem) in mem_cases() {
        cases.push(case(format!("jmp qword ptr {}", m), |c| c.jmp_m64(mem)));
        cases.push(case(format!("call qword ptr {}", m), |c| c.call_m64(mem)));
        cases.push(case(format!("push qword ptr {}", m), |c| c.push_m64(mem)));
        cases.push(case(format!("pop qword ptr {}", m), |c| c.pop_m64(mem)));
    }
    cases.push(case("push 0x7f", |c| c.push_imm8(0x7f)));
    cases.push(case("push -1", |c| c.push_imm8(-1)));
    cases.push(case("push 0x12345678", |c| c.push_imm32(0x12345678)));
    cases.push(case("ret", |c| c.ret()));
    cases.push(case("ret 0x10", |c| c.ret_imm16(0x10)));
    cases.push(case("leave", |c| c.leave()));
    cases.push(case("nop", |c| c.nop()));
    cases.push(case("int3", |c| c.int3()));
    cases.push(case("ud2", |c| c.ud2()));
    cases.push(case("pause", |c| c.pause()));
    cases.push(case("mfence", |c| c.mfence()));
    cases.push(case("lfence", |c| c.lfence()));
    cases.push(case("sfence", |c| c.sfence()));
    verify(&cases);
}

#[test]
fn atomics() {
    let mut cases = Vec::new();
    for (m, mem) in mem_cases() {
        for &ri in &[0usize, 4, 8, 15] {
            cases.push(case(format!("lock add qword ptr {}, {}", m, R64_NAMES[ri]), |c| c.lock_add_mr(mem, r64_n(ri as u8))));
            cases.push(case(format!("lock add dword ptr {}, {}", m, R32_NAMES[ri]), |c| c.lock_add_mr(mem, r32_n(ri as u8))));
            cases.push(case(format!("lock add word ptr {}, {}", m, R16_NAMES[ri]), |c| c.lock_add_mr(mem, r16_n(ri as u8))));
            cases.push(case(format!("lock add byte ptr {}, {}", m, R8_NAMES[ri]), |c| c.lock_add_mr(mem, r8_n(ri as u8))));
            cases.push(case(format!("lock or qword ptr {}, {}", m, R64_NAMES[ri]), |c| c.lock_or_mr(mem, r64_n(ri as u8))));
            cases.push(case(format!("lock adc qword ptr {}, {}", m, R64_NAMES[ri]), |c| c.lock_adc_mr(mem, r64_n(ri as u8))));
            cases.push(case(format!("lock sbb qword ptr {}, {}", m, R64_NAMES[ri]), |c| c.lock_sbb_mr(mem, r64_n(ri as u8))));
            cases.push(case(format!("lock and qword ptr {}, {}", m, R64_NAMES[ri]), |c| c.lock_and_mr(mem, r64_n(ri as u8))));
            cases.push(case(format!("lock sub qword ptr {}, {}", m, R64_NAMES[ri]), |c| c.lock_sub_mr(mem, r64_n(ri as u8))));
            cases.push(case(format!("lock xor qword ptr {}, {}", m, R64_NAMES[ri]), |c| c.lock_xor_mr(mem, r64_n(ri as u8))));
            cases.push(case(format!("xadd qword ptr {}, {}", m, R64_NAMES[ri]), |c| c.xadd_mr(mem, r64_n(ri as u8))));
            cases.push(case(format!("lock xadd qword ptr {}, {}", m, R64_NAMES[ri]), |c| c.lock_xadd_mr(mem, r64_n(ri as u8))));
            cases.push(case(format!("lock xadd dword ptr {}, {}", m, R32_NAMES[ri]), |c| c.lock_xadd_mr(mem, r32_n(ri as u8))));
            cases.push(case(format!("lock xadd word ptr {}, {}", m, R16_NAMES[ri]), |c| c.lock_xadd_mr(mem, r16_n(ri as u8))));
            cases.push(case(format!("lock xadd byte ptr {}, {}", m, R8_NAMES[ri]), |c| c.lock_xadd_mr(mem, r8_n(ri as u8))));
            cases.push(case(format!("cmpxchg qword ptr {}, {}", m, R64_NAMES[ri]), |c| c.cmpxchg_mr(mem, r64_n(ri as u8))));
            cases.push(case(format!("lock cmpxchg qword ptr {}, {}", m, R64_NAMES[ri]), |c| c.lock_cmpxchg_mr(mem, r64_n(ri as u8))));
            cases.push(case(format!("lock cmpxchg dword ptr {}, {}", m, R32_NAMES[ri]), |c| c.lock_cmpxchg_mr(mem, r32_n(ri as u8))));
            cases.push(case(format!("lock cmpxchg word ptr {}, {}", m, R16_NAMES[ri]), |c| c.lock_cmpxchg_mr(mem, r16_n(ri as u8))));
            cases.push(case(format!("lock cmpxchg byte ptr {}, {}", m, R8_NAMES[ri]), |c| c.lock_cmpxchg_mr(mem, r8_n(ri as u8))));
        }
        cases.push(case(format!("cmpxchg8b qword ptr {}", m), |c| c.cmpxchg8b(mem)));
        cases.push(case(format!("lock cmpxchg8b qword ptr {}", m), |c| c.lock_cmpxchg8b(mem)));
        cases.push(case(format!("cmpxchg16b oword ptr {}", m), |c| c.cmpxchg16b(mem)));
        cases.push(case(format!("lock cmpxchg16b oword ptr {}", m), |c| c.lock_cmpxchg16b(mem)));
        for &(w, p) in &[(8u8, "qword ptr "), (4, "dword ptr "), (2, "word ptr "), (1, "byte ptr ")] {
            cases.push(case(format!("lock inc {}{}", p, m), |c| c.lock_inc_m(mem, Width::from_bytes(w))));
            cases.push(case(format!("lock dec {}{}", p, m), |c| c.lock_dec_m(mem, Width::from_bytes(w))));
            cases.push(case(format!("lock neg {}{}", p, m), |c| c.lock_neg_m(mem, Width::from_bytes(w))));
            cases.push(case(format!("lock not {}{}", p, m), |c| c.lock_not_m(mem, Width::from_bytes(w))));
        }
        cases.push(case(format!("lock add qword ptr {}, 5", m), |c| c.lock_add_mi(mem, Width::Q, 5)));
        cases.push(case(format!("lock add qword ptr {}, 1000", m), |c| c.lock_add_mi(mem, Width::Q, 1000)));
    }
    for &(a, b) in &[(0usize, 1usize), (4, 8), (8, 15), (15, 8)] {
        cases.push(case(format!("xadd {}, {}", R64_NAMES[a], R64_NAMES[b]), |c| c.xadd_rr(r64_n(a as u8), r64_n(b as u8))));
        cases.push(case(format!("xadd {}, {}", R32_NAMES[a], R32_NAMES[b]), |c| c.xadd_rr(r32_n(a as u8), r32_n(b as u8))));
        cases.push(case(format!("xadd {}, {}", R16_NAMES[a], R16_NAMES[b]), |c| c.xadd_rr(r16_n(a as u8), r16_n(b as u8))));
        cases.push(case(format!("xadd {}, {}", R8_NAMES[a], R8_NAMES[b]), |c| c.xadd_rr(r8_n(a as u8), r8_n(b as u8))));
        cases.push(case(format!("cmpxchg {}, {}", R64_NAMES[a], R64_NAMES[b]), |c| c.cmpxchg_rr(r64_n(a as u8), r64_n(b as u8))));
        cases.push(case(format!("cmpxchg {}, {}", R32_NAMES[a], R32_NAMES[b]), |c| c.cmpxchg_rr(r32_n(a as u8), r32_n(b as u8))));
        cases.push(case(format!("cmpxchg {}, {}", R16_NAMES[a], R16_NAMES[b]), |c| c.cmpxchg_rr(r16_n(a as u8), r16_n(b as u8))));
        cases.push(case(format!("cmpxchg {}, {}", R8_NAMES[a], R8_NAMES[b]), |c| c.cmpxchg_rr(r8_n(a as u8), r8_n(b as u8))));
    }
    verify(&cases);
}

#[test]
fn jmp_jcc_short_program() {
    // Short jumps: gas auto-relaxes `jmp/jcc label` to rel8 when in range.
    let asm = "\
start:
  jmp L1
  nop
L1:
  je L2
  nop
L2:
  jne start
  jmp short start
  call L3
  nop
L3:
  ret
";
    let expected = gas_binary(asm);
    let mut c = Code::new();
    let start = c.new_label();
    let l1 = c.new_label();
    let l2 = c.new_label();
    let l3 = c.new_label();
    c.bind_label(start);
    c.jmp_label_short(l1);
    c.nop();
    c.bind_label(l1);
    c.jcc_label_short(Cond::E, l2);
    c.nop();
    c.bind_label(l2);
    c.jcc_label_short(Cond::NE, start);
    c.jmp_label_short(start);
    c.call_label(l3);
    c.nop();
    c.bind_label(l3);
    c.ret();
    c.link();
    assert_eq!(c.as_slice(), expected.as_slice(), "ours {} gas {}", common::hex(c.as_slice()), common::hex(&expected));
}

#[test]
fn jmp_jcc_long_program() {
    // Pad > 127 bytes so GNU as keeps near (rel32) encodings.
    let mut c = Code::new();
    let start = c.new_label();
    let far1 = c.new_label();
    let far2 = c.new_label();
    c.bind_label(start);
    c.jmp_label(far1);
    for _ in 0..140 { c.nop(); }
    c.bind_label(far1);
    c.jcc_label(Cond::GE, far2);
    for _ in 0..140 { c.nop(); }
    c.bind_label(far2);
    c.jcc_label(Cond::NE, start);
    c.call_label(far1);
    c.nop();
    c.link();

    let mut asm = String::from("start:\n  jmp far1\n");
    for _ in 0..140 { asm.push_str("  nop\n"); }
    asm.push_str("far1:\n  jge far2\n");
    for _ in 0..140 { asm.push_str("  nop\n"); }
    asm.push_str("far2:\n  jne start\n  call far1\n  nop\n");
    let expected = gas_binary(&asm);
    assert_eq!(c.as_slice(), expected.as_slice(), "ours {} gas {}", common::hex(c.as_slice()), common::hex(&expected));
}

#[test]
fn placeholders_and_patching() {
    // Build: jmp placeholder ; nop ; target: ret
    let mut c = Code::new();
    let jmp_id = c.jmp_placeholder();
    let disp = c.fixup_disp_offset(jmp_id);
    assert_eq!(disp, 1);
    c.nop();
    let target = c.offset();
    c.ret();
    c.patch_fixup(jmp_id, target);
    assert_eq!(c.as_slice(), &[0xE9, 0x01, 0x00, 0x00, 0x00, 0x90, 0xC3]);

    // jcc placeholder + manual rel32 patch via offset
    let mut c2 = Code::new();
    let id = c2.jcc_placeholder(Cond::L);
    c2.nop();
    c2.nop();
    let t = c2.offset();
    c2.ret();
    c2.patch_fixup(id, t);
    assert_eq!(c2.as_slice(), &[0x0F, 0x8C, 0x02, 0x00, 0x00, 0x00, 0x90, 0x90, 0xC3]);

    // call placeholder
    let mut c3 = Code::new();
    let id = c3.call_placeholder();
    c3.nop();
    let t = c3.offset();
    c3.ret();
    c3.patch_fixup(id, t);
    assert_eq!(c3.as_slice(), &[0xE8, 0x01, 0x00, 0x00, 0x00, 0x90, 0xC3]);

    // label-based rel32 with link
    let mut c4 = Code::new();
    let l = c4.new_label();
    let f = c4.jmp_label(l);
    assert_eq!(c4.fixup_disp_offset(f), 1);
    c4.nop();
    c4.bind_label(l);
    c4.ret();
    assert_eq!(c4.link(), 1);
    assert_eq!(c4.as_slice(), &[0xE9, 0x01, 0x00, 0x00, 0x00, 0x90, 0xC3]);
    assert_eq!(c4.unresolved_fixups(), 0);

    // raw rel32 patch
    let mut c5 = Code::new();
    c5.jmp_placeholder();
    c5.nop();
    c5.nop();
    c5.patch_rel32_at(1, 2);
    assert_eq!(c5.as_slice()[1..5], [0xFD, 0xFF, 0xFF, 0xFF]); // target 2, end 5 => -3

    // raw rel8 patch
    let mut c6 = Code::new();
    c6.jmp_rel8(0);
    c6.nop();
    c6.patch_rel8_at(1, 3);
    assert_eq!(c6.as_slice(), &[0xEB, 0x01, 0x90]);

    // rel8 label
    let mut c7 = Code::new();
    let l = c7.new_label();
    c7.jcc_label_short(Cond::E, l);
    c7.nop();
    c7.bind_label(l);
    c7.ret();
    c7.link();
    assert_eq!(c7.as_slice(), &[0x74, 0x01, 0x90, 0xC3]);
}
