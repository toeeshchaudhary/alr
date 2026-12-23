//! Native code for the NEON (and fused multiply-add) instructions the main translator passes on.
//!
//! Same contract as `Gen::translate`: `Some(false)` when native code was emitted, `None` (with
//! nothing emitted) to interpret. Checked against qemu by tests/jit_neon.rs and library_forms.rs.
use super::*;
use tachyon_a64::{
    AesOp, AtomicOp, FpBinaryOp, FpFmaOp, FpRound, FpUnaryOp, SimdAcrossOp, SimdByElementOp, SimdFpTwoOp, SimdShiftOp, SimdThreeDiffOp, SimdThreeFpOp,
    SimdThreeOp, SimdTwoOp, SysReg,
};

const X0: Xmm = Xmm(0);
const X1: Xmm = Xmm(1);
const X2: Xmm = Xmm(2);
const X3: Xmm = Xmm(3);
const X4: Xmm = Xmm(4);
const QC: i64 = 1 << 27;

/// (log2 of the lane size in bytes, 128-bit?)
fn shape(arr: Arrangement) -> Option<(u8, bool)> {
    use Arrangement::*;
    Some(match arr {
        B8 => (0, false),
        B16 => (0, true),
        H4 => (1, false),
        H8 => (1, true),
        S2 => (2, false),
        S4 => (2, true),
        D2 => (3, true),
        _ => return None,
    })
}

fn elem_log2(e: ElemSize) -> u8 {
    match e {
        ElemSize::B => 0,
        ElemSize::H => 1,
        ElemSize::S => 2,
        ElemSize::D => 3,
    }
}

/// The `round` immediate that rounds as `op` does, without raising inexact.
fn round_mode(op: SimdFpTwoOp) -> Option<u8> {
    Some(8 | match op {
        SimdFpTwoOp::Frintn => 0,
        SimdFpTwoOp::Frintm => 1,
        SimdFpTwoOp::Frintp => 2,
        SimdFpTwoOp::Frintz => 3,
        _ => return None,
    })
}

impl Gen {
    /// v[r], or its low half with zeros above for 64-bit forms.
    fn vload(&mut self, x: Xmm, r: u8, q: bool) {
        if q { self.c.movdqu_rm(x, Self::vmem(r)) } else { self.c.movq_xmm_m(x, Self::vlo(r)) }
    }
    fn vstore(&mut self, rd: u8, x: Xmm, q: bool) {
        if !q {
            self.c.movq_xmm_xmm(x, x);
        }
        self.c.movdqu_mr(Self::vmem(rd), x);
    }
    fn const128(&mut self, x: Xmm, tmp: Xmm, lo: u64, hi: u64) {
        self.imm64(RAX, lo);
        self.c.movq_xmm_r64(x, R64(RAX));
        if hi == lo {
            self.c.punpcklqdq_rr(x, x);
        } else {
            self.imm64(RAX, hi);
            self.c.movq_xmm_r64(tmp, R64(RAX));
            self.c.punpcklqdq_rr(x, tmp);
        }
    }
    fn ones(&mut self, x: Xmm) {
        self.c.pcmpeqd_rr(x, x);
    }
    fn not(&mut self, x: Xmm, tmp: Xmm) {
        self.ones(tmp);
        self.c.pxor_rr(x, tmp);
    }
    /// Set FPSR.QC unless every byte of `equal` is 0xff. Clobbers RAX, RCX.
    fn qc_unless(&mut self, equal: Xmm) {
        let same = self.c.new_label();
        self.c.pmovmskb_r32(R32(RAX), equal);
        self.c.cmp_ri(R32(RAX), 0xffff);
        self.c.jcc_label(X::E, same);
        self.c.mov_ri(R32(RCX), QC);
        self.c.or_mr(cpu_mem(offset_of!(Cpu, fpsr) as i32), R64(RCX));
        self.c.bind_label(same);
    }
    fn shift_l(&mut self, lane: u8, x: Xmm, n: u8) {
        match lane { 1 => self.c.psllw_ri(x, n), 2 => self.c.pslld_ri(x, n), _ => self.c.psllq_ri(x, n) }
    }
    fn shift_r(&mut self, lane: u8, x: Xmm, n: u8) {
        match lane { 1 => self.c.psrlw_ri(x, n), 2 => self.c.psrld_ri(x, n), _ => self.c.psrlq_ri(x, n) }
    }
    fn add(&mut self, lane: u8, a: Xmm, b: Xmm) {
        match lane { 0 => self.c.paddb_rr(a, b), 1 => self.c.paddw_rr(a, b), 2 => self.c.paddd_rr(a, b), _ => self.c.paddq_rr(a, b) }
    }
    fn sub(&mut self, lane: u8, a: Xmm, b: Xmm) {
        match lane { 0 => self.c.psubb_rr(a, b), 1 => self.c.psubw_rr(a, b), 2 => self.c.psubd_rr(a, b), _ => self.c.psubq_rr(a, b) }
    }
    fn cmpeq(&mut self, lane: u8, a: Xmm, b: Xmm) {
        match lane { 0 => self.c.pcmpeqb_rr(a, b), 1 => self.c.pcmpeqw_rr(a, b), 2 => self.c.pcmpeqd_rr(a, b), _ => self.c.pcmpeqq_rr(a, b) }
    }
    fn cmpgt(&mut self, lane: u8, a: Xmm, b: Xmm) {
        match lane { 0 => self.c.pcmpgtb_rr(a, b), 1 => self.c.pcmpgtw_rr(a, b), 2 => self.c.pcmpgtd_rr(a, b), _ => self.c.pcmpgtq_rr(a, b) }
    }
    /// Lanes 0..2 only.
    fn max(&mut self, lane: u8, signed: bool, a: Xmm, b: Xmm) {
        match (lane, signed) {
            (0, true) => self.c.pmaxsb_rr(a, b), (1, true) => self.c.pmaxsw_rr(a, b), (_, true) => self.c.pmaxsd_rr(a, b),
            (0, false) => self.c.pmaxub_rr(a, b), (1, false) => self.c.pmaxuw_rr(a, b), (_, false) => self.c.pmaxud_rr(a, b),
        }
    }
    fn min(&mut self, lane: u8, signed: bool, a: Xmm, b: Xmm) {
        match (lane, signed) {
            (0, true) => self.c.pminsb_rr(a, b), (1, true) => self.c.pminsw_rr(a, b), (_, true) => self.c.pminsd_rr(a, b),
            (0, false) => self.c.pminub_rr(a, b), (1, false) => self.c.pminuw_rr(a, b), (_, false) => self.c.pminud_rr(a, b),
        }
    }
    /// Widen the low 64 bits of x from lanes of size `lane` to the next size.
    fn widen(&mut self, lane: u8, signed: bool, x: Xmm) {
        match (lane, signed) {
            (0, true) => self.c.pmovsxbw_rr(x, x), (1, true) => self.c.pmovsxwd_rr(x, x), (_, true) => self.c.pmovsxdq_rr(x, x),
            (0, false) => self.c.pmovzxbw_rr(x, x), (1, false) => self.c.pmovzxwd_rr(x, x), (_, false) => self.c.pmovzxdq_rr(x, x),
        }
    }
    /// The 64-bit half a widening instruction reads: low, or high for the "2" forms.
    fn vhalf(&mut self, x: Xmm, r: u8, upper: bool) {
        self.c.movq_xmm_m(x, if upper { Self::vhi(r) } else { Self::vlo(r) });
    }
    /// Truncate x's lanes (twice the size of `lane`) into its low 64 bits.
    fn narrow(&mut self, lane: u8, x: Xmm) {
        match lane {
            0 => { self.c.psllw_ri(x, 8); self.c.psrlw_ri(x, 8); self.c.packuswb_rr(x, x); }
            1 => { self.c.pslld_ri(x, 16); self.c.psrld_ri(x, 16); self.c.packusdw_rr(x, x); }
            _ => self.c.pshufd_rr_imm(x, x, 0b10_00_10_00),
        }
    }
    /// Store a narrowing result: low half (clearing the high one), or the high half for "2" forms.
    fn store_narrowed(&mut self, rd: u8, x: Xmm, upper: bool) {
        if upper { self.c.movq_m_xmm(Self::vhi(rd), x) } else { self.vstore(rd, x, false) }
    }
    fn store_scalar_rax(&mut self, rd: u8) {
        self.c.mov_mr(Self::vlo(rd), R64(RAX));
        self.c.mov_mi(Self::vhi(rd), tachyon_x86emit::Width::Q, 0);
    }
    /// Every lane of x = element `index` of v[r].
    fn splat(&mut self, x: Xmm, r: u8, elem: ElemSize, index: u8) {
        match elem {
            ElemSize::H => {
                self.c.movdqu_rm(x, Self::vmem(r));
                let k = (index & 3) * 0x55;
                if index < 4 {
                    self.c.pshuflw_rr_imm(x, x, k);
                    self.c.punpcklqdq_rr(x, x);
                } else {
                    self.c.pshufhw_rr_imm(x, x, k);
                    self.c.punpckhqdq_rr(x, x);
                }
            }
            ElemSize::D => self.c.pshufd_rm_imm(x, Self::vmem(r), if index == 0 { 0x44 } else { 0xEE }),
            _ => self.c.pshufd_rm_imm(x, Self::vmem(r), index * 0x55),
        }
    }
    /// Leave the fast path when a lane of x is NaN, or +-MIN_NORMAL when `tiny` (see fp_check_result).
    fn check_lanes(&mut self, d: bool, x: Xmm, tmp: Xmm, tiny: bool, slow: Label) {
        self.c.movdqu_rr(tmp, x);
        if d { self.c.cmppd_rr_imm(tmp, x, 3) } else { self.c.cmpps_rr_imm(tmp, x, 3) }
        self.leave_if_any(d, tmp, slow);
        if tiny {
            let k = if d { 0x0020_0000_0000_0000 } else { 0x0100_0000_0100_0000 };
            self.imm64(RAX, k);
            self.c.movq_xmm_r64(X4, R64(RAX));
            self.c.punpcklqdq_rr(X4, X4);
            self.c.movdqu_rr(tmp, x);
            self.add(if d { 3 } else { 2 }, tmp, x); // drop the sign
            self.cmpeq(if d { 3 } else { 2 }, tmp, X4);
            self.leave_if_any(d, tmp, slow);
        }
    }
    fn leave_if_any(&mut self, d: bool, mask: Xmm, slow: Label) {
        if d { self.c.movmskpd_r32(R32(RAX), mask) } else { self.c.movmskps_r32(R32(RAX), mask) }
        self.c.test_rr(R32(RAX), R32(RAX));
        self.c.jcc_label(X::NE, slow);
    }

