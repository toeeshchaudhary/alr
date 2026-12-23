//! Tests for `overrides_cb`: guest code (assembled with llvm-mc) calls the
//! override wrappers through `tachyon_core::Machine`, which in turn calls
//! guest callbacks through the cached x86-64 thunks.

use std::ffi::{c_int, c_void, CString};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use tachyon_bridge as bridge;
use tachyon_bridge::loader::Loader;
use tachyon_bridge::namespace::Namespace;
use tachyon_core::Machine;

use tachyon::overrides_cb;

// ---------------------------------------------------------------------------
// Serialization + test loader
// ---------------------------------------------------------------------------

static SERIAL: Mutex<()> = Mutex::new(());

struct RangeLoader {
    ranges: Mutex<Vec<(u64, u64)>>,
}

impl RangeLoader {
    fn add_range(&self, lo: u64, hi: u64) {
        self.ranges
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((lo, hi));
    }
}

impl Loader for RangeLoader {
    fn load(&self, _path: &str, _flag: c_int, _ns: *mut Namespace) -> Result<*mut c_void, String> {
        Err("test loader".into())
    }
    fn unload(&self, _handle: *mut c_void) -> Result<(), String> {
        Ok(())
    }
    fn resolve(&self, _handle: *mut c_void, _name: &str) -> Option<u64> {
        None
    }
    fn contains_address(&self, addr: u64) -> bool {
        let g = self.ranges.lock().unwrap_or_else(|e| e.into_inner());
        g.iter().any(|&(a, b)| addr >= a && addr < b)
    }
}

static LOADER: OnceLock<Arc<RangeLoader>> = OnceLock::new();

fn test_loader() -> &'static Arc<RangeLoader> {
    LOADER.get_or_init(|| {
        let l = Arc::new(RangeLoader {
            ranges: Mutex::new(Vec::new()),
        });
        bridge::set_loader_arc(l.clone());
        l
    })
}

// ---------------------------------------------------------------------------
// Scratch dir + llvm-mc assembly
// ---------------------------------------------------------------------------

