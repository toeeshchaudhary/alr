//! Native code for the NEON (and fused multiply-add) instructions the main translator passes on.
//!
//! Same contract as `Gen::translate`: `Some(false)` when native code was emitted, `None` (with
//! nothing emitted) to interpret. Checked against qemu by tests/jit_neon.rs and library_forms.rs.
use super::*;
use tachyon_a64::{
    AtomicOp, FpFmaOp, SimdAcrossOp, SimdByElementOp, SimdFpTwoOp, SimdShiftOp, SimdThreeDiffOp, SimdThreeFpOp,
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
            Cmhi | Cmhs | Sabd | Uabd | Saba | Uaba => lane < 3,
            Sqadd | Uqadd | Sqsub | Uqsub | Urhadd => lane < 2,
            Addp => lane > 0,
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
                if lane == 0 || (lane == 3 && (signed || !q)) {
                    return None;
                }
                self.vload(X0, rn, q);
                match (op, lane) {
                    (Shl, _) => self.shift_l(lane, X0, sh),
                    (Sshr | Ssra, 1) => self.c.psraw_ri(X0, sh),
                    (Sshr | Ssra, _) => self.c.psrad_ri(X0, sh),
                    _ => self.shift_r(lane, X0, sh),
                }
                if matches!(op, Ssra | Usra) {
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
                self.c.movdqu_rr(X2, X0);
                match (op, lane) {
                    (Sqshrn | Sqrshrn, 0) => self.c.packsswb_rr(X0, X0),
                    (Sqshrn | Sqrshrn, _) => self.c.packssdw_rr(X0, X0),
                    (_, 0) => self.c.packuswb_rr(X0, X0),
                    _ => self.c.packusdw_rr(X0, X0),
                }
                self.c.movdqu_rr(X1, X0);
                self.widen(lane, matches!(op, Sqshrn | Sqrshrn), X1);
                self.c.pcmpeqb_rr(X1, X2);
                self.qc_unless(X1);
                self.store_narrowed(rd, X0, q);
            }
            _ => return None,
        }
        Some(false)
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
        let ok = match op {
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
                // NaNs go to the interpreter, before min/max can flag a quiet one as invalid.
                g.c.movdqu_rr(X2, X0);
                if d { g.c.cmppd_rr_imm(X2, X1, 3) } else { g.c.cmpps_rr_imm(X2, X1, 3) }
                g.leave_if_any(d, X2, slow);
                // Either order gives the same number except for (+0, -0): merge the signs.
                g.c.movdqu_rr(X2, X0);
                let max = matches!(op, Fmax | Fmaxnm);
                match (d, max) {
                    (false, true) => { g.c.maxps_rr(X0, X1); g.c.maxps_rr(X1, X2); }
                    (false, false) => { g.c.minps_rr(X0, X1); g.c.minps_rr(X1, X2); }
                    (true, true) => { g.c.maxpd_rr(X0, X1); g.c.maxpd_rr(X1, X2); }
                    (true, false) => { g.c.minpd_rr(X0, X1); g.c.minpd_rr(X1, X2); }
                }
                if max { g.c.pand_rr(X0, X1) } else { g.c.por_rr(X0, X1) }
                g.vstore(rd, X0, q);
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
