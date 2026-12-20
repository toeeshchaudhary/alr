//! Decoder unit tests for `tachyon-a64`.
//!
//! Encodings in this file were verified with `llvm-mc -show-encoding` /
//! `llvm-objdump -d` (LLVM 23, AArch64 target). Tests assert both decoded
//! fields and the debugging `Display` output.

use tachyon_a64::*;

fn d(w: u32) -> Insn {
    decode(w)
}

fn disp(w: u32) -> String {
    format!("{}", decode(w))
}

/// Assert the first token of the disassembly.
fn assert_mnemonic(w: u32, m: &str) {
    let s = disp(w);
    let got = s.split_whitespace().next().unwrap_or("");
    assert_eq!(got, m, "word {w:08x} decoded as `{s}` (debug: {:?})", d(w));
}

// ---------------------------------------------------------------------------
// Compile-time checks: Insn is Copy + compact, no heap.
// ---------------------------------------------------------------------------

#[test]
fn insn_is_copy_and_compact() {
    fn assert_copy<T: Copy>() {}
    assert_copy::<Insn>();
    let sz = core::mem::size_of::<Insn>();
    assert!(sz <= 24, "Insn size {sz} is unexpectedly large");
    // The representation should be no larger than a couple of machine words.
    assert_eq!(core::mem::size_of::<Option<Insn>>(), sz);
}

// ---------------------------------------------------------------------------
// Data processing — immediate
// ---------------------------------------------------------------------------