fn scratch_dir(tag: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let root = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target"))
        .join(format!("tachyon-nb-cb-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&root);
    let d = root.join(format!("{}-{}", tag, N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::create_dir_all(&d);
    d
}

fn assemble(text: &str) -> Vec<u32> {
    let dir = scratch_dir("asm");
    let s = dir.join("in.s");
    let o = dir.join("out.o");
    let b = dir.join("out.bin");
    std::fs::write(&s, text).unwrap();
    let st = Command::new("llvm-mc")
        .args(["--triple=aarch64", "-mattr=+all", "-filetype=obj", "-o"])
        .arg(&o)
        .arg(&s)
        .status()
        .expect("llvm-mc not found");
    assert!(st.success(), "llvm-mc failed on:\n{text}");
    let st = Command::new("llvm-objcopy")
        .args(["-O", "binary", "--only-section=.text"])
        .arg(&o)
        .arg(&b)
        .status()
        .expect("llvm-objcopy not found");
    assert!(st.success(), "llvm-objcopy failed");
    let bytes = std::fs::read(&b).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(bytes.len() % 4, 0);
    bytes
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

struct Code {
    words: Vec<u32>,
    base: u64,
}

impl Code {
    fn new(text: &str) -> Code {
        let words = assemble(text);
        let base = words.as_ptr() as u64;
        test_loader().add_range(base, base + (words.len() * 4) as u64);
        Code { words, base }
    }
    fn hi(&self) -> u64 {
        self.base + (self.words.len() * 4) as u64
    }
}

fn call_code(code: &Code, x: [u64; 8], stack: &[u64]) -> Result<tachyon_core::CallResult, tachyon_core::Fault> {
    let lo = code.base;
    let hi = code.hi();
    let mut m = Machine::new(move |a| a >= lo && a < hi);
    m.call(lo, x, [0; 8], stack)
}

fn mov_imm_lines(reg: &str, val: u64) -> String {
    let mut out = String::new();
    out.push_str(&format!("    movz {reg}, #{}\n", val & 0xffff));
    for shift in [16u32, 32, 48] {
        let part = ((val >> shift) & 0xffff) as u64;
        if part != 0 {
            out.push_str(&format!("    movk {reg}, #{part}, lsl #{shift}\n"));
        }
    }
    out
}

fn wrapper(name: &str) -> u64 {
    overrides_cb::lookup(name).unwrap_or_else(|| panic!("no override for {name}"))
}

fn host_join(tid: u64) {
    extern "C" {
        fn pthread_join(thread: u64, retval: *mut *mut c_void) -> c_int;
    }
    let r = unsafe { pthread_join(tid, std::ptr::null_mut()) };
    assert_eq!(r, 0, "pthread_join failed");
}

// ---------------------------------------------------------------------------
// qsort / qsort_r / bsearch / lsearch
// ---------------------------------------------------------------------------

#[test]
fn qsort_calls_guest_comparator() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let code = Code::new(
        r#"
        .text
        .globl _start
_start:
        adr x3, cmp
        br x7
cmp:
        ldr x2, [x0]
        ldr x3, [x1]
        cmp x2, x3
        cset w4, gt
        cset w5, lt
        sub w0, w4, w5
        ret
"#,
    );
    let mut arr: [i64; 5] = [5, -2, 9, 0, 7];
    let mut x = [0u64; 8];
    x[0] = arr.as_mut_ptr() as u64;
    x[1] = arr.len() as u64;
    x[2] = 8;
    x[7] = wrapper("qsort");
    let r = call_code(&code, x, &[]).unwrap();
    let _ = r;
    assert_eq!(arr, [-2, 0, 5, 7, 9]);
}

#[test]
fn qsort_r_forwards_context_to_guest_comparator() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let code = Code::new(
        r#"
        .text
        .globl _start
_start:
        adr x3, cmp
        br x7
cmp:
        ldr x2, [x2]
        ldr x3, [x0]
        ldr x4, [x1]
        mul x3, x3, x2
        mul x4, x4, x2
        cmp x3, x4
        cset w4, gt
        cset w5, lt
        sub w0, w4, w5
        ret
"#,
    );
    // Context -1 reverses the comparison => descending order.
    let mut sign: i64 = -1;
    let mut arr: [i64; 5] = [5, -2, 9, 0, 7];
    let mut x = [0u64; 8];
    x[0] = arr.as_mut_ptr() as u64;
    x[1] = arr.len() as u64;
    x[2] = 8;
    x[4] = &mut sign as *mut i64 as u64;
    x[7] = wrapper("qsort_r");
    call_code(&code, x, &[]).unwrap();
    assert_eq!(arr, [9, 7, 5, 0, -2]);
}

#[test]
fn bsearch_calls_guest_comparator() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let code = Code::new(
        r#"
        .text
        .globl _start
_start:
        adr x4, cmp
        br x7
cmp:
        ldr x2, [x0]
        ldr x3, [x1]
        cmp x2, x3
        cset w4, gt
        cset w5, lt
        sub w0, w4, w5
        ret
"#,
    );
    let arr: [i64; 5] = [1, 3, 5, 7, 9];
    let key: i64 = 7;
    let mut x = [0u64; 8];
    x[0] = &key as *const i64 as u64;
    x[1] = arr.as_ptr() as u64;
    x[2] = arr.len() as u64;
    x[3] = 8;
    x[7] = wrapper("bsearch");
    let r = call_code(&code, x, &[]).unwrap();
    assert_eq!(r.x0, arr.as_ptr().wrapping_add(3) as u64);
}

#[test]
fn lsearch_appends_and_finds_with_guest_comparator() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let code = Code::new(
        r#"
        .text
        .globl _start
_start:
        adr x4, cmp
        br x7
cmp:
        ldr x2, [x0]
        ldr x3, [x1]
        cmp x2, x3
        cset w4, eq
        sub w0, w4, #1
        ret
"#,
    );
    let mut arr: [i64; 8] = [0; 8];
    arr[0] = 11;
    arr[1] = 22;
    let mut n: usize = 2;
    let key: i64 = 33;
    let mut x = [0u64; 8];
    x[0] = &key as *const i64 as u64;
    x[1] = arr.as_mut_ptr() as u64;
    x[2] = &mut n as *mut usize as u64;
    x[3] = 8;
    x[7] = wrapper("lsearch");
    let r = call_code(&code, x, &[]).unwrap();
    assert_eq!(n, 3);
    assert_eq!(arr[2], 33);
    assert_eq!(r.x0, arr.as_mut_ptr().wrapping_add(2) as u64);
}

// ---------------------------------------------------------------------------
// pthread_create / pthread_once / pthread_key_create / cleanup
// ---------------------------------------------------------------------------

#[test]
fn pthread_create_runs_guest_start_routine_on_interpreter() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let code = Code::new(
        r#"
        .text
        .globl _start
_start:
        mov x19, x30
        adr x2, start
        blr x7
        mov x30, x19
        ret
start:
        ldr x1, [x0]
        add x1, x1, #1
        str x1, [x0]
        ret
"#,
    );
    let mut value: u64 = 41;
    let mut tid: u64 = 0;
    let mut x = [0u64; 8];
    x[0] = &mut tid as *mut u64 as u64;
    x[1] = 0;
    x[3] = &mut value as *mut u64 as u64;
    x[7] = wrapper("pthread_create");
    let r = call_code(&code, x, &[]).unwrap();
    assert_eq!(r.x0, 0, "pthread_create failed");
    assert_ne!(tid, 0);
    host_join(tid);
    assert_eq!(value, 42);
}

