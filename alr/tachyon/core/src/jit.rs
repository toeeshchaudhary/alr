//! Block JIT: translates guest basic blocks to x86-64.
//!
//! Guest registers live in the [`Cpu`] struct (reachable through `rbx`), except the five that make up
//! most of all uses, which stay in host registers while translated code runs (see [`PINS`]). Any instruction the JIT does not compile is
//! executed by the interpreter from inside the block, so coverage can grow without ever
//! affecting correctness. Flags stay in the host flags while the next
//! instruction can use them there, and reach `cpu.nzcv` only when something may read them.

use crate::cpu::Cpu;
use crate::interp::{bitfield_masks, Fault};
use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::offset_of;
use tachyon_a64::{
    decode, FpBinaryOp, FpType, FpUnaryOp, AddrMode, Arrangement, ElemSize, BitfieldOp, SimdThreeOp, SimdThreeFpOp, SimdByElementOp, SimdScalarPairOp, Cond, Dp1Op, Dp2Op, Insn, LogicalOp, MemKind, MemSize,
    MoveWideOp, RegBranchKind, SelectOp, ShiftKind, SimdPermuteOp,
};
use tachyon_rt::{CacheMap, CodeCache};
use tachyon_x86emit::{Code, Cond as X, Label, Mem, Xmm, R16, R32, R64, R8};

mod neon;
/// Runs translated code from the given address on, until it leaves for guest code not translated
/// yet; returns the guest address of that.
type Enter = unsafe extern "C" fn(*mut Cpu, u64) -> u64;

/// (guest register, host register). Host code sees them in the `Cpu`: whatever leaves translated code
/// or calls out of it writes them back first. All of these survive a call by the host's convention.
const PINS: [(u8, u8); 5] = [(8, 12), (0, 13), (19, 14), (9, 15), (SP_KEY, 5)];

fn pin(key: u8) -> Option<u8> {
    PINS.iter().find(|p| p.0 == key).map(|p| p.1)
}

const RAX: u8 = 0;
const RCX: u8 = 1;
const RDX: u8 = 2;
const RSI: u8 = 6;
const RDI: u8 = 7;
const R8_: u8 = 8;
const R9_: u8 = 9;
const R10_: u8 = 10;
const R11_: u8 = 11;
/// RBX points this far into the `Cpu`, the middle of what a one-byte displacement reaches.
const BIAS: i32 = 128;
const _: () = assert!(offset_of!(Cpu, x) == 0 && offset_of!(Cpu, sp) == 248);
/// The lookup table has sets of two entries: two hot targets that share a set both stay.
const IBTC_SETS: usize = 32768;

/// Guest block addresses are not attacker-chosen keys worth a keyed hash; one multiply spreads them.
#[derive(Default, Clone, Copy)]
struct PcHasher(u64);

impl std::hash::Hasher for PcHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(b as u64);
        }
    }
    fn write_u64(&mut self, v: u64) {
        let h = (self.0 ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 = h ^ (h >> 32); // the table indexes with the low bits
    }
}

type PcMap<V> = HashMap<u64, V, std::hash::BuildHasherDefault<PcHasher>>;

/// An empty lookup table. Zeroed so the kernel supplies pages only as they are used; key 0 can
/// only be looked up in set 0, which holds keys no aligned address matches.
fn empty_ibtc() -> Box<[IbtcSet]> {
    let layout = std::alloc::Layout::array::<IbtcSet>(IBTC_SETS).unwrap();
    // SAFETY: zeroes are valid sets, and Box frees with the same layout.
    let mut t = unsafe {
        let p = std::alloc::alloc_zeroed(layout) as *mut IbtcSet;
        if p.is_null() {
            std::alloc::handle_alloc_error(layout);
        }
        Box::from_raw(std::ptr::slice_from_raw_parts_mut(p, IBTC_SETS))
    };
    t[0] = IbtcSet([1, 0, 1, 0]);
    t
}

/// Two (guest pc, host entry) pairs in one cache line.
#[derive(Clone, Copy)]
#[repr(C, align(32))]
struct IbtcSet([u64; 4]);
const MAX_BLOCK_INSNS: usize = 200;

/// Where the latest calls return to: (guest pc, host code) pairs in a ring. A call adds one and a
/// return takes one, so a return seldom needs the lookup table, whose entries for all the places a
/// program returns to do not fit in the first-level cache. Only a hint: a return whose guest address
/// is not the newest entry's uses the table. Aligned to its size, so that adding to the low byte of
/// a pointer into it wraps around.
#[repr(C, align(256))]
struct Returns([[u64; 2]; 16]);
const NO_RETURNS: Returns = Returns([[1, 0]; 16]); // no aligned address matches 1

thread_local! {
    /// The CPU most recently entered on this thread (crash diagnostics only).
    static LAST_CPU: std::cell::Cell<*const Cpu> = const { std::cell::Cell::new(std::ptr::null()) };
    /// Fault raised by an interpreter fallback inside a block.
    static FAULT: RefCell<Option<Fault>> = const { RefCell::new(None) };
}

static STATS_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static FALLBACK_HIST: std::sync::OnceLock<std::sync::Mutex<HashMap<u32, (u64, u32)>>> =
    std::sync::OnceLock::new();

fn fallback_hist() -> &'static std::sync::Mutex<HashMap<u32, (u64, u32)>> {
    FALLBACK_HIST.get_or_init(Default::default)
}

