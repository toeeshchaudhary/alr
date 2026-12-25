//! Guest vector registers kept in host registers within a block.
//!
//! Before an instruction that knows of them (`uses` gives what it reads), its operands are brought in; what it
//! writes stays in a host register, and reaches the `Cpu` when that register is needed for another, at the end
//! of the block, and before anything else that may look there: every instruction `uses` does not list, and the
//! interpreter. Moving values between the two changes no host flags.
use super::*;
use tachyon_a64::SimdCopyOp;

/// Host registers 6 and up; templates compute in the ones below.
const FIRST: u8 = 6;
const COUNT: usize = 10;

#[derive(Clone, Copy, Default)]
struct Slot {
    guest: u8,
    /// The `Cpu` has an older value.
    dirty: bool,
    /// The bytes of it that are here: 0, 8 or 16. All, if `dirty`.
    have: u8,
    /// When it was last wanted.
    age: u32,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Vregs {
    slots: [Slot; COUNT],
    clock: u32,
    /// The current instruction reads and writes the `Cpu` itself; nothing is kept.
    direct: bool,
}

/// What an instruction does with vector registers.
enum Use {
    Nothing,
    /// Reads these (and whether more than the low half), through the functions below only.
    Reads([Option<(u8, bool)>; 4]),
    /// Goes to the `Cpu`.
    Direct,
}

fn uses(insn: &Insn) -> Use {
    let none = Use::Reads([None; 4]);
    let scalars = |r: &[u8]| {
        let mut out = [None; 4];
        for (o, &r) in out.iter_mut().zip(r) { *o = Some((r, false)); }
        Use::Reads(out)
    };
    let wide = |r: &[u8], q: bool| {
        let mut out = [None; 4];
        for (o, &r) in out.iter_mut().zip(r) { *o = Some((r, q)); }
        Use::Reads(out)
    };
    match *insn {
        Insn::AddSubImm { .. } | Insn::AddSubShifted { .. } | Insn::AddSubExtended { .. } | Insn::AddSubCarry { .. }
        | Insn::LogicalImm { .. } | Insn::LogicalShifted { .. } | Insn::MoveWide { .. } | Insn::Bitfield { .. }
        | Insn::Extract { .. } | Insn::Adr { .. } | Insn::CondCompare { .. } | Insn::CondSelect { .. }
        | Insn::DataProc1Src { .. } | Insn::DataProc2Src { .. } | Insn::Madd { .. } | Insn::MaddLong { .. } | Insn::MulHi { .. }
        | Insn::LoadStoreImm { fp: false, .. } | Insn::LoadStoreReg { fp: false, .. } | Insn::LoadStoreLiteral { fp: false, .. }
        | Insn::LoadStorePair { fp: false, .. } => Use::Nothing,
        // What these store or move to a general register is taken from wherever it is.
        Insn::LoadStoreImm { .. } | Insn::LoadStoreReg { .. } | Insn::LoadStoreLiteral { .. } | Insn::LoadStorePair { .. }
        | Insn::FpMovGpr { .. } | Insn::FpMovImm { .. } | Insn::FpFromInt { .. }
        | Insn::SimdLoadStoreMultiple { structures: 1 | 2 | 4, .. } | Insn::SimdLoadStoreSingle { .. } => none,
        Insn::FpUnary { rn, .. } | Insn::FpToInt { rn, .. } | Insn::FpCvt { rn, .. } => scalars(&[rn]),
        Insn::FpCompare { with_zero: true, rn, .. } => scalars(&[rn]),
        Insn::FpBinary { rm, rn, .. } | Insn::FpCompare { rm, rn, .. } | Insn::FpCompareCond { rm, rn, .. }
        | Insn::SimdThreeSameFp { scalar: true, rm, rn, .. } | Insn::FpSelect { rm, rn, .. } => scalars(&[rn, rm]),
        Insn::FpFma { rm, ra, rn, .. } => scalars(&[rn, rm, ra]),
        Insn::SimdThreeSame { rm, rn, rd, .. } | Insn::SimdThreeDiff { rm, rn, rd, .. } => {
            let reads_rd = match *insn {
                Insn::SimdThreeSame { op, .. } => {
                    use tachyon_a64::SimdThreeOp::*;
                    matches!(op, Bsl | Bit | Bif | Mla | Mls | Saba | Uaba)
                }
                _ => false,
            };
            if reads_rd { wide(&[rn, rm, rd], true) } else { wide(&[rn, rm], true) }
        }
        Insn::SimdThreeSameFp { scalar: false, q, op, rm, rn, rd, .. } => {
            if matches!(op, SimdThreeFpOp::Fmla | SimdThreeFpOp::Fmls) { wide(&[rn, rm, rd], q) } else { wide(&[rn, rm], q) }
        }
        Insn::SimdByElement { scalar: false, rm, rn, rd, op, .. } => {
            if op == SimdByElementOp::Fmul { wide(&[rn, rm], true) } else { wide(&[rn, rm, rd], true) }
        }
        Insn::SimdByElement { scalar: true, rm, rn, rd, op, .. } => {
            let mut r = [Some((rn, false)), Some((rm, true)), Some((rd, false)), None];
            if op == SimdByElementOp::Fmul { r[2] = None; }
            Use::Reads(r)
        }
        Insn::SimdPermute { q, rm, rn, .. } | Insn::SimdExt { q, rm, rn, .. } => wide(&[rn, rm], q),
        Insn::SimdTwoReg { rn, .. } | Insn::SimdShiftImm { rn, .. } | Insn::SimdScalarPair { rn, .. } => wide(&[rn], true),
        Insn::SimdFpTwoReg { scalar, q, rn, .. } => wide(&[rn], q && !scalar),
        Insn::SimdScalarShiftImm { rn, .. } => scalars(&[rn]),
        Insn::SimdScalarAddp { rn, .. } => wide(&[rn], true),
        Insn::SimdTable { rm, rn, .. } => wide(&[rm, rn], true),
        Insn::Aes { rn, rd, .. } => wide(&[rn, rd], true),
        Insn::SimdAcross { rn, .. } | Insn::SimdScalarDup { rn, .. } => wide(&[rn], true),
        Insn::SimdModifiedImm { .. } => none,
        Insn::SimdCopy { op, rn, rd, .. } => match op {
            SimdCopyOp::DupGeneral => none,
            SimdCopyOp::InsGeneral => wide(&[rd], true),
            SimdCopyOp::InsElement => wide(&[rn, rd], true),
            _ => wide(&[rn], true),
        },
        _ => Use::Direct,
    }
}

impl Vregs {
    fn find(&self, r: u8) -> Option<usize> {
        self.slots.iter().position(|s| s.have != 0 && s.guest == r)
    }
}

fn host(i: usize) -> Xmm {
    Xmm(FIRST + i as u8)
}

impl Gen {
    /// Get ready for `insn`, before any of its code. Nothing it reads takes a host register from here on, so
    /// what `self.v` says holds until it writes its result, wherever its code gives up before.
    pub(super) fn v_before(&mut self, insn: &Insn) {
        let list = match uses(insn) {
            Use::Nothing => return,
            Use::Reads(list) if self.sse41 => list,
            _ => return self.v_leave(),
        };
        self.v.direct = false;
        for (r, whole) in list.into_iter().flatten() {
            let i = self.slot_for(r);
            let want = if whole { 16 } else { 8 };
            if self.v.slots[i].have < want {
                self.v.slots[i].have = want;
                if whole { self.c.movups_rm(host(i), Self::vmem(r)) } else { self.c.movq_xmm_m(host(i), Self::vlo(r)) }
            }
        }
    }
    /// Give the `Cpu` everything, and use that from here on.
    pub(super) fn v_leave(&mut self) {
        let v = self.v;
        self.v_write(&v);
        self.v = Vregs { direct: true, ..Vregs::default() };
    }
    /// Store what is newer than in the `Cpu`, as of `v`.
    pub(super) fn v_write(&mut self, v: &Vregs) {
        for (i, s) in v.slots.iter().enumerate().filter(|(_, s)| s.dirty) {
            self.c.movups_mr(Self::vmem(s.guest), host(i));
        }
    }
    /// Load what `v` has, after other code ran.
    pub(super) fn v_read(&mut self, v: &Vregs) {
        for (i, s) in v.slots.iter().enumerate().filter(|(_, s)| s.have != 0) {
            self.c.movups_rm(host(i), Self::vmem(s.guest));
        }
    }