#[test]
fn pthread_once_runs_guest_init_once() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    static COUNT: AtomicU64 = AtomicU64::new(0);
    COUNT.store(0, Ordering::SeqCst);
    let asm = format!(
        r#"
        .text
        .globl _start
_start:
        mov x19, x30
        adr x1, init
        blr x7
        mov x30, x19
        ret
init:
{count}
        ldr x10, [x9]
        add x10, x10, #1
        str x10, [x9]
        ret
"#,
        count = mov_imm_lines("x9", &COUNT as *const _ as u64)
    );
    let code = Code::new(&asm);
    let mut once: i32 = 0;
    let mut x = [0u64; 8];
    x[0] = &mut once as *mut i32 as u64;
    x[7] = wrapper("pthread_once");
    let r = call_code(&code, x, &[]).unwrap();
    assert_eq!(r.x0, 0);
    assert_eq!(COUNT.load(Ordering::SeqCst), 1);
    // Second call must not run init again.
    let r = call_code(&code, x, &[]).unwrap();
    assert_eq!(r.x0, 0);
    assert_eq!(COUNT.load(Ordering::SeqCst), 1);
}

#[test]
fn pthread_key_create_destructor_runs_through_thunk() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    static COUNT: AtomicU64 = AtomicU64::new(0);
    COUNT.store(0, Ordering::SeqCst);
    let asm = format!(
        r#"
        .text
        .globl _start
_start:
        adr x1, dtor
        br x7
dtor:
{count}
        ldr x10, [x9]
        add x10, x10, #1
        str x10, [x9]
        ret
"#,
        count = mov_imm_lines("x9", &COUNT as *const _ as u64)
    );
    let code = Code::new(&asm);
    let mut key: u32 = 0;
    let mut x = [0u64; 8];
    x[0] = &mut key as *mut u32 as u64;
    x[7] = wrapper("pthread_key_create");
    let r = call_code(&code, x, &[]).unwrap();
    assert_eq!(r.x0, 0);
    // Set a value on a fresh host thread and let thread exit run the destructor.
    extern "C" {
        fn pthread_setspecific(key: u32, value: *const c_void) -> c_int;
    }
    let ptr = 0x1234usize;
    let t = std::thread::spawn(move || {
        let rc = unsafe { pthread_setspecific(key, ptr as *const c_void) };
        assert_eq!(rc, 0);
    });
    t.join().unwrap();
    assert_eq!(COUNT.load(Ordering::SeqCst), 1);
}

