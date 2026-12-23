//! JNI `...V` (va_list) calls from translated AArch64 code.
//!
//! Guest code calls the host `JNIEnv` function table directly. Calls with fixed arguments and the
//! `...A` (jvalue array) calls work because AAPCS64 and SysV pass them the same way. The `...V`
//! variants take a `va_list`, whose layout differs completely: AAPCS64 passes a pointer to a
//! 32-byte struct `{stack, gr_top, vr_top, gr_offs, vr_offs}`, SysV a pointer to
//! `{gp_offset, fp_offset, overflow_arg_area, reg_save_area}`. ART reading the former as the latter
//! dereferences garbage. (YouTube's libcronet / libgoogle3 build their JNI helpers on `...V`.)
//!
//! Fix: intercept guest->host calls whose target is a `...V` table entry, read the arguments out
//! of the AAPCS64 `va_list` according to the method's signature (recorded at `GetMethodID` /
//! `GetStaticMethodID`), build a `jvalue[]` and call the host's `...A` entry (the next slot).

use std::collections::HashMap;
use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use tachyon_core::Cpu;

/// How a table entry is intercepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// `GetMethodID` / `GetStaticMethodID`: run it, remember `mid -> signature`.
    GetMethod,
    /// `Call<T>MethodV(env, obj, mid, va)` / `NewObjectV(env, clazz, mid, va)` /
    /// `CallStatic<T>MethodV(env, clazz, mid, va)`: mid in x2, va_list in x3.
    V3,
    /// `CallNonvirtual<T>MethodV(env, obj, clazz, mid, va)`: mid in x3, va_list in x4.
    V4,
    /// Opt-in tracing (`ALR_JNI_TRACE=1`): run the call unchanged and log it.
    /// 0 = FindClass, 1 = RegisterNatives.
    Trace(u8),
}

static LEARNED: AtomicBool = AtomicBool::new(false);
/// The intercepted entries by address. Every call from guest to host asks here, and nearly all are
/// about functions of other libraries, so the span of addresses is looked at first.
struct Entries { low: u64, span: u64, kinds: Vec<(u64, Kind)> }

impl Entries {
    fn new(mut kinds: Vec<(u64, Kind)>) -> Entries {
        kinds.sort_by_key(|e| e.0);
        kinds.dedup_by_key(|e| e.0);
        let (low, high) = (kinds.first().map_or(0, |e| e.0), kinds.last().map_or(0, |e| e.0));
        Entries { low, span: high - low, kinds }
    }

    #[inline]
    fn get(&self, pc: u64) -> Option<Kind> {
        if pc.wrapping_sub(self.low) > self.span {
            return None;
        }
        self.kinds.binary_search_by_key(&pc, |e| e.0).ok().map(|i| self.kinds[i].1)
    }
}

static ENTRIES: OnceLock<Entries> = OnceLock::new();
static SIGS: Mutex<Option<HashMap<u64, String>>> = Mutex::new(None);

// JNI function table indices (JNI specification order).
const GET_METHOD_ID: usize = 33;
const GET_STATIC_METHOD_ID: usize = 113;
const NEW_OBJECT_V: usize = 29;
const CALL_METHOD: [usize; 10] = [34, 37, 40, 43, 46, 49, 52, 55, 58, 61]; // Object..Void
const CALL_NONVIRTUAL: [usize; 10] = [64, 67, 70, 73, 76, 79, 82, 85, 88, 91];
const CALL_STATIC: [usize; 10] = [114, 117, 120, 123, 126, 129, 132, 135, 138, 141];

/// Learn the host JNI function table once, from the first thing the host hands the guest:
/// the `JavaVM*` passed to `JNI_OnLoad`, or the `JNIEnv*` passed to a native method.
pub fn learn(is_jni_on_load: bool, arg0: u64) {
    if arg0 == 0 || LEARNED.load(Ordering::Acquire) {
        return;
    }
    let env = unsafe {
        if is_jni_on_load {
            // JNIInvokeInterface: reserved0..2, DestroyJavaVM, AttachCurrentThread, DetachCurrentThread,
            // GetEnv (index 6).
            let funcs = *(arg0 as *const *const u64);
            let get_env: extern "C" fn(*mut c_void, *mut *mut c_void, i32) -> i32 =
                std::mem::transmute(*funcs.add(6));
            let mut env: *mut c_void = std::ptr::null_mut();
            if get_env(arg0 as *mut c_void, &mut env, 0x0001_0006) != 0 || env.is_null() {
                return;
            }
            env as u64
        } else {
            arg0
        }
    };
    if LEARNED.swap(true, Ordering::AcqRel) {
        return;
    }
    let table = unsafe { *(env as *const *const u64) };
    let at = |i: usize| unsafe { *table.add(i) };
    let mut m: HashMap<u64, Kind> = HashMap::new();
    m.insert(at(GET_METHOD_ID), Kind::GetMethod);
    m.insert(at(GET_STATIC_METHOD_ID), Kind::GetMethod);
    m.insert(at(NEW_OBJECT_V), Kind::V3);
    for i in CALL_METHOD.iter().chain(CALL_STATIC.iter()) {
        m.insert(at(i + 1), Kind::V3);
    }
    for i in CALL_NONVIRTUAL {
        m.insert(at(i + 1), Kind::V4);
    }
    if std::env::var_os("ALR_JNI_TRACE").is_some() {
        m.insert(at(6), Kind::Trace(0));
        m.insert(at(215), Kind::Trace(1));
    }
    let n = m.len();
    register_pairs(table);
    let _ = ENTRIES.set(Entries::new(m.into_iter().collect()));
    tachyon_core::machine::set_host_call_hook(hook);
    crate::trace(&format!("[jni-va] intercepting {n} JNI table entries (table {table:p})"));
}