    /// The slot for `r`, perhaps with nothing in it yet.
    fn slot_for(&mut self, r: u8) -> usize {
        let i = self.v.find(r).unwrap_or_else(|| {
            let i = (0..COUNT).min_by_key(|&i| (self.v.slots[i].have != 0, self.v.slots[i].age)).unwrap();
            let old = self.v.slots[i];
            if old.dirty {
                self.c.movups_mr(Self::vmem(old.guest), host(i));
            }
            self.v.slots[i] = Slot { guest: r, ..Slot::default() };
            i
        });
        self.v.clock += 1;
        self.v.slots[i].age = self.v.clock;
        i
    }
    /// The host register that is to get the new value of `r`.
    fn v_new(&mut self, r: u8) -> Xmm {
        let i = self.slot_for(r);
        self.v.slots[i].dirty = true;
        self.v.slots[i].have = 16;
        host(i)
    }
    /// The host register with at least `bytes` of `r`.
    fn v_held(&self, r: u8, bytes: u8) -> Option<Xmm> {
        self.v.find(r).filter(|&i| self.v.slots[i].have >= bytes).map(host)
    }

    /// v[r], or its low half with zeros above for 64-bit forms.
    pub(super) fn vload(&mut self, x: Xmm, r: u8, q: bool) {
        match (self.v_held(r, if q { 16 } else { 8 }), q) {
            (Some(h), true) => self.c.movaps_rr(x, h),
            (Some(h), false) => self.c.movq_xmm_xmm(x, h),
            (None, true) => self.c.movdqu_rm(x, Self::vmem(r)),
            (None, false) => self.c.movq_xmm_m(x, Self::vlo(r)),
        }
    }
    /// v[rd] = x, or its low half with zeros above.
    pub(super) fn vstore(&mut self, rd: u8, x: Xmm, q: bool) {
        if self.v.direct {
            if !q {
                self.c.movq_xmm_xmm(x, x);
            }
            self.c.movdqu_mr(Self::vmem(rd), x);
            return;
        }
        let h = self.v_new(rd);
        if q { self.c.movaps_rr(h, x) } else { self.c.movq_xmm_xmm(h, x) }
    }
    /// The low half of v[r], or the high one, in the low half of x.
    pub(super) fn vhalf(&mut self, x: Xmm, r: u8, upper: bool) {
        match (self.v_held(r, 16), upper) {
            (Some(h), true) => self.c.pshufd_rr_imm(x, h, 0xEE),
            (None, true) => self.c.movq_xmm_m(x, Self::vhi(r)),
            _ => self.vload(x, r, false),
        }
    }
    /// The high half of v[rd] = the low half of x.
    pub(super) fn store_upper(&mut self, rd: u8, x: Xmm) {
        if self.v.direct {
            return self.c.movq_m_xmm(Self::vhi(rd), x);
        }
        let held = self.v.find(rd).is_some();
        let h = self.v_new(rd);
        if !held {
            self.c.movq_xmm_m(h, Self::vlo(rd));
        }
        self.c.punpcklqdq_rr(h, x);
    }
    /// v[rd] = RAX, zeros above.
    pub(super) fn store_scalar_rax(&mut self, rd: u8) {
        if self.v.direct {
            self.c.mov_mr(Self::vlo(rd), R64(RAX));
            self.c.mov_mi(Self::vhi(rd), tachyon_x86emit::Width::Q, 0);
            return;
        }
        let h = self.v_new(rd);
        self.c.movq_xmm_r64(h, R64(RAX));
    }
    /// The low 64 bits of v[r], or 32 with zeros above, in a general register.
    pub(super) fn v_to_gpr(&mut self, dst: u8, r: u8, wide: bool) {
        match (self.v_held(r, 8), wide) {
            (Some(h), true) => self.c.movq_r64_xmm(R64(dst), h),
            (Some(h), false) => self.c.movd_r32_xmm(R32(dst), h),
            (None, true) => self.c.mov_rm(R64(dst), Self::vlo(r)),
            (None, false) => self.c.mov_rm(R32(dst), Self::vlo(r)),
        }
    }
    /// RAX = zero-extended lane.
    pub(super) fn vlane_load(&mut self, r: u8, index: u8, elem: ElemSize) {
        if let Some(h) = self.v_held(r, 16) {
            return match (elem, index) {
                (ElemSize::B, _) => self.c.pextrb_r32_imm(R32(RAX), h, index),
                (ElemSize::H, _) => self.c.pextrw_r32_imm(R32(RAX), h, index),
                (ElemSize::S, 0) => self.c.movd_r32_xmm(R32(RAX), h),
                (ElemSize::S, _) => self.c.pextrd_r32_imm(R32(RAX), h, index),
                (ElemSize::D, 0) => self.c.movq_r64_xmm(R64(RAX), h),
                (ElemSize::D, _) => self.c.pextrq_r64_imm(R64(RAX), h, index),
            };
        }
        let m = Self::vlane(r, index, elem);
        match elem {
            ElemSize::B => self.c.movzx_r32_m8(R32(RAX), m),
            ElemSize::H => self.c.movzx_r32_m16(R32(RAX), m),
            ElemSize::S => self.c.mov_rm(R32(RAX), m),
            ElemSize::D => self.c.mov_rm(R64(RAX), m),
        }
    }
    /// lane = RAX (low element bytes).
    pub(super) fn vlane_store(&mut self, r: u8, index: u8, elem: ElemSize) {
        if self.v.direct {
            let m = Self::vlane(r, index, elem);
            return self.store_from(match elem { ElemSize::B => MemSize::B, ElemSize::H => MemSize::H, ElemSize::S => MemSize::W, ElemSize::D => MemSize::X }, m, RAX);
        }
        let whole = self.v_held(r, 16).is_some();
        let h = self.v_new(r);
        if !whole {
            self.c.movups_rm(h, Self::vmem(r));
        }
        match elem {
            ElemSize::B => self.c.pinsrb_xmm_r32_imm(h, R32(RAX), index),
            ElemSize::H => self.c.pinsrw_r32_imm(h, R32(RAX), index),
            ElemSize::S => self.c.pinsrd_xmm_r32_imm(h, R32(RAX), index),
            ElemSize::D => self.c.pinsrq_xmm_r64_imm(h, R64(RAX), index),
        }
    }