    pub(super) fn neon(&mut self, insn: &Insn, pc: u64) -> Option<bool> {
        if !self.sse41 {
            return None;
        }
        match *insn {
            Insn::Mrs { sysreg, rt } if sysreg == SysReg::TPIDR_EL0 => {
                self.c.mov_rm(R64(RAX), cpu_mem(offset_of!(Cpu, tpidr_el0) as i32));
                self.st(RAX, rt);
                Some(false)
            }
            Insn::AtomicMem { size: size @ (MemSize::W | MemSize::X), op: op @ (AtomicOp::Ldadd | AtomicOp::Swp), rs, rn, rt, .. } => {
                self.ld(RDX, rs);
                self.ld_sp(RCX, rn);
                // lock xadd / xchg [rcx], rdx
                let w = size == MemSize::X;
                match (op, w) {
                    (AtomicOp::Ldadd, true) => self.c.raw(&[0xF0, 0x48, 0x0F, 0xC1, 0x11]),
                    (AtomicOp::Ldadd, false) => self.c.raw(&[0xF0, 0x0F, 0xC1, 0x11]),
                    (_, true) => self.c.raw(&[0x48, 0x87, 0x11]),
                    (_, false) => self.c.raw(&[0x87, 0x11]),
                }
                self.st(RDX, rt); // the 32-bit forms cleared the upper half
                Some(false)
            }
            Insn::Mrs { sysreg, rt } if sysreg == SysReg::NZCV => {
                self.c.mov_rm(R32(RAX), cpu_mem(off_nzcv()));
                self.st(RAX, rt);
                Some(false)
            }
            Insn::MsrReg { sysreg, rt } if sysreg == SysReg::NZCV => {
                self.ld(RAX, rt);
                self.c.and_ri(R32(RAX), 0xF000_0000u32 as i32 as i64);
                self.c.mov_mr(cpu_mem(off_nzcv()), R32(RAX));
                Some(false)
            }
            Insn::AddSubCarry { sf, sub, set_flags, rm, rn, rd } => {
                // a - b - !C is a + ~b + C.
                self.ld(RCX, rm);
                if sub {
                    self.c.not_r(R64(RCX));
                }
                self.ld(RAX, rn);
                // bt dword [rbx + nzcv], 29: the host carry = C
                self.c.raw(&[0x0F, 0xBA, 0xA3]);
                self.c.raw(&(off_nzcv() - BIAS).to_le_bytes());
                self.c.raw(&[29]);
                if sf { self.c.adc_rr(R64(RAX), R64(RCX)) } else { self.c.adc_rr(R32(RAX), R32(RCX)) }
                if set_flags {
                    self.pending = Some(HostFlags::Add);
                }
                self.st(RAX, rd);
                Some(false)
            }
            Insn::DataProc1Src { sf, op: Dp1Op::Rev16, rn, rd } => {
                self.ld(RAX, rn);
                if sf {
                    self.c.mov_rr(R64(RCX), R64(RAX));
                    self.imm64(RDX, 0x00ff_00ff_00ff_00ff);
                    self.c.shr_ri(R64(RCX), 8);
                    self.c.and_rr(R64(RCX), R64(RDX));
                    self.c.and_rr(R64(RAX), R64(RDX));
                    self.c.shl_ri(R64(RAX), 8);
                    self.c.or_rr(R64(RAX), R64(RCX));
                } else {
                    self.c.bswap(R32(RAX));
                    self.c.ror_ri(R32(RAX), 16);
                }
                self.st(RAX, rd);
                Some(false)
            }
            Insn::AtomicMem { size: size @ (MemSize::B | MemSize::H), op: op @ (AtomicOp::Ldadd | AtomicOp::Swp), rs, rn, rt, .. } => {
                self.ld(RDX, rs);
                self.ld_sp(RCX, rn);
                let (m, byte) = (Mem::base(R64(RCX)), size == MemSize::B);
                match (op, byte) {
                    (AtomicOp::Ldadd, true) => self.c.lock_xadd_mr(m, R8(RDX)),
                    (AtomicOp::Ldadd, false) => self.c.lock_xadd_mr(m, R16(RDX)),
                    (_, true) => self.c.xchg_mr(m, R8(RDX)),
                    (_, false) => self.c.xchg_mr(m, R16(RDX)),
                }
                if byte { self.c.movzx_r32_r8(R32(RDX), R8(RDX)) } else { self.c.movzx_r32_r16(R32(RDX), R16(RDX)) }
                self.st(RDX, rt);
                Some(false)
            }
            Insn::Cas { size: size @ (MemSize::B | MemSize::H), rs, rn, rt, .. } => {
                self.ld(RAX, rs);
                self.ld(RDX, rt);
                self.ld_sp(RCX, rn);
                let m = Mem::base(R64(RCX));
                if size == MemSize::B {
                    self.c.lock_cmpxchg_mr(m, R8(RDX));
                    self.c.movzx_r32_r8(R32(RAX), R8(RAX));
                } else {
                    self.c.lock_cmpxchg_mr(m, R16(RDX));
                    self.c.movzx_r32_r16(R32(RAX), R16(RAX));
                }
                self.st(RAX, rs);
                Some(false)
            }
            Insn::FpToInt { ftype: ftype @ (FpType::S | FpType::D), unsigned, int64, rmode, frac_bits: 0, rn, rd } if rmode != FpRound::A => {
                let d = ftype == FpType::D;
                self.fp_with_slow(pc, |g, slow| {
                    g.fp_load(X0, ftype, rn);
                    // Out of range (or NaN), judged by the bits so that no exception is flagged: a positive
                    // float's bits grow with its value, and a sign bit makes them larger than any bound.
                    let exponent = if int64 { 63 } else if unsigned { 32 } else { 31 };
                    let mut bound: u64 = if d { (1023 + exponent) << 52 } else { (127 + exponent) << 23 };
                    if d { g.c.movq_r64_xmm(R64(RAX), X0) } else { g.c.movd_r32_xmm(R32(RAX), X0) }
                    if !unsigned {
                        g.c.shl_ri(R64(RAX), if d { 1 } else { 33 }); // drop the sign
                        bound <<= if d { 1 } else { 33 };
                    }
                    g.imm64(RCX, bound);
                    g.c.cmp_rr(R64(RAX), R64(RCX));
                    g.c.jcc_label(X::AE, slow);
                    let mode = match rmode { FpRound::N => 0, FpRound::M => 1, FpRound::P => 2, _ => 3 };
                    if rmode != FpRound::Z {
                        if d { g.c.roundsd_rr_imm(X0, X0, mode) } else { g.c.roundss_rr_imm(X0, X0, mode) }
                    }
                    if d { g.c.cvttsd2si_r64_r(R64(RAX), X0) } else { g.c.cvttss2si_r64_r(R64(RAX), X0) }
                    // Anything outside the range saturates with other flags: the interpreter does it.
                    match (unsigned, int64) {
                        (true, true) => {
                            g.c.test_rr(R64(RAX), R64(RAX));
                            g.c.jcc_label(X::S, slow);
                        }
                        (false, true) => {
                            g.c.mov_ri(R64(RCX), i64::MIN);
                            g.c.cmp_rr(R64(RAX), R64(RCX));
                            g.c.jcc_label(X::E, slow);
                        }
                        (true, false) => {
                            g.c.mov_rr(R32(RCX), R32(RAX));
                            g.c.cmp_rr(R64(RAX), R64(RCX));
                            g.c.jcc_label(X::NE, slow);
                        }
                        (false, false) => {
                            g.c.movsxd_r64_r32(R64(RCX), R32(RAX));
                            g.c.cmp_rr(R64(RAX), R64(RCX));
                            g.c.jcc_label(X::NE, slow);
                            g.c.mov_rr(R32(RAX), R32(RAX));
                        }
                    }
                    g.st(RAX, rd);
                });
                Some(false)
            }
            Insn::FpUnary { ftype: ftype @ (FpType::S | FpType::D), op, rn, rd } => {
                let mode = round_mode(match op {
                    FpUnaryOp::Frintn => SimdFpTwoOp::Frintn,
                    FpUnaryOp::Frintm => SimdFpTwoOp::Frintm,
                    FpUnaryOp::Frintp => SimdFpTwoOp::Frintp,
                    FpUnaryOp::Frintz => SimdFpTwoOp::Frintz,
                    _ => return None,
                })?;
                self.fp_with_slow(pc, |g, slow| {
                    g.fp_load(X0, ftype, rn);
                    if ftype == FpType::D { g.c.roundsd_rr_imm(X0, X0, mode) } else { g.c.roundss_rr_imm(X0, X0, mode) }
                    g.fp_check_result(ftype, slow, false);
                    g.fp_store0(ftype, rd);
                });
                Some(false)
            }
            Insn::FpCompareCond { ftype: ftype @ (FpType::S | FpType::D), signal, rm, cond, nzcv, rn } => {
                self.guard_fpcr(pc);
                let (skip, done) = (self.c.new_label(), self.c.new_label());
                self.cond_bool(cond);
                self.c.test_rr(R32(R10_), R32(R10_));
                self.c.jcc_label(X::E, skip);
                self.fp_load(X0, ftype, rn);
                self.fp_load(X1, ftype, rm);
                match (ftype == FpType::D, signal) {
                    (true, false) => self.c.ucomisd_rr(X0, X1),
                    (true, true) => self.c.comisd_rr(X0, X1),
                    (false, false) => self.c.ucomiss_rr(X0, X1),
                    (false, true) => self.c.comiss_rr(X0, X1),
                }
                self.store_flags(HostFlags::Fcmp);
                self.c.jmp_label(done);
                self.c.bind_label(skip);
                self.c.mov_mi(cpu_mem(off_nzcv()), tachyon_x86emit::Width::D, (((nzcv as u32) << 28) as i32) as i64);
                self.c.bind_label(done);
                Some(false)
            }
            Insn::FpBinary { ftype: ftype @ (FpType::S | FpType::D), op: FpBinaryOp::Fnmul, rm, rn, rd } => {
                let d = ftype == FpType::D;
                self.fp_with_slow(pc, |g, slow| {
                    g.fp_load(X0, ftype, rn);
                    g.fp_load(X1, ftype, rm);
                    if d { g.c.mulsd_rr(X0, X1) } else { g.c.mulss_rr(X0, X1) }
                    g.fp_check_result(ftype, slow, false);
                    g.sign_bits(d, X1, false);
                    g.c.pxor_rr(X0, X1);
                    g.fp_store0(ftype, rd);
                });
                Some(false)
            }
            Insn::SimdTable { q, tbx, len, rm, rn, rd } => {
                self.vload(X1, rm, q);
                self.byte_mask(X3, 0x70);
                self.byte_mask(X4, 16);
                self.c.pxor_rr(X0, X0);
                for i in 0..=len {
                    // An index into this register becomes 0x70..0x7f; pshufb gives 0 from 0x80 on.
                    self.c.movdqu_rr(X2, X1);
                    self.c.paddusb_rr(X2, X3);
                    self.c.movdqu_rm(Xmm(5), Self::vmem((rn + i) & 31));
                    self.c.pshufb_rr(Xmm(5), X2);
                    self.c.por_rr(X0, Xmm(5));
                    self.c.psubb_rr(X1, X4);
                }
                if tbx {
                    // Lanes with an index past the table keep their value.
                    self.vload(X1, rm, q);
                    self.byte_mask(X2, 16 * (len as u32 + 1) - 1);
                    self.c.pminub_rr(X2, X1);
                    self.c.pcmpeqb_rr(X2, X1);
                    self.c.movdqu_rm(X3, Self::vmem(rd));
                    self.c.pandn_rr(X2, X3);
                    self.c.por_rr(X0, X2);
                }
                self.vstore(rd, X0, q);
                Some(false)
            }
            Insn::Aes { op, rn, rd } if std::arch::is_x86_feature_detected!("aes") => {
                self.c.movdqu_rm(X0, Self::vmem(rn));
                self.c.pxor_rr(X1, X1);
                match op {
                    AesOp::Aese | AesOp::Aesd => {
                        self.c.movdqu_rm(X2, Self::vmem(rd));
                        self.c.pxor_rr(X0, X2);
                        if op == AesOp::Aese { self.c.aesenclast_rr(X0, X1) } else { self.c.aesdeclast_rr(X0, X1) }
                    }
                    AesOp::Aesmc => {
                        // Undo everything aesenc does before MixColumns.
                        self.c.aesdeclast_rr(X0, X1);
                        self.c.aesenc_rr(X0, X1);
                    }
                    AesOp::Aesimc => self.c.aesimc_rr(X0, X0),
                }
                self.vstore(rd, X0, true);
                Some(false)
            }
            Insn::SimdScalarShiftImm { elem: ElemSize::D, op, shift, rn, rd } => {
                use SimdShiftOp::*;
                let right = matches!(op, Ushr | Usra | Sshr | Ssra);
                if !right && op != Shl {
                    return None;
                }
                self.c.mov_rm(R64(RAX), Self::vlo(rn));
                match op {
                    Shl => self.c.shl_ri(R64(RAX), shift),
                    Sshr | Ssra => self.c.sar_ri(R64(RAX), shift.min(63)),
                    _ if shift == 64 => self.c.xor_rr(R32(RAX), R32(RAX)),
                    _ => self.c.shr_ri(R64(RAX), shift),
                }
                if matches!(op, Usra | Ssra) {
                    self.c.add_rm(R64(RAX), Self::vlo(rd));
                }
                self.store_scalar_rax(rd);
                Some(false)
            }
            Insn::SimdFpTwoReg { scalar: true, ftype: ftype @ (FpType::S | FpType::D), op: op @ (SimdFpTwoOp::Scvtf | SimdFpTwoOp::Ucvtf), rn, rd, .. } => {
                let (d, unsigned) = (ftype == FpType::D, op == SimdFpTwoOp::Ucvtf);
                self.fp_with_slow(pc, |g, slow| {
                    match (d, unsigned) {
                        (true, _) => g.c.mov_rm(R64(RCX), Self::vlo(rn)),
                        (false, true) => g.c.mov_rm(R32(RCX), Self::vlo(rn)),
                        (false, false) => g.c.movsxd_r64_m32(R64(RCX), Self::vlo(rn)),
                    }
                    if d && unsigned {
                        g.c.test_rr(R64(RCX), R64(RCX));
                        g.c.jcc_label(X::S, slow); // 2^63 and up
                    }
                    if d { g.c.cvtsi2sd_r64(X0, R64(RCX)) } else { g.c.cvtsi2ss_r64(X0, R64(RCX)) }
                    g.fp_store0(ftype, rd);
                });
                Some(false)
            }
            Insn::SimdThreeSameFp { scalar: true, ftype: ftype @ (FpType::S | FpType::D), op: SimdThreeFpOp::Fabd, rm, rn, rd, .. } => {
                let d = ftype == FpType::D;
                self.fp_with_slow(pc, |g, slow| {
                    g.fp_load(X0, ftype, rn);
                    g.fp_load(X1, ftype, rm);
                    if d { g.c.subsd_rr(X0, X1) } else { g.c.subss_rr(X0, X1) }
                    g.fp_check_result(ftype, slow, false);
                    g.sign_bits(d, X1, true);
                    g.c.pand_rr(X0, X1);
                    g.fp_store0(ftype, rd);
                });
                Some(false)
            }
            Insn::SimdByElement { scalar: true, elem: elem @ (ElemSize::S | ElemSize::D), op: op @ (SimdByElementOp::Fmul | SimdByElementOp::Fmla | SimdByElementOp::Fmls), rm, index, rn, rd, .. }
                if self.fma => {
                let d = elem == ElemSize::D;
                let ftype = if d { FpType::D } else { FpType::S };
                self.fp_with_slow(pc, |g, slow| {
                    let lane = Self::vlane(rm, index, elem);
                    if d { g.c.movsd_rm(X2, lane) } else { g.c.movss_rm(X2, lane) }
                    if op == SimdByElementOp::Fmul {
                        g.fp_load(X0, ftype, rn);
                        if d { g.c.mulsd_rr(X0, X2) } else { g.c.mulss_rr(X0, X2) }
                    } else {
                        g.fp_load(X1, ftype, rn);
                        g.fp_load(X0, ftype, rd);
                        match (op == SimdByElementOp::Fmls, d) {
                            (false, false) => g.c.vfmadd231ss(X0, X1, X2),
                            (false, true) => g.c.vfmadd231sd(X0, X1, X2),
                            (true, false) => g.c.vfnmadd231ss(X0, X1, X2),
                            (true, true) => g.c.vfnmadd231sd(X0, X1, X2),
                        }
                    }
                    g.fp_check_result(ftype, slow, op != SimdByElementOp::Fmul);
                    g.fp_store0(ftype, rd);
                });
                Some(false)
            }
            Insn::AtomicMem { size: size @ (MemSize::W | MemSize::X), op: op @ (AtomicOp::Ldset | AtomicOp::Ldclr | AtomicOp::Ldeor), rs, rn, rt, .. } => {
                let sf = size == MemSize::X;
                self.ld(R8_, rs);
                if op == AtomicOp::Ldclr {
                    self.c.not_r(R64(R8_));
                }
                self.ld_sp(RCX, rn);
                let m = Mem::base(R64(RCX));
                if sf { self.c.mov_rm(R64(RAX), m) } else { self.c.mov_rm(R32(RAX), m) }
                let again = self.c.new_label();
                self.c.bind_label(again);
                self.c.mov_rr(R64(RDX), R64(RAX));
                match op {
                    AtomicOp::Ldset => self.c.or_rr(R64(RDX), R64(R8_)),
                    AtomicOp::Ldclr => self.c.and_rr(R64(RDX), R64(R8_)),
                    _ => self.c.xor_rr(R64(RDX), R64(R8_)),
                }
                if sf { self.c.lock_cmpxchg_mr(m, R64(RDX)) } else { self.c.lock_cmpxchg_mr(m, R32(RDX)) }
                self.c.jcc_label(X::NE, again);
                self.st(RAX, rt); // loaded as 32 bits, the upper half is clear
                Some(false)
            }
            Insn::Cas { size: size @ (MemSize::W | MemSize::X), rs, rn, rt, .. } => {
                self.ld(RAX, rs);
                self.ld(RDX, rt);
                self.ld_sp(RCX, rn);
                let m = Mem::base(R64(RCX));
                if size == MemSize::X {
                    self.c.lock_cmpxchg_mr(m, R64(RDX));
                } else {
                    self.c.lock_cmpxchg_mr(m, R32(RDX));
                    self.c.mov_rr(R32(RAX), R32(RAX));
                }
                self.st(RAX, rs);
                Some(false)
            }
            Insn::LoadStoreExclusive { size: size @ (MemSize::W | MemSize::X), load, pair: true, rs, rt2, rn, rt, .. } => {
                self.exclusive_pair(size == MemSize::X, load, rs, rt2, rn, rt);
                Some(false)
            }
            Insn::SimdLoadStoreMultiple { q, load, post_index, rm, size, structures, nregs, rn, rt } => {
                if structures == 1 {
                    self.ld_sp(RSI, rn);
                    let step = if q { 16 } else { 8 };
                    for r in 0..nregs {
                        self.fp_xfer(if q { MemSize::Q } else { MemSize::X }, load, Mem::base_disp(R64(RSI), r as i32 * step), (rt + r) & 31);
                    }
                } else if !self.structures(q, load, size, structures, rn, rt) {
                    return None;
                }
                if post_index {
                    self.advance(rm, nregs as i64 * if q { 16 } else { 8 }, rn);
                }
                Some(false)
            }
            Insn::SimdLoadStoreSingle { load, post_index, rm, nregs, elem, index, replicate, q, rn, rt } => {
                self.ld_sp(RSI, rn);
                let bytes = elem.bytes() as i32;
                for r in 0..nregs {
                    let (m, reg) = (Mem::base_disp(R64(RSI), r as i32 * bytes), (rt + r) & 31);
                    if !load {
                        self.vlane_load(reg, index, elem);
                        match elem {
                            ElemSize::B => self.c.mov_mr(m, R8(RAX)),
                            ElemSize::H => self.c.mov_mr(m, R16(RAX)),
                            ElemSize::S => self.c.mov_mr(m, R32(RAX)),
                            ElemSize::D => self.c.mov_mr(m, R64(RAX)),
                        }
                        continue;
                    }
                    if !replicate {
                        self.c.movdqu_rm(X0, Self::vmem(reg));
                        match elem {
                            ElemSize::B => self.c.pinsrb_xmm_m_imm(X0, m, index),
                            ElemSize::H => self.c.pinsrw_m_imm(X0, m, index),
                            ElemSize::S => self.c.pinsrd_xmm_m_imm(X0, m, index),
                            ElemSize::D => self.c.pinsrq_xmm_m_imm(X0, m, index),
                        }
                        self.c.movdqu_mr(Self::vmem(reg), X0);
                        continue;
                    }
                    match elem {
                        ElemSize::B => {
                            self.c.movzx_r32_m8(R32(RAX), m);
                            self.c.movd_xmm_r32(X0, R32(RAX));
                            self.c.pxor_rr(X1, X1);
                            self.c.pshufb_rr(X0, X1);
                        }
                        ElemSize::H => {
                            self.c.movzx_r32_m16(R32(RAX), m);
                            self.c.movd_xmm_r32(X0, R32(RAX));
                            self.c.pshuflw_rr_imm(X0, X0, 0);
                            self.c.punpcklqdq_rr(X0, X0);
                        }
                        ElemSize::S => {
                            self.c.movd_xmm_m(X0, m);
                            self.c.pshufd_rr_imm(X0, X0, 0);
                        }
                        ElemSize::D => {
                            self.c.movq_xmm_m(X0, m);
                            self.c.punpcklqdq_rr(X0, X0);
                        }
                    }
                    self.vstore(reg, X0, q);
                }
                if post_index {
                    self.advance(rm, nregs as i64 * bytes as i64, rn);
                }
                Some(false)
            }
            Insn::FpBinary { ftype: ftype @ (FpType::S | FpType::D), op: op @ (FpBinaryOp::Fmax | FpBinaryOp::Fmin | FpBinaryOp::Fmaxnm | FpBinaryOp::Fminnm), rm, rn, rd } => {
                self.fp_with_slow(pc, |g, slow| {
                    g.fp_load(X0, ftype, rn);
                    g.fp_load(X1, ftype, rm);
                    g.min_max(ftype == FpType::D, matches!(op, FpBinaryOp::Fmax | FpBinaryOp::Fmaxnm), slow);
                    g.fp_store0(ftype, rd);
                });
                Some(false)
            }
            Insn::FpFromInt { ftype: ftype @ (FpType::S | FpType::D), unsigned: true, int64, frac_bits: 0, rn, rd } => {
                self.fp_with_slow(pc, |g, slow| {
                    g.ld(RCX, rn);
                    if int64 {
                        g.c.test_rr(R64(RCX), R64(RCX));
                        g.c.jcc_label(X::S, slow); // 2^63 and up
                    } else {
                        g.c.mov_rr(R32(RCX), R32(RCX));
                    }
                    if ftype == FpType::D { g.c.cvtsi2sd_r64(X0, R64(RCX)) } else { g.c.cvtsi2ss_r64(X0, R64(RCX)) }
                    g.fp_store0(ftype, rd);
                });
                Some(false)
            }
            Insn::SimdThreeSame { arr, op, rm, rn, rd } => self.three_same_more(arr, op, rm, rn, rd),
            Insn::SimdThreeDiff { arr, op, rm, rn, rd } => self.three_diff(arr, op, rm, rn, rd),
            Insn::SimdShiftImm { q, elem, op, shift, rn, rd } => self.shift_imm(q, elem_log2(elem), op, shift, rn, rd),
            Insn::SimdTwoReg { arr, op, rn, rd } => self.two_reg(arr, op, rn, rd),
            Insn::SimdAcross { arr, op, rn, rd } => self.across(arr, op, rn, rd),
            Insn::SimdPermute { q, size, op, rm, rn, rd } => self.permute(q, size, op, rm, rn, rd),
            Insn::SimdExt { q, imm4, rm, rn, rd } => {
                self.vload(X0, rn, q);
                self.vload(X1, rm, q);
                if q {
                    self.c.palignr_rr_imm(X1, X0, imm4);
                    self.vstore(rd, X1, true);
                } else {
                    self.c.punpcklqdq_rr(X0, X1);
                    self.c.psrldq_ri(X0, imm4);
                    self.vstore(rd, X0, false);
                }
                Some(false)
            }
            Insn::SimdByElement { q, scalar: false, elem, op, rm, index, rn, rd } => self.by_element(q, elem, op, rm, index, rn, rd, pc),
            Insn::SimdThreeSameFp { scalar: false, q, ftype: ftype @ (FpType::S | FpType::D), op, rm, rn, rd }
                if q || ftype == FpType::S => self.three_same_fp(q, ftype == FpType::D, op, rm, rn, rd, pc),
            Insn::SimdFpTwoReg { scalar: false, q, ftype: ftype @ (FpType::S | FpType::D), op, rn, rd }
                if q || ftype == FpType::S => self.two_reg_fp(q, ftype == FpType::D, op, rn, rd, pc),
            Insn::FpFma { ftype: ftype @ (FpType::S | FpType::D), op, rm, ra, rn, rd } if self.fma => {
                let d = ftype == FpType::D;
                self.fp_with_slow(pc, |g, slow| {
                    g.fp_load(X1, ftype, rn);
                    g.fp_load(X2, ftype, rm);
                    g.fp_load(X0, ftype, ra);
                    match (op, d) {
                        (FpFmaOp::Fmadd, false) => g.c.vfmadd231ss(X0, X1, X2),
                        (FpFmaOp::Fmadd, true) => g.c.vfmadd231sd(X0, X1, X2),
                        (FpFmaOp::Fmsub, false) => g.c.vfnmadd231ss(X0, X1, X2),
                        (FpFmaOp::Fmsub, true) => g.c.vfnmadd231sd(X0, X1, X2),
                        (FpFmaOp::Fnmadd, false) => g.c.vfnmsub231ss(X0, X1, X2),
                        (FpFmaOp::Fnmadd, true) => g.c.vfnmsub231sd(X0, X1, X2),
                        (FpFmaOp::Fnmsub, false) => g.c.vfmsub231ss(X0, X1, X2),
                        (FpFmaOp::Fnmsub, true) => g.c.vfmsub231sd(X0, X1, X2),
                    }
                    g.fp_check_result(ftype, slow, true);
                    g.fp_store0(ftype, rd);
                });
                Some(false)
            }
            _ => None,
        }
    }

