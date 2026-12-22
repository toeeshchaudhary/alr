use tachyon_core::Machine;

/// libhello.so's JNI_OnLoad exactly as assembled: mov w0,#6; movk w0,#1,lsl #16; ret
#[test]
fn jni_onload_returns_jni_version_1_6() {
    let code: Vec<u32> = vec![0x528000c0, 0x72a00020, 0xd65f03c0];
    let (lo, hi) = (code.as_ptr() as u64, code.as_ptr() as u64 + 12);
    let mut m = Machine::new(move |a| a >= lo && a < hi);
    m.use_interpreter(true);
    let r = m.call(lo, [0; 8], [0; 8], &[]).unwrap();
    assert_eq!(r.x0, 0x10006);
    assert_eq!(m.steps, 3);
    // The JIT runs the same code as a single block.
    m.use_interpreter(false);
    let r = m.call(lo, [0; 8], [0; 8], &[]).unwrap();
    assert_eq!(r.x0, 0x10006);
    assert_eq!(m.steps, 1);
}

extern "C" fn host_double(a: u64) -> u64 {
    a * 2
}

/// Guest tail-calls a host function with `br`: ldr x2,[x1]; br x2 -- result returns to the guest caller.
#[test]
fn guest_branch_into_host_code_is_a_host_call() {
    // ldr x2, [x1] ; br x2
    let code: Vec<u32> = vec![0xf9400022, 0xd61f0040];
    let (lo, hi) = (code.as_ptr() as u64, code.as_ptr() as u64 + 8);
    let table: [u64; 1] = [host_double as usize as u64];
    let mut m = Machine::new(move |a| a >= lo && a < hi);
    let mut x = [0u64; 8];
    x[0] = 21;
    x[1] = table.as_ptr() as u64;
    let r = m.call(lo, x, [0; 8], &[]).unwrap();
    assert_eq!(r.x0, 42);
}

/// A guest loop with a function call (bl) and stack usage, to exercise the stack and flags.
#[test]
fn guest_calls_guest_with_stack_frame() {
    // sum(n): stp x29,x30,[sp,#-16]!; mov x1,x0 ; mov x0,#0
    // loop: add x0,x0,x1 ; subs x1,x1,#1 ; b.ne loop ; ldp x29,x30,[sp],#16 ; ret
    let code: Vec<u32> = vec![
        0xa9bf7bfd, // stp x29, x30, [sp, #-16]!
        0xaa0003e1, // mov x1, x0
        0xd2800000, // mov x0, #0
        0x8b010000, // add x0, x0, x1
        0xf1000421, // subs x1, x1, #1
        0x54ffffc1, // b.ne -8 (to the add)
        0xa8c17bfd, // ldp x29, x30, [sp], #16
        0xd65f03c0, // ret
    ];
    let (lo, hi) = (code.as_ptr() as u64, code.as_ptr() as u64 + 32);
    let mut m = Machine::new(move |a| a >= lo && a < hi);
    let mut x = [0u64; 8];
    x[0] = 100;
    let r = m.call(lo, x, [0; 8], &[]).unwrap();
    assert_eq!(r.x0, 5050);
}

/// `sscanf` over /proc/self/stat takes two dozen pointers; all must reach the host function.
#[test]
fn a_host_call_with_many_arguments_gets_them_all() {
    extern "C" {
        fn sscanf(s: *const u8, fmt: *const u8, ...) -> i32;
        fn mmap(a: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
        fn munmap(a: *mut u8, len: usize) -> i32;
    }
    const N: usize = 40;
    let text: String = (0..N).map(|i| format!("{} ", i * 7 + 1)).chain(["\0".into()]).collect();
    let fmt = "%ld ".repeat(N) + "\0";
    let mut out = [0i64; N];
    let base = out.as_mut_ptr();
    let at = |i: usize| unsafe { base.add(i) } as u64;
    let want: Vec<i64> = (0..N as i64).map(|i| i * 7 + 1).collect();
    let mut x = [0u64; 8];
    x[0] = text.as_ptr() as u64;
    x[1] = fmt.as_ptr() as u64;
    (0..6).for_each(|i| x[i + 2] = at(i));
    let rest: Vec<u64> = (6..N).map(at).collect();
    let r = tachyon_core::Machine::new(|_| false).call(sscanf as *const () as u64, x, [0; 8], &rest).unwrap();
    assert_eq!((r.x0 as usize, out.to_vec()), (N, want.clone()));

    // The same from a stack of the guest's own that ends right after the arguments:
    // mov x20,x30; mov x21,sp; mov sp,x9; blr x10; mov sp,x21; br x20.
    let stub: [u32; 6] = [0xaa1e03f4, 0x910003f5, 0x9100013f, 0xd63f0140, 0x910002bf, 0xd61f0280];
    unsafe {
        let p = mmap(std::ptr::null_mut(), 0x3000, 3, 0x22, -1, 0);
        munmap(p.add(0x2000), 0x1000);
        let sp = p as u64 + 0x2000 - 8 * rest.len() as u64;
        std::ptr::copy_nonoverlapping(rest.as_ptr(), sp as *mut u64, rest.len());
        out.fill(0);
        // x9 and x10 are not arguments: load them in front of the stub.
        let mov = |rd: u32, v: u64| -> Vec<u32> {
            (0..4u32).map(|k| if k == 0 { 0xd2800000 } else { 0xf2800000 } | k << 21 | ((v >> (16 * k)) as u32 & 0xffff) << 5 | rd).collect()
        };
        let code: Vec<u32> = [mov(9, sp), mov(10, sscanf as *const () as u64), stub.to_vec()].concat();
        let (clo, chi) = (code.as_ptr() as u64, code.as_ptr() as u64 + 4 * code.len() as u64);
        let r = tachyon_core::Machine::new(move |a| a >= clo && a < chi).call(clo, x, [0; 8], &[]).unwrap();
        assert_eq!((r.x0 as usize, out.to_vec()), (N, want));
        munmap(p, 0x2000);
    }
}