    pub(super) fn fp_load(&mut self, x: Xmm, ft: FpType, r: u8) {
        match self.v_held(r, 8) {
            Some(h) => self.c.movaps_rr(x, h),
            None if ft == FpType::D => self.c.movsd_rm(x, Self::vlo(r)),
            None => self.c.movss_rm(x, Self::vlo(r)),
        }
    }
    /// A host register with the scalar in v[r], `x` if it has to be loaded.
    pub(super) fn fp_src(&mut self, x: Xmm, ft: FpType, r: u8) -> Xmm {
        self.v_held(r, 8).unwrap_or_else(|| { self.fp_load(x, ft, r); x })
    }
    /// Store xmm0's scalar to v[rd], zeroing the rest of the register. Clobbers xmm1.
    pub(super) fn fp_store0(&mut self, ft: FpType, rd: u8) {
        let to = if self.v.direct { Xmm(1) } else { self.v_new(rd) };
        if ft == FpType::D {
            self.c.movq_xmm_xmm(to, Xmm(0));
        } else {
            self.c.xorps_rr(to, to);
            self.c.movss_rr(to, Xmm(0));
        }
        if self.v.direct {
            self.c.movdqu_mr(Self::vmem(rd), to);
        }
    }

    /// Move an FP/SIMD register to/from memory at `m`. Narrow loads zero the rest of the
    /// 128-bit register. Clobbers RDX, xmm0.
    pub(super) fn fp_xfer(&mut self, size: MemSize, load: bool, m: Mem, rt: u8) {
        // Whole registers at once: a register written in two halves cannot be forwarded to the
        // 128-bit load of the next vector instruction.
        if load {
            let x = if self.v.direct { Xmm(0) } else { self.v_new(rt) };
            match size {
                MemSize::B => { self.c.movzx_r32_m8(R32(RDX), m); self.c.movd_xmm_r32(x, R32(RDX)); }
                MemSize::H => { self.c.movzx_r32_m16(R32(RDX), m); self.c.movd_xmm_r32(x, R32(RDX)); }
                MemSize::W => self.c.movd_xmm_m(x, m),
                MemSize::Q => self.c.movdqu_rm(x, m),
                _ => self.c.movq_xmm_m(x, m),
            }
            if self.v.direct {
                self.c.movdqu_mr(Self::vmem(rt), x);
            }
            return;
        }
        match (size, self.v_held(rt, if size == MemSize::Q { 16 } else { 8 })) {
            (MemSize::Q, Some(h)) => self.c.movups_mr(m, h),
            (MemSize::Q, None) => { self.c.movdqu_rm(Xmm(0), Self::vmem(rt)); self.c.movdqu_mr(m, Xmm(0)); }
            (MemSize::X, Some(h)) => self.c.movq_m_xmm(m, h),
            (MemSize::W, Some(h)) => self.c.movd_m_xmm(m, h),
            _ => {
                self.v_to_gpr(RDX, rt, size == MemSize::X);
                self.store_from(size, m, RDX);
            }
        }
    }
}