    fn three_same_more(&mut self, arr: Arrangement, op: SimdThreeOp, rm: u8, rn: u8, rd: u8) -> Option<bool> {
        use SimdThreeOp::*;
        let (lane, q) = shape(arr)?;
        let ok = match op {
            Bit | Bif | Cmtst => true,
            Mla | Mls => lane == 1 || lane == 2,
            Sabd | Uabd | Saba | Uaba => lane < 3,
            Cmhi | Cmhs => true,
            Ushl => lane >= 2 && self.avx2,
            Sshl => lane == 2 && self.avx2,
            Sqdmulh | Sqrdmulh => lane == 1,
            Sqadd | Uqadd | Sqsub | Uqsub | Urhadd => lane < 2,
            Addp => true,
            Smaxp | Sminp | Umaxp | Uminp => lane < 3,
            _ => false,
        };
        if !ok {
            return None;
        }
        self.vload(X0, rn, q);
        self.vload(X1, rm, q);
        match op {
            Bit | Bif => {
                // rd ^= (rd ^ rn) & (rm or ~rm)
                self.c.movdqu_rm(X2, Self::vmem(rd));
                self.c.pxor_rr(X0, X2);
                if op == Bit {
                    self.c.pand_rr(X0, X1);
                } else {
                    self.c.pandn_rr(X1, X0);
                    self.c.movdqu_rr(X0, X1);
                }
                self.c.pxor_rr(X0, X2);
            }
            Cmtst => {
                self.c.pand_rr(X0, X1);
                self.c.pxor_rr(X1, X1);
                self.cmpeq(lane, X0, X1);
                self.not(X0, X1);
            }
            Mla | Mls => {
                if lane == 1 { self.c.pmullw_rr(X1, X0) } else { self.c.pmulld_rr(X1, X0) }
                self.c.movdqu_rm(X0, Self::vmem(rd));
                if op == Mla { self.add(lane, X0, X1) } else { self.sub(lane, X0, X1) }
            }
            Sqdmulh | Sqrdmulh => self.doubling_high(op == Sqrdmulh),
            Ushl | Sshl => {
                // The signed low byte of each lane of rm: left, or right when negative. Counts of
                // the lane size and more give 0 (or the sign), as on ARM.
                self.imm64(RAX, if lane == 2 { 0x0000_00ff_0000_00ff } else { 0xff });
                self.c.movq_xmm_r64(X2, R64(RAX));
                self.c.punpcklqdq_rr(X2, X2);
                self.c.pand_rr(X1, X2);
                self.c.pxor_rr(X3, X3);
                self.sub(lane, X3, X1);
                self.c.pand_rr(X3, X2);
                let w = lane == 3;
                self.vex_shift(0x47, w, X2, X0, X1); // left
                self.vex_shift(if op == Ushl { 0x45 } else { 0x46 }, w, X0, X0, X3); // right
                if op == Sshl {
                    // A left shift made the right one smear the sign: pick by the count's sign.
                    self.c.pslld_ri(X1, 24);
                    self.c.psrad_ri(X1, 31);
                    self.c.pand_rr(X0, X1);
                    self.c.pandn_rr(X1, X2);
                    self.c.movdqu_rr(X2, X1);
                }
                self.c.por_rr(X0, X2);
            }
            Cmhi | Cmhs if lane == 3 => {
                self.const128(X2, X2, 1 << 63, 1 << 63);
                self.c.pxor_rr(X0, X2);
                self.c.pxor_rr(X1, X2);
                if op == Cmhi {
                    self.cmpgt(3, X0, X1);
                } else {
                    self.cmpgt(3, X1, X0);
                    self.not(X1, X2);
                    self.c.movdqu_rr(X0, X1);
                }
            }
            Cmhs => {
                // a >= b  ==  max(a, b) == a
                self.max(lane, false, X1, X0);
                self.cmpeq(lane, X0, X1);
            }
            Cmhi => {
                // a > b  ==  !(min(a, b) == a)
                self.min(lane, false, X1, X0);
                self.cmpeq(lane, X0, X1);
                self.not(X0, X1);
            }
            Sabd | Uabd | Saba | Uaba => {
                let signed = matches!(op, Sabd | Saba);
                self.c.movdqu_rr(X2, X0);
                self.max(lane, signed, X0, X1);
                self.min(lane, signed, X2, X1);
                self.sub(lane, X0, X2);
                if matches!(op, Saba | Uaba) {
                    self.c.movdqu_rm(X1, Self::vmem(rd));
                    self.add(lane, X0, X1);
                }
            }
            Sqadd | Uqadd | Sqsub | Uqsub => {
                self.c.movdqu_rr(X2, X0);
                if matches!(op, Sqadd | Uqadd) { self.add(lane, X2, X1) } else { self.sub(lane, X2, X1) }
                match (op, lane) {
                    (Sqadd, 0) => self.c.paddsb_rr(X0, X1),
                    (Sqadd, _) => self.c.paddsw_rr(X0, X1),
                    (Uqadd, 0) => self.c.paddusb_rr(X0, X1),
                    (Uqadd, _) => self.c.paddusw_rr(X0, X1),
                    (Sqsub, 0) => self.c.psubsb_rr(X0, X1),
                    (Sqsub, _) => self.c.psubsw_rr(X0, X1),
                    (_, 0) => self.c.psubusb_rr(X0, X1),
                    (_, _) => self.c.psubusw_rr(X0, X1),
                }
                self.c.pcmpeqb_rr(X2, X0);
                self.qc_unless(X2);
            }
            Urhadd => if lane == 0 { self.c.pavgb_rr(X0, X1) } else { self.c.pavgw_rr(X0, X1) },
            Addp if lane == 0 => {
                self.unzip(lane, q);
                self.add(lane, X0, X2);
            }
            Smaxp | Umaxp => {
                self.unzip(lane, q);
                self.max(lane, op == Smaxp, X0, X2);
            }
            Sminp | Uminp => {
                self.unzip(lane, q);
                self.min(lane, op == Sminp, X0, X2);
            }
            Addp => {
                if !q {
                    self.c.punpcklqdq_rr(X0, X1);
                }
                let second = if q { X1 } else { X0 };
                match lane {
                    1 => self.c.phaddw_rr(X0, second),
                    2 => self.c.phaddd_rr(X0, second),
                    _ => {
                        self.c.movdqu_rr(X2, X0);
                        self.c.punpcklqdq_rr(X0, X1);
                        self.c.punpckhqdq_rr(X2, X1);
                        self.c.paddq_rr(X0, X2);
                    }
                }
            }
            _ => unreachable!(),
        }
        self.vstore(rd, X0, q);
        Some(false)
    }

