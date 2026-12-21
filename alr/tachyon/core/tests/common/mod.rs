//! Shared helpers for differential tests: run instructions on the interpreter and on real
//! qemu-aarch64 and compare the complete architectural state.
#![allow(dead_code)]
use std::ffi::c_void;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use tachyon_core::Cpu;
use tachyon_difftest::backend::{compare_states, Backend, QemuBackend};
use tachyon_difftest::gen::random_state;
use tachyon_difftest::rng::Rng;
use tachyon_difftest::state::{State, PAGE_SIZE, SCRATCH_BASE};

extern "C" {
    fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut c_void;
}

/// Serializes tests: every case shares the fixed scratch page at SCRATCH_BASE.
pub static SERIAL: Mutex<()> = Mutex::new(());

pub struct InterpBackend {
    scratch: *mut u8,
}
unsafe impl Send for InterpBackend {}
unsafe impl Sync for InterpBackend {}

impl InterpBackend {
    pub fn shared() -> &'static InterpBackend {
        static B: OnceLock<InterpBackend> = OnceLock::new();
        B.get_or_init(|| {
            let p = unsafe { mmap(SCRATCH_BASE as *mut c_void, PAGE_SIZE, 3, 0x02 | 0x20 | 0x100000, -1, 0) };
            assert_eq!(p as u64, SCRATCH_BASE, "could not map scratch page at {SCRATCH_BASE:#x}");
            InterpBackend { scratch: p as *mut u8 }
        })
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
            panic!("interpreter fault: {f:?} (words {words:08x?})");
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

/// Assemble AArch64 text (one instruction per entry) to words with llvm-mc.
pub fn assemble(lines: &[&str]) -> Vec<u32> {
    let mut child = Command::new("llvm-mc")
        .args(["--triple=aarch64", "-mattr=+all", "--show-encoding"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("llvm-mc not found");
    child.stdin.take().unwrap().write_all(lines.join("\n").as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "llvm-mc failed: {}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8_lossy(&out.stdout);
    let mut words = Vec::new();
    for l in text.lines() {
        if let Some(i) = l.find("encoding: [") {
            let inner = &l[i + 11..];
            let inner = &inner[..inner.find(']').unwrap()];
            let b: Vec<u8> = inner.split(',').map(|x| u8::from_str_radix(x.trim().trim_start_matches("0x"), 16).unwrap()).collect();
            words.push(u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        }
    }
    assert_eq!(words.len(), lines.len(), "llvm-mc produced {} encodings for {} lines", words.len(), lines.len());
    words
}

/// Run `cases` random initial states through each assembly line individually on qemu and on the
/// interpreter. Returns human-readable mismatch descriptions (empty = all identical).
pub fn check_asm(asm: &[&str], cases: usize, seed: u64) -> Vec<String> {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let words = assemble(asm);
    let qemu = QemuBackend::new().expect("qemu-aarch64 not found");
    let interp = InterpBackend::shared();
    let mut rng = Rng::new(seed);
    let mut bad = Vec::new();
    for (line, w) in asm.iter().zip(&words) {
        for c in 0..cases {
            let st = random_state(&mut rng);
            let want = qemu.run(&st, &[*w]);
            let got = interp.run(&st, &[*w]);
            let d = compare_states(&want, &got);
            if !d.is_empty() {
                bad.push(format!("`{line}` ({w:08x}) case {c}:\n    {}", d.join("\n    ")));
                break; // one failing case per instruction is enough
            }
        }
    }
    bad
}

/// Same as InterpBackend but executes through the block JIT.
pub struct JitBackend;
impl Backend for JitBackend {
    fn run(&self, init: &State, words: &[u32]) -> State {
        let scratch = InterpBackend::shared().scratch;
        unsafe { std::ptr::copy_nonoverlapping(init.mem.as_ptr(), scratch, PAGE_SIZE) };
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
        let mut jit = tachyon_core::jit::Jit::new();
        if let Err(f) = jit.run_until(&mut cpu, start + 4 * code.len() as u64) {
            panic!("jit fault: {f:?} (words {words:08x?})");
        }
        let mut out = init.clone();
        out.x = cpu.x;
        out.sp = cpu.sp;
        out.nzcv = cpu.nzcv as u64;
        out.fpcr = cpu.fpcr;
        out.fpsr = cpu.fpsr;
        out.v = cpu.v;
        unsafe { std::ptr::copy_nonoverlapping(scratch, out.mem.as_mut_ptr(), PAGE_SIZE) };
        out
    }
}