/// An AAPCS64 `va_list`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VaList {
    pub stack: u64,
    pub gr_top: u64,
    pub vr_top: u64,
    pub gr_offs: i32,
    pub vr_offs: i32,
}

impl VaList {
    /// `va_arg(ap, <8-byte integer or pointer>)`.
    pub(crate) unsafe fn next_gp(&mut self) -> u64 {
        if self.gr_offs < 0 {
            let new = self.gr_offs + 8;
            let addr = self.gr_top.wrapping_add((self.gr_offs as i64) as u64);
            self.gr_offs = new;
            if new <= 0 {
                return std::ptr::read(addr as *const u64);
            }
        }
        let addr = self.stack;
        self.stack += 8;
        std::ptr::read(addr as *const u64)
    }

    /// `va_arg(ap, double)`.
    pub(crate) unsafe fn next_fp(&mut self) -> u64 {
        if self.vr_offs < 0 {
            let new = self.vr_offs + 16;
            let addr = self.vr_top.wrapping_add((self.vr_offs as i64) as u64);
            self.vr_offs = new;
            if new <= 0 {
                return std::ptr::read(addr as *const u64);
            }
        }
        let addr = self.stack;
        self.stack += 8;
        std::ptr::read(addr as *const u64)
    }

    /// `va_arg(ap, long double)`: a full 16-byte vector register slot, or 16 aligned stack bytes.
    pub(crate) unsafe fn next_q(&mut self) -> u128 {
        if self.vr_offs < 0 {
            let new = self.vr_offs + 16;
            let addr = self.vr_top.wrapping_add((self.vr_offs as i64) as u64);
            self.vr_offs = new;
            if new <= 0 {
                return std::ptr::read_unaligned(addr as *const u128);
            }
        }
        let addr = (self.stack + 15) & !15;
        self.stack = addr + 16;
        std::ptr::read_unaligned(addr as *const u128)
    }
}