    fn three_diff(&mut self, arr: Arrangement, op: SimdThreeDiffOp, rm: u8, rn: u8, rd: u8) -> Option<bool> {
        use SimdThreeDiffOp::*;
        let (lane, upper) = shape(arr)?; // the narrow lanes
        let signed = matches!(op, Saddl | Ssubl | Saddw | Ssubw | Smlal | Smlsl | Smull | Sabdl | Sabal);
        let mul = matches!(op, Smlal | Umlal | Smlsl | Umlsl | Smull | Umull);
        let ok = lane < 3
            && match op {
                Saddl | Uaddl | Ssubl | Usubl | Saddw | Uaddw | Ssubw | Usubw => true,
                Sabdl | Uabdl | Sabal | Uabal => lane < 2,
                _ => mul && (lane < 2 || !signed),
            };
        if !ok {
            return None;
        }
        self.vhalf(X1, rm, upper);
        self.widen(lane, signed, X1);
        if matches!(op, Saddw | Uaddw | Ssubw | Usubw) {
            self.vload(X0, rn, true);
        } else {
            self.vhalf(X0, rn, upper);
            self.widen(lane, signed, X0);
        }
        let wide = lane + 1;
        match op {
            Saddl | Uaddl | Saddw | Uaddw => self.add(wide, X0, X1),
            Ssubl | Usubl | Ssubw | Usubw => self.sub(wide, X0, X1),
            Sabdl | Uabdl | Sabal | Uabal => {
                self.c.movdqu_rr(X2, X0);
                self.max(wide, true, X0, X1);
                self.min(wide, true, X2, X1);
                self.sub(wide, X0, X2);
                if matches!(op, Sabal | Uabal) {
                    self.vload(X1, rd, true);
                    self.add(wide, X0, X1);
                }
            }
            _ => self.mul_accumulate(lane, matches!(op, Smlal | Umlal), matches!(op, Smlsl | Umlsl), rd),
        }
        self.vstore(rd, X0, true);
        Some(false)
    }

