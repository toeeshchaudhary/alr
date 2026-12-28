//! Translation invalidation: guest self-modifying code with `ic ivau`, and host-side range
//! invalidation (munmap/mprotect/MAP_FIXED paths), plus recovery when the code cache fills.
mod common;
use common::assemble;
use tachyon_core::cpu::Cpu;
use tachyon_core::jit::{invalidate_code_range, Jit};

const STOP: u64 = 0x7777_0000;

fn map_code(words: &[u32]) -> u64 {
    unsafe {
        let p = libc_mmap(4096);
        std::ptr::copy_nonoverlapping(words.as_ptr(), p as *mut u32, words.len());
        p
    }
}

extern "C" {
    fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
}
unsafe fn libc_mmap(len: usize) -> u64 {
    // PROT_READ|WRITE|EXEC, MAP_PRIVATE|MAP_ANONYMOUS
    let p = mmap(std::ptr::null_mut(), len, 7, 0x22, -1, 0);
    assert!(p as isize != -1);
    p as u64
}

fn run(jit: &mut Jit, entry: u64) -> Cpu {
    let mut cpu = Cpu::default();
    cpu.pc = entry;
    cpu.x[30] = STOP;
    jit.run_until(&mut cpu, STOP).unwrap();
    cpu
}

#[test]
fn host_range_invalidation_retranslates() {
    let a = assemble(&["mov x0, #1", "ret"]);
    let b = assemble(&["mov x0, #2", "ret"]);
    let base = map_code(&a);
    let mut jit = Jit::new();
    assert_eq!(run(&mut jit, base).x[0], 1);
    // Rewrite the code. Without invalidation the cached translation still returns 1.
    unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), base as *mut u32, b.len()) };
    assert_eq!(run(&mut jit, base).x[0], 1, "stale translation expected before invalidation");
    assert!(invalidate_code_range(base, 8), "translated page must be reported as hit");
    assert_eq!(run(&mut jit, base).x[0], 2);
    // An unrelated range does not invalidate.
    assert!(!invalidate_code_range(0x1000_0000_0000, 4096));
}

#[test]
fn guest_ic_after_self_modification() {
    // Patch the instruction at `target` to `mov x0, #7` (0xD28000E0), then ic ivau; the code after
    // the ic must see the patched word even though it was in the same straight-line block.
    let words = assemble(&[
        "movz w1, #0x00E0",
        "movk w1, #0xD280, lsl #16",
        "adr x2, #12",   // address of `target`
        "str w1, [x2]",
        "ic ivau, x2",
        "mov x0, #1",    // target (patched to mov x0, #7)
        "ret",
    ]);
    let base = map_code(&words);
    let mut jit = Jit::new();
    let cpu = run(&mut jit, base);
    assert_eq!(cpu.x[0], 7);
}

#[test]
fn ic_for_code_never_run_keeps_translations() {
    // What a loader does after unpacking a library: `ic ivau` for each of its lines.
    let words = assemble(&["ic ivau, x1", "add x1, x1, #64", "subs x0, x0, #1", "b.ne #-12", "ret"]);
    let base = map_code(&words);
    let unpacked = unsafe { libc_mmap(1 << 20) };
    let mut jit = Jit::new();
    let mut cpu = Cpu::default();
    cpu.pc = base;
    cpu.x[30] = STOP;
    cpu.x[0] = (1 << 20) / 64;
    cpu.x[1] = unpacked;
    jit.run_until(&mut cpu, STOP).unwrap();
    assert_eq!(cpu.x[1], unpacked + (1 << 20));
    // Other tests in this process may invalidate now and then; 16384 lines would show.
    assert!(jit.translated < 1000, "{} blocks translated", jit.translated);
}

#[test]
fn ic_after_another_thread_reported_the_change() {
    // The other thread's report leaves no page on record, but this thread's translation is still old.
    let words = assemble(&[
        "adr x2, #24",
        "str x2, [x4]",     // ready
        "ldar w5, [x3]",
        "cbz w5, #-4",
        "ic ivau, x2",
        "isb",
        "mov x0, #1",       // patched to mov x0, #7
        "ret",
    ]);
    let base = map_code(&words);
    let (go, ready) = (std::sync::atomic::AtomicU32::new(0), std::sync::atomic::AtomicU64::new(0));
    use std::sync::atomic::Ordering::SeqCst;
    std::thread::scope(|s| {
        s.spawn(|| {
            while ready.load(SeqCst) == 0 {
                std::hint::spin_loop();
            }
            std::thread::sleep(std::time::Duration::from_millis(50)); // it is in the loop by then
            unsafe { ((base + 24) as *mut u32).write_volatile(0xD280_00E0) };
            invalidate_code_range(base, 32);
            go.store(1, SeqCst);
        });
        let mut jit = Jit::new();
        // Translate everything from the `ldar` on first: flag up, and `ic` for a line of no interest.
        let raised = 1u32;
        let mut cpu = Cpu::default();
        (cpu.pc, cpu.x[30], cpu.x[2], cpu.x[3]) = (base + 8, STOP, 0x1000, &raised as *const _ as u64);
        jit.run_until(&mut cpu, STOP).unwrap();
        assert_eq!(cpu.x[0], 1);
        (cpu.pc, cpu.x[30], cpu.x[3], cpu.x[4]) = (base, STOP, go.as_ptr() as u64, ready.as_ptr() as u64);
        jit.run_until(&mut cpu, STOP).unwrap();
        assert_eq!(cpu.x[0], 7);
    });
}

#[test]
fn code_cache_full_flushes_instead_of_panicking() {
    // A long chain of distinct tiny functions, far more blocks than a deliberately small cache
    // would hold, run repeatedly.
    let mut jit = Jit::new_with_cache(1 << 20);
    let mut lines = Vec::new();
    for _ in 0..2000 {
        lines.push("add x0, x0, #1");
        lines.push("b #4");
    }
    lines.push("ret");
    let words = assemble(&lines.iter().map(|s| *s).collect::<Vec<_>>());
    let n = words.len() * 4;
    let base = unsafe {
        let p = mmap(std::ptr::null_mut(), n.next_multiple_of(4096), 7, 0x22, -1, 0);
        std::ptr::copy_nonoverlapping(words.as_ptr(), p as *mut u32, words.len());
        p as u64
    };
    for _ in 0..30 {
        assert_eq!(run(&mut jit, base).x[0], 2000);
    }
}
