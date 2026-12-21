//! Differential test: the Tachyon interpreter vs real qemu-aarch64 on random instruction streams.
use std::ffi::c_void;
use tachyon_core::Cpu;
use tachyon_difftest::backend::{compare_states, Backend, QemuBackend};
use tachyon_difftest::gen::{gen_stream, random_state, Category};
use tachyon_difftest::rng::Rng;
use tachyon_difftest::state::{State, PAGE_SIZE, SCRATCH_BASE};

extern "C" {
    fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut c_void;
}

/// Executes the words in-process with the interpreter. The scratch page lives at the same
/// fixed address qemu uses (SCRATCH_BASE), so generated addresses mean the same thing.
struct InterpBackend {
    scratch: *mut u8,
}

impl InterpBackend {
    fn new() -> Self {
        const PROT_RW: i32 = 3;
        const MAP_PRIVATE_ANON_FIXED_NOREPLACE: i32 = 0x02 | 0x20 | 0x100000;
        let p = unsafe {
            mmap(SCRATCH_BASE as *mut c_void, PAGE_SIZE, PROT_RW, MAP_PRIVATE_ANON_FIXED_NOREPLACE, -1, 0)
        };
        assert_eq!(p as u64, SCRATCH_BASE, "could not map scratch page at {SCRATCH_BASE:#x}");
        InterpBackend { scratch: p as *mut u8 }
    }
}

impl Backend for InterpBackend {
    fn run(&self, init: &State, words: &[u32]) -> State {
        unsafe { std::ptr::copy_nonoverlapping(init.mem.as_ptr(), self.scratch, PAGE_SIZE) };
        let code: Vec<u32> = words.to_vec();
        let start = code.as_ptr() as u64;
        let mut cpu = Cpu::default();
        cpu.x = init.x;
        cpu.sp = init.sp;
        cpu.nzcv = init.nzcv as u32;
        cpu.fpcr = init.fpcr;
        cpu.fpsr = init.fpsr;
        cpu.v = init.v;
        cpu.pc = start;
        if let Err(f) = cpu.run_until(start + 4 * code.len() as u64) {
            panic!("interpreter fault: {f:?}");
        }
        let mut out = init.clone();
        out.x = cpu.x;
        out.sp = cpu.sp;
        out.nzcv = cpu.nzcv as u64;
        out.fpcr = cpu.fpcr;
        out.fpsr = cpu.fpsr;
        out.v = cpu.v;
        unsafe { std::ptr::copy_nonoverlapping(self.scratch, out.mem.as_mut_ptr(), PAGE_SIZE) };
        out
    }
}

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn run_category(cat: Category, streams: usize, len: usize, seed: u64) {
    // All cases share the fixed scratch page, so categories must not run concurrently.
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let qemu = QemuBackend::new().expect("qemu-aarch64 not found");
    let interp = InterpBackend::new_once();
    let mut rng = Rng::new(seed);
    let mut bad = 0;
    for i in 0..streams {
        let mut st = random_state(&mut rng);
        let words = gen_stream(&mut rng, cat, &mut st, len);
        let want = qemu.run(&st, &words);
        let got = interp.run(&st, &words);
        let d = compare_states(&want, &got);
        if !d.is_empty() {
            bad += 1;
            if bad <= 3 {
                let w: Vec<String> = words.iter().map(|w| format!("{w:08x}")).collect();
                eprintln!("{cat:?} stream {i} MISMATCH words={w:?}\n  {}", d.join("\n  "));
            }
        }
    }
    assert_eq!(bad, 0, "{cat:?}: {bad}/{streams} streams differ from qemu");
}

impl InterpBackend {
    fn new_once() -> &'static InterpBackend {
        use std::sync::OnceLock;
        struct S(InterpBackend);
        unsafe impl Sync for S {}
        unsafe impl Send for S {}
        static B: OnceLock<S> = OnceLock::new();
        &B.get_or_init(|| S(InterpBackend::new())).0
    }
}

#[test]
fn alu_matches_qemu() { run_category(Category::Alu, 300, 8, 1); }
#[test]
fn shifts_match_qemu() { run_category(Category::Shift, 300, 8, 2); }
#[test]
fn bitfield_matches_qemu() { run_category(Category::Bitfield, 300, 8, 3); }
#[test]
fn muldiv_matches_qemu() { run_category(Category::MulDiv, 300, 8, 4); }
#[test]
fn csel_matches_qemu() { run_category(Category::Csel, 300, 8, 5); }
#[test]
fn loads_stores_match_qemu() { run_category(Category::LdSt, 300, 9, 6); }