    /// X0 = X0 * X1 on widened lanes, then added to / subtracted from v[rd].
    fn mul_accumulate(&mut self, lane: u8, plus: bool, minus: bool, rd: u8) {
        match lane {
            0 => self.c.pmullw_rr(X0, X1),
            1 => self.c.pmulld_rr(X0, X1),
            _ => self.c.pmuludq_rr(X0, X1),
        }
        if plus || minus {
            self.vload(X1, rd, true);
            if plus {
                self.add(lane + 1, X0, X1);
            } else {
                self.sub(lane + 1, X1, X0);
                self.c.movdqu_rr(X0, X1);
            }
        }
    }

    /// `lane` is the operand size; for narrowing and widening shifts the narrow one.
    fn shift_imm(&mut self, q: bool, lane: u8, op: SimdShiftOp, sh: u8, rn: u8, rd: u8) -> Option<bool> {
        use SimdShiftOp::*;
        match op {
            Sshll | Ushll if lane < 3 => {
                self.vhalf(X0, rn, q);
                self.widen(lane, op == Sshll, X0);
                if sh > 0 {
                    self.shift_l(lane + 1, X0, sh);
                }
                self.vstore(rd, X0, true);
            }
            Sshr | Ushr | Shl | Ssra | Usra => {
                let signed = matches!(op, Sshr | Ssra);
                if lane == 3 && (signed || !q) {
                    return None;
                }
                self.vload(X0, rn, q);
                match op {
                    Shl if lane == 0 => {
                        self.c.psllw_ri(X0, sh);
                        self.byte_mask(X1, 0xff << sh);
                        self.c.pand_rr(X0, X1);
                    }
                    Shl => self.shift_l(lane, X0, sh),
                    _ => self.shift_right(lane, signed, X0, X1, sh),
                }
                if matches!(op, Ssra | Usra) {
                    self.c.movdqu_rm(X1, Self::vmem(rd));
                    self.add(lane, X0, X1);
                }
                self.vstore(rd, X0, q);
            }
            Srshr | Urshr | Srsra | Ursra if lane < 3 => {
                let signed = matches!(op, Srshr | Srsra);
                self.vload(X0, rn, q);
                // (x >> n) plus the last bit shifted out: x + round could overflow.
                self.c.movdqu_rr(X2, X0);
                self.shift_right(lane, signed, X0, X1, sh);
                self.shift_right(lane, false, X2, X1, sh - 1);
                if lane == 0 {
                    self.byte_mask(X1, 1);
                } else {
                    self.round_bit(lane, 0);
                }
                self.c.pand_rr(X2, X1);
                self.add(lane, X0, X2);
                if matches!(op, Srsra | Ursra) {
                    self.c.movdqu_rm(X1, Self::vmem(rd));
                    self.add(lane, X0, X1);
                }
                self.vstore(rd, X0, q);
            }
            Shrn | Rshrn if lane < 3 => {
                self.vload(X0, rn, true);
                if op == Rshrn {
                    self.round_bit(lane + 1, sh - 1);
                    self.add(lane + 1, X0, X1);
                }
                self.shift_r(lane + 1, X0, sh);
                self.narrow(lane, X0);
                self.store_narrowed(rd, X0, q);
            }
            Sqshrn | Sqrshrn | Uqshrn | Uqrshrn | Sqshrun | Sqrshrun if lane < 2 => {
                let round = matches!(op, Sqrshrn | Uqrshrn | Sqrshrun);
                if round && sh < 2 {
                    return None; // adding the rounding bit could overflow
                }
                let signed = !matches!(op, Uqshrn | Uqrshrn);
                self.vload(X0, rn, true);
                let right = |g: &mut Gen, n: u8| match (signed, lane) {
                    (true, 0) => g.c.psraw_ri(X0, n),
                    (true, _) => g.c.psrad_ri(X0, n),
                    _ => g.shift_r(lane + 1, X0, n),
                };
                if round {
                    // ((x >> (n-1)) + 1) >> 1
                    right(self, sh - 1);
                    self.round_bit(lane + 1, 0);
                    self.add(lane + 1, X0, X1);
                    right(self, 1);
                } else {
                    right(self, sh);
                }
                // Saturate, then widen again: lanes that changed saturated.
                self.saturate(lane, matches!(op, Sqshrn | Sqrshrn), rd, q);
            }
            _ => return None,
        }
        Some(false)
    }

    /// X0's lanes (twice the size of `lane`, signed) saturated into v[rd] (the high half for "2" forms).
    fn saturate(&mut self, lane: u8, signed: bool, rd: u8, upper: bool) {
        self.c.movdqu_rr(X2, X0);
        match (signed, lane) {
            (true, 0) => self.c.packsswb_rr(X0, X0),
            (true, _) => self.c.packssdw_rr(X0, X0),
            (false, 0) => self.c.packuswb_rr(X0, X0),
            (false, _) => self.c.packusdw_rr(X0, X0),
        }
        self.c.movdqu_rr(X1, X0);
        self.widen(lane, signed, X1);
        self.c.pcmpeqb_rr(X1, X2);
        self.qc_unless(X1);
        self.store_narrowed(rd, X0, upper);
    }

    /// From X0 and X1: X0 = their even lanes, X2 = their odd lanes (twice over for 64-bit forms).
    fn unzip(&mut self, lane: u8, q: bool) {
        if !q {
            self.c.punpcklqdq_rr(X0, X1);
            self.c.movdqu_rr(X1, X0);
        }
        self.c.movdqu_rr(X2, X0);
        match lane {
            3 => {
                self.c.punpcklqdq_rr(X0, X1);
                self.c.punpckhqdq_rr(X2, X1);
            }
            2 => {
                self.c.shufps_rr_imm(X0, X1, 0b10_00_10_00);
                self.c.shufps_rr_imm(X2, X1, 0b11_01_11_01);
            }
            _ => {
                let bits = 8u8 << lane;
                self.c.movdqu_rr(X3, X1);
                for x in [X0, X1] {
                    self.shift_l(lane + 1, x, bits);
                }
                for x in [X0, X1, X2, X3] {
                    self.shift_r(lane + 1, x, bits);
                }
                if lane == 0 {
                    self.c.packuswb_rr(X0, X1);
                    self.c.packuswb_rr(X2, X3);
                } else {
                    self.c.packusdw_rr(X0, X1);
                    self.c.packusdw_rr(X2, X3);
                }
            }
        }
    }

    /// x = the sign bit of every float lane, or everything but it.
    fn sign_bits(&mut self, d: bool, x: Xmm, others: bool) {
        self.ones(x);
        match (d, others) {
            (false, false) => self.c.pslld_ri(x, 31),
            (false, true) => self.c.psrld_ri(x, 1),
            (true, false) => self.c.psllq_ri(x, 63),
            (true, true) => self.c.psrlq_ri(x, 1),
        }
    }

    /// Every byte of x = `b`.
    fn byte_mask(&mut self, x: Xmm, b: u32) {
        let v = (b & 0xff) as u64 * 0x0101_0101_0101_0101;
        self.const128(x, x, v, v);
    }