#[test]
fn pthread_cleanup_push_pop_executes_guest_routine() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    static COUNT: AtomicU64 = AtomicU64::new(0);
    COUNT.store(0, Ordering::SeqCst);
    let asm = format!(
        r#"
        .text
        .globl _start
_start:
        mov x19, x30
        mov x20, x0
        mov x21, x2
        adr x1, routine
{wpush}
{wpop}
        blr x7
        mov x0, x20
        mov w1, #1
        blr x8
        mov x30, x19
        ret
routine:
{count}
        ldr x10, [x9]
        add x10, x10, #1
        str x10, [x9]
        ret
"#,
        wpush = mov_imm_lines("x7", wrapper("__pthread_cleanup_push")),
        wpop = mov_imm_lines("x8", wrapper("__pthread_cleanup_pop")),
        count = mov_imm_lines("x9", &COUNT as *const _ as u64)
    );
    let code = Code::new(&asm);
    let mut buf = [0u64; 4];
    let counter_cell: u64 = 0;
    let mut x = [0u64; 8];
    x[0] = buf.as_mut_ptr() as u64;
    x[2] = &counter_cell as *const u64 as u64;
    let r = call_code(&code, x, &[]).unwrap();
    let _ = r;
    assert_eq!(COUNT.load(Ordering::SeqCst), 1);
    // Routine ignored the cell but must have run exactly once.
}

// ---------------------------------------------------------------------------
// signal / sigaction
// ---------------------------------------------------------------------------

#[test]
fn signal_and_sigaction_record_handlers() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let code = Code::new(
        r#"
        .text
        .globl _start
_start:
        br x7
"#,
    );
    // signal(10, 0x1111) -> SIG_DFL (0)
    let mut x = [0u64; 8];
    x[0] = 10;
    x[1] = 0x1111;
    x[7] = wrapper("signal");
    assert_eq!(call_code(&code, x, &[]).unwrap().x0, 0);
    // signal(10, 0x2222) -> previous handler 0x1111
    x[1] = 0x2222;
    assert_eq!(call_code(&code, x, &[]).unwrap().x0, 0x1111);

    // Bionic LP64 struct sigaction: flags@0, handler@8, mask@16, restorer@24.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Act {
        flags: i32,
        pad: i32,
        handler: u64,
        mask: u64,
        restorer: u64,
    }
    let new = Act {
        flags: 0x1234,
        pad: 0,
        handler: 0x3333,
        mask: 0,
        restorer: 0,
    };
    let mut old = Act::default();
    x[0] = 10;
    x[1] = &new as *const Act as u64;
    x[2] = &mut old as *mut Act as u64;
    x[7] = wrapper("sigaction");
    let r = call_code(&code, x, &[]).unwrap();
    assert_eq!(r.x0, 0);
    assert_eq!(old.handler, 0x2222);
    assert_eq!(old.flags, 0x1000_0000); // SA_RESTART set by signal()
    // signal now reports the newly installed handler 0x3333.
    x[0] = 10;
    x[1] = 0;
    x[7] = wrapper("signal");
    assert_eq!(call_code(&code, x, &[]).unwrap().x0, 0x3333);
}

/// Install the guest handler at `code.base + off` for `sig`.
fn install_handler(code: &Code, sig: c_int, off: u64) {
    let f: extern "C" fn(c_int, u64) -> u64 = unsafe { std::mem::transmute(wrapper("signal") as usize) };
    f(sig, code.base + off);
}

