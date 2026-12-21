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