    /// Lanes of x shifted right by 0 up to their size (signed: not for 64-bit lanes).
    fn shift_right(&mut self, lane: u8, signed: bool, x: Xmm, tmp: Xmm, n: u8) {
        match (lane, signed) {
            (0, _) => {
                let n = if signed { n.min(7) } else { n };
                self.c.psrlw_ri(x, n);
                self.byte_mask(tmp, 0xff >> n);
                self.c.pand_rr(x, tmp);
                if signed {
                    // The sign bit is at 0x80 >> n: extend it.
                    self.byte_mask(tmp, 0x80 >> n);
                    self.c.pxor_rr(x, tmp);
                    self.c.psubb_rr(x, tmp);
                }
            }
            (1, true) => self.c.psraw_ri(x, n),
            (_, true) => self.c.psrad_ri(x, n),
            _ => self.shift_r(lane, x, n),
        }
    }

    /// VEX.128.66.0F38 shift by per-lane counts: d = a shifted by b (registers 0..7).
    fn vex_shift(&mut self, op: u8, w: bool, d: Xmm, a: Xmm, b: Xmm) {
        self.c.raw(&[0xC4, 0xE2, (w as u8) << 7 | (!a.0 & 15) << 3 | 1, op, 0xC0 | d.0 << 3 | b.0]);
    }

    /// X0 = the high half of 2 * X0 * X1 in signed 16-bit lanes, saturated. Clobbers X1..X3, RAX, RCX.
    fn doubling_high(&mut self, round: bool) {
        if round {
            self.c.pmulhrsw_rr(X0, X1);
        } else {
            self.c.movdqu_rr(X2, X0);
            self.c.pmulhw_rr(X0, X1);
            self.c.pmullw_rr(X2, X1);
            self.c.psllw_ri(X0, 1);
            self.c.psrlw_ri(X2, 15);
            self.c.por_rr(X0, X2);
        }
        // Only -32768 * -32768 gives 0x8000, which has to be 0x7fff.
        self.const128(X1, X1, 0x8000_8000_8000_8000, 0x8000_8000_8000_8000);
        self.c.pcmpeqw_rr(X1, X0);
        self.c.pxor_rr(X0, X1);
        self.not(X1, X3);
        self.qc_unless(X1);
    }

    /// rn += the post-index step: `bytes`, or xm.
    fn advance(&mut self, rm: u8, bytes: i64, rn: u8) {
        self.ld_sp(RAX, rn);
        if rm == 31 {
            self.c.add_ri(R64(RAX), bytes);
        } else {
            let step = self.src(RCX, rm);
            self.c.add_rr(R64(RAX), R64(step));
        }
        self.st_sp(RAX, rn);
    }

    /// LD2/LD4/ST2/ST4 as repeated interleaving, LD3/ST3 with byte shuffles.
    ///
    /// Taking all the bytes as one sequence, interleaving its two halves rotates the bits of an
    /// element's position left by one. ST-n is log2(n) such steps, LD-n log2(lanes per register).
    fn structures(&mut self, q: bool, load: bool, size: u8, n: u8, rn: u8, rt: u8) -> bool {
        let reg = |i: usize| (rt + i as u8) & 31;
        let width = if q { 16 } else { 8 };
        self.ld_sp(RSI, rn);
        if n == 3 {
            // Byte `b` of register `r` is byte `from(r, b)` of memory.
            let from = |r: usize, b: usize| ((b >> size) * 3 + r << size) + (b & ((1 << size) - 1));
            let load_part = |g: &mut Gen, x: Xmm, i: usize| {
                let m = Mem::base_disp(R64(RSI), i as i32 * width);
                match (load, q) {
                    (true, true) => g.c.movdqu_rm(x, m),
                    (true, false) => g.c.movq_xmm_m(x, m),
                    (false, _) => g.vload(x, reg(i), q),
                }
            };
            let w = width as usize;
            for out in 0..3 {
                for i in 0..3 {
                    let mut mask = [0x80u8; 16];
                    for b in 0..w {
                        if load {
                            let f = from(out, b);
                            if f / w == i { mask[b] = (f % w) as u8; }
                        } else {
                            let f = from(i, b);
                            if f / w == out { mask[f % w] = b as u8; }
                        }
                    }
                    let k = u128::from_le_bytes(mask);
                    let acc = Xmm(5 + out as u8);
                    load_part(self, X0, i);
                    self.const128(X1, X2, k as u64, (k >> 64) as u64);
                    self.c.pshufb_rr(X0, X1);
                    if i == 0 { self.c.movdqu_rr(acc, X0) } else { self.c.por_rr(acc, X0) }
                }
            }
            for out in 0..3 {
                let acc = Xmm(5 + out as u8);
                let m = Mem::base_disp(R64(RSI), out as i32 * width);
                match (load, q) {
                    (true, _) => self.vstore(reg(out), acc, q),
                    (false, true) => self.c.movdqu_mr(m, acc),
                    (false, false) => self.c.movq_m_xmm(m, acc),
                }
            }
            return true;
        }
        let count = n as usize * width as usize / 16; // xmm registers in use
        let mut r: Vec<Xmm> = (0..count as u8).map(Xmm).collect();
        let mut spare = Xmm(4);
        for i in 0..count {
            if load {
                self.c.movdqu_rm(r[i], Mem::base_disp(R64(RSI), 16 * i as i32));
            } else if q {
                self.vload(r[i], reg(i), true);
            } else {
                self.vload(r[i], reg(2 * i), false);
                self.vload(spare, reg(2 * i + 1), false);
                self.c.punpcklqdq_rr(r[i], spare);
            }
        }
        let steps = if load { (width as u32 >> size).trailing_zeros() } else { (n as u32).trailing_zeros() };
        for _ in 0..steps {
            if count == 1 {
                self.c.movdqu_rr(spare, r[0]);
                self.c.psrldq_ri(spare, 8);
                self.zip(size, false, r[0], spare);
                continue;
            }
            let half = count / 2;
            let mut next = Vec::with_capacity(count);
            for i in 0..half {
                let (a, b) = (r[i], r[i + half]);
                self.c.movdqu_rr(spare, a);
                self.zip(size, false, a, b);
                self.zip(size, true, spare, b);
                next.extend([a, spare]);
                spare = b;
            }
            r = next;
        }
        for i in 0..count {
            if !load {
                self.c.movdqu_mr(Mem::base_disp(R64(RSI), 16 * i as i32), r[i]);
            } else if q {
                self.vstore(reg(i), r[i], true);
            } else {
                self.c.movdqu_rr(spare, r[i]);
                self.c.psrldq_ri(spare, 8);
                self.vstore(reg(2 * i), r[i], false);
                self.vstore(reg(2 * i + 1), spare, false);
            }
        }
        true
    }

    fn zip(&mut self, size: u8, high: bool, a: Xmm, b: Xmm) {
        match (size, high) {
            (0, false) => self.c.punpcklbw_rr(a, b), (0, true) => self.c.punpckhbw_rr(a, b),
            (1, false) => self.c.punpcklwd_rr(a, b), (1, true) => self.c.punpckhwd_rr(a, b),
            (2, false) => self.c.punpckldq_rr(a, b), (2, true) => self.c.punpckhdq_rr(a, b),
            (_, false) => self.c.punpcklqdq_rr(a, b), (_, true) => self.c.punpckhqdq_rr(a, b),
        }
    }

    /// LDXP/STXP, two registers of 8 (`x`) or 4 bytes.
    fn exclusive_pair(&mut self, x: bool, load: bool, rs: u8, rt2: u8, rn: u8, rt: u8) {
        use tachyon_x86emit::Width::Q;
        let field = |o: usize| cpu_mem(o as i32);
        let (xaddr, xsize) = (field(offset_of!(Cpu, xaddr)), field(offset_of!(Cpu, xsize)));
        let (lo, hi) = (field(offset_of!(Cpu, xval_lo)), field(offset_of!(Cpu, xval_hi)));
        let bytes = if x { 16 } else { 8 };
        self.ld_sp(RSI, rn);
        let m = Mem::base(R64(RSI));
        if load {
            self.c.mov_rm(R64(RAX), m);
            if x { self.c.mov_rm(R64(RDX), Mem::base_disp(R64(RSI), 8)) } else { self.c.xor_rr(R32(RDX), R32(RDX)) }
            self.c.mov_mr(lo, R64(RAX));
            self.c.mov_mr(hi, R64(RDX));
            self.c.mov_mr(xaddr, R64(RSI));
            self.c.mov_mi(xsize, Q, bytes);
            if !x {
                self.c.mov_rr(R64(RDX), R64(RAX));
                self.c.shr_ri(R64(RDX), 32);
                self.c.mov_rr(R32(RAX), R32(RAX));
            }
            self.st(RAX, rt);
            self.st(RDX, rt2);
            return;
        }
        let (fail, done) = (self.c.new_label(), self.c.new_label());
        self.c.cmp_rm(R64(RSI), xaddr);
        self.c.jcc_label(X::NE, fail);
        self.c.mov_ri(R32(RCX), bytes);
        self.c.cmp_rm(R64(RCX), xsize);
        self.c.jcc_label(X::NE, fail);
        self.c.mov_rm(R64(RAX), lo);
        if x {
            self.c.mov_rm(R64(RDX), hi);
            self.ld(RCX, rt2);
            self.ld(RDI, rt);
            // cmpxchg16b takes the new low half in RBX, which holds the Cpu.
            self.c.mov_rr(R64(R8_), R64::RBX);
            self.c.mov_rr(R64::RBX, R64(RDI));
            self.c.lock_cmpxchg16b(m);
            self.c.mov_rr(R64::RBX, R64(R8_));
        } else {
            self.ld(RDX, rt);
            self.c.mov_rr(R32(RDX), R32(RDX));
            self.ld(RCX, rt2);
            self.c.shl_ri(R64(RCX), 32);
            self.c.or_rr(R64(RDX), R64(RCX));
            self.c.lock_cmpxchg_mr(m, R64(RDX));
        }
        self.c.setcc(X::NE, R8(RAX));
        self.c.movzx_r32_r8(R32(RAX), R8(RAX));
        self.c.jmp_label(done);
        self.c.bind_label(fail);
        self.c.mov_ri(R32(RAX), 1);
        self.c.bind_label(done);
        self.c.mov_mi(xaddr, Q, 0); // the monitor is consumed either way
        self.st(RAX, rs);
    }