/// A handler that interrupts a host call sees the guest registers in its ucontext, runs on the
/// guest stack below the interrupted frame, and can call host functions.
#[test]
fn signal_during_host_call_runs_guest_handler() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    extern "C" fn raise_usr1() {
        extern "C" {
            fn raise(sig: c_int) -> c_int;
        }
        unsafe { raise(10) };
    }
    static SEEN: AtomicU64 = AtomicU64::new(0);
    extern "C" fn note(sig: u64) {
        SEEN.store(sig, Ordering::SeqCst);
    }
    // out: [handler's x19 from ucontext, ucontext sp, handler sp, x19 after, note fn]
    let code = Code::new(
        r#"
        .text
_start:
        stp x29, x30, [sp, #-32]!
        stp x19, x20, [sp, #16]
        mov x20, x0
        movz x19, #0xBEEF
        adr x9, out
        str x0, [x9]
        mov x10, sp
        str x10, [x20, #40]
        blr x1
        str x19, [x20, #24]
        ldp x19, x20, [sp, #16]
        ldp x29, x30, [sp], #32
        ret
        .balign 8
out:    .quad 0
handler:
        stp x29, x30, [sp, #-16]!
        adr x9, out
        ldr x9, [x9]
        ldr x10, [x2, #336]
        str x10, [x9]
        ldr x10, [x2, #432]
        str x10, [x9, #8]
        mov x10, sp
        str x10, [x9, #16]
        movz x19, #0
        ldr x11, [x9, #32]
        blr x11
        ldp x29, x30, [sp], #16
        ret
"#,
    );
    let off = code.words.len() as u64 * 4 - 14 * 4;
    install_handler(&code, 10, off);
    let mut out = [0u64; 6];
    out[4] = note as *const () as u64;
    let mut x = [0u64; 8];
    x[0] = out.as_mut_ptr() as u64;
    x[1] = raise_usr1 as *const () as u64;
    call_code(&code, x, &[]).unwrap();
    let out = unsafe { std::ptr::read_volatile(&out) };
    assert_eq!(SEEN.load(Ordering::SeqCst), 10);
    assert_eq!(out[0], 0xBEEF);
    assert_eq!(out[1], out[5]);
    assert!(out[2] < out[1] - 2048 && out[1] - out[2] < 16384);
    assert_eq!(out[3], 0xBEEF);
}

/// A handler can interrupt translated code that never leaves its loop.
#[test]
fn signal_interrupts_translated_loop() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    extern "C" {
        fn pthread_self() -> u64;
        fn pthread_kill(t: u64, sig: c_int) -> c_int;
    }
    let code = Code::new(
        r#"
        .text
_start:
        adr x1, flag
1:      ldr x2, [x1]
        add x0, x0, #1
        cbz x2, 1b
        mov x0, x2
        ret
        .balign 8
flag:   .quad 0
handler:
        adr x1, flag
        mov x2, #77
        str x2, [x1]
        ret
"#,
    );
    let off = code.words.len() as u64 * 4 - 4 * 4;
    install_handler(&code, 12, off);
    let me = unsafe { pthread_self() };
    let t = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        unsafe { pthread_kill(me, 12) };
    });
    assert_eq!(call_code(&code, [0; 8], &[]).unwrap().x0, 77);
    t.join().unwrap();
}

/// NDK registration functions hand the host a thunk, not the guest address.
#[test]
fn ndk_callback_is_thunked() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // The wrapper resolves the host function with dlsym(RTLD_DEFAULT), which cannot see a symbol
    // of this test binary; check the pure lookup part here, the call path runs in e2e.
    for n in ["AAudioStreamBuilder_setDataCallback", "ALooper_addFd", "AMediaCodec_setAsyncNotifyCallback"] {
        assert!(tachyon::overrides_ndk::lookup(n).is_some(), "{n}");
    }
    assert!(tachyon::overrides_ndk::lookup("AAudioStream_requestStart").is_none());
}

// ---------------------------------------------------------------------------
// tsearch / tfind / twalk / tdelete
// ---------------------------------------------------------------------------

#[test]
fn tsearch_tfind_twalk_tdelete_callbacks() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    static COUNT: AtomicU64 = AtomicU64::new(0);
    COUNT.store(0, Ordering::SeqCst);
    let asm = format!(
        r#"
        .text
_search:
        adr x2, cmp
        br x7
        .globl _walkstart
_walkstart:
        adr x1, walkcb
        br x7
cmp:
        ldr x2, [x0]
        ldr x3, [x1]
        cmp x2, x3
        cset w4, gt
        cset w5, lt
        sub w0, w4, w5
        ret
walkcb:
{count}
        ldr x10, [x9]
        add x10, x10, #1
        str x10, [x9]
        ret
"#,
        count = mov_imm_lines("x9", &COUNT as *const _ as u64)
    );
    let code = Code::new(&asm);
    // _search is at offset 0 (4 words in before _walkstart?) Let's use known labels:
    // _start at 0: adr, br (2 words); _walkstart at offset 8 (3 words)
    // Actually entry offsets are computed from the generated layout below.
    let search_off = 0usize;
    let walk_off = 8usize;
    let mut root: u64 = 0;
    let mut k1: i64 = 10;
    let mut k2: i64 = 20;
    let mut x = [0u64; 8];
    x[1] = &mut root as *mut u64 as u64;
    x[7] = wrapper("tsearch");
    x[0] = &mut k1 as *mut i64 as u64;
    let r1 = {
        let lo = code.base + search_off as u64;
        let hi = code.hi();
        let mut m = Machine::new(move |a| a >= lo && a < hi);
        m.call(lo, x, [0; 8], &[]).unwrap()
    };
    assert_ne!(r1.x0, 0);
    x[0] = &mut k2 as *mut i64 as u64;
    let r2 = {
        let lo = code.base + search_off as u64;
        let hi = code.hi();
        let mut m = Machine::new(move |a| a >= lo && a < hi);
        m.call(lo, x, [0; 8], &[]).unwrap()
    };
    assert_ne!(r2.x0, 0);
    // tfind existing key
    x[7] = wrapper("tfind");
    x[0] = &mut k1 as *mut i64 as u64;
    let r3 = {
        let lo = code.base + search_off as u64;
        let hi = code.hi();
        let mut m = Machine::new(move |a| a >= lo && a < hi);
        m.call(lo, x, [0; 8], &[]).unwrap()
    };
    assert_eq!(r3.x0, r1.x0);
    // twalk root
    let root_node = root;
    let mut w = [0u64; 8];
    w[0] = root_node;
    w[7] = wrapper("twalk");
    let lo = code.base + walk_off as u64;
    let hi = code.hi();
    let mut m = Machine::new(move |a| a >= lo && a < hi);
    m.call(lo, w, [0; 8], &[]).unwrap();
    assert!(COUNT.load(Ordering::SeqCst) > 0);
    // tdelete both keys; root should become empty
    x[7] = wrapper("tdelete");
    for k in [&mut k1 as *mut i64, &mut k2 as *mut i64] {
        x[0] = k as u64;
        let lo = code.base + search_off as u64;
        let hi = code.hi();
        let mut m = Machine::new(move |a| a >= lo && a < hi);
        m.call(lo, x, [0; 8], &[]).unwrap();
    }
    assert_eq!(root, 0);
}

// ---------------------------------------------------------------------------
// scandir / nftw / dl_iterate_phdr
// ---------------------------------------------------------------------------

#[test]
fn scandir_guest_filter_and_compar() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    static FILTERS: AtomicU64 = AtomicU64::new(0);
    static COMPARES: AtomicU64 = AtomicU64::new(0);
    FILTERS.store(0, Ordering::SeqCst);
    COMPARES.store(0, Ordering::SeqCst);
    let asm = format!(
        r#"
        .text
        .globl _start
_start:
        adr x2, filt
        adr x3, comp
        br x7
filt:
{fcount}
        ldr x10, [x9]
        add x10, x10, #1
        str x10, [x9]
        mov w0, #1
        ret
comp:
{ccount}
        ldr x10, [x9]
        add x10, x10, #1
        str x10, [x9]
        mov w0, #0
        ret
"#,
        fcount = mov_imm_lines("x9", &FILTERS as *const _ as u64),
        ccount = mov_imm_lines("x9", &COMPARES as *const _ as u64)
    );
    let code = Code::new(&asm);
    let dir = scratch_dir("scandir");
    for name in ["a.txt", "b.txt", "c.txt"] {
        std::fs::write(dir.join(name), b"x").unwrap();
    }
    let cpath = CString::new(dir.to_string_lossy().as_bytes()).unwrap();
    let mut namelist: u64 = 0;
    let mut x = [0u64; 8];
    x[0] = cpath.as_ptr() as u64;
    x[1] = &mut namelist as *mut u64 as u64;
    x[7] = wrapper("scandir");
    let r = call_code(&code, x, &[]).unwrap();
    assert!(r.x0 as i64 >= 3, "scandir returned {}", r.x0);
    assert_ne!(namelist, 0);
    assert!(FILTERS.load(Ordering::SeqCst) >= 3);
    assert!(COMPARES.load(Ordering::SeqCst) > 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn nftw_converts_stat_and_invokes_guest_callback() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    static SUM: AtomicU64 = AtomicU64::new(0);
    static CALLS: AtomicU64 = AtomicU64::new(0);
    SUM.store(0, Ordering::SeqCst);
    CALLS.store(0, Ordering::SeqCst);
    let asm = format!(
        r#"
        .text
        .globl _start
_start:
        adr x1, cb
        br x7
cb:
{calls}
        ldr x10, [x9]
        add x10, x10, #1
        str x10, [x9]
        cmp w2, #0
        b.ne skip
{sum}
        ldr x9, [x1, #48]
        ldr x10, [x11]
        add x10, x10, x9
        str x10, [x11]
skip:
        mov w0, #0
        ret
"#,
        calls = mov_imm_lines("x9", &CALLS as *const _ as u64),
        sum = mov_imm_lines("x11", &SUM as *const _ as u64)
    );
    let code = Code::new(&asm);
    let dir = scratch_dir("nftw");
    std::fs::write(dir.join("file"), b"1234567").unwrap();
    let cpath = CString::new(dir.to_string_lossy().as_bytes()).unwrap();
    let mut x = [0u64; 8];
    x[0] = cpath.as_ptr() as u64;
    x[2] = 10; // nopenfd
    x[3] = 1; // FTW_PHYS
    x[7] = wrapper("nftw");
    let r = call_code(&code, x, &[]).unwrap();
    assert_eq!(r.x0, 0);
    assert!(CALLS.load(Ordering::SeqCst) >= 2);
    assert_eq!(SUM.load(Ordering::SeqCst), 7);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dl_iterate_phdr_calls_guest_callback() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    static COUNT: AtomicU64 = AtomicU64::new(0);
    COUNT.store(0, Ordering::SeqCst);
    let asm = format!(
        r#"
        .text
        .globl _start
_start:
        adr x0, cb
        mov x1, #0
        br x7
cb:
{count}
        ldr x10, [x9]
        add x10, x10, #1
        str x10, [x9]
        mov w0, #0
        ret
"#,
        count = mov_imm_lines("x9", &COUNT as *const _ as u64)
    );
    let code = Code::new(&asm);
    let mut x = [0u64; 8];
    x[7] = wrapper("dl_iterate_phdr");
    let r = call_code(&code, x, &[]).unwrap();
    assert_eq!(r.x0, 0);
    assert!(COUNT.load(Ordering::SeqCst) > 0);
}

// ---------------------------------------------------------------------------
// lookup sanity
// ---------------------------------------------------------------------------

#[test]
fn lookup_covers_expected_names() {
    for name in [
        "qsort",
        "qsort_r",
        "bsearch",
        "lsearch",
        "lfind",
        "atexit",
        "at_quick_exit",
        "__cxa_atexit",
        "__cxa_thread_atexit_impl",
        "on_exit",
        "pthread_create",
        "pthread_once",
        "pthread_key_create",
        "pthread_atfork",
        "__register_atfork",
        "__pthread_cleanup_push",
        "__pthread_cleanup_pop",
        "signal",
        "sigaction",
        "tsearch",
        "tfind",
        "tdelete",
        "twalk",
        "twalk_r",
        "tdestroy",
        "scandir",
        "scandir64",
        "scandirat",
        "glob",
        "glob64",
        "globfree",
        "fts_open",
        "ftw",
        "nftw",
        "dl_iterate_phdr",
    ] {
        assert!(overrides_cb::lookup(name).is_some(), "missing {name}");
    }
    assert!(overrides_cb::lookup("not_a_real_override").is_none());
}

// ---------------------------------------------------------------------------
// glob / fts_open
// ---------------------------------------------------------------------------

#[test]
fn glob_and_globfree_use_guest_sized_glob_t() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let code = Code::new(
        r#"
        .text
        .globl _start
_start:
        br x7
"#,
    );
    #[repr(C)]
    #[derive(Default)]
    struct GuestGlob {
        pathc: usize,
        pathv: *mut *mut c_void,
        offs: usize,
    }
    let dir = scratch_dir("glob");
    std::fs::write(dir.join("a.txt"), b"a").unwrap();
    std::fs::write(dir.join("b.txt"), b"b").unwrap();
    let pattern = CString::new(format!("{}/*.txt", dir.to_string_lossy())).unwrap();
    let mut g = GuestGlob::default();
    let mut x = [0u64; 8];
    x[0] = pattern.as_ptr() as u64;
    x[1] = 0;
    x[2] = 0;
    x[3] = &mut g as *mut GuestGlob as u64;
    x[7] = wrapper("glob");
    let r = call_code(&code, x, &[]).unwrap();
    assert_eq!(r.x0 as i32, 0);
    assert_eq!(g.pathc, 2);
    assert!(!g.pathv.is_null());
    let mut f = [0u64; 8];
    f[0] = &mut g as *mut GuestGlob as u64;
    f[7] = wrapper("globfree");
    call_code(&code, f, &[]).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fts_open_accepts_guest_comparator_or_null() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let code = Code::new(
        r#"
        .text
        .globl _start
_start:
        br x7
"#,
    );
    let dir = scratch_dir("fts");
    std::fs::write(dir.join("f"), b"x").unwrap();
    let cpath = CString::new(dir.to_string_lossy().as_bytes()).unwrap();
    let argv = [cpath.as_ptr(), std::ptr::null()];
    let mut x = [0u64; 8];
    x[0] = argv.as_ptr() as u64;
    x[1] = 0;
    x[2] = 0;
    x[7] = wrapper("fts_open");
    let r = call_code(&code, x, &[]).unwrap();
    assert_ne!(r.x0, 0);
    extern "C" {
        fn fts_close(fts: *mut c_void) -> c_int;
    }
    let rc = unsafe { fts_close(r.x0 as *mut c_void) };
    assert_eq!(rc, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// exit registrations (safe no-op guest callbacks; run at process exit)
// ---------------------------------------------------------------------------

#[test]
fn a_timer_calls_guest_code_on_a_thread_of_its_own() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // cb(value): *value = 7
    let code = Code::new(
        r#"
        .text
        .globl _start
_start:
        mov w1, #7
        str w1, [x0]
        ret
"#,
    );
    extern "C" {
        fn timer_settime(id: u64, flags: c_int, new: *const [i64; 4], old: *mut c_void) -> c_int;
        fn timer_delete(id: u64) -> c_int;
    }
    static RANG: AtomicU64 = AtomicU64::new(0);
    // sigevent: value, SIGEV_THREAD, function
    let event = [RANG.as_ptr() as u64, 2 << 32, code.base, 0, 0, 0, 0, 0];
    let mut id = 0u64;
    let create: extern "C" fn(c_int, *const u64, *mut u64) -> c_int = unsafe { std::mem::transmute(wrapper("timer_create")) };
    assert_eq!(create(1, event.as_ptr(), &mut id), 0);
    assert_eq!(unsafe { timer_settime(id, 0, &[0, 0, 0, 1_000_000], std::ptr::null_mut()) }, 0);
    for _ in 0..500 {
        if RANG.load(Ordering::SeqCst) == 7 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(RANG.load(Ordering::SeqCst), 7);
    assert_eq!(unsafe { timer_delete(id) }, 0);
}

#[test]
fn exit_family_and_atfork_wrappers_register_guest_callbacks() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // main: mov x19,x30; blr x7; mov x30,x19; ret (4 instructions => cb at +16)
    let code = Code::new(
        r#"
        .text
        .globl _start
_start:
        mov x19, x30
        blr x7
        mov x30, x19
        ret
cb:
        ret
"#,
    );
    let cb = code.base + 16;
    // Guest main called with x0..x7; wrapper address in x7.  For wrappers
    // needing a function pointer in another argument, x0 is the callback.
    let mut x = [0u64; 8];
    x[0] = cb;
    x[1] = 0;
    x[2] = 0;
    x[3] = 0;
    x[4] = cb;
    x[5] = cb;

    x[7] = wrapper("atexit");
    assert_eq!(call_code(&code, x, &[]).unwrap().x0, 0);

    x[7] = wrapper("__cxa_atexit");
    assert_eq!(call_code(&code, x, &[]).unwrap().x0, 0);

    x[7] = wrapper("on_exit");
    assert_eq!(call_code(&code, x, &[]).unwrap().x0, 0);

    x[7] = wrapper("__cxa_thread_atexit_impl");
    assert_eq!(call_code(&code, x, &[]).unwrap().x0, 0);

    x[7] = wrapper("at_quick_exit");
    assert_eq!(call_code(&code, x, &[]).unwrap().x0, 0);

    // pthread_atfork(prepare=x0, parent=x1, child=x2)
    x[1] = cb;
    x[2] = cb;
    x[7] = wrapper("pthread_atfork");
    assert_eq!(call_code(&code, x, &[]).unwrap().x0, 0);

    // __register_atfork(prepare=x0, parent=x1, child=x2, dso=x3)
    x[7] = wrapper("__register_atfork");
    assert_eq!(call_code(&code, x, &[]).unwrap().x0, 0);

    // Keep the code buffer alive for the atexit callbacks at process exit.
    std::mem::forget(code);
}