/// Parameter type characters of a method signature `(...)R`.
fn params(sig: &str) -> Vec<u8> {
    let b = sig.as_bytes();
    let mut out = Vec::new();
    let mut i = 1; // after '('
    while i < b.len() && b[i] != b')' {
        match b[i] {
            b'L' => {
                out.push(b'L');
                while i < b.len() && b[i] != b';' {
                    i += 1;
                }
            }
            b'[' => {
                out.push(b'L');
                while i < b.len() && b[i] == b'[' {
                    i += 1;
                }
                if i < b.len() && b[i] == b'L' {
                    while i < b.len() && b[i] != b';' {
                        i += 1;
                    }
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    out
}

/// Read the arguments described by `sig` out of an AAPCS64 `va_list` as a `jvalue[]`.
///
/// # Safety
/// `va` must point to a valid AAPCS64 `va_list` whose register save areas and stack are readable.
pub unsafe fn va_to_jvalues(sig: &str, va: *const VaList) -> Vec<u64> {
    let mut ap = *va; // work on a copy: the caller still owns the original
    let mut out = Vec::new();
    for c in params(sig) {
        out.push(match c {
            // Integer types promote to int: read the low 32 bits of the slot.
            b'Z' | b'B' | b'C' | b'S' | b'I' => ap.next_gp() & 0xFFFF_FFFF,
            b'J' | b'L' => ap.next_gp(),
            // float promotes to double in varargs.
            b'F' => (f64::from_bits(ap.next_fp()) as f32).to_bits() as u64,
            b'D' => ap.next_fp(),
            _ => ap.next_gp(),
        });
    }
    out
}

fn sig_of(mid: u64) -> Option<String> {
    let _hold = tachyon_core::hold::Hold::new();
    SIGS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&mid).cloned()
}

fn hook(cpu: &mut Cpu) -> bool {
    let Some(entries) = ENTRIES.get() else { return false };
    let Some(kind) = entries.get(cpu.pc) else { return false };
    let f = cpu.pc;
    let gp = [cpu.x[0], cpu.x[1], cpu.x[2], cpu.x[3], cpu.x[4], cpu.x[5]];
    let mut xmm = [[0u64; 2]; 8];
    for i in 0..8 {
        xmm[i] = [cpu.v[i] as u64, (cpu.v[i] >> 64) as u64];
    }
    let stack = [0u64; 8];
    match kind {
        Kind::GetMethod => {
            let (rax, x0) = unsafe { tachyon_core::hostcall::host_call(f, &gp, &xmm, &stack) };
            if rax != 0 && cpu.x[3] != 0 {
                let sig = unsafe { CStr::from_ptr(cpu.x[3] as *const std::ffi::c_char) }
                    .to_string_lossy()
                    .into_owned();
                let _hold = tachyon_core::hold::Hold::new();
                SIGS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(rax, sig);
            }
            cpu.x[0] = rax;
            cpu.v[0] = (x0[0] as u128) | ((x0[1] as u128) << 64);
        }
        Kind::Trace(which) => {
            let (rax, x0) = unsafe { tachyon_core::hostcall::host_call(f, &gp, &xmm, &stack) };
            let text = |p: u64| unsafe {
                if p == 0 { String::from("<null>") } else {
                    CStr::from_ptr(p as *const std::ffi::c_char).to_string_lossy().into_owned() }
            };
            if which == 0 {
                crate::trace(&format!("[jni] FindClass({}) -> {rax:#x}", text(cpu.x[1])));
            } else {
                let (methods, n) = (cpu.x[2], cpu.x[3] as i32);
                let mut names = Vec::new();
                for i in 0..n.clamp(0, 512) as u64 {
                    // JNINativeMethod { const char* name; const char* signature; void* fnPtr; }
                    let name = unsafe { *((methods + i * 24) as *const u64) };
                    let fnp = unsafe { *((methods + i * 24 + 16) as *const u64) };
                    names.push(format!("{}@{}", text(name), crate::diag::describe(fnp)));
                }
                crate::trace(&format!("[jni] RegisterNatives(clazz={:#x}, n={n}) -> {} {:?}", cpu.x[1], rax as i32, names));
            }
            cpu.x[0] = rax;
            cpu.v[0] = (x0[0] as u128) | ((x0[1] as u128) << 64);
        }
        Kind::V3 | Kind::V4 => {
            let (mid_reg, va_reg) = if kind == Kind::V3 { (2, 3) } else { (3, 4) };
            let (mid, va) = (cpu.x[mid_reg], cpu.x[va_reg]);
            let Some(sig) = sig_of(mid) else {
                crate::trace(&format!("[jni-va] unknown method id {mid:#x}: cannot translate va_list call"));
                cpu.x[0] = 0;
                cpu.pc = cpu.x[30];
                return true;
            };
            let jvalues = unsafe { va_to_jvalues(&sig, va as *const VaList) };
            // The `...A` variant is the next table slot after the `...V` one: same leading
            // arguments, `jvalue*` in place of the va_list. Slot address = table[index+1]; the
            // table is contiguous, so find it from this entry's own position.
            let a_fn = unsafe { a_variant_of(f) };
            let mut gp2 = gp;
            gp2[va_reg] = jvalues.as_ptr() as u64;
            let (rax, x0) = unsafe { tachyon_core::hostcall::host_call(a_fn, &gp2, &xmm, &stack) };
            cpu.x[0] = rax;
            cpu.v[0] = (x0[0] as u128) | ((x0[1] as u128) << 64);
        }
    }
    cpu.pc = cpu.x[30];
    true
}

static A_OF: OnceLock<HashMap<u64, u64>> = OnceLock::new();

/// Host address of the `...A` entry that follows the `...V` entry `v` in the table.
unsafe fn a_variant_of(v: u64) -> u64 {
    *A_OF.get().and_then(|m| m.get(&v)).unwrap_or(&v)
}

/// Record the V -> A pairing; called from `learn` once the table is known.
pub(crate) fn register_pairs(table: *const u64) {
    let mut m = HashMap::new();
    let at = |i: usize| unsafe { *table.add(i) };
    m.insert(at(NEW_OBJECT_V), at(NEW_OBJECT_V + 1));
    for i in CALL_METHOD.iter().chain(CALL_STATIC.iter()).chain(CALL_NONVIRTUAL.iter()) {
        m.insert(at(i + 1), at(i + 2));
    }
    let _ = A_OF.set(m);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a va_list whose register areas live in `gr`/`vr`, with `used_gp`/`used_fp` registers
    /// already consumed by named arguments, followed by `stack` words.
    fn make(gr: &[u64; 8], vr: &[[u64; 2]; 8], used_gp: usize, used_fp: usize, stack: &[u64]) -> VaList {
        VaList {
            stack: stack.as_ptr() as u64,
            gr_top: gr.as_ptr() as u64 + 64,
            vr_top: vr.as_ptr() as u64 + 128,
            gr_offs: -64 + 8 * used_gp as i32,
            vr_offs: -128 + 16 * used_fp as i32,
        }
    }

    #[test]
    fn entries_are_found_and_nothing_else_is() {
        let e = Entries::new(vec![(900, Kind::V4), (100, Kind::V3), (500, Kind::GetMethod)]);
        assert!(matches!((e.get(100), e.get(500), e.get(900)), (Some(Kind::V3), Some(Kind::GetMethod), Some(Kind::V4))));
        for pc in [0, 99, 101, 499, 901, u64::MAX] { assert!(e.get(pc).is_none(), "{pc}"); }
        assert!(Entries::new(vec![]).get(5).is_none());
    }

    #[test]
    fn signature_params() {
        assert_eq!(params("()V"), b"");
        assert_eq!(params("(IJLjava/lang/String;[I[[Ljava/lang/Object;Z)V"), b"IJLLLZ");
        assert_eq!(params("(FD)D"), b"FD");
    }

    #[test]
    fn ints_longs_and_pointers_from_registers() {
        let gr = [0, 0, 0, 7, 0x1_0000_0002, 0xdead_beef_0000, 0, 0]; // x3.. hold the variadic args
        let vr = [[0u64; 2]; 8];
        let va = make(&gr, &vr, 3, 0, &[]);
        let j = unsafe { va_to_jvalues("(IJL)V", &va) };
        // I: low 32 bits of the slot (the upper half is garbage by the ABI), J: full 8 bytes.
        assert_eq!(j, vec![7, 0x1_0000_0002, 0xdead_beef_0000]);
        let j = unsafe { va_to_jvalues("(I)V", &make(&[0, 0, 0, 0xAAAA_0000_0000_0009, 0, 0, 0, 0], &vr, 3, 0, &[])) };
        assert_eq!(j, vec![9]);
    }

    #[test]
    fn floats_and_doubles_come_from_vector_registers() {
        let gr = [0u64; 8];
        let mut vr = [[0u64; 2]; 8];
        vr[0][0] = 2.5f64.to_bits(); // a float argument arrives promoted to double
        vr[1][0] = (-1.25f64).to_bits();
        let va = make(&gr, &vr, 3, 0, &[]);
        let j = unsafe { va_to_jvalues("(FD)V", &va) };
        assert_eq!(j[0], 2.5f32.to_bits() as u64);
        assert_eq!(f64::from_bits(j[1]), -1.25);
    }

    #[test]
    fn spills_to_the_stack_when_registers_run_out() {
        // Only x7 is left (used_gp = 7); the second and third integer arguments come from the stack.
        let gr = [0, 0, 0, 0, 0, 0, 0, 100];
        let vr = [[0u64; 2]; 8];
        let stack = [200u64, 300];
        let va = make(&gr, &vr, 7, 0, &stack);
        assert_eq!(unsafe { va_to_jvalues("(JJJ)V", &va) }, vec![100, 200, 300]);
        // Doubles after the eighth vector register also spill.
        let mut vr = [[0u64; 2]; 8];
        for i in 0..8 {
            vr[i][0] = (i as f64).to_bits();
        }
        let stack = [9.0f64.to_bits()];
        let va = make(&[0; 8], &vr, 3, 0, &stack);
        let j = unsafe { va_to_jvalues("(DDDDDDDDD)V", &va) };
        assert_eq!(j.iter().map(|b| f64::from_bits(*b)).collect::<Vec<_>>(), vec![0., 1., 2., 3., 4., 5., 6., 7., 9.]);
    }

    #[test]
    fn the_original_va_list_is_not_consumed() {
        let gr = [0, 0, 0, 1, 2, 3, 0, 0];
        let vr = [[0u64; 2]; 8];
        let va = make(&gr, &vr, 3, 0, &[]);
        let a = unsafe { va_to_jvalues("(JJJ)V", &va) };
        let b = unsafe { va_to_jvalues("(JJJ)V", &va) };
        assert_eq!(a, b);
        assert_eq!(va.gr_offs, -40);
    }
}