    /// X0 = the larger (smaller) of X0 and X1 in every lane; a NaN leaves for `slow`.
    fn min_max(&mut self, d: bool, max: bool, slow: Label) {
        // NaNs go to the interpreter, before min/max can flag a quiet one as invalid.
        self.c.movdqu_rr(X2, X0);
        if d { self.c.cmppd_rr_imm(X2, X1, 3) } else { self.c.cmpps_rr_imm(X2, X1, 3) }
        self.leave_if_any(d, X2, slow);
        // Either order gives the same number except for (+0, -0): merge the signs.
        self.c.movdqu_rr(X2, X0);
        match (d, max) {
            (false, true) => { self.c.maxps_rr(X0, X1); self.c.maxps_rr(X1, X2); }
            (false, false) => { self.c.minps_rr(X0, X1); self.c.minps_rr(X1, X2); }
            (true, true) => { self.c.maxpd_rr(X0, X1); self.c.maxpd_rr(X1, X2); }
            (true, false) => { self.c.minpd_rr(X0, X1); self.c.minpd_rr(X1, X2); }
        }
        if max { self.c.pand_rr(X0, X1) } else { self.c.por_rr(X0, X1) }
    }

    /// X1 = 1 << bit in every lane.
    fn round_bit(&mut self, lane: u8, bit: u8) {
        self.ones(X1);
        self.shift_r(lane, X1, (8 << lane) - 1);
        if bit > 0 {
            self.shift_l(lane, X1, bit);
        }
    }

    fn two_reg(&mut self, arr: Arrangement, op: SimdTwoOp, rn: u8, rd: u8) -> Option<bool> {
        use SimdTwoOp::*;
        let (lane, q) = shape(arr)?;
        if op == Xtn {
            if lane > 2 {
                return None;
            }
            self.vload(X0, rn, true);
            self.narrow(lane, X0);
            self.store_narrowed(rd, X0, q);
            return Some(false);
        }
        if matches!(op, Sqxtn | Uqxtn | Sqxtun) {
            if lane > 1 {
                return None;
            }
            self.vload(X0, rn, true);
            if op == Uqxtn {
                // The pack instructions take signed lanes: clamp first, and flag what that changed.
                let top = if lane == 0 { 0x00ff_00ff_00ff_00ff } else { 0x0000_ffff_0000_ffff };
                self.const128(X1, X1, top, top);
                self.c.movdqu_rr(X2, X0);
                self.min(lane + 1, false, X0, X1);
                self.c.pcmpeqb_rr(X2, X0);
                self.qc_unless(X2);
            }
            self.saturate(lane, op == Sqxtn, rd, q);
            return Some(false);
        }
        let ok = match op {
            Uaddlp | Uadalp if lane == 1 || lane == 2 => true,
            Saddlp | Sadalp => lane < 2,
            Mvn | Neg | CmgtZero | CmgeZero | CmeqZero | CmleZero | CmltZero | Rev16 | Rev32 | Rev64 => true,
            Abs => lane < 3,
            Cnt | Uaddlp | Uadalp => lane == 0,
            _ => false,
        };
        if !ok {
            return None;
        }
        self.vload(X0, rn, q);
        match op {
            Mvn => self.not(X0, X1),
            Neg => {
                self.c.pxor_rr(X1, X1);
                self.sub(lane, X1, X0);
                self.c.movdqu_rr(X0, X1);
            }
            Abs => match lane { 0 => self.c.pabsb_rr(X0, X0), 1 => self.c.pabsw_rr(X0, X0), _ => self.c.pabsd_rr(X0, X0) },
            CmeqZero => {
                self.c.pxor_rr(X1, X1);
                self.cmpeq(lane, X0, X1);
            }
            CmgtZero | CmleZero => {
                self.c.pxor_rr(X1, X1);
                self.cmpgt(lane, X0, X1);
                if op == CmleZero {
                    self.not(X0, X1);
                }
            }
            CmltZero | CmgeZero => {
                self.c.pxor_rr(X1, X1);
                self.cmpgt(lane, X1, X0);
                self.c.movdqu_rr(X0, X1);
                if op == CmgeZero {
                    self.not(X0, X1);
                }
            }
            Rev16 | Rev32 | Rev64 => {
                let group: u64 = match op { Rev16 => 2, Rev32 => 4, _ => 8 };
                let size = 1u64 << lane;
                let half = |base: u64| (0..8u64).fold(0u64, |v, i| {
                    let i = i + base;
                    let (g, within) = (i / group * group, i % group);
                    v | (g + (group - size - within / size * size) + within % size) << (8 * (i - base))
                });
                self.const128(X1, X2, half(0), half(8));
                self.c.pshufb_rr(X0, X1);
            }
            Cnt => {
                self.const128(X1, X1, 0x0f0f_0f0f_0f0f_0f0f, 0x0f0f_0f0f_0f0f_0f0f);
                self.c.movdqu_rr(X2, X0);
                self.c.psrlw_ri(X2, 4);
                self.c.pand_rr(X0, X1);
                self.c.pand_rr(X2, X1);
                self.const128(X3, X4, 0x0302_0201_0201_0100, 0x0403_0302_0302_0201);
                self.c.movdqu_rr(X4, X3);
                self.c.pshufb_rr(X3, X0);
                self.c.pshufb_rr(X4, X2);
                self.c.paddb_rr(X3, X4);
                self.c.movdqu_rr(X0, X3);
            }
            Saddlp | Sadalp | Uaddlp | Uadalp if lane > 0 || matches!(op, Saddlp | Sadalp) => {
                // Even lanes and odd lanes, each widened in place.
                let (signed, bits) = (matches!(op, Saddlp | Sadalp), 8 << lane);
                self.c.movdqu_rr(X2, X0);
                self.shift_l(lane + 1, X0, bits);
                self.shift_right(lane + 1, signed, X0, X1, bits);
                self.shift_right(lane + 1, signed, X2, X1, bits);
                self.add(lane + 1, X0, X2);
                if matches!(op, Sadalp | Uadalp) {
                    self.c.movdqu_rm(X1, Self::vmem(rd));
                    self.add(lane + 1, X0, X1);
                }
            }
            Uaddlp | Uadalp => {
                self.const128(X1, X1, 0x0101_0101_0101_0101, 0x0101_0101_0101_0101);
                self.c.pmaddubsw_rr(X0, X1);
                if op == Uadalp {
                    self.c.movdqu_rm(X1, Self::vmem(rd));
                    self.c.paddw_rr(X0, X1);
                }
            }
            _ => unreachable!(),
        }
        self.vstore(rd, X0, q);
        Some(false)
    }

    fn across(&mut self, arr: Arrangement, op: SimdAcrossOp, rn: u8, rd: u8) -> Option<bool> {
        let (lane, q) = shape(arr)?;
        if !matches!((op, lane), (SimdAcrossOp::Uaddlv, 0) | (SimdAcrossOp::Addv, 0 | 2)) {
            return None;
        }
        self.vload(X0, rn, q);
        if lane == 0 {
            self.c.pxor_rr(X1, X1);
            self.c.psadbw_rr(X0, X1);
            self.c.pshufd_rr_imm(X1, X0, 0xEE);
            self.c.paddd_rr(X0, X1);
        } else {
            self.c.pshufd_rr_imm(X1, X0, 0xEE);
            self.c.paddd_rr(X0, X1);
            self.c.pshufd_rr_imm(X1, X0, 0x55);
            self.c.paddd_rr(X0, X1);
        }
        self.c.movd_r32_xmm(R32(RAX), X0);
        if op == SimdAcrossOp::Addv && lane == 0 {
            self.c.and_ri(R32(RAX), 0xff);
        }
        self.store_scalar_rax(rd);
        Some(false)
    }

    /// The byte and halfword permutes, and the 64-bit forms, the main translator leaves out.
    fn permute(&mut self, q: bool, size: u8, op: SimdPermuteOp, rm: u8, rn: u8, rd: u8) -> Option<bool> {
        use SimdPermuteOp::*;
        if size > 2 {
            return None;
        }
        self.vload(X0, rn, q);
        self.vload(X1, rm, q);
        let bits = 8u8 << size;
        match op {
            Zip1 | Zip2 => {
                if q {
                    // Handled before; emitted loads are harmless but this keeps the contract simple.
                    match (size, op == Zip2) {
                        (0, false) => self.c.punpcklbw_rr(X0, X1), (0, true) => self.c.punpckhbw_rr(X0, X1),
                        (1, false) => self.c.punpcklwd_rr(X0, X1), (1, true) => self.c.punpckhwd_rr(X0, X1),
                        (_, false) => self.c.punpckldq_rr(X0, X1), (_, true) => self.c.punpckhdq_rr(X0, X1),
                    }
                } else {
                    match size { 0 => self.c.punpcklbw_rr(X0, X1), 1 => self.c.punpcklwd_rr(X0, X1), _ => self.c.punpckldq_rr(X0, X1) }
                    if op == Zip2 {
                        self.c.psrldq_ri(X0, 8);
                    }
                }
            }
            Trn1 | Trn2 => {
                // Pairs of lanes as one lane of twice the size.
                if op == Trn1 {
                    self.shift_l(size + 1, X0, bits);
                    self.shift_r(size + 1, X0, bits);
                    self.shift_l(size + 1, X1, bits);
                } else {
                    self.shift_r(size + 1, X0, bits);
                    self.shift_r(size + 1, X1, bits);
                    self.shift_l(size + 1, X1, bits);
                }
                self.c.por_rr(X0, X1);
            }
            Uzp1 | Uzp2 => {
                if !q {
                    self.c.punpcklqdq_rr(X0, X1);
                    self.c.movdqu_rr(X1, X0);
                }
                if size == 2 {
                    self.c.shufps_rr_imm(X0, X1, if op == Uzp2 { 0b11_01_11_01 } else { 0b10_00_10_00 });
                } else {
                    for x in [X0, X1] {
                        if op == Uzp1 {
                            self.shift_l(size + 1, x, bits);
                        }
                        self.shift_r(size + 1, x, bits);
                    }
                    if size == 0 { self.c.packuswb_rr(X0, X1) } else { self.c.packusdw_rr(X0, X1) }
                }
            }
        }
        self.vstore(rd, X0, q);
        Some(false)
    }