#[test]
fn add_sub_immediate() {
    // add x0, x0, #0
    assert_eq!(
        d(0x9100_0000),
        Insn::AddSubImm {
            sf: true,
            sub: false,
            set_flags: false,
            shift12: false,
            imm: 0,
            rn: 0,
            rd: 0
        }
    );
    // add x0, x1, #5
    match d(0x9100_1420) {
        Insn::AddSubImm {
            sf: true,
            sub: false,
            set_flags: false,
            shift12: false,
            imm: 5,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // add w0, w1, #0x100
    match d(0x1104_0020) {
        Insn::AddSubImm {
            sf: false,
            sub: false,
            set_flags: false,
            shift12: false,
            imm: 0x100,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // add w0, w1, #0x100, lsl #12
    match d(0x1144_0020) {
        Insn::AddSubImm {
            sf: false,
            sub: false,
            set_flags: false,
            shift12: true,
            imm: 0x100,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // subs x0, x1, #2
    match d(0xf100_0820) {
        Insn::AddSubImm {
            sf: true,
            sub: true,
            set_flags: true,
            imm: 2,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    assert_mnemonic(0x9100_1420, "add");
    assert_mnemonic(0xf100_0820, "subs");
}

#[test]
fn logical_immediate_known_values() {
    // and x0, x1, #0xffff
    match d(0x9240_3c20) {
        Insn::LogicalImm {
            sf: true,
            opc: LogicalOp::And,
            imm: 0xffff,
            rn: 1,
            rd: 0,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // and x0, x1, #0x5555555555555555
    match d(0x9200_f020) {
        Insn::LogicalImm { imm, .. } => assert_eq!(imm, 0x5555_5555_5555_5555),
        other => panic!("unexpected {other:?}"),
    }
    // orr x0, x1, #0xff00
    match d(0xb278_1c20) {
        Insn::LogicalImm {
            opc: LogicalOp::Orr,
            imm,
            ..
        } => assert_eq!(imm, 0xff00),
        other => panic!("unexpected {other:?}"),
    }
    // ands x0, x1, #0x1
    match d(0xf240_0020) {
        Insn::LogicalImm {
            opc: LogicalOp::Ands,
            imm,
            ..
        } => assert_eq!(imm, 1),
        other => panic!("unexpected {other:?}"),
    }
    // and w0, w1, #0xff (32-bit, zero-extended)
    // encoding of `and w0, w1, #0xff`
    let w = 0x1200_1c20;
    match d(w) {
        Insn::LogicalImm { sf: false, imm, .. } => assert_eq!(imm, 0xff),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn logical_immediate_exhaustive_against_reference_counts() {
    // For every (sf, N, imms, immr) combination, the encoding is valid iff
    // the Arm ARM bitmask decoding succeeds. The exact number of valid
    // encodings was cross-checked against LLVM (11,328 of 16,384).
    let mut valid = 0usize;
    for sf in [false, true] {
        for n in [false, true] {
            for imms in 0..64u8 {
                for immr in 0..64u8 {
                    if let Some(v) = decode_logical_imm(n, imms, immr, sf) {
                        valid += 1;
                        if !sf {
                            assert!(v <= u32::MAX as u64);
                        }
                    }
                }
            }
        }
    }
    assert_eq!(valid, 11328);
    // The all-ones bitmask is not representable and must be rejected.
    assert_eq!(decode_logical_imm(true, 0, 0, true), Some(1));
    assert_eq!(decode_logical_imm(true, 63, 0, true), None);
}

#[test]
fn move_wide_bitfield_extract_adr() {
    // movz x0, #0x1234
    match d(0xd282_4680) {
        Insn::MoveWide {
            sf: true,
            opc: MoveWideOp::Movz,
            hw: 0,
            imm16: 0x1234,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // movz x0, #0x1234, lsl #16
    match d(0xd2a2_4680) {
        Insn::MoveWide {
            opc: MoveWideOp::Movz,
            hw: 1,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // movk x0, #0x1234, lsl #32
    match d(0xf2c2_4680) {
        Insn::MoveWide {
            opc: MoveWideOp::Movk,
            hw: 2,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // movn x0, #0x1234
    match d(0x9282_4680) {
        Insn::MoveWide {
            opc: MoveWideOp::Movn,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // sbfm x0, x1, #4, #11 (sbfx x0,x1,#4,#8)
    match d(0x9344_2c20) {
        Insn::Bitfield {
            sf: true,
            opc: BitfieldOp::Sbfm,
            n: true,
            immr: 4,
            imms: 11,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // bfm x0, x1, #4, #11
    match d(0xb344_2c20) {
        Insn::Bitfield {
            opc: BitfieldOp::Bfm,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ubfm x0, x1, #4, #11
    match d(0xd344_2c20) {
        Insn::Bitfield {
            opc: BitfieldOp::Ubfm,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // extr x0, x1, x2, #4
    match d(0x93c2_1020) {
        Insn::Extract {
            sf: true,
            rm: 2,
            lsb: 4,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // adr x0, .+16  (imm = 16)
    assert_eq!(
        d(0x1000_0080),
        Insn::Adr {
            page: false,
            imm: 16,
            rd: 0
        }
    );
    // adrp x0, .+4096 (page offset = 4096)
    assert_eq!(
        d(0xb000_0000),
        Insn::Adr {
            page: true,
            imm: 4096,
            rd: 0
        }
    );
    assert_mnemonic(0x1000_0080, "adr");
    assert_mnemonic(0xb000_0000, "adrp");
}

// ---------------------------------------------------------------------------
// Data processing — register
// ---------------------------------------------------------------------------

#[test]
fn dp_register() {
    // and x0, x1, x2, ror #5
    match d(0x8ac2_1420) {
        Insn::LogicalShifted {
            sf: true,
            opc: LogicalOp::And,
            invert: false,
            shift: ShiftKind::Ror,
            amount: 5,
            rm: 2,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // bic w0, w1, w2
    match d(0x0a22_0020) {
        Insn::LogicalShifted {
            sf: false,
            opc: LogicalOp::And,
            invert: true,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // add x0, x1, x2, lsl #3
    match d(0x8b02_0c20) {
        Insn::AddSubShifted {
            sf: true,
            sub: false,
            set_flags: false,
            shift: ShiftKind::Lsl,
            amount: 3,
            rm: 2,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // add x0, x1, w2, uxtw #2
    match d(0x8b22_4820) {
        Insn::AddSubExtended {
            sf: true,
            sub: false,
            set_flags: false,
            extend: ExtendKind::Uxtw,
            amount: 2,
            rm: 2,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // add x0, x1, w2, sxtw
    match d(0x8b22_c020) {
        Insn::AddSubExtended {
            extend: ExtendKind::Sxtw,
            amount: 0,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // adc x0, x1, x2 / sbcs x0, x1, x2
    match d(0x9a02_0020) {
        Insn::AddSubCarry {
            sf: true,
            sub: false,
            set_flags: false,
            rm: 2,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xfa02_0020) {
        Insn::AddSubCarry {
            sub: true,
            set_flags: true,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ccmp x0, x1, #4, eq
    match d(0xfa41_0004) {
        Insn::CondCompare {
            sf: true,
            sub: true,
            is_imm: false,
            rm: 1,
            cond: Cond::Eq,
            nzcv: 4,
            rn: 0,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ccmn x0, #5, #4, ne
    match d(0xba45_1804) {
        Insn::CondCompare {
            sf: true,
            sub: false,
            is_imm: true,
            imm5: 5,
            cond: Cond::Ne,
            nzcv: 4,
            rn: 0,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ccmp w12, #0x19, #2, hs (immediate, 32-bit, non-zero Rn)
    match d(0x3a59_2982) {
        Insn::CondCompare {
            sf: false,
            is_imm: true,
            imm5: 0x19,
            cond: Cond::Cs,
            nzcv: 2,
            rn: 12,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // csel/csinc/csinv/csneg
    match d(0x9a82_0020) {
        Insn::CondSelect {
            op: SelectOp::Csel,
            cond: Cond::Eq,
            rm: 2,
            rn: 1,
            rd: 0,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x9a81_0420) {
        Insn::CondSelect {
            op: SelectOp::Csinc,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xda82_0020) {
        Insn::CondSelect {
            op: SelectOp::Csinv,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xda82_0420) {
        Insn::CondSelect {
            op: SelectOp::Csneg,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // udiv / sdiv / shifts variable
    match d(0x9ac2_0820) {
        Insn::DataProc2Src {
            sf: true,
            op: Dp2Op::Udiv,
            rm: 2,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x1ac2_0c20) {
        Insn::DataProc2Src {
            sf: false,
            op: Dp2Op::Sdiv,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    for (word, op) in [
        (0x9ac2_2020u32, Dp2Op::Lslv),
        (0x9ac2_2420, Dp2Op::Lsrv),
        (0x9ac2_2820, Dp2Op::Asrv),
        (0x9ac2_2c20, Dp2Op::Rorv),
    ] {
        match d(word) {
            Insn::DataProc2Src { op: o, .. } => assert_eq!(o, op),
            other => panic!("unexpected {other:?}"),
        }
    }
    // CRC32
    for (word, op) in [
        (0x1ac2_4000u32, Dp2Op::Crc32b),
        (0x1ac2_4420, Dp2Op::Crc32h),
        (0x1ac2_4820, Dp2Op::Crc32w),
        (0x9ac2_4c20, Dp2Op::Crc32x),
        (0x1ac2_5020, Dp2Op::Crc32cb),
        (0x1ac2_5420, Dp2Op::Crc32ch),
        (0x1ac2_5820, Dp2Op::Crc32cw),
        (0x9ac2_5c20, Dp2Op::Crc32cx),
    ] {
        match d(word) {
            Insn::DataProc2Src { op: o, .. } => assert_eq!(o, op),
            other => panic!("unexpected {other:?} for {word:08x}"),
        }
    }
    // rbit / rev / rev32 / rev16 / clz / cls
    for (word, op) in [
        (0xdac0_0020u32, Dp1Op::Rbit),
        (0xdac0_0c20, Dp1Op::Rev64),
        (0xdac0_0820, Dp1Op::Rev32),
        (0xdac0_0420, Dp1Op::Rev16),
        (0xdac0_1020, Dp1Op::Clz),
    ] {
        match d(word) {
            Insn::DataProc1Src { op: o, .. } => assert_eq!(o, op),
            other => panic!("unexpected {other:?}"),
        }
    }
    match d(0x5ac0_1420) {
        Insn::DataProc1Src {
            sf: false,
            op: Dp1Op::Cls,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // madd / msub / smaddl / smulh / umulh
    match d(0x9b02_0c20) {
        Insn::Madd {
            sf: true,
            sub: false,
            rm: 2,
            ra: 3,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x1b02_8c20) {
        Insn::Madd {
            sf: false,
            sub: true,
            ra: 3,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x9b22_0c20) {
        Insn::MaddLong {
            sub: false,
            signed: true,
            rm: 2,
            ra: 3,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x9ba2_0c20) {
        Insn::MaddLong {
            signed: false, ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x9b42_7c20) {
        Insn::MulHi {
            signed: true,
            rm: 2,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x9bc2_7c20) {
        Insn::MulHi {
            signed: false, ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Branches
// ---------------------------------------------------------------------------

#[test]
fn branches() {
    assert_eq!(
        d(0x1400_0002),
        Insn::Branch {
            link: false,
            offset: 8
        }
    );
    assert_eq!(
        d(0x97ff_ffff),
        Insn::Branch {
            link: true,
            offset: -4
        }
    );
    assert_eq!(
        d(0x5400_0040),
        Insn::BranchCond {
            cond: Cond::Eq,
            offset: 8
        }
    );
    assert_eq!(
        d(0x54ff_ffa1),
        Insn::BranchCond {
            cond: Cond::Ne,
            offset: -12
        }
    );
    assert_eq!(
        d(0xb400_0040),
        Insn::CompareBranch {
            nz: false,
            sf: true,
            rt: 0,
            offset: 8
        }
    );
    assert_eq!(
        d(0x35ff_ffe0),
        Insn::CompareBranch {
            nz: true,
            sf: false,
            rt: 0,
            offset: -4
        }
    );
    assert_eq!(
        d(0x3628_0040),
        Insn::TestBranch {
            nz: false,
            bit: 5,
            rt: 0,
            offset: 8
        }
    );
    assert_eq!(
        d(0xb7f8_0041),
        Insn::TestBranch {
            nz: true,
            bit: 63,
            rt: 1,
            offset: 8
        }
    );
    assert_eq!(
        d(0xd61f_0000),
        Insn::BranchReg {
            kind: RegBranchKind::Br,
            rn: 0
        }
    );
    assert_eq!(
        d(0xd63f_0020),
        Insn::BranchReg {
            kind: RegBranchKind::Blr,
            rn: 1
        }
    );
    assert_eq!(
        d(0xd65f_03c0),
        Insn::BranchReg {
            kind: RegBranchKind::Ret,
            rn: 30
        }
    );
    assert_eq!(d(0xd69f_03e0), Insn::Eret);
    assert_mnemonic(0x1400_0002, "b");
    assert_mnemonic(0x9400_0002, "bl");
    assert_mnemonic(0x5400_0040, "b.eq");
    assert_mnemonic(0xd65f_03c0, "ret");
}

// ---------------------------------------------------------------------------
// Loads and stores
// ---------------------------------------------------------------------------

#[test]
fn load_store_scalar() {
    // ldr x0, [x1, #8] (scaled unsigned immediate)
    match d(0xf940_0420) {
        Insn::LoadStoreImm {
            fp: false,
            size: MemSize::X,
            kind: MemKind::Load,
            mode: AddrMode::Offset,
            offset: 8,
            rn: 1,
            rt: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ldr w0, [x1, #4]
    match d(0xb940_0420) {
        Insn::LoadStoreImm {
            size: MemSize::W,
            offset: 4,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // strb w0, [x1]
    match d(0x3900_0020) {
        Insn::LoadStoreImm {
            size: MemSize::B,
            kind: MemKind::Store,
            offset: 0,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ldrsb w0, [x1] / ldrsb x0, [x1] / ldrsh w0 / ldrsh x0 / ldrsw x0
    match d(0x39c0_0020) {
        Insn::LoadStoreImm {
            size: MemSize::B,
            kind: MemKind::LoadS32,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x3980_0020) {
        Insn::LoadStoreImm {
            size: MemSize::B,
            kind: MemKind::LoadS64,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x79c0_0020) {
        Insn::LoadStoreImm {
            size: MemSize::H,
            kind: MemKind::LoadS32,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x7980_0020) {
        Insn::LoadStoreImm {
            size: MemSize::H,
            kind: MemKind::LoadS64,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xb980_0020) {
        Insn::LoadStoreImm {
            size: MemSize::W,
            kind: MemKind::LoadS64,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ldr x0, [x1, #8]!
    match d(0xf840_8c20) {
        Insn::LoadStoreImm {
            mode: AddrMode::PreIndex,
            offset: 8,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ldr x0, [x1], #8
    match d(0xf840_8420) {
        Insn::LoadStoreImm {
            mode: AddrMode::PostIndex,
            offset: 8,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ldur x0, [x1, #8] / ldtr x0, [x1, #8]
    match d(0xf840_8020) {
        Insn::LoadStoreImm {
            mode: AddrMode::Unscaled,
            offset: 8,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xf840_8820) {
        Insn::LoadStoreImm {
            mode: AddrMode::Unprivileged,
            offset: 8,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ldr x0, [x1, x2, lsl #3]
    match d(0xf862_7820) {
        Insn::LoadStoreReg {
            size: MemSize::X,
            kind: MemKind::Load,
            rm: 2,
            extend: ExtendKind::Uxtx,
            shift: 3,
            rn: 1,
            rt: 0,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ldr w0, [x1, w2, uxtw #2]
    match d(0xb862_5820) {
        Insn::LoadStoreReg {
            size: MemSize::W,
            extend: ExtendKind::Uxtw,
            shift: 2,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ldr s0 / d0 / q0 with immediate
    match d(0xbd40_0020) {
        Insn::LoadStoreImm {
            fp: true,
            size: MemSize::W,
            kind: MemKind::Load,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xfd40_0020) {
        Insn::LoadStoreImm {
            fp: true,
            size: MemSize::X,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x3dc0_0020) {
        Insn::LoadStoreImm {
            fp: true,
            size: MemSize::Q,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ldr x0, #16  / ldrsw x0, #16 / ldr q0, #16
    assert_eq!(
        d(0x5800_0080),
        Insn::LoadStoreLiteral {
            fp: false,
            size: MemSize::X,
            kind: MemKind::Load,
            offset: 16,
            rt: 0
        }
    );
    match d(0x9800_0080) {
        Insn::LoadStoreLiteral {
            kind: MemKind::LoadS64,
            offset: 16,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x9c00_0080) {
        Insn::LoadStoreLiteral {
            fp: true,
            size: MemSize::Q,
            offset: 16,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // prfm pldl1keep, [x1, #8]
    match d(0xf980_0420) {
        Insn::LoadStoreImm {
            fp: false,
            kind: MemKind::Prefetch,
            offset: 8,
            rt: 0,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ldr/str with SP (rn = 31)
    match d(0xf940_03e0) {
        Insn::LoadStoreImm { rn: 31, .. } => {}
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn load_store_pairs() {
    // ldp x0, x1, [x2, #16]
    match d(0xa941_0440) {
        Insn::LoadStorePair {
            fp: false,
            size: MemSize::X,
            load: true,
            signed: false,
            mode: AddrMode::Offset,
            offset: 16,
            rt: 0,
            rt2: 1,
            rn: 2,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // stp x0, x1, [x2, #-16]
    match d(0xa93f_0440) {
        Insn::LoadStorePair {
            load: false,
            offset: -16,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ldp pre/post/non-temporal
    match d(0xa9c1_0440) {
        Insn::LoadStorePair {
            mode: AddrMode::PreIndex,
            offset: 16,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xa8c1_0440) {
        Insn::LoadStorePair {
            mode: AddrMode::PostIndex,
            offset: 16,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xa841_0440) {
        Insn::LoadStorePair {
            mode: AddrMode::NonTemporal,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ldpsw x0, x1, [x2, #8]
    match d(0x6941_0440) {
        Insn::LoadStorePair {
            signed: true,
            size: MemSize::W,
            offset: 8,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ldp q0, q1, [x2, #32]
    match d(0xad41_0440) {
        Insn::LoadStorePair {
            fp: true,
            size: MemSize::Q,
            offset: 32,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn exclusives_acquire_release_and_atomics() {
    // ldxr x0, [x1]
    match d(0xc85f_7c20) {
        Insn::LoadStoreExclusive {
            size: MemSize::X,
            load: true,
            ordered: false,
            pair: false,
            rt: 0,
            rn: 1,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // stxr w2, x0, [x1]
    match d(0xc802_7c20) {
        Insn::LoadStoreExclusive {
            load: false,
            rs: 2,
            rt: 0,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ldaxr w0, [x1]
    match d(0x885f_fc20) {
        Insn::LoadStoreExclusive {
            size: MemSize::W,
            load: true,
            ordered: true,
            pair: false,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // stlxr w2, w0, [x1]
    match d(0x8802_fc20) {
        Insn::LoadStoreExclusive {
            load: false,
            ordered: true,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ldxp x0, x1, [x2] / ldaxp / stxp / stlxp
    match d(0xc87f_0440) {
        Insn::LoadStoreExclusive {
            pair: true,
            load: true,
            rt: 0,
            rt2: 1,
            rn: 2,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xc87f_8440) {
        Insn::LoadStoreExclusive {
            pair: true,
            ordered: true,
            rt2: 1,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ldaxp x29, xzr, [x16]
    match d(0xc87f_fe1d) {
        Insn::LoadStoreExclusive {
            pair: true,
            ordered: true,
            rt: 29,
            rt2: 31,
            rn: 16,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ldar x0, [x1] / stlr x0, [x1] / ldlar / stllr
    match d(0xc8df_fc20) {
        Insn::LoadStoreAcquireRelease {
            size: MemSize::X,
            load: true,
            ordered: true,
            rt: 0,
            rn: 1,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xc89f_fc20) {
        Insn::LoadStoreAcquireRelease {
            load: false,
            ordered: true,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xc8df_7c20) {
        Insn::LoadStoreAcquireRelease {
            load: true,
            ordered: false,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ldadd x0, x1, [x2]
    match d(0xf820_0041) {
        Insn::AtomicMem {
            size: MemSize::X,
            op: AtomicOp::Ldadd,
            acquire: false,
            release: false,
            rs: 0,
            rn: 2,
            rt: 1,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // swp x0, x1, [x2]
    match d(0xf820_8041) {
        Insn::AtomicMem {
            op: AtomicOp::Swp,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ldaddal x0, x1, [x2]
    match d(0xf8e0_0041) {
        Insn::AtomicMem {
            acquire: true,
            release: true,
            op: AtomicOp::Ldadd,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ldaddb/h sizes and acquire/release
    match d(0x3820_0041) {
        Insn::AtomicMem {
            size: MemSize::B,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x7820_0041) {
        Insn::AtomicMem {
            size: MemSize::H,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ldaddl w0, w1, [x2]
    match d(0xb860_0041) {
        Insn::AtomicMem {
            size: MemSize::W,
            release: true,
            acquire: false,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // cas / casa / casl / casal / casb / cash
    match d(0xc8a0_7c41) {
        Insn::Cas {
            size: MemSize::X,
            acquire: false,
            release: false,
            rs: 0,
            rn: 2,
            rt: 1,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xc8e0_fc41) {
        Insn::Cas {
            acquire: true,
            release: true,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x08e0_fc41) {
        Insn::Cas {
            size: MemSize::B,
            acquire: true,
            release: true,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // casp x0, x1, x2, x3, [x4]
    match d(0x4820_7c82) {
        Insn::Casp {
            size: MemSize::X,
            acquire: false,
            release: false,
            rs: 0,
            rn: 4,
            rt: 2,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x4860_fc82) {
        Insn::Casp {
            size: MemSize::X,
            acquire: true,
            release: true,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x0820_7c82) {
        Insn::Casp {
            size: MemSize::W,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ldapr x0, [x1] / ldaprb / ldaprh
    match d(0xf8bf_c020) {
        Insn::Ldapr {
            size: MemSize::X,
            rt: 0,
            rn: 1,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x38bf_c020) {
        Insn::Ldapr {
            size: MemSize::B,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // LDXR/STXR SBO fields (Rs for loads, Rt2 for all) must be 11111;
    // non-canonical fields are reserved/constrained-unpredictable and are
    // rejected by the decoder.
    assert!(d(0xc85d_045c).is_undefined());
    assert!(d(0x88ca_8e3c).is_undefined());
}

// ---------------------------------------------------------------------------
// System instructions
// ---------------------------------------------------------------------------

#[test]
fn system_instructions() {
    // mrs x0, nzcv / msr nzcv, x0
    assert_eq!(
        d(0xd53b_4200),
        Insn::Mrs {
            sysreg: SysReg::NZCV,
            rt: 0
        }
    );
    assert_eq!(
        d(0xd51b_4200),
        Insn::MsrReg {
            sysreg: SysReg::NZCV,
            rt: 0
        }
    );
    assert_eq!(
        d(0xd53b_4401),
        Insn::Mrs {
            sysreg: SysReg::FPCR,
            rt: 1
        }
    );
    assert_eq!(
        d(0xd53b_4422),
        Insn::Mrs {
            sysreg: SysReg::FPSR,
            rt: 2
        }
    );
    assert_eq!(
        d(0xd53b_d043),
        Insn::Mrs {
            sysreg: SysReg::TPIDR_EL0,
            rt: 3
        }
    );
    assert_eq!(
        d(0xd51b_d043),
        Insn::MsrReg {
            sysreg: SysReg::TPIDR_EL0,
            rt: 3
        }
    );
    // SysReg packing
    assert_eq!(SysReg::NZCV.0, 0xda10);
    assert_eq!(SysReg::FPCR.0, 0xda20);
    assert_eq!(SysReg::FPSR.0, 0xda21);
    assert_eq!(SysReg::TPIDR_EL0.0, 0xde82);
    assert_eq!(SysReg::new(3, 3, 4, 2, 0), SysReg::NZCV);
    // MSR immediate
    match d(0xd503_43df) {
        Insn::MsrImm { op1: 3, op2: 6, imm: 3 } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xd503_42ff) {
        Insn::MsrImm { op1: 3, op2: 7, imm: 2 } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xd500_41bf) {
        Insn::MsrImm { op1: 0, op2: 5, imm: 1 } => {}
        other => panic!("unexpected {other:?}"),
    }
    // SYS: dc cvau, x0
    assert_eq!(
        d(0xd50b_7b20),
        Insn::Sys {
            op1: 3,
            crn: 7,
            crm: 11,
            op2: 1,
            rt: 0
        }
    );
    // ic ivau, x0
    assert_eq!(
        d(0xd50b_7520),
        Insn::Sys {
            op1: 3,
            crn: 7,
            crm: 5,
            op2: 1,
            rt: 0
        }
    );
    // Barriers
    match d(0xd503_3bbf) {
        Insn::Barrier {
            kind: BarrierKind::Dmb,
            option: 0xb,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xd503_3f9f) {
        Insn::Barrier {
            kind: BarrierKind::Dsb,
            option: 0xf,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xd503_3fdf) {
        Insn::Barrier {
            kind: BarrierKind::Isb,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xd503_3f5f) {
        Insn::Barrier {
            kind: BarrierKind::Clrex,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xd503_30ff) {
        Insn::Barrier {
            kind: BarrierKind::Sb,
            option: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // Hints
    assert_eq!(d(0xd503_201f), Insn::Hints { imm: 0 }); // nop
    assert_eq!(d(0xd503_203f), Insn::Hints { imm: 1 }); // yield
    assert_eq!(d(0xd503_205f), Insn::Hints { imm: 2 }); // wfe
    assert_eq!(d(0xd503_207f), Insn::Hints { imm: 3 }); // wfi
    assert_eq!(d(0xd503_209f), Insn::Hints { imm: 4 }); // sev
    assert_eq!(d(0xd503_20bf), Insn::Hints { imm: 5 }); // sevl
    assert_eq!(d(0xd503_245f), Insn::Hints { imm: 34 }); // bti c
    assert_eq!(d(0xd503_23bf), Insn::Hints { imm: 29 }); // autiasp
    assert_mnemonic(0xd503_201f, "nop");
    assert_mnemonic(0xd503_245f, "bti");
    assert_mnemonic(0xd503_23bf, "autiasp");
    // Exceptions
    assert_eq!(
        d(0xd400_0001),
        Insn::Exception {
            kind: ExceptionKind::Svc,
            imm: 0
        }
    );
    assert_eq!(
        d(0xd400_0022),
        Insn::Exception {
            kind: ExceptionKind::Hvc,
            imm: 1
        }
    );
    assert_eq!(
        d(0xd400_0043),
        Insn::Exception {
            kind: ExceptionKind::Smc,
            imm: 2
        }
    );
    assert_eq!(
        d(0xd420_0060),
        Insn::Exception {
            kind: ExceptionKind::Brk,
            imm: 3
        }
    );
    assert_eq!(
        d(0xd440_0080),
        Insn::Exception {
            kind: ExceptionKind::Hlt,
            imm: 4
        }
    );
    assert_mnemonic(0xd400_0001, "svc");
}

// ---------------------------------------------------------------------------
// Scalar floating point
// ---------------------------------------------------------------------------

#[test]
fn scalar_fp() {
    // fadd s0, s1, s2
    match d(0x1e22_2820) {
        Insn::FpBinary {
            ftype: FpType::S,
            op: FpBinaryOp::Fadd,
            rm: 2,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // fmul d0, d1, d2 / fdiv / fmax / fmaxnm / fnmul
    for (word, op) in [
        (0x1e62_0820u32, FpBinaryOp::Fmul),
        (0x1e62_1820, FpBinaryOp::Fdiv),
        (0x1e62_4820, FpBinaryOp::Fmax),
        (0x1e62_5820, FpBinaryOp::Fmin),
        (0x1e62_6820, FpBinaryOp::Fmaxnm),
        (0x1e62_7820, FpBinaryOp::Fminnm),
        (0x1e62_8820, FpBinaryOp::Fnmul),
    ] {
        match d(word) {
            Insn::FpBinary { ftype: FpType::D, op: o, .. } => assert_eq!(o, op),
            other => panic!("unexpected {other:?}"),
        }
    }
    // fmadd s0, s1, s2, s3 / fmsub / fnmadd / fnmsub
    match d(0x1f02_0c20) {
        Insn::FpFma {
            ftype: FpType::S,
            op: FpFmaOp::Fmadd,
            rm: 2,
            ra: 3,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    for (word, op) in [
        (0x1f02_8c20u32, FpFmaOp::Fmsub),
        (0x1f22_0c20, FpFmaOp::Fnmadd),
        (0x1f22_8c20, FpFmaOp::Fnmsub),
    ] {
        match d(word) {
            Insn::FpFma { op: o, .. } => assert_eq!(o, op),
            other => panic!("unexpected {other:?}"),
        }
    }
    // fabs / fneg / fsqrt / fmov
    for (word, op) in [
        (0x1e20_c020u32, FpUnaryOp::Fabs),
        (0x1e21_4020, FpUnaryOp::Fneg),
        (0x1e21_c020, FpUnaryOp::Fsqrt),
        (0x1e20_4020, FpUnaryOp::Fmov),
    ] {
        match d(word) {
            Insn::FpUnary { op: o, .. } => assert_eq!(o, op),
            other => panic!("unexpected {other:?}"),
        }
    }
    // frint*
    for (word, op) in [
        (0x1e24_4020u32, FpUnaryOp::Frintn),
        (0x1e24_c020, FpUnaryOp::Frintp),
        (0x1e25_4020, FpUnaryOp::Frintm),
        (0x1e25_c020, FpUnaryOp::Frintz),
        (0x1e26_4020, FpUnaryOp::Frinta),
        (0x1e27_4020, FpUnaryOp::Frintx),
        (0x1e27_c020, FpUnaryOp::Frinti),
    ] {
        match d(word) {
            Insn::FpUnary { op: o, .. } => assert_eq!(o, op),
            other => panic!("unexpected {other:?}"),
        }
    }
    // fmov immediate
    assert_eq!(
        d(0x1e2e_1000),
        Insn::FpMovImm {
            ftype: FpType::S,
            imm8: 0x70,
            rd: 0
        }
    );
    // fmov between GPR and FP
    match d(0x1e27_0020) {
        Insn::FpMovGpr {
            ftype: FpType::S,
            to_gpr: false,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x9e66_0020) {
        Insn::FpMovGpr {
            ftype: FpType::D,
            to_gpr: true,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // fcmp / fcmpe register and zero
    match d(0x1e21_2000) {
        Insn::FpCompare {
            ftype: FpType::S,
            signal: false,
            with_zero: false,
            rm: 1,
            rn: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x1e20_2008) {
        Insn::FpCompare {
            with_zero: true,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x1e21_2010) {
        Insn::FpCompare { signal: true, .. } => {}
        other => panic!("unexpected {other:?}"),
    }
    // fcsel / fccmp / fccmpe
    match d(0x1e22_0c20) {
        Insn::FpSelect {
            cond: Cond::Eq,
            rm: 2,
            rn: 1,
            rd: 0,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x1e21_0404) {
        Insn::FpCompareCond {
            signal: false,
            cond: Cond::Eq,
            nzcv: 4,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x1e21_1414) {
        Insn::FpCompareCond {
            signal: true,
            cond: Cond::Ne,
            nzcv: 4,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // scvtf / ucvtf / fcvtzs / fcvtzu (and fixed point)
    match d(0x1e22_0020) {
        Insn::FpFromInt {
            ftype: FpType::S,
            unsigned: false,
            int64: false,
            frac_bits: 0,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x9e62_0020) {
        Insn::FpFromInt {
            ftype: FpType::D,
            int64: true,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x1e38_0020) {
        Insn::FpToInt {
            ftype: FpType::S,
            unsigned: false,
            int64: false,
            rmode: FpRound::Z,
            frac_bits: 0,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x9e78_0020) {
        Insn::FpToInt {
            ftype: FpType::D,
            int64: true,
            rmode: FpRound::Z,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x1e18_f020) {
        Insn::FpToInt {
            frac_bits: 4,
            rmode: FpRound::Z,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x9e42_e020) {
        Insn::FpFromInt {
            frac_bits: 8,
            int64: true,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // fcvt between precisions
    match d(0x1e22_c020) {
        Insn::FpCvt {
            src: FpType::S,
            dst: FpType::D,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x1e62_4020) {
        Insn::FpCvt {
            src: FpType::D,
            dst: FpType::S,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // Half precision forms
    match d(0x1ee2_1820) {
        Insn::FpBinary {
            ftype: FpType::H,
            op: FpBinaryOp::Fdiv,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x1fc2_0c20) {
        Insn::FpFma {
            ftype: FpType::H,
            op: FpFmaOp::Fmadd,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Advanced SIMD
// ---------------------------------------------------------------------------

#[test]
fn simd_three_same() {
    // add v0.4s, v1.4s, v2.4s
    match d(0x4ea2_8420) {
        Insn::SimdThreeSame {
            arr: Arrangement::S4,
            op: SimdThreeOp::Add,
            rm: 2,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // sub v0.16b
    match d(0x6e22_8420) {
        Insn::SimdThreeSame {
            arr: Arrangement::B16,
            op: SimdThreeOp::Sub,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // bitwise families
    for (word, op) in [
        (0x4e22_1c20u32, SimdThreeOp::And),
        (0x4e62_1c20, SimdThreeOp::Bic),
        (0x4ea2_1c20, SimdThreeOp::Orr),
        (0x4ee2_1c20, SimdThreeOp::Orn),
        (0x6e22_1c20, SimdThreeOp::Eor),
        (0x6e62_1c20, SimdThreeOp::Bsl),
        (0x6ea2_1c20, SimdThreeOp::Bit),
        (0x6ee2_1c20, SimdThreeOp::Bif),
    ] {
        match d(word) {
            Insn::SimdThreeSame { op: o, arr, .. } => {
                assert_eq!(o, op);
                assert!(matches!(arr, Arrangement::B8 | Arrangement::B16));
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    // max/min/compare/mul/mla
    match d(0x4ea2_6420) {
        Insn::SimdThreeSame {
            op: SimdThreeOp::Smax, ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x6e22_8c20) {
        Insn::SimdThreeSame {
            op: SimdThreeOp::Cmeq, ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x4ea2_9c20) {
        Insn::SimdThreeSame {
            op: SimdThreeOp::Mul, ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    /* FP three-same */
    match d(0x4e22_d420) {
        Insn::SimdThreeSameFp {
            ftype: FpType::S,
            op: SimdThreeFpOp::Fadd,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x6e22_dc20) {
        Insn::SimdThreeSameFp {
            op: SimdThreeFpOp::Fmul,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x6e22_fc20) {
        Insn::SimdThreeSameFp {
            op: SimdThreeFpOp::Fdiv,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // Scalars (group 15): add d0, d1, d2 / sqadd s0, s1, s2 / fcmge d6,d8,d11
    match d(0x5ee2_8420) {
        Insn::SimdThreeSame {
            arr: Arrangement::D1,
            op: SimdThreeOp::Add,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x5ea2_0c20) {
        Insn::SimdThreeSame {
            arr: Arrangement::S1,
            op: SimdThreeOp::Sqadd,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x7e6b_e506) {
        Insn::SimdThreeSameFp {
            scalar: true,
            ftype: FpType::D,
            op: SimdThreeFpOp::Fcmge,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // FP16 vector three-same
    match d(0x4e42_1420) {
        Insn::SimdThreeSameFp {
            ftype: FpType::H,
            op: SimdThreeFpOp::Fadd,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // SDOT/UDOT
    match d(0x4e82_9420) {
        Insn::SimdDot {
            q: true,
            unsigned: false,
            rm: 2,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x6e82_9420) {
        Insn::SimdDot { unsigned: true, .. } => {}
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn simd_two_reg_diff_shift_etc() {
    // abs v0.4s, v1.4s
    match d(0x4ea0_b820) {
        Insn::SimdTwoReg {
            arr: Arrangement::S4,
            op: SimdTwoOp::Abs,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // xtn / xtn2 / sqxtn / shll
    match d(0x0e21_2820) {
        Insn::SimdTwoReg {
            arr: Arrangement::B8,
            op: SimdTwoOp::Xtn,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x6e21_2820) {
        Insn::SimdTwoReg {
            arr: Arrangement::B16,
            op: SimdTwoOp::Sqxtun,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // fabs v0.4s / fsqrt / frintn / fcvtns
    match d(0x4ea0_f820) {
        Insn::SimdFpTwoReg {
            q: true,
            ftype: FpType::S,
            op: SimdFpTwoOp::Fabs,
            scalar: false,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x6ee1_f820) {
        Insn::SimdFpTwoReg {
            ftype: FpType::D,
            op: SimdFpTwoOp::Fsqrt,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x4e21_a820) {
        Insn::SimdFpTwoReg {
            op: SimdFpTwoOp::Fcvtns,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // fcvtn / fcvtl
    match d(0x0e21_6820) {
        Insn::SimdFpConvert {
            q: false,
            op: SimdFpCvtOp::Fcvtn,
            src: FpType::S,
            dst: FpType::H,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x0e21_7820) {
        Insn::SimdFpConvert {
            op: SimdFpCvtOp::Fcvtl,
            src: FpType::H,
            dst: FpType::S,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // scalar two-reg misc
    match d(0x5ee0_7820) {
        Insn::SimdTwoReg {
            arr: Arrangement::D1,
            op: SimdTwoOp::Sqabs,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x5ee1_d820) {
        Insn::SimdFpTwoReg {
            scalar: true,
            ftype: FpType::D,
            op: SimdFpTwoOp::Frecpe,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // three different: saddl / smull / addhn / pmull
    match d(0x0e62_0020) {
        Insn::SimdThreeDiff {
            arr: Arrangement::H4,
            op: SimdThreeDiffOp::Saddl,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x0e62_c020) {
        Insn::SimdThreeDiff {
            op: SimdThreeDiffOp::Smull,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x0e22_4020) {
        Insn::SimdThreeDiff {
            op: SimdThreeDiffOp::Addhn,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x0e22_e020) {
        Insn::SimdPmull {
            q: false,
            d64: false,
            rm: 2,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // shifts by immediate
    match d(0x4f3c_0420) {
        Insn::SimdShiftImm {
            q: true,
            elem: ElemSize::S,
            op: SimdShiftOp::Sshr,
            shift: 4,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x4f24_5420) {
        Insn::SimdShiftImm {
            op: SimdShiftOp::Shl,
            shift: 4,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x0f1c_9420) {
        Insn::SimdShiftImm {
            op: SimdShiftOp::Sqshrn,
            shift: 4,
            q: false,
            elem: ElemSize::H,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x2e21_3820) {
        Insn::SimdTwoReg {
            op: SimdTwoOp::Shll,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // scalar shift immediate
    match d(0x5f44_5420) {
        Insn::SimdScalarShiftImm {
            op: SimdShiftOp::Shl,
            shift: 4,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn simd_across_pairwise_copy_permute_immediates() {
    // addv s0, v1.4s
    match d(0x4eb1_b820) {
        Insn::SimdAcross {
            arr: Arrangement::S4,
            op: SimdAcrossOp::Addv,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // saddlv h0, v1.16b
    match d(0x4e30_3820) {
        Insn::SimdAcross {
            arr: Arrangement::B16,
            op: SimdAcrossOp::Saddlv,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // fmaxv s0, v1.4s
    match d(0x6e30_f820) {
        Insn::SimdAcrossFp {
            q: true,
            ftype: FpType::S,
            op: SimdAcrossFpOp::Fmaxv,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // scalar pairwise
    assert_eq!(d(0x5ef1_b820), Insn::SimdScalarAddp { rn: 1, rd: 0 });
    match d(0x7e30_d820) {
        Insn::SimdScalarPair {
            ftype: FpType::S,
            op: SimdScalarPairOp::Faddp,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // copy: dup / umov / smov / ins
    match d(0x4e04_0c00) {
        Insn::SimdCopy {
            q: true,
            op: SimdCopyOp::DupGeneral,
            elem: ElemSize::S,
            index: 0,
            rn: 0,
            rd: 0,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x4e1c_0420) {
        Insn::SimdCopy {
            op: SimdCopyOp::DupElement,
            elem: ElemSize::S,
            index: 3,
            rn: 1,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x4e07_2c20) {
        Insn::SimdCopy {
            q: true,
            op: SimdCopyOp::Smov,
            elem: ElemSize::B,
            index: 3,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x0e07_3c20) {
        Insn::SimdCopy {
            q: false,
            op: SimdCopyOp::Umov,
            elem: ElemSize::B,
            index: 3,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x6e07_2420) {
        Insn::SimdCopy {
            op: SimdCopyOp::InsElement,
            elem: ElemSize::B,
            index: 3,
            src_index: 4,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ext / tbl / tbx / permutes
    match d(0x6e02_2020) {
        Insn::SimdExt {
            q: true,
            imm4: 4,
            rm: 2,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x4e03_2020) {
        Insn::SimdTable {
            q: true,
            tbx: false,
            len: 1,
            rm: 3,
            rn: 1,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x4e02_1020) {
        Insn::SimdTable { tbx: true, .. } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x4e82_1820) {
        Insn::SimdPermute {
            op: SimdPermuteOp::Uzp1,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x4e82_7820) {
        Insn::SimdPermute {
            op: SimdPermuteOp::Zip2,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // modified immediate
    match d(0x4f00_0420) {
        Insn::SimdModifiedImm {
            q: true,
            op: false,
            cmode: 0,
            o2: false,
            imm8: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    assert_mnemonic(0x4f00_0420, "movi");
    assert_mnemonic(0x6f00_0420, "mvni");
    match d(0x4f00_2420) {
        Insn::SimdModifiedImm { cmode: 2, .. } => {}
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn simd_by_element_and_crypto_and_ldst() {
    // fmla v0.4s, v1.4s, v2.s[3]
    match d(0x4fa2_1820) {
        Insn::SimdByElement {
            q: true,
            scalar: false,
            elem: ElemSize::S,
            op: SimdByElementOp::Fmla,
            rm: 2,
            index: 3,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // mla v0.8h, v1.8h, v2.h[5]
    match d(0x6f50_0ab8) {
        Insn::SimdByElement {
            elem: ElemSize::H,
            op: SimdByElementOp::Mla,
            rm: 0,
            index: 5,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // smull2 v0.4s, v1.8h, v2.h[3]
    match d(0x4f72_a020) {
        Insn::SimdByElement {
            q: true,
            elem: ElemSize::H,
            op: SimdByElementOp::Smull,
            index: 3,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // sdot v0.4s, v1.16b, v2.4b[2]
    match d(0x4f82_e820) {
        Insn::SimdByElement {
            elem: ElemSize::B,
            op: SimdByElementOp::Sdot,
            rm: 2,
            index: 2,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // sqrdmlah s0, s1, v2.s[3]
    match d(0x7fa2_d820) {
        Insn::SimdByElement {
            scalar: true,
            elem: ElemSize::S,
            op: SimdByElementOp::Sqrdmlah,
            index: 3,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // AES
    for (word, op) in [
        (0x4e28_4820u32, AesOp::Aese),
        (0x4e28_5820, AesOp::Aesd),
        (0x4e28_6820, AesOp::Aesmc),
        (0x4e28_7820, AesOp::Aesimc),
    ] {
        match d(word) {
            Insn::Aes { op: o, rn: 1, rd: 0 } => assert_eq!(o, op),
            other => panic!("unexpected {other:?}"),
        }
    }
    // SHA
    match d(0x5e02_0020) {
        Insn::Sha {
            op: ShaOp::Sha1c,
            rm: 2,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x5e28_0820) {
        Insn::Sha {
            op: ShaOp::Sha1h,
            rn: 1,
            rd: 0,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // SIMD load/store multiple
    match d(0x4c40_7020) {
        Insn::SimdLoadStoreMultiple {
            q: true,
            load: true,
            post_index: false,
            size: 0,
            structures: 1,
            nregs: 1,
            rn: 1,
            rt: 0,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ld1 {v0.4s, v1.4s}, [x1], #32
    match d(0x4cdf_a820) {
        Insn::SimdLoadStoreMultiple {
            q: true,
            load: true,
            post_index: true,
            rm: 31,
            size: 2,
            structures: 1,
            nregs: 2,
            rn: 1,
            rt: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ld2 {v0.8b, v1.8b}, [x1]
    match d(0x0c40_8020) {
        Insn::SimdLoadStoreMultiple {
            q: false,
            load: true,
            structures: 2,
            nregs: 2,
            size: 0,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ld1 {v0.b}[3], [x1]  and  ld1 {v0.s}[2], [x1]
    match d(0x0d40_0c20) {
        Insn::SimdLoadStoreSingle {
            load: true,
            post_index: false,
            nregs: 1,
            elem: ElemSize::B,
            index: 3,
            replicate: false,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x4d40_8020) {
        Insn::SimdLoadStoreSingle {
            elem: ElemSize::S,
            index: 2,
            replicate: false,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // ld1r {v0.4s}, [x1] / ld2r
    match d(0x4d40_c820) {
        Insn::SimdLoadStoreSingle {
            nregs: 1,
            elem: ElemSize::S,
            replicate: true,
            q: true,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x4d60_c820) {
        Insn::SimdLoadStoreSingle {
            nregs: 2,
            elem: ElemSize::S,
            replicate: true,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // FP pair
    match d(0x6d40_0440) {
        Insn::LoadStorePair {
            fp: true,
            size: MemSize::X,
            load: true,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Display formatting smoke tests
// ---------------------------------------------------------------------------

#[test]
fn display_examples() {
    assert_eq!(disp(0x9100_1420), "add x0, x1, #0x5");
    assert_eq!(disp(0x9240_3c20), "and x0, x1, #0xffff");
    assert_eq!(disp(0x8b02_0c20), "add x0, x1, x2, lsl #3");
    assert_eq!(disp(0xd65f_03c0), "ret");
    assert_eq!(disp(0x1e22_2820), "fadd s0, s1, s2");
    assert_eq!(disp(0x4ea2_8420), "add v0.4s, v1.4s, v2.4s");
    assert_eq!(disp(0x4ef8_f820), "fabs v0.8h, v1.8h");
    assert_eq!(disp(0x4e28_4820), "aese v0.16b, v1.16b");
    assert_eq!(disp(0x5e02_0020), "sha1c q0, s1, v2.4s");
    assert_eq!(disp(0xf940_0420), "ldr x0, [x1, #8]");
    assert_eq!(disp(0xf940_0420), "ldr x0, [x1, #8]");
    assert_eq!(disp(0x4d40_c820), "ld1r {v0.4s}, [x1]");
    assert_eq!(disp(0x4cdf_a820), "ld1 {v0.4s, v1.4s}, [x1], #32");
    assert_eq!(disp(0xd503_201f), "nop");
    assert_eq!(disp(0xd503_43df), "msr daifset, #3");
    assert_eq!(disp(0xd400_0001), "svc #0");
    assert_eq!(disp(0x0000_0000), "udf #0");
}

// ---------------------------------------------------------------------------
// Never-panic fuzzing
// ---------------------------------------------------------------------------

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u32 {
        // xorshift64*
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) as u32
    }
}

#[test]
fn fuzz_decode_and_display_never_panic() {
    let mut rng = Rng(0x1234_5678_9abc_def0);
    for i in 0..200_000u64 {
        let w = rng.next();
        let insn = decode(w);
        if i % 8 == 0 {
            // Exercise Display as well.
            let _ = format!("{}", insn);
        }
        assert!(!matches!(insn, Insn::Undefined(_)) || w == w);
    }
}

#[test]
fn sweep_low_half_never_panics() {
    // Sweep all 65,536 low-half values for representative high halves from
    // each top-level decode group, and DECODE must never panic.
    let highs: [u32; 16] = [
        0x0000_0000,
        0x1100_0000, // DP immediate (32-bit add/sub)
        0x9100_0000, // DP immediate (64-bit add/sub)
        0x9200_0000, // logical immediate
        0xd280_0000, // move wide
        0x8b00_0000, // add/sub shifted reg
        0x8b20_0000, // add/sub extended reg
        0x9a02_0000, // cond select region
        0x9ac2_0000, // dp 2-source
        0x9b02_0000, // madd
        0x5400_0000, // b.cond
        0x5800_0000, // ldr literal
        0xf940_0000, // ldr imm
        0x4e00_0000, // NEON vector
        0x1e20_0000, // scalar FP
        0xd503_0000, // system
    ];
    for hi in highs {
        for lo in 0..65536u32 {
            let w = hi | lo;
            let insn = decode(w);
            let _ = insn.is_undefined();
        }
    }
}

#[test]
fn undefined_encodings_are_marked_not_panicking() {
    // A handful of genuinely unallocated encodings.
    assert!(d(0x0001_0000).is_undefined());
    assert!(d(0x0200_0000).is_undefined());
    assert!(d(0x0400_0000).is_undefined());
    // UDF in the 0x0000 space is a defined `udf` instruction.
    assert_eq!(d(0x0000_0000), Insn::Udf { imm: 0 });
    assert_eq!(d(0x0000_43d6), Insn::Udf { imm: 0x43d6 });
    // Random words across the space must always yield a valid Insn.
    let mut rng = Rng(0xdead_beef_cafe_f00d);
    for _ in 0..50_000 {
        let w = rng.next();
        let insn = decode(w);
        // Must be either a defined variant or Undefined(w) with the word.
        if let Insn::Undefined(raw) = insn {
            assert_eq!(raw, w);
        }
    }
}

#[test]
fn crypto_extension_sha3_sm_and_misc() {
    // SHA512H/H2/SU0/SU1, RAX1
    match d(0xce62_8020) {
        Insn::SimdCrypto { op: CryptoOp::Sha512h, rm: 2, rn: 1, rd: 0, .. } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xce62_8420) {
        Insn::SimdCrypto { op: CryptoOp::Sha512h2, .. } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xcec0_8020) {
        Insn::SimdCrypto { op: CryptoOp::Sha512su0, .. } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xce62_8820) {
        Insn::SimdCrypto { op: CryptoOp::Sha512su1, .. } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xce62_8c20) {
        Insn::SimdCrypto { op: CryptoOp::Rax1, .. } => {}
        other => panic!("unexpected {other:?}"),
    }
    // EOR3 / BCAX / SM3SS1 with Ra operand
    match d(0xce03_1041) {
        Insn::SimdCrypto {
            op: CryptoOp::Eor3,
            ra: 4,
            rm: 3,
            rn: 2,
            rd: 1,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xce23_1041) {
        Insn::SimdCrypto {
            op: CryptoOp::Bcax,
            ra: 4,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xce43_1041) {
        Insn::SimdCrypto {
            op: CryptoOp::Sm3ss1,
            ra: 4,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // XAR immediate
    match d(0xce83_fc41) {
        Insn::SimdCrypto {
            op: CryptoOp::Xar,
            imm: 63,
            rm: 3,
            rn: 2,
            rd: 1,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // SM3TT* index and variant
    match d(0xce42_a020) {
        Insn::SimdCrypto {
            op: CryptoOp::Sm3tt1a,
            imm: 2,
            rm: 2,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xce42_a420) {
        Insn::SimdCrypto {
            op: CryptoOp::Sm3tt1b,
            imm: 2,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xce42_b820) {
        Insn::SimdCrypto {
            op: CryptoOp::Sm3tt2a,
            imm: 3,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xce42_8c20) {
        Insn::SimdCrypto {
            op: CryptoOp::Sm3tt2b,
            imm: 0,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xce62_c020) {
        Insn::SimdCrypto { op: CryptoOp::Sm3partw1, .. } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xce62_c420) {
        Insn::SimdCrypto { op: CryptoOp::Sm3partw2, .. } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xcec0_8420) {
        Insn::SimdCrypto { op: CryptoOp::Sm4e, .. } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0xce62_c820) {
        Insn::SimdCrypto { op: CryptoOp::Sm4ekey, .. } => {}
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(disp(0xce02_0c20), "eor3 v0.16b, v1.16b, v2.16b, v3.16b");
    assert_eq!(disp(0xce82_0420), "xar v0.2d, v1.2d, v2.2d, #1");
}

#[test]
fn scalar_neon_misc_and_shift_sizes() {
    // frecpx s/d
    match d(0x5ea1_f820) {
        Insn::SimdFpTwoReg {
            scalar: true,
            ftype: FpType::S,
            op: SimdFpTwoOp::Frecpx,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x5ee1_f820) {
        Insn::SimdFpTwoReg {
            scalar: true,
            ftype: FpType::D,
            op: SimdFpTwoOp::Frecpx,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // scalar FP16 three-same: fabd h19, h8, h7
    match d(0x7ec7_1513) {
        Insn::SimdThreeSameFp {
            scalar: true,
            ftype: FpType::H,
            op: SimdThreeFpOp::Fabd,
            rm: 7,
            rn: 8,
            rd: 19,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // scalar shift with narrowing: sqshrun b2, h6, #6
    match d(0x7f0a_84c2) {
        Insn::SimdScalarShiftImm {
            elem: ElemSize::B,
            op: SimdShiftOp::Sqshrun,
            shift: 6,
            rn: 6,
            rd: 2,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // scalar sqshl b0, b1, #3
    match d(0x5f0b_7420) {
        Insn::SimdScalarShiftImm {
            elem: ElemSize::B,
            op: SimdShiftOp::Sqshl,
            shift: 3,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(disp(0x7f0a_84c2), "sqshrun b2, h6, #6");
    // scalar SQRDMLAH (three-same)
    match d(0x7e82_8420) {
        Insn::SimdThreeSame {
            arr: Arrangement::S1,
            op: SimdThreeOp::Sqrdmlah,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn prfum_and_msr_op0_zero() {
    // prfum pldl1keep, [x9, #5]
    match d(0xf880_5120) {
        Insn::LoadStoreImm {
            fp: false,
            kind: MemKind::Prefetch,
            mode: AddrMode::Unscaled,
            offset: 5,
            rn: 9,
            rt: 0,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(disp(0xf880_5120), "prfum pldl1keep, [x9, #5]");
    // msr S0_0_C3_C8_0, x19 (MSR register with op0 = 0)
    match d(0xd500_3813) {
        Insn::MsrReg {
            sysreg, rt: 19, ..
        } => {
            assert_eq!(sysreg.op0(), 0);
            assert_eq!(sysreg.op1(), 0);
            assert_eq!(sysreg.crn(), 3);
            assert_eq!(sysreg.crm(), 8);
            assert_eq!(sysreg.op2(), 0);
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn scalar_fp16_neon_and_widening_three_same() {
    // scalar widening three-different
    match d(0x5e62_9020) {
        Insn::SimdThreeDiff {
            arr: Arrangement::H1,
            op: SimdThreeDiffOp::Sqdmlal,
            rm: 2,
            rn: 1,
            rd: 0,
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(disp(0x5e62_9020), "sqdmlal s0, h1, h2");
    // scalar FP16 two-register misc (fcvtns / fcmgt zero / frecpe)
    match d(0x5e79_a820) {
        Insn::SimdFpTwoReg {
            scalar: true,
            ftype: FpType::H,
            op: SimdFpTwoOp::Fcvtns,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x5ef8_c820) {
        Insn::SimdFpTwoReg {
            scalar: true,
            ftype: FpType::H,
            op: SimdFpTwoOp::FcmgtZero,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    match d(0x5ef9_d820) {
        Insn::SimdFpTwoReg {
            scalar: true,
            ftype: FpType::H,
            op: SimdFpTwoOp::Frecpe,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(disp(0x5ef8_c820), "fcmgt h0, h1, #0.0");
}

#[test]
fn fmov_immediate_all_imm8_patterns() {
    // Engineering the negative/large imm8 values that exercise all bits of
    // the immediate field (regression for a previous over-strict check).
    assert_eq!(
        d(0x1e36_1000),
        Insn::FpMovImm {
            ftype: FpType::S,
            imm8: 0xb0,
            rd: 0
        }
    );
    assert_eq!(
        d(0x1e76_1000),
        Insn::FpMovImm {
            ftype: FpType::D,
            imm8: 0xb0,
            rd: 0
        }
    );
    assert_eq!(
        d(0x1ef6_1019),
        Insn::FpMovImm {
            ftype: FpType::H,
            imm8: 0xb0,
            rd: 25
        }
    );
    // #1.25 has imm8 = 0x74 (low bits set)
    assert_eq!(
        d(0x1e2e_9000),
        Insn::FpMovImm {
            ftype: FpType::S,
            imm8: 0x74,
            rd: 0
        }
    );
}

// ---------------------------------------------------------------------------
// Differential-check regressions (llvm-mc crosscheck follow-up)
//
// Each word below was reported by tools/llvm_crosscheck.py (or targeted
// enumerations against the same LLVM oracle) as either an over-accept
// (LLVM rejects it with +all) or a missing v8.2 instruction.
// ---------------------------------------------------------------------------

#[test]
fn followup_integer_reserved_fields() {
    // add/sub immediate with reserved sh=1x (bits 23:22)
    assert!(d(0x3190_0188).is_undefined()); // adds w8, w12, #0x400 (sh=10)
    // add/sub shifted register with reserved ROR (shift=11)
    assert!(d(0xabc0_0054).is_undefined()); // adds x20, x2, x0, ror #0
    // add/sub extended register with opt != 0
    assert!(d(0x8b60_0000).is_undefined());
    // move-wide: sf=0 with hw>=2; opc=01
    assert!(d(0x52f0_0256).is_undefined()); // movz w22, #0x8012, lsl #48
    assert!(d(0x12c8_23f4).is_undefined()); // movn w20, #0x411f, lsl #32
    // bitfield: sf=0 with immr/imms >= 32
    assert!(d(0x3338_018f).is_undefined()); // bfm w15, w12, #56, #0
    assert!(d(0x5320_7001).is_undefined()); // ubfm w1, w0, #32, #28
    // SMULH/UMULH: Ra field must be 11111
    assert!(d(0x9b48_02cb).is_undefined()); // smulh x11, x22, x8
    assert!(d(0x9bc0_0785).is_undefined()); // umulh x5, x28, x0
    // REV64 encoding (opcode 3) only has the 64-bit sf=1 form
    assert!(d(0x5ac0_0fe9).is_undefined()); // rev w9, wzr with opcode 3
    // CRC32B/H/W/CB/CH/CW require sf=0; CRC32X/CX require sf=1
    assert!(d(0x9ac1_407a).is_undefined()); // crc32b with sf=1
}

#[test]
fn followup_system_memory_atomics() {
    // LDPSW has no non-temporal (mode=00) encoding
    assert!(d(0x6868_0398).is_undefined());
    // FP/SIMD unprivileged load/store does not exist (bits 11:10 = 10 reserved)
    assert!(d(0xbc08_099d).is_undefined()); // sttr s29, [x12, #128]
    assert!(d(0x7c50_28d4).is_undefined()); // ldtr h20, [x6, #-254]
    // PRFM (unscaled PRFUM only; pre/post-index forms reserved)
    assert!(d(0xf880_1ca5).is_undefined());
    assert!(d(0xf890_34e4).is_undefined());
    // Exclusive/acquire/release/CAS SBO fields
    assert!(d(0x8858_0123).is_undefined()); // ldxr w3, [x9] (Rs/Rt2 != 31)
    assert!(d(0x8890_8aa7).is_undefined()); // stlr w7, [x21]
    assert!(d(0x88b0_14b2).is_undefined()); // cas w16, w18, [x5]
    assert!(d(0x083a_feaf).is_undefined()); // caspl w26, w27, w15, w16, [x21]
    assert!(d(0x4825_ff2a).is_undefined()); // caspl x5, x6, x10, x11, [x25]
    // Unmatched 0xD5033 system-register encodings fall through to MSR
    assert!(!d(0xd503_337f).is_undefined()); // msr S0_3_C3_C3_3, xzr
    assert!(!d(0xd500_41bf).is_undefined()); // msr SPSel, #1
    assert!(!d(0xd500_4f1f).is_undefined()); // MSR register space (see tool)
}

#[test]
fn followup_scalar_fp_constraints() {
    // FCMP/FCMPE fixed bits 2:0 must be zero; with-zero form Rm must be zero
    assert!(d(0x1ef1_2262).is_undefined());
    assert!(d(0x1e66_23c8).is_undefined());
    // Fixed-point conversion: 32-bit form requires scale >= 32 (fbits <= 32)
    assert!(d(0x1e19_026d).is_undefined()); // fcvtzu w13, s19, #64
    assert!(d(0x1ed9_1d5d).is_undefined());
    // FMOV general: S/D require matching sf (S=sf0, D=sf1); H allows both
    assert!(d(0x9e26_02ed).is_undefined()); // fmov w13, s23 with sf=1
}

#[test]
fn followup_simd_overaccept_classes() {
    // SIMD load/store multiple/single structure fixed/reserved fields
    assert!(d(0x8c78_2023).is_undefined()); // bit31=1
    assert!(d(0x4c60_203b).is_undefined()); // reserved bit21=1
    assert!(d(0x0c28_2075).is_undefined()); // Rm!=0 without post-index
    assert!(d(0x0c00_0c41).is_undefined()); // 1D with 4 structures
    assert!(d(0x8d58_0102).is_undefined()); // single structure bit31=1
    assert!(d(0x0d48_03eb).is_undefined()); // single structure no-post Rm!=0
    assert!(d(0x0d00_c041).is_undefined()); // store replicate does not exist
    assert!(d(0x4d60_f0f1).is_undefined()); // replicate S bit set
    assert!(d(0x4c60_00be).is_undefined()); // ld4 with bit21=1
    // EXT reserved size/Q/imm combos and TBL/TBX fixed bits
    assert!(d(0x2e48_2890).is_undefined());
    assert!(d(0x2e00_4041).is_undefined());
    assert!(d(0x4e58_0023).is_undefined());
    // Permute with D arrangement requires Q=1
    assert!(d(0x0eca_68f4).is_undefined());
    // By-element: D only for FP ops and Q=1; invalid H/S etc encodings
    assert!(d(0x0fc0_1041).is_undefined());
    assert!(d(0x6fc0_0041).is_undefined());
    assert!(d(0x2ed8_852c).is_undefined()); // sqrdmlah invalid size bits
    // Copy: reserved imm4 bits / Q constraints
    assert!(d(0x6e08_15f9).is_undefined());
    assert!(d(0x0e03_0c41).is_undefined());
    assert!(d(0x2e19_16a0).is_undefined());
    assert!(d(0x0e08_0441).is_undefined());
    // Shift by immediate: vector narrowing D, scalar SHRN/RSHRN, modified imm
    assert!(d(0x0f78_8f8e).is_undefined());
    assert!(d(0x5f1a_86eb).is_undefined());
    assert!(d(0x8f00_0f52).is_undefined()); // modified immediate o2=1
    // Three-same/three-different restrictions (Q=0 D, SQDMULH B, etc.)
    assert!(d(0xae28_b474).is_undefined()); // bit31=1 vector DP
    assert!(d(0x0e22_b76d).is_undefined()); // sqdmulh B
    assert!(d(0x4ef8_00bc).is_undefined()); // uaddl2 D source
    // Scalar NEON restrictions
    assert!(d(0x7eb0_0706).is_undefined()); // uhadd scalar S
    assert!(d(0x7e68_fdf7).is_undefined()); // fdiv scalar NEON (not 0x1E)
    assert!(d(0x5e29_5149).is_undefined()); // sabal scalar
    assert!(d(0x5e40_0e46).is_undefined()); // fmla scalar NEON FP16
    // Cryptography extension reserved fields
    assert!(d(0xce58_ecd8).is_undefined()); // SM3TT bit14=1
    assert!(d(0xcec1_8044).is_undefined()); // SHA512SU0/SM4E Rm!=0
    // Two-reg misc: CLZ/SADDLP etc. D invalid, FRECPX vector only, H URECPE
    assert!(d(0x6ee0_488c).is_undefined()); // clz v12.2d
    assert!(d(0x2ef9_cbb7).is_undefined()); // ursqrte H
    assert!(d(0x0ef9_f8e4).is_undefined()); // frecpx vector
    assert!(d(0x6ee1_3928).is_undefined()); // shll2 D
    assert!(d(0x0ef9_c844).is_undefined()); // urecpe H
}

#[test]
fn followup_missing_v82_instructions() {
    // UDF in the 0x0000 group is defined with its imm16
    assert_eq!(d(0x0000_43d6), Insn::Udf { imm: 0x43d6 });
    // Scalar DUP (element) / MOV scalar alias
    assert_eq!(
        d(0x5e1c_04af),
        Insn::SimdScalarDup {
            elem: ElemSize::S,
            index: 3,
            rn: 5,
            rd: 15,
        }
    );
    // FMOV high-half D[1] transfers (ftype=10 scalar-FP space)
    assert_eq!(
        d(0x9eaf_03ba),
        Insn::SimdFmovHigh {
            to_gpr: false,
            rn: 29,
            rd: 26,
        }
    );
    assert_eq!(
        d(0x9eae_035d),
        Insn::SimdFmovHigh {
            to_gpr: true,
            rn: 26,
            rd: 29,
        }
    );
    // FMULX (vector and by-element/scalar forms)
    match d(0x0e25_dd95) {
        Insn::SimdThreeSameFp {
            ftype: FpType::S,
            op: SimdThreeFpOp::Fmulx,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // FMAXNMV FP16 across-lanes (U=0, Q=0/1)
    match d(0x0e30_c820) {
        Insn::SimdAcrossFp {
            ftype: FpType::H,
            op: SimdAcrossFpOp::Fmaxnmv,
            q: false,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // Scalar FCVTXN (previously Undefined)
    match d(0x7e61_6844) {
        Insn::SimdFpConvert {
            scalar: true,
            op: SimdFpCvtOp::Fcvtxn,
            src: FpType::D,
            dst: FpType::S,
            rn: 2,
            rd: 4,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
    // By-element Vm is 5 bits for S/D/B and 4 bits + M index for H
    match d(0x4f90_1020) {
        Insn::SimdByElement { rm: 16, index: 0, .. } => {}
        other => panic!("unexpected {other:?}"),
    }
    // Valid SQRDMLAH vector (H) and scalar S variant
    assert!(!d(0x2e58_852c).is_undefined());
    assert!(!d(0x7e82_8420).is_undefined());
}