/// Enable or disable counting of instructions that fall back to the interpreter.
pub fn set_fallback_stats(on: bool) {
    STATS_ON.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The `top` most frequent interpreter-fallback instruction classes: `(count, example word)`.
/// A class is the encoding with the register fields masked out.
pub fn fallback_report(top: usize) -> Vec<(u64, u32)> {
    let _hold = crate::hold::Hold::new();
    let h = fallback_hist().lock().unwrap_or_else(|e| e.into_inner());
    let mut v: Vec<(u64, u32)> = h.values().copied().collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v.truncate(top);
    v
}

static FLUSHES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static TRANSLATIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// (JIT cache flushes, blocks translated) since process start, across all JITs.
pub fn jit_counters() -> (u64, u64) {
    (
        FLUSHES.load(std::sync::atomic::Ordering::Relaxed),
        TRANSLATIONS.load(std::sync::atomic::Ordering::Relaxed),
    )
}

static CODE_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// 4 KiB guest pages that some JIT in this process has translated code from.
static TRANSLATED_PAGES: std::sync::Mutex<std::collections::BTreeSet<u64>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

fn note_translated(start: u64, end: u64) {
    let _hold = crate::hold::Hold::new();
    let mut s = TRANSLATED_PAGES.lock().unwrap_or_else(|e| e.into_inner());
    let mut p = start >> 12;
    while p <= (end.max(start + 1) - 1) >> 12 {
        s.insert(p);
        p += 1;
    }
}

/// Tell every JIT in the process that guest code changed (`ic ivau`): each drops its
/// translations at its next dispatch.
pub fn invalidate_code() {
    let _hold = crate::hold::Hold::new();
    TRANSLATED_PAGES.lock().unwrap_or_else(|e| e.into_inner()).clear();
    CODE_EPOCH.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

/// The guest address range `[addr, addr + len)` was unmapped, remapped or (re)protected as
/// executable. Invalidates translations only if some already-translated code lives there, so
/// ordinary allocator munmap/mmap traffic costs a set lookup. Returns whether it invalidated.
pub fn invalidate_code_range(addr: u64, len: u64) -> bool {
    let _hold = crate::hold::Hold::new();
    let lo = addr >> 12;
    let hi = addr.saturating_add(len.max(1) - 1) >> 12;
    let hit = TRANSLATED_PAGES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .range(lo..=hi)
        .next()
        .is_some();
    if hit {
        invalidate_code();
    }
    hit
}

pub(crate) fn prepare_thread() {
    LAST_CPU.with(|_| ());
    FAULT.with(|_| ());
}

/// Whether translated code must return to the dispatcher (non-zero) after host code ran.
fn leave(cpu: &Cpu) -> u32 {
    (cpu.exit.is_some() || cpu.flush_jit || cpu.proc.as_ref().is_some_and(|p| p.exited())) as u32
}

/// Helper called from generated code for instructions without a template.
extern "C" fn jit_step(cpu: *mut Cpu) -> u32 {
    let cpu = unsafe { &mut *cpu };
    if STATS_ON.load(std::sync::atomic::Ordering::Relaxed) {
        let word = unsafe { std::ptr::read_unaligned(cpu.pc as *const u32) };
        let _hold = crate::hold::Hold::new();
        let mut h = fallback_hist().lock().unwrap_or_else(|e| e.into_inner());
        let e = h.entry(word & 0xFFE0_FC00).or_insert((0, word));
        e.0 += 1;
    }
    // MRS and MSR may name FPSR.
    if unsafe { std::ptr::read_unaligned(cpu.pc as *const u32) } & 0xFFD0_0000 == 0xD510_0000 {
        fold_mxcsr(cpu);
    }
    match cpu.step() {
        Ok(()) => leave(cpu),
        Err(f) => {
            FAULT.with(|c| *c.borrow_mut() = Some(f));
            1
        }
    }
}

/// Move the exception flags translated code left in MXCSR into FPSR.
pub(crate) fn fold_mxcsr(cpu: &mut Cpu) {
    let mut m = 0u32;
    unsafe { std::arch::asm!("stmxcsr [{}]", in(reg) &mut m, options(nostack)) };
    if m & 0x3F != 0 {
        // IE->IOC(0)  ZE(2)->DZC(1)  OE(3)->OFC(2)  UE(4)->UFC(3)  PE(5)->IXC(4); DE ignored.
        cpu.fpsr |= (m & 1 | m >> 1 & 0x1E) as u64;
        clear_mxcsr(m);
    }
}

fn clear_mxcsr(m: u32) {
    let clean = m & !0x3F;
    unsafe { std::arch::asm!("ldmxcsr [{}]", in(reg) &clean, options(nostack, readonly)) };
}

/// Called from `host_stub`: run the host function at `cpu.pc`. Non-zero sends the thread back to the
/// dispatcher, before the call when guest code changed since `epoch` (this may be guest code now).
extern "C" fn jit_host_call(cpu: *mut Cpu, epoch: *const u64) -> u32 {
    let cpu = unsafe { &mut *cpu };
    if CODE_EPOCH.load(std::sync::atomic::Ordering::SeqCst) != unsafe { *epoch } {
        return 1;
    }
    fold_mxcsr(cpu);
    crate::machine::host_call_at(cpu);
    leave(cpu)
}

fn off_x(i: u8) -> i32 {
    (offset_of!(Cpu, x) + 8 * i as usize) as i32
}
fn off_sp() -> i32 {
    offset_of!(Cpu, sp) as i32
}
fn off_pc() -> i32 {
    offset_of!(Cpu, pc) as i32
}
fn off_nzcv() -> i32 {
    offset_of!(Cpu, nzcv) as i32
}
fn off_returns() -> i32 {
    offset_of!(Cpu, returns) as i32
}
fn cpu_mem(off: i32) -> Mem {
    Mem::base_disp(R64::RBX, off - BIAS)
}

pub struct Jit {
    cache: CodeCache,
    blocks: PcMap<u64>,
    /// Direct exits waiting for their target block, by target pc.
    pending: PcMap<Vec<Site>>,
    pub chained: usize,
    /// Direct-mapped (guest pc, host entry) pairs for indirect branches.
    ibtc: Box<[IbtcSet]>,
    returns: Box<Returns>,
    lzcnt: bool,
    sse41: bool,
    fma: bool,
    avx2: bool,
    /// Blocks translated (for tests/profiling).
    pub translated: usize,
    /// `CODE_EPOCH` value this JIT's translations are valid for. Boxed: `host_stub` holds its address.
    epoch: Box<u64>,
    /// Where the lookup table sends a branch to a host function.
    host_stub: u64,
    /// Second half of `Gen::indirect_exit`, the same for every block.
    second_stub: u64,
    /// `Gen::indirect_exit` for returns the return stack does not know.
    lookup_stub: u64,
    /// Back to the dispatcher, which goes on at the guest address in RAX.
    leave_stub: u64,
    /// Interprets the instruction at the guest address in RAX (see `Gen::fallback`).
    step_stub: u64,
    enter: Enter,
    /// Guest address just past the most recently translated block.
    last_end: u64,
}

struct Gen {
    /// Direct-branch exits.
    exits: Vec<Exit>,
    /// Offsets of the displacements of jumps and calls to code shared by all blocks.
    shared: Vec<(usize, Shared)>,
    /// Slow paths, emitted after the block's straight-line code.
    cold: Vec<Cold>,
    /// The block has checked that FPCR is 0 (compile-time state).
    fpcr_ok: bool,
    /// After the code offset .0, host register .1 holds guest register .2 (SP_KEY = sp).
    fwd: Option<(usize, u8, u8)>,
    /// How many of the following instructions the last one covered.
    skip: u64,
    c: Code,
    lzcnt: bool,
    /// Address of the indirect-branch lookup table.
    ibtc: u64,
    sse41: bool,
    fma: bool,
    avx2: bool,
    /// The last instruction's ARM flags are still in the host flags, not in `cpu.nzcv` (compile-time state).
    pending: Option<HostFlags>,
    /// Where translation stops; everything is live there.
    stop: Option<u64>,
}

const SP_KEY: u8 = 32;

#[derive(Clone, Copy)]
enum Shared { Second, Lookup, Leave, Step }

/// A direct branch out of the block.
struct Exit {
    /// Offset of the displacement of the jump that leads here, and can go to the target itself.
    at: usize,
    target: u64,
    /// Where that jump goes until the target is translated: back to the dispatcher.
    stub: Label,
}

enum Cold {
    /// The fast path of the FP instruction at `pc` gave up: interpret it and go on at `done`.
    Slow { slow: Label, done: Label, pc: u64 },
    /// FPCR is not 0: interpret the instruction at `pc` and leave the block, which assumes 0.
    Fpcr { slow: Label, pc: u64 },
}

/// The displacement of a jump that waits for its target's address (writable, executable).
#[derive(Clone, Copy)]
struct Site {
    rw: *mut u8,
    rx: *mut u8,
}

/// What produced the host flags, which decides how ARM's C reads from them.
#[derive(Clone, Copy, PartialEq)]
enum HostFlags {
    /// Subtraction: ARM C = !CF.
    Sub,
    /// Addition or logic: ARM C = CF.
    Add,
    /// `ucomis`: unordered sets ZF, PF and CF.
    Fcmp,
}

impl HostFlags {
    /// The host condition equal to `cond`, if one exists.
    fn cond(self, cond: Cond) -> Option<X> {
        if self == HostFlags::Fcmp {
            // The conditions that are one host condition, also when unordered.
            return Some(match cond {
                Cond::Gt => X::A,
                Cond::Ge => X::AE,
                Cond::Lt => X::B,
                Cond::Le => X::BE,
                Cond::Vs => X::P,
                Cond::Vc => X::NP,
                _ => return None,
            });
        }
        let sub = self == HostFlags::Sub;
        Some(match cond {
            Cond::Eq => X::E,
            Cond::Ne => X::NE,
            Cond::Cs => if sub { X::AE } else { X::B },
            Cond::Cc => if sub { X::B } else { X::AE },
            Cond::Mi => X::S,
            Cond::Pl => X::NS,
            Cond::Vs => X::O,
            Cond::Vc => X::NO,
            Cond::Hi if sub => X::A,
            Cond::Ls if sub => X::BE,
            Cond::Ge => X::GE,
            Cond::Lt => X::L,
            Cond::Gt => X::G,
            Cond::Le => X::LE,
            _ => return None,
        })
    }
}

/// Can code from `pc` read NZCV before setting it? Looks only at code in `page`, which holds the
/// block being translated and so is known to be readable; anything not understood counts as a reader.
fn flags_live(mut pc: u64, page: u64, stop: Option<u64>, mut budget: u32) -> bool {
    while budget > 0 {
        budget -= 1;
        if pc >> 12 != page || pc & 3 != 0 || Some(pc) == stop {
            return true;
        }
        match decode(unsafe { std::ptr::read_unaligned(pc as *const u32) }) {
            Insn::AddSubImm { set_flags, .. } | Insn::AddSubShifted { set_flags, .. } | Insn::AddSubExtended { set_flags, .. } => {
                if set_flags { return false; }
            }
            Insn::LogicalImm { opc, .. } | Insn::LogicalShifted { opc, .. } => {
                if opc == LogicalOp::Ands { return false; }
            }
            Insn::FpCompare { .. } => return false,
            Insn::MoveWide { .. } | Insn::Bitfield { .. } | Insn::Extract { .. } | Insn::Adr { .. } | Insn::Madd { .. }
            | Insn::MaddLong { .. } | Insn::MulHi { .. } | Insn::LoadStoreImm { .. } | Insn::LoadStoreReg { .. }
            | Insn::LoadStoreLiteral { .. } | Insn::LoadStorePair { .. } | Insn::FpMovGpr { .. } => {}
            Insn::Branch { link: false, offset } => {
                pc = pc.wrapping_add(offset as i64 as u64);
                continue;
            }
            Insn::CompareBranch { offset, .. } | Insn::TestBranch { offset, .. } => {
                budget /= 2;
                if flags_live(pc.wrapping_add(offset as i64 as u64), page, stop, budget) { return true; }
            }
            _ => return true,
        }
        pc += 4;
    }
    true
}

macro_rules! w2 {
    ($g:expr, $sf:expr, $m:ident, $a:expr, $b:expr) => {
        if $sf { $g.c.$m(R64($a), R64($b)) } else { $g.c.$m(R32($a), R32($b)) }
    };
}
macro_rules! w1 {
    ($g:expr, $sf:expr, $m:ident, $a:expr) => {
        if $sf { $g.c.$m(R64($a)) } else { $g.c.$m(R32($a)) }
    };
}
macro_rules! wi {
    ($g:expr, $sf:expr, $m:ident, $a:expr, $imm:expr) => {
        if $sf { $g.c.$m(R64($a), $imm) } else { $g.c.$m(R32($a), $imm) }
    };
}

#[derive(Clone, Copy, PartialEq)]
enum Alu {
    Add,
    Sub,
    And,
    Or,
    Xor,
}

impl Gen {
    fn ld(&mut self, dst: u8, r: u8) {
        if r == 31 {
            self.c.xor_rr(R32(dst), R32(dst));
        } else {
            self.ld_key(dst, r);
        }
    }
    fn ld_sp(&mut self, dst: u8, r: u8) {
        self.ld_key(dst, if r == 31 { SP_KEY } else { r });
    }
    fn st(&mut self, src: u8, r: u8) {
        if r != 31 {
            self.st_key(src, r);
        }
    }
    fn st_sp(&mut self, src: u8, r: u8) {
        self.st_key(src, if r == 31 { SP_KEY } else { r });
    }
    fn key_mem(key: u8) -> Mem {
        cpu_mem(if key == SP_KEY { off_sp() } else { off_x(key) })
    }
    /// The host register known to hold guest register `key` at this very point.
    fn held(&self, key: u8) -> Option<u8> {
        match self.fwd {
            Some((at, host, k)) if k == key && at == self.c.offset() && !self.c.bound_here() => Some(host),
            _ => pin(key),
        }
    }
    /// A host register with the value of guest register `r` (31 = zero), `scratch` if it has to be loaded.
    fn src(&mut self, scratch: u8, r: u8) -> u8 {
        match if r == 31 { None } else { pin(r) } {
            Some(h) => h,
            None => { self.ld(scratch, r); scratch }
        }
    }
    /// Where to compute the new value of `r`: its own host register, or `scratch`. `st` follows.
    fn dst(&self, scratch: u8, r: u8) -> u8 {
        pin(r).unwrap_or(scratch)
    }
    fn ld_key(&mut self, dst: u8, key: u8) {
        match self.held(key) {
            Some(h) if h == dst => return,
            Some(h) => self.c.mov_rr(R64(dst), R64(h)),
            None => self.c.mov_rm(R64(dst), Self::key_mem(key)),
        }
        self.fwd = Some((self.c.offset(), dst, key));
    }
    fn st_key(&mut self, src: u8, key: u8) {
        match pin(key) {
            Some(h) if h != src => self.c.mov_rr(R64(h), R64(src)),
            Some(_) => {}
            None => self.c.mov_mr(Self::key_mem(key), R64(src)),
        }
        if key == SP_KEY {
            // Kept in memory as well: a signal handler starts guest code below it.
            self.c.mov_mr(Self::key_mem(key), R64(src));
        }
        self.fwd = Some((self.c.offset(), src, key));
    }
    /// xd = xn op xm. Leaves the flags of the operation.
    fn alu(&mut self, sf: bool, op: Alu, rn: u8, rm: u8, rd: u8) {
        // Start from the operand that is in a register already, the destination's own if possible.
        let swap = op != Alu::Sub && rm != 31 && rn != rd && self.held(rm).is_some();
        let (rn, rm) = if swap { (rm, rn) } else { (rn, rm) };
        // The other operand must survive the first step.
        let d = if rm == rd && rn != rd { RAX } else { self.dst(RAX, rd) };
        self.ld(d, rn);
        if rm == 31 || self.held(rm).is_some() {
            let h = if rm == 31 { self.ld(RCX, 31); RCX } else { self.held(rm).unwrap() };
            match op {
                Alu::Add => w2!(self, sf, add_rr, d, h),
                Alu::Sub => w2!(self, sf, sub_rr, d, h),
                Alu::And => w2!(self, sf, and_rr, d, h),
                Alu::Or => w2!(self, sf, or_rr, d, h),
                Alu::Xor => w2!(self, sf, xor_rr, d, h),
            }
        } else {
            let m = Self::key_mem(rm);
            match op {
                Alu::Add => wi!(self, sf, add_rm, d, m),
                Alu::Sub => wi!(self, sf, sub_rm, d, m),
                Alu::And => wi!(self, sf, and_rm, d, m),
                Alu::Or => wi!(self, sf, or_rm, d, m),
                Alu::Xor => wi!(self, sf, xor_rm, d, m),
            }
        }
        self.st(d, rd);
    }
    fn imm64(&mut self, dst: u8, v: u64) {
        if v <= u32::MAX as u64 {
            self.c.mov_ri(R32(dst), v as i64);
        } else {
            self.c.movabs_r64(R64(dst), v as i64);
        }
    }
    /// `reg op= imm` where imm may need a scratch register (uses RDI).
    fn and_imm(&mut self, sf: bool, r: u8, v: u64) {
        let v = if sf { v } else { v & 0xFFFF_FFFF };
        if !sf || (v as i64) >= i32::MIN as i64 && (v as i64) <= i32::MAX as i64 {
            wi!(self, sf, and_ri, r, v as i32 as i64);
        } else {
            self.imm64(RDI, v);
            w2!(self, sf, and_rr, r, RDI);
        }
    }
    fn or_imm(&mut self, sf: bool, r: u8, v: u64) {
        let v = if sf { v } else { v & 0xFFFF_FFFF };
        if !sf || (v as i64) >= i32::MIN as i64 && (v as i64) <= i32::MAX as i64 {
            wi!(self, sf, or_ri, r, v as i32 as i64);
        } else {
            self.imm64(RDI, v);
            w2!(self, sf, or_rr, r, RDI);
        }
    }

    /// Put the pending host flags into `cpu.nzcv`. Leaves the host flags unusable. Clobbers R8-R11.
    fn store_flags(&mut self, kind: HostFlags) {
        if kind == HostFlags::Fcmp {
            // x86 ZF/PF/CF -> ARM NZCV: eq 0110, lt 1000, gt 0010, unordered 0011.
            self.c.mov_ri(R32(R8_), 0x6000_0000);
            self.c.mov_ri(R32(R9_), 0x2000_0000);
            self.c.cmov_rr(X::A, R32(R8_), R32(R9_));
            self.c.mov_ri(R32(R9_), 0x8000_0000u32 as i32 as i64);
            self.c.cmov_rr(X::B, R32(R8_), R32(R9_));
            self.c.mov_ri(R32(R9_), 0x3000_0000);
            self.c.cmov_rr(X::P, R32(R8_), R32(R9_));
            self.c.mov_mr(cpu_mem(off_nzcv()), R32(R8_));
            return;
        }
        let (n, z, c, v) = (R8_, R9_, R10_, R11_);
        self.c.setcc(X::S, R8(n));
        self.c.setcc(X::E, R8(z));
        self.c.setcc(if kind == HostFlags::Sub { X::AE } else { X::B }, R8(c));
        self.c.setcc(X::O, R8(v));
        for r in [n, z, c, v] {
            self.c.movzx_r32_r8(R32(r), R8(r));
        }
        self.c.lea_r32(R32(n), Mem::base_index(R64(z), R64(n), 2));
        self.c.lea_r32(R32(c), Mem::base_index(R64(v), R64(c), 2));
        self.c.lea_r32(R32(n), Mem::base_index(R64(c), R64(n), 4));
        self.c.shl_ri(R32(n), 28);
        self.c.mov_mr(cpu_mem(off_nzcv()), R32(n));
    }
    /// End the pending state before the code at `pc`, storing the flags if it may read them.
    fn settle_flags(&mut self, pc: u64, page: u64) {
        if let Some(kind) = self.pending.take() {
            if flags_live(pc, page, self.stop, 12) {
                self.store_flags(kind);
            }
        }
    }

    /// Evaluate an ARM condition into R10 (0 or 1). Clobbers R10, R11.
    fn cond_bool(&mut self, cond: Cond) {
        let (r10, r11) = (R32(R10_), R32(R11_));
        self.c.mov_rm(r10, cpu_mem(off_nzcv()));
        let bit = |g: &mut Gen, n: u8, invert: bool| {
            g.c.shr_ri(r10, n);
            g.c.and_ri(r10, 1);
            if invert {
                g.c.xor_ri(r10, 1);
            }
        };
        match cond {
            Cond::Eq => bit(self, 30, false),
            Cond::Ne => bit(self, 30, true),
            Cond::Cs => bit(self, 29, false),
            Cond::Cc => bit(self, 29, true),
            Cond::Mi => bit(self, 31, false),
            Cond::Pl => bit(self, 31, true),
            Cond::Vs => bit(self, 28, false),
            Cond::Vc => bit(self, 28, true),
            Cond::Hi | Cond::Ls => {
                // C && !Z
                self.c.mov_rr(r11, r10);
                self.c.shr_ri(r10, 29);
                self.c.shr_ri(r11, 30);
                self.c.not_r(r11);
                self.c.and_rr(r10, r11);
                self.c.and_ri(r10, 1);
                if cond == Cond::Ls {
                    self.c.xor_ri(r10, 1);
                }
            }
            Cond::Ge | Cond::Lt => {
                // N != V  (Lt)
                self.c.mov_rr(r11, r10);
                self.c.shr_ri(r10, 31);
                self.c.shr_ri(r11, 28);
                self.c.xor_rr(r10, r11);
                self.c.and_ri(r10, 1);
                if cond == Cond::Ge {
                    self.c.xor_ri(r10, 1);
                }
            }
            Cond::Gt | Cond::Le => {
                // !Z && N == V  (Gt)
                self.c.mov_rr(r11, r10);
                self.c.shr_ri(r10, 31);
                self.c.shr_ri(r11, 28);
                self.c.xor_rr(r10, r11); // bit0 = N^V
                self.c.mov_rm(r11, cpu_mem(off_nzcv()));
                self.c.shr_ri(r11, 30); // bit0 = Z
                self.c.or_rr(r10, r11); // bit0 = Z | (N^V)
                self.c.and_ri(r10, 1);
                if cond == Cond::Gt {
                    self.c.xor_ri(r10, 1);
                }
            }
            Cond::Al | Cond::Nv => {
                self.c.mov_ri(r10, 1);
            }
        }
    }

    fn epilogue_with_rax(&mut self) {
        self.c.raw(&[0xE9, 0, 0, 0, 0]);
        self.shared.push((self.c.offset() - 4, Shared::Leave));
    }
    fn write_pins(&mut self) {
        for (key, h) in PINS {
            if key != SP_KEY { self.c.mov_mr(Self::key_mem(key), R64(h)); }
        }
    }
    fn read_pins(&mut self) {
        for (key, h) in PINS { self.c.mov_rm(R64(h), Self::key_mem(key)); }
    }
    /// Undo what `Jit::enter` did and return RAX to its caller.
    fn leave(&mut self) {
        self.c.add_ri(R64(4), 8);
        for r in [15, 14, 13, 12, 5, 3] { self.c.pop_r64(R64(r)); }
        self.c.ret();
    }
    /// Jump to the guest address in RAX: hit the lookup table and jump straight into the target
    /// block when it is translated, otherwise return to the dispatcher.
    fn indirect_exit(&mut self) {
        // Set number = pc / 4 modulo the number of sets, 32 bytes each: scale by 8 what is left of pc.
        self.c.movabs_r64(R64(RDX), self.ibtc as i64);
        self.c.mov_rr(R32(RCX), R32(RAX));
        self.c.and_ri(R32(RCX), ((IBTC_SETS - 1) << 2) as i64);
        self.c.lea_r64(R64(RDX), Mem::base_index(R64(RDX), R64(RCX), 8));
        self.c.cmp_rm(R64(RAX), Mem::base(R64(RDX)));
        self.c.jcc_placeholder(X::NE);
        self.shared.push((self.c.offset() - 4, Shared::Second));
        self.c.jmp_m64(Mem::base_disp(R64(RDX), 8));
    }

    /// Jump to the guest address in RAX, most likely where the newest call returns to.
    fn return_exit(&mut self) {
        self.c.mov_rm(R64(RCX), cpu_mem(off_returns()));
        self.c.mov_rm(R64(RDX), Mem::base(R64(RCX)));
        self.c.mov_rm(R64::RSI, Mem::base_disp(R64(RCX), 8));
        self.c.sub_ri(R8(RCX), 16);
        self.c.mov_mr(cpu_mem(off_returns()), R64(RCX));
        self.c.cmp_rr(R64(RAX), R64(RDX));
        self.c.jcc_placeholder(X::NE);
        self.shared.push((self.c.offset() - 4, Shared::Lookup));
        self.c.jmp_r64(R64::RSI);
    }

    /// A call: `ret` to x30 and the return stack. Leaves RAX alone.
    fn call_returns_to(&mut self, ret: u64) {
        self.imm64(RDX, ret);
        self.st(RDX, 30);
        self.c.mov_rm(R64(RCX), cpu_mem(off_returns()));
        self.c.add_ri(R8(RCX), 16);
        self.c.mov_mr(Mem::base(R64(RCX)), R64(RDX));
        let stub = self.c.new_label();
        self.c.lea_label(R64(RDX), stub);
        self.exits.push(Exit { at: self.c.offset() - 4, target: ret, stub });
        self.c.mov_mr(Mem::base_disp(R64(RCX), 8), R64(RDX));
        self.c.mov_mr(cpu_mem(off_returns()), R64(RCX));
    }

    fn goto(&mut self, target: u64) {
        let stub = self.c.new_label();
        self.c.jmp_label(stub);
        self.exits.push(Exit { at: self.c.offset() - 4, target, stub });
    }

    /// End the block with a two-way branch on the host condition `x`.
    fn branch(&mut self, x: X, pc: u64, offset: i32) {
        let kind = self.pending.take();
        let to = pc.wrapping_add(offset as i64 as u64);
        let taken = self.c.new_label();
        self.c.jcc_label(x, taken);
        let jcc = self.c.offset() - 4;
        self.pending = kind;
        self.settle_flags(pc + 4, pc >> 12);
        self.goto(pc + 4);
        self.c.bind_label(taken);
        let bound = self.c.offset();
        self.pending = kind;
        self.settle_flags(to, pc >> 12);
        if self.c.offset() == bound {
            self.exits.push(Exit { at: jcc, target: to, stub: taken });
        } else {
            self.goto(to);
        }
    }

    fn shift_reg(&mut self, sf: bool, r: u8, kind: ShiftKind, amt: u32) {
        if amt == 0 {
            return;
        }
        match kind {
            ShiftKind::Lsl => wi!(self, sf, shl_ri, r, amt as u8),
            ShiftKind::Lsr => wi!(self, sf, shr_ri, r, amt as u8),
            ShiftKind::Asr => wi!(self, sf, sar_ri, r, amt as u8),
            ShiftKind::Ror => wi!(self, sf, ror_ri, r, amt as u8),
        }
    }

    /// Fallback: run one instruction on the interpreter. If that
    /// reports an exit or fault, the block is left with pc as the interpreter left it.
    fn fallback(&mut self, pc: u64) {
        self.imm64(RAX, pc);
        self.c.raw(&[0xE8, 0, 0, 0, 0]);
        self.shared.push((self.c.offset() - 4, Shared::Step));
    }

    /// Emit the slow paths the block's code left for later, and the ways back to the dispatcher.
    fn emit_cold(&mut self) {
        for cold in std::mem::take(&mut self.cold) {
            match cold {
                Cold::Slow { slow, done, pc } => {
                    self.c.bind_label(slow);
                    self.fallback(pc);
                    self.c.jmp_label(done);
                }
                Cold::Fpcr { slow, pc } => {
                    self.c.bind_label(slow);
                    self.fallback(pc);
                    self.imm64(RAX, pc + 4);
                    if self.stop.is_some() { self.epilogue_with_rax() } else { self.indirect_exit() }
                }
            }
        }
        for i in 0..self.exits.len() {
            let (stub, target) = (self.exits[i].stub, self.exits[i].target);
            self.c.bind_label(stub);
            self.imm64(RAX, target);
            self.epilogue_with_rax();
        }
    }

    /// Try to translate `insn` at `pc`. Returns Some(is_terminator) if handled, None to fall back.
    fn translate(&mut self, insn: &Insn, pc: u64) -> Option<bool> {
        match *insn {
            Insn::AddSubImm { sf, sub, set_flags, shift12, imm, rn, rd } => {
                let v = ((imm as i32) << if shift12 { 12 } else { 0 }) as i64;
                let (from, to) = (if rn == 31 { SP_KEY } else { rn }, if rd == 31 && !set_flags { SP_KEY } else { rd });
                if set_flags {
                    self.pending = Some(if sub { HostFlags::Sub } else { HostFlags::Add });
                    if sub && rd == 31 {
                        let h = match pin(from) { Some(h) => h, None => { self.ld_key(RAX, from); RAX } };
                        wi!(self, sf, cmp_ri, h, v);
                        return Some(false);
                    }
                }
                let d = self.dst(RAX, to);
                match self.held(from) {
                    // A new value in one step; keeps no flags.
                    Some(h) if h != d && v != 0 && !set_flags => {
                        let m = Mem::base_disp(R64(h), if sub { -v } else { v } as i32);
                        if sf { self.c.lea_r64(R64(d), m) } else { self.c.lea_r32(R32(d), m) }
                    }
                    _ => {
                        self.ld_key(d, from);
                        if v != 0 || set_flags || !sf {
                            if sub { wi!(self, sf, sub_ri, d, v) } else { wi!(self, sf, add_ri, d, v) }
                        }
                    }
                }
                if to != 31 { self.st_key(d, to); }
                Some(false)
            }
            Insn::AddSubShifted { sf, sub, set_flags, shift, amount, rm, rn, rd } => {
                if shift == ShiftKind::Ror {
                    return None;
                }
                if set_flags {
                    self.pending = Some(if sub { HostFlags::Sub } else { HostFlags::Add });
                }
                if amount == 0 && sub && set_flags && rd == 31 && rn != 31 && pin(rn).is_some() {
                    let h = pin(rn).unwrap();
                    match self.held(rm) {
                        _ if rm == 31 => wi!(self, sf, cmp_ri, h, 0),
                        Some(m) => w2!(self, sf, cmp_rr, h, m),
                        None => wi!(self, sf, cmp_rm, h, Self::key_mem(rm)),
                    }
                } else if amount == 0 {
                    self.alu(sf, if sub { Alu::Sub } else { Alu::Add }, rn, rm, rd);
                } else {
                    self.ld(RCX, rm);
                    self.shift_reg(sf, RCX, shift, amount as u32);
                    let d = self.dst(RAX, rd);
                    self.ld(d, rn);
                    if sub { w2!(self, sf, sub_rr, d, RCX) } else { w2!(self, sf, add_rr, d, RCX) }
                    self.st(d, rd);
                }
                Some(false)
            }
            Insn::LogicalImm { sf, opc, imm, rn, rd, .. } => {
                let v = if sf { imm } else { imm & 0xFFFF_FFFF };
                if rn == 31 && opc == LogicalOp::Orr {
                    self.imm64(RAX, v); // mov
                } else {
                    self.ld(RAX, rn);
                    match opc {
                        LogicalOp::And | LogicalOp::Ands => self.and_imm(sf, RAX, v),
                        LogicalOp::Orr => self.or_imm(sf, RAX, v),
                        LogicalOp::Eor if sf && v as i64 != v as i32 as i64 => {
                            self.imm64(RCX, v);
                            self.c.xor_rr(R64(RAX), R64(RCX));
                        }
                        LogicalOp::Eor => wi!(self, sf, xor_ri, RAX, v as i32 as i64),
                    }
                }
                if opc == LogicalOp::Ands {
                    self.pending = Some(HostFlags::Add);
                    self.st(RAX, rd);
                } else {
                    self.st_sp(RAX, rd);
                }
                Some(false)
            }
            Insn::LogicalShifted { sf, opc, invert, shift, amount, rm, rn, rd } => {
                let op = match opc {
                    LogicalOp::And | LogicalOp::Ands => Alu::And,
                    LogicalOp::Orr => Alu::Or,
                    LogicalOp::Eor => Alu::Xor,
                };
                if opc == LogicalOp::Ands {
                    self.pending = Some(HostFlags::Add);
                }
                if rn == 31 && op == Alu::Or {
                    // mov, mvn, and shifts of them
                    if amount == 0 && !invert {
                        match self.held(rm) {
                            Some(h) if rm != 31 && sf => { self.st(h, rd); return Some(false); }
                            Some(h) if rm != 31 => {
                                let d = self.dst(RAX, rd);
                                self.c.mov_rr(R32(d), R32(h));
                                self.st(d, rd);
                                return Some(false);
                            }
                            _ => {}
                        }
                    }
                    let d = self.dst(RAX, rd);
                    self.ld(d, rm);
                    self.shift_reg(sf, d, shift, amount as u32);
                    if invert {
                        w1!(self, sf, not_r, d);
                    } else if !sf && amount == 0 {
                        self.c.mov_rr(R32(d), R32(d));
                    }
                    self.st(d, rd);
                } else if amount == 0 && !invert {
                    self.alu(sf, op, rn, rm, rd);
                } else {
                    self.ld(RCX, rm);
                    self.shift_reg(sf, RCX, shift, amount as u32);
                    if invert {
                        w1!(self, sf, not_r, RCX);
                    }
                    let d = self.dst(RAX, rd);
                    self.ld(d, rn);
                    match op {
                        Alu::And => w2!(self, sf, and_rr, d, RCX),
                        Alu::Or => w2!(self, sf, or_rr, d, RCX),
                        _ => w2!(self, sf, xor_rr, d, RCX),
                    }
                    self.st(d, rd);
                }
                Some(false)
            }
            Insn::MoveWide { sf, opc, hw, imm16, rd } => {
                let sh = hw as u32 * 16;
                let v = (imm16 as u64) << sh;
                let mask = if sf { u64::MAX } else { 0xFFFF_FFFF };
                match opc {
                    MoveWideOp::Movz | MoveWideOp::Movn => {
                        let mut value = if opc == MoveWideOp::Movz { v } else { !v & mask };
                        // The MOVKs that usually follow, all of them one constant.
                        loop {
                            let next = pc + 4 * (self.skip + 1);
                            if next >> 12 != pc >> 12 || Some(next) == self.stop {
                                break;
                            }
                            match decode(unsafe { std::ptr::read_unaligned(next as *const u32) }) {
                                Insn::MoveWide { sf: s, opc: MoveWideOp::Movk, hw, imm16, rd: r } if s == sf && r == rd => {
                                    let sh = hw as u32 * 16;
                                    value = value & !(0xFFFFu64 << sh) | (imm16 as u64) << sh;
                                    self.skip += 1;
                                }
                                _ => break,
                            }
                        }
                        let d = self.dst(RAX, rd);
                        self.imm64(d, value);
                        self.st(d, rd);
                        return Some(false);
                    }
                    MoveWideOp::Movk => {
                        self.ld(RAX, rd);
                        self.imm64(RCX, !(0xFFFFu64 << sh));
                        self.c.and_rr(R64(RAX), R64(RCX));
                        self.imm64(RCX, v);
                        self.c.or_rr(R64(RAX), R64(RCX));
                        if !sf {
                            self.c.mov_rr(R32(RAX), R32(RAX));
                        }
                    }
                }
                self.st(RAX, rd);
                Some(false)
            }
            Insn::Adr { page, imm, rd } => {
                let base = if page { pc & !0xFFF } else { pc };
                let d = self.dst(RAX, rd);
                self.imm64(d, base.wrapping_add(imm as u64));
                self.st(d, rd);
                Some(false)
            }
            Insn::CondSelect { sf, op, cond, rm, rn, rd } if self.pending.is_some() => {
                // Nothing here may touch the host flags: a later reader can still use them.
                let x = self.pending.and_then(|k| k.cond(cond))?;
                for (dst, r) in [(RDX, rn), (RCX, rm)] {
                    if r == 31 { self.c.mov_ri(R32(dst), 0) } else { self.ld(dst, r) }
                }
                if matches!(op, SelectOp::Csinv | SelectOp::Csneg) {
                    w1!(self, sf, not_r, RCX);
                }
                if matches!(op, SelectOp::Csinc | SelectOp::Csneg) {
                    let m = Mem::base_disp(R64(RCX), 1);
                    if sf { self.c.lea_r64(R64(RCX), m) } else { self.c.lea_r32(R32(RCX), m) }
                }
                if sf { self.c.cmov_rr(x.invert(), R64(RDX), R64(RCX)) } else { self.c.cmov_rr(x.invert(), R32(RDX), R32(RCX)) }
                self.st(RDX, rd);
                Some(false)
            }
            Insn::CondSelect { sf, op, cond, rm, rn, rd } => {
                self.ld(RDX, rn);
                self.ld(RCX, rm);
                match op {
                    SelectOp::Csel => {}
                    SelectOp::Csinc => wi!(self, sf, add_ri, RCX, 1),
                    SelectOp::Csinv => w1!(self, sf, not_r, RCX),
                    SelectOp::Csneg => w1!(self, sf, neg_r, RCX),
                }
                self.cond_bool(cond);
                self.c.test_rr(R32(R10_), R32(R10_));
                if sf { self.c.cmov_rr(X::E, R64(RDX), R64(RCX)) } else { self.c.cmov_rr(X::E, R32(RDX), R32(RCX)) }
                self.st(RDX, rd);
                Some(false)
            }
            Insn::Bitfield { sf, opc, n, immr, imms, rn, rd } => {
                let (wmask, tmask) = bitfield_masks(sf, n, imms as u32, immr as u32);
                let dm = if sf { u64::MAX } else { 0xFFFF_FFFF };
                let d = if opc == BitfieldOp::Bfm { RAX } else { self.dst(RAX, rd) };
                self.ld(d, rn);
                let top = if sf { 63 } else { 31 };
                match opc {
                    // lsr, lsl
                    BitfieldOp::Ubfm if imms == top => wi!(self, sf, shr_ri, d, immr),
                    BitfieldOp::Ubfm if imms + 1 == immr => wi!(self, sf, shl_ri, d, top + 1 - immr),
                    // uxtb, uxth
                    BitfieldOp::Ubfm if immr == 0 && imms == 7 => self.c.movzx_r32_r8(R32(d), R8(d)),
                    BitfieldOp::Ubfm if immr == 0 && imms == 15 => self.c.movzx_r32_r16(R32(d), R16(d)),
                    BitfieldOp::Ubfm if immr == 0 && imms == 31 => self.c.mov_rr(R32(d), R32(d)),
                    // asr, sxtw
                    BitfieldOp::Sbfm if imms == top => wi!(self, sf, sar_ri, d, immr),
                    BitfieldOp::Sbfm if sf && immr == 0 && imms == 31 => self.c.movsxd_r64_r32(R64(d), R32(d)),
                    // sbfx, sbfiz
                    BitfieldOp::Sbfm if imms >= immr => {
                        wi!(self, sf, shl_ri, d, top - imms);
                        wi!(self, sf, sar_ri, d, top - imms + immr);
                    }
                    BitfieldOp::Sbfm => {
                        wi!(self, sf, shl_ri, d, top - imms);
                        wi!(self, sf, sar_ri, d, immr - 1 - imms);
                    }
                    BitfieldOp::Ubfm => {
                        if immr != 0 {
                            wi!(self, sf, ror_ri, d, immr);
                        }
                        self.and_imm(sf, d, wmask & tmask);
                    }
                    BitfieldOp::Bfm => {
                        // bot = (dst & !wmask) | (ror(src) & wmask); res = (dst & !tmask) | (bot & tmask)
                        if immr != 0 {
                            wi!(self, sf, ror_ri, RAX, immr);
                        }
                        self.ld(RDX, rd);
                        self.c.mov_rr(R64(RCX), R64(RDX)); // rcx = dst
                        self.and_imm(sf, RAX, wmask);
                        self.and_imm(sf, RDX, !wmask & dm);
                        w2!(self, sf, or_rr, RAX, RDX); // rax = bot
                        self.and_imm(sf, RAX, tmask);
                        self.and_imm(sf, RCX, !tmask & dm);
                        w2!(self, sf, or_rr, RAX, RCX);
                    }
                }
                self.st(d, rd);
                Some(false)
            }
            Insn::Extract { sf, rm, lsb, rn, rd } => {
                self.ld(RAX, rm);
                self.ld(RCX, rn);
                if lsb != 0 {
                    if sf { self.c.shrd_rr_ri(R64(RAX), R64(RCX), lsb) } else { self.c.shrd_rr_ri(R32(RAX), R32(RCX), lsb) }
                } else if !sf {
                    self.c.mov_rr(R32(RAX), R32(RAX));
                }
                self.st(RAX, rd);
                Some(false)
            }
            Insn::DataProc2Src { sf, op, rm, rn, rd } => match op {
                Dp2Op::Lslv | Dp2Op::Lsrv | Dp2Op::Asrv | Dp2Op::Rorv => {
                    self.ld(RAX, rn);
                    self.ld(RCX, rm);
                    match op {
                        Dp2Op::Lslv => w1!(self, sf, shl_rcl, RAX),
                        Dp2Op::Lsrv => w1!(self, sf, shr_rcl, RAX),
                        Dp2Op::Asrv => w1!(self, sf, sar_rcl, RAX),
                        _ => w1!(self, sf, ror_rcl, RAX),
                    }
                    self.st(RAX, rd);
                    Some(false)
                }
                Dp2Op::Udiv | Dp2Op::Sdiv => {
                    let (zero, done, neg) = (self.c.new_label(), self.c.new_label(), self.c.new_label());
                    self.ld(RAX, rn);
                    self.ld(RCX, rm);
                    w2!(self, sf, test_rr, RCX, RCX);
                    self.c.jcc_label(X::E, zero);
                    if op == Dp2Op::Sdiv {
                        wi!(self, sf, cmp_ri, RCX, -1);
                        self.c.jcc_label(X::E, neg);
                        self.c.mov_rr(R64(RDX), R64(RAX));
                        wi!(self, sf, sar_ri, RDX, if sf { 63 } else { 31 });
                        w1!(self, sf, idiv_r, RCX);
                    } else {
                        self.c.xor_rr(R32(RDX), R32(RDX));
                        w1!(self, sf, div_r, RCX);
                    }
                    self.c.jmp_label(done);
                    self.c.bind_label(neg);
                    w1!(self, sf, neg_r, RAX);
                    self.c.jmp_label(done);
                    self.c.bind_label(zero);
                    self.c.xor_rr(R32(RAX), R32(RAX));
                    self.c.bind_label(done);
                    self.st(RAX, rd);
                    Some(false)
                }
                _ => None,
            },
            Insn::DataProc1Src { sf, op, rn, rd } => match op {
                Dp1Op::Rbit => {
                    self.ld(RAX, rn);
                    if sf {
                        self.c.bswap(R64(RAX));
                    } else {
                        self.c.bswap(R32(RAX));
                    }
                    // Reverse the bits inside every byte: swap nibbles, pairs, then singles.
                    for (shift, mask) in [(4u8, 0x0F0F_0F0F_0F0F_0F0Fu64), (2, 0x3333_3333_3333_3333), (1, 0x5555_5555_5555_5555)] {
                        self.imm64(RSI, mask);
                        self.c.mov_rr(R64(RCX), R64(RAX));
                        wi!(self, sf, shr_ri, RCX, shift);
                        w2!(self, sf, and_rr, RCX, RSI);
                        w2!(self, sf, and_rr, RAX, RSI);
                        wi!(self, sf, shl_ri, RAX, shift);
                        w2!(self, sf, or_rr, RAX, RCX);
                    }
                    self.st(RAX, rd);
                    Some(false)
                }
                Dp1Op::Rev64 if sf => {
                    self.ld(RAX, rn);
                    self.c.bswap(R64(RAX));
                    self.st(RAX, rd);
                    Some(false)
                }
                Dp1Op::Rev32 if sf => {
                    self.ld(RAX, rn);
                    self.c.bswap(R64(RAX));
                    self.c.ror_ri(R64(RAX), 32);
                    self.st(RAX, rd);
                    Some(false)
                }
                Dp1Op::Rev32 if !sf => {
                    self.ld(RAX, rn);
                    self.c.bswap(R32(RAX));
                    self.st(RAX, rd);
                    Some(false)
                }
                Dp1Op::Clz if self.lzcnt => {
                    self.ld(RAX, rn);
                    if sf { self.c.lzcnt_rr(R64(RAX), R64(RAX)) } else { self.c.lzcnt_rr(R32(RAX), R32(RAX)) }
                    self.st(RAX, rd);
                    Some(false)
                }
                _ => self.neon(insn, pc),
            },
            Insn::Madd { sf, sub, rm, ra, rn, rd } => {
                self.ld(RAX, rn);
                self.ld(RCX, rm);
                w2!(self, sf, imul_rr, RAX, RCX);
                self.ld(RDX, ra);
                if sub { w2!(self, sf, sub_rr, RDX, RAX) } else { w2!(self, sf, add_rr, RDX, RAX) }
                if !sf {
                    self.c.mov_rr(R32(RDX), R32(RDX));
                }
                self.st(RDX, rd);
                Some(false)
            }
            Insn::MaddLong { sub, signed, rm, ra, rn, rd } => {
                self.ld(RAX, rn);
                self.ld(RCX, rm);
                if signed {
                    self.c.movsxd_r64_r32(R64(RAX), R32(RAX));
                    self.c.movsxd_r64_r32(R64(RCX), R32(RCX));
                } else {
                    self.c.mov_rr(R32(RAX), R32(RAX));
                    self.c.mov_rr(R32(RCX), R32(RCX));
                }
                self.c.imul_rr(R64(RAX), R64(RCX));
                self.ld(RDX, ra);
                if sub { self.c.sub_rr(R64(RDX), R64(RAX)) } else { self.c.add_rr(R64(RDX), R64(RAX)) }
                self.st(RDX, rd);
                Some(false)
            }
            Insn::MulHi { signed, rm, rn, rd } => {
                self.ld(RAX, rn);
                self.ld(RCX, rm);
                if signed { self.c.imul1_r(R64(RCX)) } else { self.c.mul_r(R64(RCX)) }
                self.st(RDX, rd);
                Some(false)
            }
            Insn::SimdThreeSameFp { scalar: false, q, ftype, op, rm, rn, rd }
                if matches!(ftype, FpType::S | FpType::D)
                    && matches!(op, SimdThreeFpOp::Fadd | SimdThreeFpOp::Fsub | SimdThreeFpOp::Fmul | SimdThreeFpOp::Fdiv)
                    // Narrow forms leave zeros in the dead lanes (0/0 would be NaN): no divide there.
                    && (q || op != SimdThreeFpOp::Fdiv)
                    // 1D is not a vector arrangement of this encoding.
                    && (q || ftype == FpType::S) =>
            {
                let d = ftype == FpType::D;
                self.fp_with_slow(pc, |g, slow| {
                    let (x0, x1, x2) = (Xmm(0), Xmm(1), Xmm(2));
                    if q {
                        g.c.movdqu_rm(x0, Self::vmem(rn));
                        g.c.movdqu_rm(x1, Self::vmem(rm));
                    } else {
                        g.c.movq_xmm_m(x0, Self::vlo(rn));
                        g.c.movq_xmm_m(x1, Self::vlo(rm));
                    }
                    match (op, d) {
                        (SimdThreeFpOp::Fadd, false) => g.c.addps_rr(x0, x1),
                        (SimdThreeFpOp::Fadd, true) => g.c.addpd_rr(x0, x1),
                        (SimdThreeFpOp::Fsub, false) => g.c.subps_rr(x0, x1),
                        (SimdThreeFpOp::Fsub, true) => g.c.subpd_rr(x0, x1),
                        (SimdThreeFpOp::Fmul, false) => g.c.mulps_rr(x0, x1),
                        (SimdThreeFpOp::Fmul, true) => g.c.mulpd_rr(x0, x1),
                        (_, false) => g.c.divps_rr(x0, x1),
                        (_, true) => g.c.divpd_rr(x0, x1),
                    }
                    // Any NaN lane (x86 default NaN / propagation differs from ARM): interpret instead.
                    g.c.movdqu_rr(x2, x0);
                    if d { g.c.cmppd_rr_imm(x2, x0, 3) } else { g.c.cmpps_rr_imm(x2, x0, 3) }
                    if d { g.c.movmskpd_r32(R32(RAX), x2) } else { g.c.movmskps_r32(R32(RAX), x2) }
                    g.c.test_rr(R32(RAX), R32(RAX));
                    g.c.jcc_label(X::NE, slow);
                    g.c.movdqu_mr(Self::vmem(rd), x0);
                });
                Some(false)
            }
            Insn::FpSelect { ftype, cond, rm, rn, rd } if matches!(ftype, FpType::S | FpType::D) && self.pending.is_some() => {
                let x = self.pending?.cond(cond)?;
                for (dst, r) in [(RDX, rn), (RCX, rm)] {
                    if ftype == FpType::D { self.c.mov_rm(R64(dst), Self::vlo(r)) } else { self.c.mov_rm(R32(dst), Self::vlo(r)) }
                }
                self.c.cmov_rr(x.invert(), R64(RDX), R64(RCX));
                self.c.mov_mr(Self::vlo(rd), R64(RDX));
                self.c.mov_mi(Self::vhi(rd), tachyon_x86emit::Width::Q, 0);
                Some(false)
            }
            Insn::FpSelect { ftype, cond, rm, rn, rd } if matches!(ftype, FpType::S | FpType::D) => {
                // FCSEL: pure data movement, no FP exceptions. Result is the scalar, upper bits zeroed.
                if ftype == FpType::D {
                    self.c.mov_rm(R64(RDX), Self::vlo(rn));
                    self.c.mov_rm(R64(RCX), Self::vlo(rm));
                } else {
                    self.c.mov_rm(R32(RDX), Self::vlo(rn));
                    self.c.mov_rm(R32(RCX), Self::vlo(rm));
                }
                self.cond_bool(cond);
                self.c.test_rr(R32(R10_), R32(R10_));
                self.c.cmov_rr(X::E, R64(RDX), R64(RCX));
                self.c.mov_mr(Self::vlo(rd), R64(RDX));
                self.c.mov_mi(Self::vhi(rd), tachyon_x86emit::Width::Q, 0);
                Some(false)
            }
            Insn::SimdScalarPair { ftype, op: SimdScalarPairOp::Faddp, rn, rd } if matches!(ftype, FpType::S | FpType::D) => {
                let d = ftype == FpType::D;
                self.fp_with_slow(pc, |g, slow| {
                    g.fp_load(Xmm(0), ftype, rn); // element 0
                    // Element 1 into lane 0 of xmm1.
                    if d {
                        g.c.movsd_rm(Xmm(1), Self::vhi(rn));
                        g.c.addsd_rr(Xmm(0), Xmm(1));
                    } else {
                        g.c.movss_rm(Xmm(1), cpu_mem(offset_of!(Cpu, v) as i32 + 16 * rn as i32 + 4));
                        g.c.addss_rr(Xmm(0), Xmm(1));
                    }
                    g.fp_check_result(ftype, slow, false);
                    g.fp_store0(ftype, rd);
                });
                Some(false)
            }
            Insn::SimdByElement { q, scalar: false, elem, op: SimdByElementOp::Fmul, rm, index, rn, rd }
                if matches!(elem, ElemSize::S) || (matches!(elem, ElemSize::D) && q) =>
            {
                let d = elem == ElemSize::D;
                self.fp_with_slow(pc, |g, slow| {
                    let (x0, x1, x2) = (Xmm(0), Xmm(1), Xmm(2));
                    if q {
                        g.c.movdqu_rm(x0, Self::vmem(rn));
                    } else {
                        g.c.movq_xmm_m(x0, Self::vlo(rn));
                    }
                    // Broadcast the selected lane of Vm.
                    let imm = if d { if index == 0 { 0x44 } else { 0xEE } } else { index * 0x55 };
                    g.c.pshufd_rm_imm(x1, Self::vmem(rm), imm);
                    if d { g.c.mulpd_rr(x0, x1) } else { g.c.mulps_rr(x0, x1) }
                    if !q {
                        // The broadcast made the dead upper lanes non-zero (0 * -x = -0): clear them.
                        g.c.movq_xmm_xmm(x0, x0);
                    }
                    g.c.movdqu_rr(x2, x0);
                    if d { g.c.cmppd_rr_imm(x2, x0, 3) } else { g.c.cmpps_rr_imm(x2, x0, 3) }
                    if d { g.c.movmskpd_r32(R32(RAX), x2) } else { g.c.movmskps_r32(R32(RAX), x2) }
                    g.c.test_rr(R32(RAX), R32(RAX));
                    g.c.jcc_label(X::NE, slow);
                    g.c.movdqu_mr(Self::vmem(rd), x0);
                });
                Some(false)
            }
            Insn::FpBinary { .. } | Insn::FpUnary { .. } | Insn::FpCompare { .. } | Insn::FpFromInt { .. } | Insn::FpToInt { .. } | Insn::FpCvt { .. } => self.fp_scalar(insn, pc).or_else(|| self.neon(insn, pc)),
            Insn::SimdThreeSame { arr, op, rm, rn, rd } => self.simd_three_same(arr, op, rm, rn, rd).or_else(|| self.neon(insn, pc)),
            Insn::LoadStoreImm { fp: true, size, kind, mode, offset, rn, rt } => {
                if !matches!(kind, MemKind::Load | MemKind::Store) {
                    return None;
                }
                let (b, disp) = self.address(mode, offset, rn);
                self.fp_xfer(size, kind == MemKind::Load, Mem::base_disp(R64(b), disp), rt);
                self.write_back(mode, offset, rn, b);
                Some(false)
            }
            Insn::LoadStorePair { fp: true, size, load, signed: false, mode, offset, rt, rt2, rn } => {
                let sz = match size {
                    MemSize::W => 4,
                    MemSize::X => 8,
                    MemSize::Q => 16,
                    _ => return None,
                };
                let (b, disp) = self.address(mode, offset, rn);
                self.fp_xfer(size, load, Mem::base_disp(R64(b), disp), rt);
                self.fp_xfer(size, load, Mem::base_disp(R64(b), disp + sz), rt2);
                self.write_back(mode, offset, rn, b);
                Some(false)
            }
            Insn::LoadStoreLiteral { fp: true, size, kind: MemKind::Load, offset, rt } => {
                self.imm64(RSI, pc.wrapping_add(offset as i64 as u64));
                self.fp_xfer(size, true, Mem::base(R64(RSI)), rt);
                Some(false)
            }
            Insn::LoadStoreImm { fp: false, size, kind, mode, offset, rn, rt } => {
                if size == MemSize::Q || kind == MemKind::Prefetch {
                    return if kind == MemKind::Prefetch { Some(false) } else { None };
                }
                let v = if kind == MemKind::Store { self.src(RDX, rt) } else { RDX };
                let (b, disp) = self.address(mode, offset, rn);
                let m = Mem::base_disp(R64(b), disp);
                if kind == MemKind::Store { self.store_from(size, m, v) } else { self.load(size, kind, m, rt) }
                self.write_back(mode, offset, rn, b);
                Some(false)
            }
            Insn::LoadStoreReg { fp: false, size, kind, rm, extend, shift, rn, rt } => {
                if size == MemSize::Q || kind == MemKind::Prefetch {
                    return if kind == MemKind::Prefetch { Some(false) } else { None };
                }
                let v = if kind == MemKind::Store { self.src(RDX, rt) } else { RDX };
                let m = self.address_reg(rm, extend, shift, rn)?;
                if kind == MemKind::Store { self.store_from(size, m, v) } else { self.load(size, kind, m, rt) }
                Some(false)
            }
            Insn::LoadStoreLiteral { fp: false, size, kind, offset, rt } => {
                if size == MemSize::Q || kind == MemKind::Prefetch {
                    return if kind == MemKind::Prefetch { Some(false) } else { None };
                }
                self.imm64(RSI, pc.wrapping_add(offset as i64 as u64));
                self.load(size, kind, Mem::base(R64(RSI)), rt);
                Some(false)
            }
            Insn::LoadStorePair { fp: false, size, load, signed, mode, offset, rt, rt2, rn } => {
                if !matches!(size, MemSize::W | MemSize::X) {
                    return None;
                }
                let sz = if size == MemSize::X { 8 } else { 4 };
                let (v, v2) = if load { (RDX, RCX) } else { (self.src(RDX, rt), self.src(RCX, rt2)) };
                let (b, disp) = self.address(mode, offset, rn);
                let (m0, m1) = (Mem::base_disp(R64(b), disp), Mem::base_disp(R64(b), disp + sz));
                if load {
                    let kind = if signed && size == MemSize::W { MemKind::LoadS64 } else { MemKind::Load };
                    // The first load may be to the base itself.
                    let d = if rt == rn { RDX } else { self.dst(RDX, rt) };
                    let d2 = self.dst(RCX, rt2);
                    self.load_to(size, kind, m0, d);
                    self.load_to(size, kind, m1, d2);
                    self.st(d, rt);
                    self.st(d2, rt2);
                } else {
                    self.store_from(size, m0, v);
                    self.store_from(size, m1, v2);
                }
                self.write_back(mode, offset, rn, b);
                Some(false)
            }
            Insn::LoadStoreAcquireRelease { size, load, ordered: true, rt, rn } if size != MemSize::Q => {
                self.ld_sp(RAX, rn);
                if load {
                    // x86 loads already have acquire semantics.
                    self.load(size, MemKind::Load, Mem::base(R64(RAX)), rt);
                } else {
                    // Release store followed by acquire load must not reorder (RCsc): use xchg.
                    self.ld(RDX, rt);
                    let m = Mem::base(R64(RAX));
                    match size {
                        MemSize::B => self.c.xchg_mr(m, R8(RDX)),
                        MemSize::H => self.c.xchg_mr(m, R16(RDX)),
                        MemSize::W => self.c.xchg_mr(m, R32(RDX)),
                        _ => self.c.xchg_mr(m, R64(RDX)),
                    }
                }
                Some(false)
            }
            Insn::LoadStoreExclusive { size, load, pair: false, rs, rt, rn, .. } if size != MemSize::Q => {
                let bytes: i64 = match size {
                    MemSize::B => 1,
                    MemSize::H => 2,
                    MemSize::W => 4,
                    _ => 8,
                };
                let (xaddr, xsize, xlo) = (
                    cpu_mem(offset_of!(Cpu, xaddr) as i32),
                    cpu_mem(offset_of!(Cpu, xsize) as i32),
                    cpu_mem(offset_of!(Cpu, xval_lo) as i32),
                );
                if load {
                    self.ld_sp(RAX, rn);
                    self.load_to(size, MemKind::Load, Mem::base(R64(RAX)), RDX); // value stays in RDX
                    self.st(RDX, rt);
                    self.c.mov_mr(xaddr, R64(RAX));
                    self.c.mov_mr(xlo, R64(RDX));
                    self.c.mov_mi(xsize, tachyon_x86emit::Width::Q, bytes);
                } else {
                    let (fail, done) = (self.c.new_label(), self.c.new_label());
                    self.ld_sp(RSI, rn);
                    self.c.cmp_rm(R64(RSI), xaddr);
                    self.c.jcc_label(X::NE, fail);
                    self.c.mov_ri(R32(RCX), bytes);
                    self.c.cmp_rm(R64(RCX), xsize);
                    self.c.jcc_label(X::NE, fail);
                    self.c.mov_rm(R64(RAX), xlo);
                    self.ld(RDX, rt);
                    let m = Mem::base(R64(RSI));
                    match size {
                        MemSize::B => self.c.lock_cmpxchg_mr(m, R8(RDX)),
                        MemSize::H => self.c.lock_cmpxchg_mr(m, R16(RDX)),
                        MemSize::W => self.c.lock_cmpxchg_mr(m, R32(RDX)),
                        _ => self.c.lock_cmpxchg_mr(m, R64(RDX)),
                    }
                    self.c.setcc(X::NE, R8(RAX));
                    self.c.movzx_r32_r8(R32(RAX), R8(RAX));
                    self.c.jmp_label(done);
                    self.c.bind_label(fail);
                    self.c.mov_ri(R32(RAX), 1);
                    self.c.bind_label(done);
                    self.c.mov_mi(xaddr, tachyon_x86emit::Width::Q, 0); // monitor is consumed either way
                    self.st(RAX, rs);
                }
                Some(false)
            }
            Insn::LoadStoreReg { fp: true, size, kind, rm, extend, shift, rn, rt } => {
                if !matches!(kind, MemKind::Load | MemKind::Store) {
                    return None;
                }
                let m = self.address_reg(rm, extend, shift, rn)?;
                self.fp_xfer(size, kind == MemKind::Load, m, rt);
                Some(false)
            }
            Insn::CondCompare { sf, sub, is_imm, imm5, rm, cond, nzcv, rn } => {
                let (skip, done) = (self.c.new_label(), self.c.new_label());
                if let Some(x) = self.pending.take().and_then(|k| k.cond(cond)) {
                    self.c.jcc_label(x.invert(), skip);
                } else {
                    self.cond_bool(cond);
                    self.c.test_rr(R32(R10_), R32(R10_));
                    self.c.jcc_label(X::E, skip);
                }
                self.ld(RAX, rn);
                if is_imm {
                    self.c.mov_ri(R32(RCX), imm5 as i64);
                } else {
                    self.ld(RCX, rm);
                }
                if sub { w2!(self, sf, cmp_rr, RAX, RCX) } else { w2!(self, sf, add_rr, RAX, RCX) }
                self.store_flags(if sub { HostFlags::Sub } else { HostFlags::Add });
                self.c.jmp_label(done);
                self.c.bind_label(skip);
                self.c.mov_mi(cpu_mem(off_nzcv()), tachyon_x86emit::Width::D, (((nzcv as u32) << 28) as i32) as i64);
                self.c.bind_label(done);
                Some(false)
            }
            Insn::AddSubExtended { sf, sub, set_flags, extend, amount, rm, rn, rd } => {
                use tachyon_a64::ExtendKind as E;
                self.ld_sp(RAX, rn);
                self.ld(RCX, rm);
                match extend {
                    E::Uxtb => self.c.movzx_r32_r8(R32(RCX), R8(RCX)),
                    E::Uxth => self.c.movzx_r32_r16(R32(RCX), R16(RCX)),
                    E::Uxtw => self.c.mov_rr(R32(RCX), R32(RCX)),
                    E::Uxtx | E::Sxtx => {}
                    E::Sxtb => self.c.movsx_r64_r8(R64(RCX), R8(RCX)),
                    E::Sxth => self.c.movsx_r64_r16(R64(RCX), R16(RCX)),
                    E::Sxtw => self.c.movsxd_r64_r32(R64(RCX), R32(RCX)),
                }
                if amount != 0 {
                    self.c.shl_ri(R64(RCX), amount);
                }
                if sub { w2!(self, sf, sub_rr, RAX, RCX) } else { w2!(self, sf, add_rr, RAX, RCX) }
                if set_flags {
                    self.pending = Some(if sub { HostFlags::Sub } else { HostFlags::Add });
                    self.st(RAX, rd);
                } else {
                    self.st_sp(RAX, rd);
                }
                Some(false)
            }
            Insn::FpMovGpr { ftype, to_gpr, rn, rd } if matches!(ftype, FpType::S | FpType::D) => {
                let d = ftype == FpType::D;
                if to_gpr {
                    let lo = cpu_mem(offset_of!(Cpu, v) as i32 + 16 * rn as i32);
                    if d {
                        self.c.mov_rm(R64(RAX), lo);
                    } else {
                        self.c.mov_rm(R32(RAX), lo); // zero-extends
                    }
                    self.st(RAX, rd);
                } else {
                    let lo = cpu_mem(offset_of!(Cpu, v) as i32 + 16 * rd as i32);
                    let hi = cpu_mem(offset_of!(Cpu, v) as i32 + 16 * rd as i32 + 8);
                    self.ld(RAX, rn);
                    if !d {
                        self.c.mov_rr(R32(RAX), R32(RAX));
                    }
                    self.c.mov_mr(lo, R64(RAX));
                    self.c.mov_mi(hi, tachyon_x86emit::Width::Q, 0);
                }
                Some(false)
            }
            Insn::FpMovImm { ftype, imm8, rd } if matches!(ftype, FpType::S | FpType::D) => {
                let v = crate::fpu::expand_imm(ftype, imm8);
                let lo = cpu_mem(offset_of!(Cpu, v) as i32 + 16 * rd as i32);
                let hi = cpu_mem(offset_of!(Cpu, v) as i32 + 16 * rd as i32 + 8);
                self.imm64(RAX, v);
                self.c.mov_mr(lo, R64(RAX));
                self.c.mov_mi(hi, tachyon_x86emit::Width::Q, 0);
                Some(false)
            }
            Insn::SimdPermute { q: true, size, op, rm, rn, rd }
                if match op {
                    SimdPermuteOp::Zip1 | SimdPermuteOp::Zip2 => size <= 3,
                    // For 64-bit lanes uzp/trn are the same as zip.
                    _ => size == 3,
                } =>
            {
                let hi = matches!(op, SimdPermuteOp::Zip2 | SimdPermuteOp::Uzp2 | SimdPermuteOp::Trn2);
                let (x0, x1) = (Xmm(0), Xmm(1));
                self.c.movdqu_rm(x0, Self::vmem(rn));
                self.c.movdqu_rm(x1, Self::vmem(rm));
                match (size, hi) {
                    (0, false) => self.c.punpcklbw_rr(x0, x1),
                    (0, true) => self.c.punpckhbw_rr(x0, x1),
                    (1, false) => self.c.punpcklwd_rr(x0, x1),
                    (1, true) => self.c.punpckhwd_rr(x0, x1),
                    (2, false) => self.c.punpckldq_rr(x0, x1),
                    (2, true) => self.c.punpckhdq_rr(x0, x1),
                    (_, false) => self.c.punpcklqdq_rr(x0, x1),
                    (_, true) => self.c.punpckhqdq_rr(x0, x1),
                }
                self.c.movdqu_mr(Self::vmem(rd), x0);
                Some(false)
            }
            Insn::SimdPermute { q: true, size: 2, op, rm, rn, rd }
                if matches!(op, SimdPermuteOp::Uzp1 | SimdPermuteOp::Uzp2 | SimdPermuteOp::Trn1 | SimdPermuteOp::Trn2) =>
            {
                // 32-bit lanes: uzp1 = [n0 n2 m0 m2], uzp2 = [n1 n3 m1 m3]; trn1/trn2 are those with the
                // middle two lanes swapped ([n0 m0 n2 m2] / [n1 m1 n3 m3]).
                let (x0, x1) = (Xmm(0), Xmm(1));
                self.c.movdqu_rm(x0, Self::vmem(rn));
                self.c.movdqu_rm(x1, Self::vmem(rm));
                let odd = matches!(op, SimdPermuteOp::Uzp2 | SimdPermuteOp::Trn2);
                self.c.shufps_rr_imm(x0, x1, if odd { 0b11_01_11_01 } else { 0b10_00_10_00 });
                if matches!(op, SimdPermuteOp::Trn1 | SimdPermuteOp::Trn2) {
                    self.c.pshufd_rr_imm(x0, x0, 0b11_01_10_00);
                }
                self.c.movdqu_mr(Self::vmem(rd), x0);
                Some(false)
            }
            Insn::SimdScalarAddp { rn, rd } => {
                let lo = cpu_mem(offset_of!(Cpu, v) as i32 + 16 * rn as i32);
                let hi = cpu_mem(offset_of!(Cpu, v) as i32 + 16 * rn as i32 + 8);
                let dlo = cpu_mem(offset_of!(Cpu, v) as i32 + 16 * rd as i32);
                let dhi = cpu_mem(offset_of!(Cpu, v) as i32 + 16 * rd as i32 + 8);
                self.c.mov_rm(R64(RAX), lo);
                self.c.add_rm(R64(RAX), hi);
                self.c.mov_mr(dlo, R64(RAX));
                self.c.mov_mi(dhi, tachyon_x86emit::Width::Q, 0);
                Some(false)
            }
            Insn::SimdModifiedImm { q, op, cmode, o2, imm8, rd } => {
                // MOVI/MVNI/FMOV-vector write a constant; ORR/BIC read the destination. Evaluate the
                // interpreter's semantics at translation time with two different old values: if the
                // result does not depend on them, emit the constant.
                let run = |old: u128| {
                    let mut c = Cpu::default();
                    c.v[rd as usize] = old;
                    crate::simd_b::simd_modified_imm(&mut c, q, op, cmode, o2, imm8, rd);
                    c.v[rd as usize]
                };
                let (a, b) = (run(0), run(u128::MAX));
                if a != b {
                    // ORR and BIC change some bits and keep the others.
                    self.c.movdqu_rm(Xmm(0), Self::vmem(rd));
                    for (k, and) in [(b, true), (a, false)] {
                        self.imm64(RAX, k as u64);
                        self.c.movq_xmm_r64(Xmm(1), R64(RAX));
                        self.imm64(RAX, (k >> 64) as u64);
                        self.c.movq_xmm_r64(Xmm(2), R64(RAX));
                        self.c.punpcklqdq_rr(Xmm(1), Xmm(2));
                        if and { self.c.pand_rr(Xmm(0), Xmm(1)) } else { self.c.por_rr(Xmm(0), Xmm(1)) }
                    }
                    self.c.movdqu_mr(Self::vmem(rd), Xmm(0));
                    return Some(false);
                }
                let lo = cpu_mem(offset_of!(Cpu, v) as i32 + 16 * rd as i32);
                let hi = cpu_mem(offset_of!(Cpu, v) as i32 + 16 * rd as i32 + 8);
                self.imm64(RAX, a as u64);
                self.c.mov_mr(lo, R64(RAX));
                self.imm64(RAX, (a >> 64) as u64);
                self.c.mov_mr(hi, R64(RAX));
                Some(false)
            }
            Insn::SimdScalarDup { elem, index, rn, rd } => {
                self.vlane_load(rn, index, elem);
                let lo = cpu_mem(offset_of!(Cpu, v) as i32 + 16 * rd as i32);
                let hi = cpu_mem(offset_of!(Cpu, v) as i32 + 16 * rd as i32 + 8);
                self.c.mov_mr(lo, R64(RAX));
                self.c.mov_mi(hi, tachyon_x86emit::Width::Q, 0);
                Some(false)
            }
            Insn::SimdCopy { q, op, elem, index, src_index, rn, rd } => {
                use tachyon_a64::SimdCopyOp as C;
                match op {
                    C::Umov => {
                        self.vlane_load(rn, index, elem);
                        self.st(RAX, rd);
                    }
                    C::Smov => {
                        let m = Self::vlane(rn, index, elem);
                        match (elem, q) {
                            (ElemSize::B, false) => self.c.movsx_r32_m8(R32(RAX), m),
                            (ElemSize::H, false) => self.c.movsx_r32_m16(R32(RAX), m),
                            (ElemSize::B, true) => self.c.movsx_r64_m8(R64(RAX), m),
                            (ElemSize::H, true) => self.c.movsx_r64_m16(R64(RAX), m),
                            (ElemSize::S, true) => self.c.movsxd_r64_m32(R64(RAX), m),
                            _ => return None,
                        }
                        self.st(RAX, rd);
                    }
                    C::InsGeneral => {
                        self.ld(RAX, rn);
                        self.vlane_store(rd, index, elem);
                    }
                    C::InsElement => {
                        self.vlane_load(rn, src_index, elem);
                        self.vlane_store(rd, index, elem);
                    }
                    C::DupGeneral | C::DupElement => {
                        if op == C::DupGeneral {
                            self.ld(RAX, rn);
                            match elem {
                                ElemSize::B => self.c.movzx_r32_r8(R32(RAX), R8(RAX)),
                                ElemSize::H => self.c.movzx_r32_r16(R32(RAX), R16(RAX)),
                                ElemSize::S => self.c.mov_rr(R32(RAX), R32(RAX)),
                                ElemSize::D => {}
                            }
                        } else {
                            self.vlane_load(rn, index, elem);
                        }
                        let pattern: u64 = match elem {
                            ElemSize::B => 0x0101_0101_0101_0101,
                            ElemSize::H => 0x0001_0001_0001_0001,
                            ElemSize::S => 0x0000_0001_0000_0001,
                            ElemSize::D => 0,
                        };
                        if pattern != 0 {
                            self.imm64(RDX, pattern);
                            self.c.imul_rr(R64(RAX), R64(RDX));
                        }
                        let lo = cpu_mem(offset_of!(Cpu, v) as i32 + 16 * rd as i32);
                        let hi = cpu_mem(offset_of!(Cpu, v) as i32 + 16 * rd as i32 + 8);
                        self.c.mov_mr(lo, R64(RAX));
                        if q {
                            self.c.mov_mr(hi, R64(RAX));
                        } else {
                            self.c.mov_mi(hi, tachyon_x86emit::Width::Q, 0);
                        }
                    }
                }
                Some(false)
            }
            Insn::Branch { link, offset } => {
                if link {
                    self.call_returns_to(pc + 4);
                }
                self.goto(pc.wrapping_add(offset as i64 as u64));
                Some(true)
            }
            Insn::BranchCond { cond, offset } if self.pending.is_some() => {
                let x = self.pending?.cond(cond)?;
                self.branch(x, pc, offset);
                Some(true)
            }
            Insn::BranchCond { cond, offset } => {
                self.cond_bool(cond);
                self.c.test_rr(R32(R10_), R32(R10_));
                self.branch(X::NE, pc, offset);
                Some(true)
            }
            Insn::CompareBranch { nz, sf, rt, offset } => {
                let h = self.src(RAX, rt);
                w2!(self, sf, test_rr, h, h);
                self.branch(if nz { X::NE } else { X::E }, pc, offset);
                Some(true)
            }
            Insn::TestBranch { nz, bit, rt, offset } => {
                let h = self.src(RAX, rt);
                if bit < 31 {
                    self.c.test_ri(R32(h), 1i64 << bit);
                } else {
                    self.imm64(RCX, 1u64 << bit);
                    self.c.test_rr(R64(h), R64(RCX));
                }
                self.branch(if nz { X::NE } else { X::E }, pc, offset);
                Some(true)
            }
            Insn::BranchReg { kind, rn } => {
                self.ld(RAX, rn);
                match kind {
                    RegBranchKind::Ret => self.return_exit(),
                    RegBranchKind::Br => self.indirect_exit(),
                    RegBranchKind::Blr => {
                        self.call_returns_to(pc + 4);
                        self.indirect_exit();
                    }
                }
                Some(true)
            }
            Insn::Sys { crn: 7, crm: 5, .. } => None, // IC: the interpreter requests a JIT flush
            Insn::Hints { .. } | Insn::MsrImm { .. } | Insn::Sys { .. } => Some(false),
            Insn::Barrier { kind, option } => match kind {
                tachyon_a64::BarrierKind::Dmb | tachyon_a64::BarrierKind::Dsb => {
                    // x86 only lets a load pass an earlier store: the load-only (01) and store-only
                    // (10) barriers come for free. A locked operation is a cheaper full one than mfence.
                    if !matches!(option & 3, 1 | 2) {
                        self.c.raw(&[0xF0, 0x83, 0x4C, 0x24, 0xF8, 0x00]); // lock or dword [rsp-8], 0
                    }
                    Some(false)
                }
                tachyon_a64::BarrierKind::Isb => {
                    // Mostly seen in spin-wait loops: `pause` is the x86 spin hint.
                    self.c.pause();
                    Some(false)
                }
                tachyon_a64::BarrierKind::Clrex => {
                    self.c.mov_mi(cpu_mem(offset_of!(Cpu, xaddr) as i32), tachyon_x86emit::Width::Q, 0);
                    Some(false)
                }
                _ => None,
            },
            _ => self.neon(insn, pc),
        }
    }



    fn vmem(r: u8) -> Mem {
        cpu_mem(offset_of!(Cpu, v) as i32 + 16 * r as i32)
    }

    /// NEON integer three-same ops with exact SSE equivalents. None = not handled.
    fn simd_three_same(&mut self, arr: Arrangement, op: SimdThreeOp, rm: u8, rn: u8, rd: u8) -> Option<bool> {
        use Arrangement::*;
        // lane size class: 0=b 1=h 2=s 3=d, and whether only the low 64 bits are live
        let (lane, wide) = match arr {
            B8 => (0, false),
            B16 => (0, true),
            H4 => (1, false),
            H8 => (1, true),
            S2 => (2, false),
            S4 => (2, true),
            D1 => (3, false),
            D2 => (3, true),
            _ => return None,
        };
        let (x0, x1, x2) = (Xmm(0), Xmm(1), Xmm(2));
        let sse41 = self.sse41;
        // Decide support before emitting anything.
        let ok = match op {
            SimdThreeOp::And | SimdThreeOp::Bic | SimdThreeOp::Orr | SimdThreeOp::Orn | SimdThreeOp::Eor
            | SimdThreeOp::Bsl => true,
            SimdThreeOp::Add | SimdThreeOp::Sub | SimdThreeOp::Cmeq | SimdThreeOp::Cmgt | SimdThreeOp::Cmge => {
                lane < 3 || sse41
            }
            SimdThreeOp::Mul => (lane == 1) || (lane == 2 && sse41),
            SimdThreeOp::Smax | SimdThreeOp::Smin | SimdThreeOp::Umax | SimdThreeOp::Umin => lane < 3 && (sse41 || matches!((op, lane), (SimdThreeOp::Smax | SimdThreeOp::Smin, 1) | (SimdThreeOp::Umax | SimdThreeOp::Umin, 0))),
            _ => false,
        };
        if !ok {
            return None;
        }
        self.c.movdqu_rm(x0, Self::vmem(rn));
        self.c.movdqu_rm(x1, Self::vmem(rm));
        let mut res = x0;
        match op {
            SimdThreeOp::And => self.c.pand_rr(x0, x1),
            SimdThreeOp::Orr => self.c.por_rr(x0, x1),
            SimdThreeOp::Eor => self.c.pxor_rr(x0, x1),
            SimdThreeOp::Bic => {
                self.c.pandn_rr(x1, x0);
                res = x1;
            }
            SimdThreeOp::Orn => {
                self.c.pcmpeqd_rr(x2, x2);
                self.c.pxor_rr(x1, x2);
                self.c.por_rr(x0, x1);
            }
            SimdThreeOp::Bsl => {
                self.c.movdqu_rm(x2, Self::vmem(rd));
                self.c.pand_rr(x0, x2);
                self.c.pandn_rr(x2, x1);
                self.c.por_rr(x0, x2);
            }
            SimdThreeOp::Add => match lane {
                0 => self.c.paddb_rr(x0, x1),
                1 => self.c.paddw_rr(x0, x1),
                2 => self.c.paddd_rr(x0, x1),
                _ => self.c.paddq_rr(x0, x1),
            },
            SimdThreeOp::Sub => match lane {
                0 => self.c.psubb_rr(x0, x1),
                1 => self.c.psubw_rr(x0, x1),
                2 => self.c.psubd_rr(x0, x1),
                _ => self.c.psubq_rr(x0, x1),
            },
            SimdThreeOp::Cmeq => match lane {
                0 => self.c.pcmpeqb_rr(x0, x1),
                1 => self.c.pcmpeqw_rr(x0, x1),
                2 => self.c.pcmpeqd_rr(x0, x1),
                _ => self.c.pcmpeqq_rr(x0, x1),
            },
            SimdThreeOp::Cmgt => match lane {
                0 => self.c.pcmpgtb_rr(x0, x1),
                1 => self.c.pcmpgtw_rr(x0, x1),
                2 => self.c.pcmpgtd_rr(x0, x1),
                _ => self.c.pcmpgtq_rr(x0, x1),
            },
            SimdThreeOp::Cmge => {
                // rn >= rm  ==  !(rm > rn)
                match lane {
                    0 => self.c.pcmpgtb_rr(x1, x0),
                    1 => self.c.pcmpgtw_rr(x1, x0),
                    2 => self.c.pcmpgtd_rr(x1, x0),
                    _ => self.c.pcmpgtq_rr(x1, x0),
                }
                self.c.pcmpeqd_rr(x2, x2);
                self.c.pxor_rr(x1, x2);
                res = x1;
            }
            SimdThreeOp::Mul => {
                if lane == 1 { self.c.pmullw_rr(x0, x1) } else { self.c.pmulld_rr(x0, x1) }
            }
            SimdThreeOp::Smax => match lane { 0 => self.c.pmaxsb_rr(x0, x1), 1 => self.c.pmaxsw_rr(x0, x1), _ => self.c.pmaxsd_rr(x0, x1) },
            SimdThreeOp::Smin => match lane { 0 => self.c.pminsb_rr(x0, x1), 1 => self.c.pminsw_rr(x0, x1), _ => self.c.pminsd_rr(x0, x1) },
            SimdThreeOp::Umax => match lane { 0 => self.c.pmaxub_rr(x0, x1), 1 => self.c.pmaxuw_rr(x0, x1), _ => self.c.pmaxud_rr(x0, x1) },
            SimdThreeOp::Umin => match lane { 0 => self.c.pminub_rr(x0, x1), 1 => self.c.pminuw_rr(x0, x1), _ => self.c.pminud_rr(x0, x1) },
            _ => unreachable!(),
        }
        if !wide {
            self.c.movq_xmm_xmm(res, res); // zero the upper 64 bits
        }
        self.c.movdqu_mr(Self::vmem(rd), res);
        Some(false)
    }


    // ---------------------------------------------------------------------------------------
    // Scalar floating point on SSE.
    //
    // Fast path conditions (everything else re-executes the instruction on the interpreter,
    // which uses the exact soft-float):  FPCR == 0 (round-nearest, no FZ/DN/AH), result is not a
    // NaN, result is not +-MIN_NORMAL (ARM detects tininess before rounding, x86 after).
    // x86 sticky exception flags stay in MXCSR while translated code runs, and are folded into FPSR
    // before anything reads that or host code runs (`fold_mxcsr`).
    // ---------------------------------------------------------------------------------------

    /// Leave the block at `pc` unless FPCR is 0, checked once per block.
    fn guard_fpcr(&mut self, pc: u64) {
        if self.fpcr_ok {
            return;
        }
        self.fpcr_ok = true;
        let slow = self.c.new_label();
        self.c.cmp_mi(cpu_mem(offset_of!(Cpu, fpcr) as i32), tachyon_x86emit::Width::D, 0);
        self.c.jcc_label(X::NE, slow);
        self.cold.push(Cold::Fpcr { slow, pc });
    }

    fn vlo(r: u8) -> Mem {
        cpu_mem(offset_of!(Cpu, v) as i32 + 16 * r as i32)
    }
    fn vhi(r: u8) -> Mem {
        cpu_mem(offset_of!(Cpu, v) as i32 + 16 * r as i32 + 8)
    }

    fn fp_load(&mut self, x: Xmm, ft: FpType, r: u8) {
        if ft == FpType::D { self.c.movsd_rm(x, Self::vlo(r)) } else { self.c.movss_rm(x, Self::vlo(r)) }
    }

    /// Store xmm0's scalar to v[rd], zeroing the rest of the register. Clobbers xmm1.
    fn fp_store0(&mut self, ft: FpType, rd: u8) {
        if ft == FpType::D {
            self.c.movq_xmm_xmm(Xmm(0), Xmm(0));
            self.c.movdqu_mr(Self::vmem(rd), Xmm(0));
        } else {
            self.c.pxor_rr(Xmm(1), Xmm(1));
            self.c.movss_rr(Xmm(1), Xmm(0));
            self.c.movdqu_mr(Self::vmem(rd), Xmm(1));
        }
    }

    /// Result checks for the fast path: NaN -> `slow`; with `tiny_guard` also +-MIN_NORMAL (cvtsd2ss
    /// differs from ARM on tininess at that boundary; add/sub/mul/div/sqrt were verified to agree). Clobbers RCX, RDX.
    fn fp_check_result(&mut self, ft: FpType, slow: Label, tiny_guard: bool) {
        if ft == FpType::D {
            self.c.ucomisd_rr(Xmm(0), Xmm(0));
        } else {
            self.c.ucomiss_rr(Xmm(0), Xmm(0));
        }
        self.c.jcc_label(X::P, slow);
        if !tiny_guard {
            return;
        }
        if ft == FpType::D {
            self.c.movq_r64_xmm(R64(RCX), Xmm(0));
            self.c.shl_ri(R64(RCX), 1);
            self.c.mov_ri(R64(RDX), 0x0020_0000_0000_0000);
            self.c.cmp_rr(R64(RCX), R64(RDX));
        } else {
            self.c.movd_r32_xmm(R32(RCX), Xmm(0));
            self.c.shl_ri(R32(RCX), 1);
            self.c.cmp_ri(R32(RCX), 0x0100_0000);
        }
        self.c.jcc_label(X::E, slow);
    }

    /// Run `body` as the fast path with the interpreter as the slow path.
    fn fp_with_slow(&mut self, pc: u64, body: impl FnOnce(&mut Gen, Label)) {
        let slow = self.c.new_label();
        let done = self.c.new_label();
        self.guard_fpcr(pc);
        body(self, slow);
        self.c.bind_label(done);
        self.cold.push(Cold::Slow { slow, done, pc });
    }

    fn fp_scalar(&mut self, insn: &Insn, pc: u64) -> Option<bool> {
        match *insn {
            Insn::FpBinary { ftype, op, rm, rn, rd } if ftype != FpType::H => {
                if !matches!(op, FpBinaryOp::Fadd | FpBinaryOp::Fsub | FpBinaryOp::Fmul | FpBinaryOp::Fdiv) {
                    return None;
                }
                let d = ftype == FpType::D;
                self.fp_with_slow(pc, |g, slow| {
                    g.fp_load(Xmm(0), ftype, rn);
                    g.fp_load(Xmm(1), ftype, rm);
                    match (op, d) {
                        (FpBinaryOp::Fadd, true) => g.c.addsd_rr(Xmm(0), Xmm(1)),
                        (FpBinaryOp::Fadd, false) => g.c.addss_rr(Xmm(0), Xmm(1)),
                        (FpBinaryOp::Fsub, true) => g.c.subsd_rr(Xmm(0), Xmm(1)),
                        (FpBinaryOp::Fsub, false) => g.c.subss_rr(Xmm(0), Xmm(1)),
                        (FpBinaryOp::Fmul, true) => g.c.mulsd_rr(Xmm(0), Xmm(1)),
                        (FpBinaryOp::Fmul, false) => g.c.mulss_rr(Xmm(0), Xmm(1)),
                        (FpBinaryOp::Fdiv, true) => g.c.divsd_rr(Xmm(0), Xmm(1)),
                        _ => g.c.divss_rr(Xmm(0), Xmm(1)),
                    }
                    g.fp_check_result(ftype, slow, false);
                    g.fp_store0(ftype, rd);
                });
                Some(false)
            }
            Insn::FpUnary { ftype, op, rn, rd } if ftype != FpType::H => {
                let d = ftype == FpType::D;
                match op {
                    FpUnaryOp::Fsqrt => {
                        self.fp_with_slow(pc, |g, slow| {
                            g.fp_load(Xmm(0), ftype, rn);
                            if d { g.c.sqrtsd_rr(Xmm(0), Xmm(0)) } else { g.c.sqrtss_rr(Xmm(0), Xmm(0)) }
                            g.fp_check_result(ftype, slow, false);
                            g.fp_store0(ftype, rd);
                        });
                        Some(false)
                    }
                    FpUnaryOp::Fmov | FpUnaryOp::Fabs | FpUnaryOp::Fneg => {
                        // Pure bit manipulation: no FPCR dependence, no flags.
                        if d {
                            self.c.mov_rm(R64(RCX), Self::vlo(rn));
                        } else {
                            self.c.mov_rm(R32(RCX), Self::vlo(rn));
                        }
                        match op {
                            FpUnaryOp::Fabs => {
                                self.c.mov_ri(R64(RAX), if d { i64::MAX } else { 0x7FFF_FFFF });
                                self.c.and_rr(R64(RCX), R64(RAX));
                            }
                            FpUnaryOp::Fneg => {
                                self.c.mov_ri(R64(RAX), if d { i64::MIN } else { 0x8000_0000 });
                                self.c.xor_rr(R64(RCX), R64(RAX));
                            }
                            _ => {}
                        }
                        self.c.xor_rr(R32(RDX), R32(RDX));
                        self.c.mov_mr(Self::vlo(rd), R64(RCX));
                        self.c.mov_mr(Self::vhi(rd), R64(RDX));
                        Some(false)
                    }
                    _ => None,
                }
            }
            Insn::FpCompare { ftype, signal, with_zero, rm, rn } if ftype != FpType::H => {
                let d = ftype == FpType::D;
                self.guard_fpcr(pc);
                self.fp_load(Xmm(0), ftype, rn);
                if with_zero {
                    self.c.xorps_rr(Xmm(1), Xmm(1));
                } else {
                    self.fp_load(Xmm(1), ftype, rm);
                }
                match (d, signal) {
                    (true, false) => self.c.ucomisd_rr(Xmm(0), Xmm(1)),
                    (true, true) => self.c.comisd_rr(Xmm(0), Xmm(1)),
                    (false, false) => self.c.ucomiss_rr(Xmm(0), Xmm(1)),
                    (false, true) => self.c.comiss_rr(Xmm(0), Xmm(1)),
                }
                self.pending = Some(HostFlags::Fcmp);
                Some(false)
            }
            Insn::FpFromInt { ftype, unsigned, int64, frac_bits: 0, rn, rd } if ftype != FpType::H => {
                if unsigned && int64 {
                    return None;
                }
                let d = ftype == FpType::D;
                self.fp_with_slow(pc, |g, _slow| {
                    g.ld(RAX, rn);
                    if unsigned {
                        g.c.mov_rr(R32(RAX), R32(RAX)); // zero-extend, then convert as signed 64
                    }
                    let wide = int64 || unsigned;
                    // cvtsi2sd/ss xmm0, rax|eax
                    let pre: u8 = if d { 0xF2 } else { 0xF3 };
                    if wide { g.c.raw(&[pre, 0x48, 0x0F, 0x2A, 0xC0]) } else { g.c.raw(&[pre, 0x0F, 0x2A, 0xC0]) }
                    g.fp_store0(ftype, rd);
                });
                Some(false)
            }
            Insn::FpToInt { ftype, unsigned: false, int64, rmode: tachyon_a64::FpRound::Z, frac_bits: 0, rn, rd } if ftype != FpType::H => {
                let d = ftype == FpType::D;
                self.fp_with_slow(pc, |g, slow| {
                    g.fp_load(Xmm(0), ftype, rn);
                    let pre: u8 = if d { 0xF2 } else { 0xF3 };
                    if int64 { g.c.raw(&[pre, 0x48, 0x0F, 0x2C, 0xC0]) } else { g.c.raw(&[pre, 0x0F, 0x2C, 0xC0]) }
                    // "integer indefinite" means NaN/overflow: ARM saturates and flags IOC -> interpreter.
                    if int64 {
                        g.c.mov_ri(R64(RCX), i64::MIN);
                        g.c.cmp_rr(R64(RAX), R64(RCX));
                    } else {
                        g.c.cmp_ri(R32(RAX), i32::MIN as i64);
                    }
                    g.c.jcc_label(X::E, slow);
                    g.st(RAX, rd);
                });
                Some(false)
            }
            Insn::FpCvt { src, dst, rn, rd } if src != FpType::H && dst != FpType::H && src != dst => {
                self.fp_with_slow(pc, |g, slow| {
                    g.fp_load(Xmm(0), src, rn);
                    if src == FpType::S { g.c.cvtss2sd_rr(Xmm(0), Xmm(0)) } else { g.c.cvtsd2ss_rr(Xmm(0), Xmm(0)) }
                    g.fp_check_result(dst, slow, src == FpType::D);
                    g.fp_store0(dst, rd);
                });
                Some(false)
            }
            _ => None,
        }
    }

    /// Address for register-offset forms (uses RSI, RCX). None, with nothing emitted, if the extend
    /// kind is unsupported.
    fn address_reg(&mut self, rm: u8, extend: tachyon_a64::ExtendKind, shift: u8, rn: u8) -> Option<Mem> {
        use tachyon_a64::ExtendKind as E;
        if !matches!(extend, E::Uxtw | E::Sxtw | E::Uxtx | E::Sxtx) {
            return None;
        }
        let from = self.src(RCX, rm);
        let index = match extend {
            E::Uxtw => { self.c.mov_rr(R32(RCX), R32(from)); RCX }
            E::Sxtw => { self.c.movsxd_r64_r32(R64(RCX), R32(from)); RCX }
            _ if shift > 3 => { if from != RCX { self.c.mov_rr(R64(RCX), R64(from)); } RCX }
            _ => from,
        };
        if shift > 3 {
            self.c.shl_ri(R64(RCX), shift);
        }
        let base = self.base(rn);
        Some(Mem::base_index(R64(base), R64(index), if shift > 3 { 1 } else { 1 << shift }))
    }

    fn vlane(r: u8, index: u8, elem: ElemSize) -> Mem {
        let e = match elem {
            ElemSize::B => 1,
            ElemSize::H => 2,
            ElemSize::S => 4,
            ElemSize::D => 8,
        };
        cpu_mem(offset_of!(Cpu, v) as i32 + 16 * r as i32 + index as i32 * e)
    }
    /// RAX = zero-extended lane.
    fn vlane_load(&mut self, r: u8, index: u8, elem: ElemSize) {
        let m = Self::vlane(r, index, elem);
        match elem {
            ElemSize::B => self.c.movzx_r32_m8(R32(RAX), m),
            ElemSize::H => self.c.movzx_r32_m16(R32(RAX), m),
            ElemSize::S => self.c.mov_rm(R32(RAX), m),
            ElemSize::D => self.c.mov_rm(R64(RAX), m),
        }
    }
    /// lane = RAX (low element bytes).
    fn vlane_store(&mut self, r: u8, index: u8, elem: ElemSize) {
        let m = Self::vlane(r, index, elem);
        match elem {
            ElemSize::B => self.c.mov_mr(m, R8(RAX)),
            ElemSize::H => self.c.mov_mr(m, R16(RAX)),
            ElemSize::S => self.c.mov_mr(m, R32(RAX)),
            ElemSize::D => self.c.mov_mr(m, R64(RAX)),
        }
    }

    /// Move an FP/SIMD register to/from memory at `m`. Narrow loads zero the rest of the
    /// 128-bit register. Clobbers RDX, xmm0.
    fn fp_xfer(&mut self, size: MemSize, load: bool, m: Mem, rt: u8) {
        let x = Xmm(0);
        // Whole registers at once: a register written in two halves cannot be forwarded to the
        // 128-bit load of the next vector instruction.
        if load {
            match size {
                MemSize::B => { self.c.movzx_r32_m8(R32(RDX), m); self.c.movd_xmm_r32(x, R32(RDX)); }
                MemSize::H => { self.c.movzx_r32_m16(R32(RDX), m); self.c.movd_xmm_r32(x, R32(RDX)); }
                MemSize::W => self.c.movd_xmm_m(x, m),
                MemSize::Q => self.c.movdqu_rm(x, m),
                _ => self.c.movq_xmm_m(x, m),
            }
            self.c.movdqu_mr(Self::vmem(rt), x);
        } else {
            match size {
                MemSize::B => { self.c.movzx_r32_m8(R32(RDX), Self::vlo(rt)); self.c.mov_mr(m, R8(RDX)); }
                MemSize::H => { self.c.movzx_r32_m16(R32(RDX), Self::vlo(rt)); self.c.mov_mr(m, R16(RDX)); }
                MemSize::W => { self.c.mov_rm(R32(RDX), Self::vlo(rt)); self.c.mov_mr(m, R32(RDX)); }
                MemSize::Q => { self.c.movdqu_rm(x, Self::vmem(rt)); self.c.movdqu_mr(m, x); }
                _ => { self.c.mov_rm(R64(RDX), Self::vlo(rt)); self.c.mov_mr(m, R64(RDX)); }
            }
        }
    }

    /// A host register with xn or sp as an address, RSI if it has to be loaded.
    fn base(&mut self, rn: u8) -> u8 {
        match pin(if rn == 31 { SP_KEY } else { rn }) {
            Some(h) => h,
            None => { self.ld_sp(RSI, rn); RSI }
        }
    }
    /// For immediate-offset forms: the base register and the displacement of the access from it.
    fn address(&mut self, mode: AddrMode, offset: i32, rn: u8) -> (u8, i32) {
        let b = self.base(rn);
        match mode {
            AddrMode::PreIndex => {
                self.c.lea_r64(R64(b), Mem::base_disp(R64(b), offset));
                (b, 0)
            }
            AddrMode::PostIndex => (b, 0),
            _ => (b, offset),
        }
    }
    /// After the access: store the updated base, if the form has one.
    fn write_back(&mut self, mode: AddrMode, offset: i32, rn: u8, b: u8) {
        match mode {
            AddrMode::PreIndex => self.st_sp(b, rn),
            AddrMode::PostIndex => {
                self.c.lea_r64(R64(b), Mem::base_disp(R64(b), offset));
                self.st_sp(b, rn);
            }
            _ => {}
        }
    }
    /// Load xt or wt through `m` straight into its host register if it has one.
    fn load(&mut self, size: MemSize, kind: MemKind, m: Mem, rt: u8) {
        let d = self.dst(RDX, rt);
        self.load_to(size, kind, m, d);
        self.st(d, rt);
    }
    fn store_from(&mut self, size: MemSize, m: Mem, v: u8) {
        match size {
            MemSize::B => self.c.mov_mr(m, R8(v)),
            MemSize::H => self.c.mov_mr(m, R16(v)),
            MemSize::W => self.c.mov_mr(m, R32(v)),
            _ => self.c.mov_mr(m, R64(v)),
        }
    }
    fn load_to(&mut self, size: MemSize, kind: MemKind, m: Mem, d: u8) {
        match (kind, size) {
            (MemKind::Load, MemSize::B) => self.c.movzx_r32_m8(R32(d), m),
            (MemKind::Load, MemSize::H) => self.c.movzx_r32_m16(R32(d), m),
            (MemKind::Load, MemSize::W) => self.c.mov_rm(R32(d), m),
            (MemKind::Load, _) => self.c.mov_rm(R64(d), m),
            (MemKind::LoadS32, MemSize::B) => self.c.movsx_r32_m8(R32(d), m),
            (MemKind::LoadS32, _) => self.c.movsx_r32_m16(R32(d), m),
            (_, MemSize::B) => self.c.movsx_r64_m8(R64(d), m),
            (_, MemSize::H) => self.c.movsx_r64_m16(R64(d), m),
            _ => self.c.movsxd_r64_m32(R64(d), m),
        }
    }
}

/// Translations of threads that ended, for threads to come. An engine that starts a thread for every
/// frame would otherwise translate the same code again every frame.
static IDLE: std::sync::Mutex<Vec<Jit>> = std::sync::Mutex::new(Vec::new());
const MAX_IDLE: usize = 32;

/// A thread's own JIT, passed on when the thread ends.
pub struct ThreadJit(Option<Jit>);

impl ThreadJit {
    /// For a thread that starts at guest address `entry`: the translations that already have it, or
    /// else the largest set there is, or else a new one.
    pub fn take(entry: u64) -> ThreadJit {
        let _hold = crate::hold::Hold::new();
        let mut idle = IDLE.lock().unwrap_or_else(|e| e.into_inner());
        let best = (0..idle.len()).max_by_key(|&i| (idle[i].blocks.contains_key(&entry), idle[i].blocks.len()));
        let jit = best.map(|i| idle.swap_remove(i));
        drop(idle);
        let jit = jit.unwrap_or_default();
        OWNED.lock().unwrap_or_else(|e| e.into_inner()).push((std::thread::current().id(), jit.cache.map()));
        ThreadJit(Some(jit))
    }
}

/// The code caches in use, each with the thread whose translations it holds.
static OWNED: std::sync::Mutex<Vec<(std::thread::ThreadId, CacheMap)>> = std::sync::Mutex::new(Vec::new());

/// fork() for guest code. The code caches are shared mappings, so the child takes copies of those of this
/// thread, the only one it has, before either process translates anything more.
///
/// # Safety
/// As fork().
pub unsafe fn fork() -> i32 {
    use tachyon_rt::libc::{_exit, close, pipe2, read};
    const O_CLOEXEC: i32 = 0o2000000;
    let _hold = crate::hold::Hold::new();
    let me = std::thread::current().id();
    // Held across the fork: no other thread leaves them locked, or half changed, in the child.
    let mut idle = IDLE.lock().unwrap_or_else(|e| e.into_inner());
    let owned = OWNED.lock().unwrap_or_else(|e| e.into_inner());
    let mut ends = [0i32; 2];
    if pipe2(ends.as_mut_ptr(), O_CLOEXEC) != 0 {
        return -1;
    }
    let pid = tachyon_rt::libc::fork();
    if pid == 0 {
        if !owned.iter().filter(|(thread, _)| *thread == me).all(|(_, cache)| cache.unshare()) {
            _exit(127);
        }
        // The parent's threads may take these up.
        std::mem::forget(std::mem::take(&mut *idle));
        close(ends[0]);
        close(ends[1]);
        return 0;
    }
    close(ends[1]);
    if pid > 0 {
        // Until the child has closed its end, or is gone.
        let mut byte = 0u8;
        while read(ends[0], &mut byte as *mut u8 as *mut _, 1) < 0 && tachyon_rt::libc::errno() == 4 {}
    }
    close(ends[0]);
    pid
}

impl std::ops::Deref for ThreadJit {
    type Target = Jit;
    fn deref(&self) -> &Jit { self.0.as_ref().unwrap() }
}

impl std::ops::DerefMut for ThreadJit {
    fn deref_mut(&mut self) -> &mut Jit { self.0.as_mut().unwrap() }
}

impl Drop for ThreadJit {
    fn drop(&mut self) {
        let _hold = crate::hold::Hold::new();
        if let Some(jit) = &self.0 {
            let base = jit.cache.map();
            OWNED.lock().unwrap_or_else(|e| e.into_inner()).retain(|(_, cache)| *cache != base);
        }
        let mut idle = IDLE.lock().unwrap_or_else(|e| e.into_inner());
        let surplus = if idle.len() < MAX_IDLE { None } else {
            (0..idle.len()).min_by_key(|&i| idle[i].blocks.len()).map(|i| idle.swap_remove(i))
        };
        idle.extend(self.0.take());
        drop(idle);
        drop(surplus); // unmaps its cache: not under the lock
    }
}

unsafe extern "C" fn not_yet(_: *mut Cpu, _: u64) -> u64 {
    unreachable!("the stubs are written before anything runs")
}

impl Jit {
    pub fn new() -> Jit {
        // Sparse: only what is translated uses memory. The main thread of a large game fills 64 MiB
        // within minutes, and a full cache means translating everything again mid-frame.
        Self::new_with_cache(256 << 20)
    }

    /// A JIT with a code cache of `capacity` bytes (tests use small caches to exercise flushing).
    pub fn new_with_cache(capacity: usize) -> Jit {
        let mut jit = Jit {
            cache: CodeCache::new(capacity).expect("code cache"),
            blocks: PcMap::default(),
            pending: PcMap::default(),
            chained: 0,
            ibtc: empty_ibtc(),
            returns: Box::new(NO_RETURNS),
            lzcnt: std::arch::is_x86_feature_detected!("lzcnt"),
            sse41: std::arch::is_x86_feature_detected!("sse4.2"),
            fma: std::arch::is_x86_feature_detected!("fma"),
            avx2: std::arch::is_x86_feature_detected!("avx2"),
            translated: 0,
            epoch: Box::new(CODE_EPOCH.load(std::sync::atomic::Ordering::SeqCst)),
            host_stub: 0,
            second_stub: 0,
            lookup_stub: 0,
            leave_stub: 0,
            step_stub: 0,
            enter: not_yet,
            last_end: 0,
        };
        jit.emit_stubs();
        jit
    }

    fn gen(&self, stop: Option<u64>) -> Gen {
        Gen {
            exits: Vec::new(),
            shared: Vec::new(),
            cold: Vec::new(),
            fpcr_ok: false,
            fwd: None,
            skip: 0,
            c: Code::new(),
            lzcnt: self.lzcnt,
            ibtc: self.ibtc.as_ptr() as u64,
            sse41: self.sse41,
            fma: self.fma,
            avx2: self.avx2,
            pending: None,
            stop,
        }
    }

    fn emit_stubs(&mut self) {
        let mut g = self.gen(None);
        for r in [3, 5, 12, 13, 14, 15] { g.c.push_r64(R64(r)); }
        g.c.sub_ri(R64(4), 8); // aligned for calls
        g.c.lea_r64(R64::RBX, Mem::base_disp(R64::RDI, BIAS));
        g.read_pins();
        g.c.jmp_r64(R64::RSI);
        let enter = self.install(g, None).1;
        // SAFETY: the code just written takes and returns what `Enter` says.
        self.enter = unsafe { std::mem::transmute::<*mut u8, Enter>(enter) };
        let mut g = self.gen(None);
        g.write_pins();
        g.c.mov_mr(cpu_mem(off_pc()), R64::RAX);
        g.leave();
        self.leave_stub = self.install(g, None).1 as u64;
        self.emit_step_stub();
        let mut g = self.gen(None);
        let miss = g.c.new_label();
        g.c.cmp_rm(R64(RAX), Mem::base_disp(R64(RDX), 16));
        g.c.jcc_label(X::NE, miss);
        g.c.jmp_m64(Mem::base_disp(R64(RDX), 24));
        g.c.bind_label(miss);
        g.epilogue_with_rax();
        self.second_stub = self.install(g, None).1 as u64;
        let mut g = self.gen(None);
        g.indirect_exit();
        self.lookup_stub = self.install(g, None).1 as u64;
        self.emit_host_stub();
    }

    fn emit_step_stub(&mut self) {
        let mut g = self.gen(None);
        let exit = g.c.new_label();
        g.c.mov_mr(cpu_mem(off_pc()), R64::RAX);
        g.write_pins();
        g.c.lea_r64(R64::RDI, cpu_mem(0));
        g.c.movabs_r64(R64::RAX, jit_step as *const () as usize as i64);
        g.c.sub_ri(R64(4), 8);
        g.c.call_r64(R64::RAX);
        g.c.add_ri(R64(4), 8);
        g.c.test_rr(R32(RAX), R32(RAX));
        g.c.jcc_label(X::NE, exit);
        g.read_pins();
        g.c.ret();
        g.c.bind_label(exit);
        g.c.add_ri(R64(4), 8); // the block that called
        g.c.mov_rm(R64::RAX, cpu_mem(off_pc()));
        g.leave();
        self.step_stub = self.install(g, None).1 as u64;
    }

    /// Code that calls the host function whose address is in RAX and goes on in the guest where it
    /// returns to, without passing through the dispatcher.
    fn emit_host_stub(&mut self) {
        let mut g = self.gen(None);
        g.c.mov_mr(cpu_mem(off_pc()), R64::RAX);
        g.write_pins();
        g.c.lea_r64(R64::RDI, cpu_mem(0));
        g.c.movabs_r64(R64::RSI, &*self.epoch as *const u64 as i64);
        g.c.movabs_r64(R64::RAX, jit_host_call as *const () as usize as i64);
        g.c.call_r64(R64::RAX);
        g.c.test_rr(R32(RAX), R32(RAX));
        g.c.mov_rm(R64::RAX, cpu_mem(off_pc()));
        let exit = g.c.new_label();
        g.c.jcc_label(X::NE, exit);
        g.read_pins();
        g.return_exit();
        g.c.bind_label(exit);
        g.leave();
        self.host_stub = self.install(g, None).1 as u64;
    }

    /// Copy finished code into the cache: its writable and its executable address. What starts at
    /// `split` seldom runs and goes elsewhere, so that the instruction cache holds more of the rest.
    fn install(&mut self, mut g: Gen, split: Option<usize>) -> (*mut u8, *mut u8) {
        let split = split.unwrap_or(g.c.len());
        let a = self.cache.alloc(split, 16).expect("code cache full");
        let far = self.cache.alloc_high(g.c.len() - split).expect("code cache full");
        g.c.link_split(split, far.rx as i64 - (a.rx as i64 + split as i64));
        let (near, rest) = g.c.as_slice().split_at(split);
        unsafe {
            std::ptr::copy_nonoverlapping(near.as_ptr(), a.rw, near.len());
            std::ptr::copy_nonoverlapping(rest.as_ptr(), far.rw, rest.len());
            for &(at, to) in &g.shared {
                let stub = match to {
                    Shared::Second => self.second_stub,
                    Shared::Lookup => self.lookup_stub,
                    Shared::Leave => self.leave_stub,
                    Shared::Step => self.step_stub,
                };
                assert!(at + 4 <= split || at >= split);
                let (rw, rx) = if at < split { (a.rw.add(at), a.rx.add(at)) } else { (far.rw.add(at - split), far.rx.add(at - split)) };
                Self::patch(Site { rw, rx }, stub);
            }
        }
        self.cache.flush();
        (a.rw, a.rx)
    }

    /// `pc` is a host function the guest calls: from now on translated code calls it directly.
    pub fn note_host(&mut self, pc: u64) {
        if CODE_EPOCH.load(std::sync::atomic::Ordering::SeqCst) != *self.epoch {
            return; // the next block() drops everything first
        }
        // Guest code may be mapped here once the host library is gone.
        note_translated(pc, pc + 1);
        self.remember(pc, self.host_stub);
    }

    /// Put (guest pc, host entry) first in its set, moving the entry that was first to second place.
    fn remember(&mut self, pc: u64, to: u64) {
        let set = &mut self.ibtc[((pc >> 2) as usize) & (IBTC_SETS - 1)];
        *set = IbtcSet([pc, to, set.0[0], set.0[1]]);
    }

    /// Drop every translation (code mappings changed, or the code cache is nearly full).
    fn flush_all(&mut self) {
        let _hold = crate::hold::Hold::new();
        FLUSHES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.cache.reset();
        self.blocks.clear();
        self.pending.clear();
        // In place: translated code holds this table's address.
        self.ibtc.fill(IbtcSet([0; 4]));
        self.ibtc[0] = IbtcSet([1, 0, 1, 0]);
        *self.returns = NO_RETURNS;
        self.chained = 0;
        self.emit_stubs();
    }

    /// Translate (or fetch) the block starting at `pc`. `stop`, if given, ends translation when
    /// reached (used by tests that run an exact instruction range).
    pub fn block(&mut self, pc: u64, stop: Option<u64>) -> u64 {
        // NOTE: a cached block is never split, so `stop` must be a block boundary the guest
        // actually reaches (true for the test harness: stop = end of the code under test).
        let epoch = CODE_EPOCH.load(std::sync::atomic::Ordering::SeqCst);
        if epoch != *self.epoch {
            *self.epoch = epoch;
            self.flush_all();
        } else if self.cache.remaining() < (4usize << 20).min(self.cache.capacity() / 8) {
            self.flush_all(); // retranslate on demand instead of dying with "code cache full"
        }
        let set = self.ibtc[((pc >> 2) as usize) & (IBTC_SETS - 1)].0;
        for [key, to] in [[set[0], set[1]], [set[2], set[3]]] {
            // Not the host stub: this address is guest code now.
            if key == pc && to != self.host_stub {
                return to;
            }
        }
        if let Some(&f) = self.blocks.get(&pc) {
            // Another block took this one's slot; take it back, or every later indirect branch
            // here would leave translated code.
            self.remember(pc, f);
            return f;
        }
        let _hold = crate::hold::Hold::new();
        let (f, truncated, sites) = self.translate_block(pc, stop);
        note_translated(pc, self.last_end);
        if !truncated {
            self.blocks.insert(pc, f);
            self.remember(pc, f);
            // Chain: everyone already waiting for this block jumps straight in.
            if let Some(list) = self.pending.remove(&pc) {
                for site in list {
                    Self::patch(site, f);
                    self.chained += 1;
                }
            }
            for (site, target) in sites {
                if let Some(t) = self.blocks.get(&target) {
                    Self::patch(site, *t);
                    self.chained += 1;
                } else {
                    self.pending.entry(target).or_default().push(site);
                }
            }
        }
        f
    }

    /// Make `site` jump to `target`.
    fn patch(site: Site, target: u64) {
        let rel = target as i64 - (site.rx as i64 + 4);
        assert!(rel >= i32::MIN as i64 && rel <= i32::MAX as i64, "code cache too large for rel32");
        unsafe { std::ptr::copy_nonoverlapping((rel as i32).to_le_bytes().as_ptr(), site.rw, 4) };
    }

    fn translate_block(&mut self, start: u64, stop: Option<u64>) -> (u64, bool, Vec<(Site, u64)>) {
        let mut g = self.gen(stop);
        let mut pc = start;
        let mut ended = false;
        let mut truncated = false;
        for _ in 0..MAX_BLOCK_INSNS {
            if Some(pc) == stop {
                truncated = true;
                break;
            }
            let word = unsafe { std::ptr::read_unaligned(pc as *const u32) };
            let insn = decode(word);
            let direct = match insn {
                Insn::BranchCond { cond, .. } | Insn::CondSelect { cond, .. } | Insn::CondCompare { cond, .. } | Insn::FpSelect { cond, .. } =>
                    g.pending.is_some_and(|k| k.cond(cond).is_some()),
                _ => false,
            };
            if !direct {
                g.settle_flags(pc, pc >> 12);
            }
            match g.translate(&insn, pc) {
                Some(term) => {
                    if term {
                        ended = true;
                        break;
                    }
                }
                None => {
                    if matches!(insn, Insn::MsrReg { .. }) {
                        g.fpcr_ok = false;
                    }
                    g.fallback(pc);
                    // An instruction that may redirect control ends the block after running.
                    if matches!(insn, Insn::Eret | Insn::Undefined(_)) {
                        g.c.mov_rm(R64::RAX, cpu_mem(off_pc()));
                        g.epilogue_with_rax();
                        ended = true;
                        break;
                    }
                }
            }
            pc += 4 * (1 + std::mem::take(&mut g.skip));
        }
        if !ended {
            g.settle_flags(pc, (pc - 4) >> 12);
            g.goto(pc);
        }
        self.last_end = pc + 4;
        let split = g.c.len();
        g.emit_cold();
        let exits = std::mem::take(&mut g.exits);
        let (rw, rx) = self.install(g, Some(split));
        self.translated += 1;
        TRANSLATIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let sites = exits.iter().map(|e| (unsafe { Site { rw: rw.add(e.at), rx: rx.add(e.at) } }, e.target)).collect();
        (rx as u64, truncated, sites)
    }

    /// Run guest code until `cpu.pc == stop_pc` (exclusive) or the thread exits.
    pub fn run_until(&mut self, cpu: &mut Cpu, stop_pc: u64) -> Result<(), Fault> {
        while cpu.pc != stop_pc && cpu.exit.is_none() {
            let f = self.block(cpu.pc, Some(stop_pc));
            self.lend_returns(cpu);
            let next = unsafe { (self.enter)(cpu, f) };
            cpu.pc = next;
            if cpu.flush_jit {
                cpu.flush_jit = false;
                self.flush_all();
            }
            if let Some(fault) = FAULT.with(|c| c.borrow_mut().take()) {
                return Err(fault);
            }
        }
        fold_mxcsr(cpu);
        Ok(())
    }

    /// Make `cpu` use this JIT's return stack; it may have run elsewhere before.
    fn lend_returns(&self, cpu: &mut Cpu) {
        let ring = &*self.returns as *const Returns as u64;
        if cpu.returns & !255 != ring {
            cpu.returns = ring;
        }
    }

    /// Execute exactly one translated block at `cpu.pc` and return. For use by dispatchers.
    pub fn step_block(&mut self, cpu: &mut Cpu) -> Result<(), Fault> {
        LAST_CPU.with(|c| c.set(cpu as *const Cpu));
        let f = self.block(cpu.pc, None);
        self.lend_returns(cpu);
        let next = unsafe { (self.enter)(cpu, f) };
        cpu.pc = next;
        if cpu.flush_jit {
            cpu.flush_jit = false;
            self.flush_all();
        }
        match FAULT.with(|c| c.borrow_mut().take()) {
            Some(fault) => Err(fault),
            None => Ok(()),
        }
    }
}

// The code cache and block table are only touched through &mut self.
unsafe impl Send for Jit {}

/// Record the CPU currently executing on this thread (crash diagnostics).
pub fn set_last_cpu(cpu: *const Cpu) {
    LAST_CPU.with(|c| c.set(cpu));
}

/// The CPU last run through the JIT on this thread (for crash reporters; may be dangling).
pub fn last_cpu() -> *const Cpu {
    LAST_CPU.with(|c| c.get())
}

impl Default for Jit {
    fn default() -> Self {
        Self::new()
    }
}