    #[allow(clippy::too_many_arguments)]
    fn by_element(&mut self, q: bool, elem: ElemSize, op: SimdByElementOp, rm: u8, index: u8, rn: u8, rd: u8, pc: u64) -> Option<bool> {
        use SimdByElementOp::*;
        let lane = elem_log2(elem);
        match op {
            Fmla | Fmls if self.fma && (elem == ElemSize::S || (elem == ElemSize::D && q)) => {
                let d = elem == ElemSize::D;
                self.fp_with_slow(pc, |g, slow| {
                    g.vload(X1, rn, q);
                    g.splat(X2, rm, elem, index);
                    if !q {
                        g.c.movq_xmm_xmm(X2, X2);
                    }
                    g.vload(X0, rd, q);
                    g.fused(d, op == Fmls);
                    g.check_lanes(d, X0, X3, true, slow);
                    g.vstore(rd, X0, q);
                });
            }
            Mul | Mla | Mls if lane == 1 || lane == 2 => {
                self.vload(X0, rn, q);
                self.splat(X1, rm, elem, index);
                if lane == 1 { self.c.pmullw_rr(X1, X0) } else { self.c.pmulld_rr(X1, X0) }
                if op == Mul {
                    self.vstore(rd, X1, q);
                } else {
                    self.c.movdqu_rm(X0, Self::vmem(rd));
                    if op == Mla { self.add(lane, X0, X1) } else { self.sub(lane, X0, X1) }
                    self.vstore(rd, X0, q);
                }
            }
            Smull | Umull | Smlal | Umlal | Smlsl | Umlsl if lane == 1 || (lane == 2 && matches!(op, Umull | Umlal | Umlsl)) => {
                let signed = matches!(op, Smull | Smlal | Smlsl);
                self.vhalf(X0, rn, q);
                self.widen(lane, signed, X0);
                self.splat(X1, rm, elem, index);
                self.widen(lane, signed, X1);
                self.mul_accumulate(lane, matches!(op, Smlal | Umlal), matches!(op, Smlsl | Umlsl), rd);
                self.vstore(rd, X0, true);
            }
            Sqdmulh | Sqrdmulh if lane == 1 => {
                self.vload(X0, rn, q);
                self.splat(X1, rm, elem, index);
                if !q {
                    self.c.movq_xmm_xmm(X1, X1);
                }
                self.doubling_high(op == Sqrdmulh);
                self.vstore(rd, X0, q);
            }
            _ => return None,
        }
        Some(false)
    }

    /// X0 += X1 * X2 (or -=), fused.
    fn fused(&mut self, d: bool, negate: bool) {
        match (d, negate) {
            (false, false) => self.c.vfmadd231ps(X0, X1, X2),
            (false, true) => self.c.vfnmadd231ps(X0, X1, X2),
            (true, false) => self.c.vfmadd231pd(X0, X1, X2),
            (true, true) => self.c.vfnmadd231pd(X0, X1, X2),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn three_same_fp(&mut self, q: bool, d: bool, op: SimdThreeFpOp, rm: u8, rn: u8, rd: u8, pc: u64) -> Option<bool> {
        use SimdThreeFpOp::*;
        match op {
            Fmla | Fmls if self.fma => self.fp_with_slow(pc, |g, slow| {
                g.vload(X1, rn, q);
                g.vload(X2, rm, q);
                g.vload(X0, rd, q);
                g.fused(d, op == Fmls);
                g.check_lanes(d, X0, X3, true, slow);
                g.vstore(rd, X0, q);
            }),
            Frecps | Frsqrts if self.fma => self.fp_with_slow(pc, |g, slow| {
                // 2 - n*m, and (3 - n*m) / 2 as 1.5 - (n/2)*m so that it overflows only when the
                // result does. Halving n is exact unless n is about to go subnormal.
                g.vload(X1, rn, q);
                g.vload(X2, rm, q);
                if op == Frsqrts {
                    let abs = if d { 0x7fff_ffff_ffff_ffff } else { 0x7fff_ffff_7fff_ffff };
                    let least = if d { 0x0020_0000_0000_0000 } else { 0x0100_0000_0100_0000 };
                    let half = if d { 0x3fe0_0000_0000_0000 } else { 0x3f00_0000_3f00_0000 };
                    g.const128(X0, X0, abs, abs);
                    g.c.pand_rr(X0, X1);
                    g.const128(X4, X4, least, if q { least } else { 0 });
                    g.cmpgt(if d { 3 } else { 2 }, X4, X0);
                    g.leave_if_any(d, X4, slow);
                    g.const128(X4, X4, half, half);
                    if d { g.c.mulpd_rr(X1, X4) } else { g.c.mulps_rr(X1, X4) }
                }
                let k = match (op, d) {
                    (Frecps, false) => 0x4000_0000_4000_0000,
                    (Frecps, true) => 0x4000_0000_0000_0000,
                    (_, false) => 0x3fc0_0000_3fc0_0000,
                    _ => 0x3ff8_0000_0000_0000,
                };
                g.const128(X0, X0, k, k);
                g.fused(d, true);
                g.check_lanes(d, X0, X3, true, slow);
                g.vstore(rd, X0, q);
            }),
            Fmax | Fmin | Fmaxnm | Fminnm => self.fp_with_slow(pc, |g, slow| {
                g.vload(X0, rn, q);
                g.vload(X1, rm, q);
                g.min_max(d, matches!(op, Fmax | Fmaxnm), slow);
                g.vstore(rd, X0, q);
            }),
            Faddp | Fmaxp | Fminp | Fmaxnmp | Fminnmp => self.fp_with_slow(pc, |g, slow| {
                g.vload(X0, rn, q);
                g.vload(X1, rm, q);
                g.unzip(if d { 3 } else { 2 }, q);
                if op == Faddp {
                    if d { g.c.addpd_rr(X0, X2) } else { g.c.addps_rr(X0, X2) }
                    g.check_lanes(d, X0, X3, false, slow);
                } else {
                    g.c.movdqu_rr(X1, X2);
                    g.min_max(d, matches!(op, Fmaxp | Fmaxnmp), slow);
                }
                g.vstore(rd, X0, q);
            }),
            Fabd => self.fp_with_slow(pc, |g, slow| {
                g.vload(X0, rn, q);
                g.vload(X1, rm, q);
                if d { g.c.subpd_rr(X0, X1) } else { g.c.subps_rr(X0, X1) }
                g.check_lanes(d, X0, X3, false, slow);
                g.sign_bits(d, X1, true);
                g.c.pand_rr(X0, X1);
                g.vstore(rd, X0, q);
            }),
            Fdiv if !q => self.fp_with_slow(pc, |g, slow| {
                // Both halves the same: the unused one must not divide 0 by 0.
                for (x, r) in [(X0, rn), (X1, rm)] {
                    g.vload(x, r, false);
                    g.c.punpcklqdq_rr(x, x);
                }
                g.c.divps_rr(X0, X1);
                g.check_lanes(false, X0, X3, false, slow);
                g.vstore(rd, X0, false);
            }),
            Facge | Facgt => self.fp_with_slow(pc, |g, _| {
                g.vload(X0, rn, q);
                g.vload(X1, rm, q);
                g.sign_bits(d, X2, true);
                g.c.pand_rr(X0, X2);
                g.c.pand_rr(X1, X2);
                let k = if op == Facgt { 1 } else { 2 };
                if d { g.c.cmppd_rr_imm(X1, X0, k) } else { g.c.cmpps_rr_imm(X1, X0, k) }
                g.vstore(rd, X1, q);
            }),
            Fcmeq | Fcmge | Fcmgt => self.fp_with_slow(pc, |g, _| {
                g.vload(X0, rn, q);
                g.vload(X1, rm, q);
                // Predicates 1 (<) and 2 (<=) raise invalid for quiet NaNs, 0 (==) does not: as on ARM.
                let (a, b, k) = match op { Fcmeq => (X0, X1, 0), Fcmgt => (X1, X0, 1), _ => (X1, X0, 2) };
                if d { g.c.cmppd_rr_imm(a, b, k) } else { g.c.cmpps_rr_imm(a, b, k) }
                g.vstore(rd, a, q);
            }),
            _ => return None,
        }
        Some(false)
    }

    fn two_reg_fp(&mut self, q: bool, d: bool, op: SimdFpTwoOp, rn: u8, rd: u8, pc: u64) -> Option<bool> {
        use SimdFpTwoOp::*;
        match op {
            FcmgtZero | FcmgeZero | FcmeqZero | FcmleZero | FcmltZero => self.fp_with_slow(pc, |g, _| {
                g.vload(X0, rn, q);
                g.c.pxor_rr(X1, X1);
                let (a, b, k) = match op {
                    FcmeqZero => (X0, X1, 0),
                    FcmltZero => (X0, X1, 1),
                    FcmleZero => (X0, X1, 2),
                    FcmgtZero => (X1, X0, 1),
                    _ => (X1, X0, 2),
                };
                if d { g.c.cmppd_rr_imm(a, b, k) } else { g.c.cmpps_rr_imm(a, b, k) }
                g.vstore(rd, a, q);
            }),
            Fabs | Fneg => {
                self.vload(X0, rn, q);
                self.sign_bits(d, X1, op == Fabs);
                if op == Fabs { self.c.pand_rr(X0, X1) } else { self.c.pxor_rr(X0, X1) }
                self.vstore(rd, X0, q);
            }
            Frintn | Frintm | Frintp | Frintz => {
                let mode = round_mode(op)?;
                self.fp_with_slow(pc, |g, slow| {
                    g.vload(X0, rn, q);
                    if d { g.c.roundpd_rr_imm(X0, X0, mode) } else { g.c.roundps_rr_imm(X0, X0, mode) }
                    g.check_lanes(d, X0, X3, false, slow);
                    g.vstore(rd, X0, q);
                })
            }
            Fsqrt => self.fp_with_slow(pc, |g, slow| {
                g.vload(X0, rn, q);
                if d { g.c.sqrtpd_rr(X0, X0) } else { g.c.sqrtps_rr(X0, X0) }
                g.check_lanes(d, X0, X3, false, slow);
                g.vstore(rd, X0, q);
            }),
            Scvtf if !d => self.fp_with_slow(pc, |g, _| {
                g.vload(X0, rn, q);
                g.c.cvtdq2ps_rr(X0, X0);
                g.vstore(rd, X0, q);
            }),
            Ucvtf if !d => self.fp_with_slow(pc, |g, slow| {
                g.vload(X0, rn, q);
                g.leave_if_any(false, X0, slow); // 2^31 and up
                g.c.cvtdq2ps_rr(X0, X0);
                g.vstore(rd, X0, q);
            }),
            Fcvtzs | Fcvtzu if !d => self.fp_with_slow(pc, |g, slow| {
                g.vload(X0, rn, q);
                // Out-of-range lanes saturate with different flags: test before converting.
                // Fcvtzu: sign bit set, or bits > 0x4effffff (2^31 and up, inf, NaN).
                if op == Fcvtzu {
                    g.leave_if_any(false, X0, slow);
                }
                g.c.movdqu_rr(X1, X0);
                g.c.pslld_ri(X1, 1);
                g.c.psrld_ri(X1, 1);
                g.const128(X2, X2, 0x4eff_ffff_4eff_ffff, 0x4eff_ffff_4eff_ffff);
                g.c.pcmpgtd_rr(X1, X2);
                g.leave_if_any(false, X1, slow);
                g.c.cvttps2dq_rr(X0, X0);
                g.vstore(rd, X0, q);
            }),
            _ => return None,
        }
        Some(false)
    }
}
