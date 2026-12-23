//! Translated code calls host functions without the dispatcher, until guest code takes the address.
use std::sync::atomic::{AtomicBool, Ordering};
use tachyon_core::{jit, machine::Machine};

extern "C" {
    fn mmap(a: usize, n: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
}
static NOW_GUEST: AtomicBool = AtomicBool::new(false);

#[test]
fn an_address_can_turn_from_host_into_guest_code() {
    let page = unsafe { mmap(0, 4096, 7, 0x22, -1, 0) };
    let at = page as u64;
    // Host code first: mov eax, 7; ret
    unsafe { std::ptr::copy_nonoverlapping([0xB8u8, 7, 0, 0, 0, 0xC3].as_ptr(), page, 6) };
    // stp x29,x30,[sp,#-16]!; mov x29,sp; mov x19,x0; mov x20,#100; 1: blr x19; subs x20,x20,#1; b.ne 1b;
    // ldp x29,x30,[sp],#16; ret
    let code: Vec<u32> = vec![0xA9BF7BFD, 0x910003FD, 0xAA0003F3, 0xD2800C94, 0xD63F0260, 0xF1000694, 0x54FFFFC1,
        0xA8C17BFD, 0xD65F03C0];
    let (lo, hi) = (code.as_ptr() as u64, code.as_ptr() as u64 + 4 * code.len() as u64);
    let mut m = Machine::new(move |a| (a >= lo && a < hi) || (NOW_GUEST.load(Ordering::SeqCst) && a >> 12 == at >> 12));
    let mut call = || m.call(lo, [at, 0, 0, 0, 0, 0, 0, 0], [0; 8], &[]).unwrap().x0;
    assert_eq!(call(), 7);
    assert_eq!(call(), 7);
    // Now guest code at the same address: mov x0, #9; ret
    unsafe { std::ptr::copy_nonoverlapping([0xD2800120u32, 0xD65F03C0].as_ptr() as *const u8, page, 8) };
    NOW_GUEST.store(true, Ordering::SeqCst);
    assert!(jit::invalidate_code_range(at, 4096));
    assert_eq!(call(), 9);
}

extern "C" fn weigh(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64, h: u64, i: u64, j: u64, k: u64, l: u64,
    p: f64, q: f64, r: f64, s: f64, t: f64, u: f64, v: f64, w: f64) -> f64 {
    let ints = [a, b, c, d, e, f, g, h, i, j, k, l];
    let floats = [p, q, r, s, t, u, v, w];
    ints.iter().enumerate().map(|(n, &x)| (n as u64 + 1) * x).sum::<u64>() as f64
        + floats.iter().enumerate().map(|(n, &x)| (n + 100) as f64 * x).sum::<f64>()
}

/// Every argument register and the words on the stack reach the host function, and v0 comes back.
#[test]
fn a_host_function_gets_registers_and_stack() {
    let ints: Vec<u64> = (1..=12).map(|n| n * n).collect();
    let floats: Vec<f64> = (0..8).map(|n| 0.5 + n as f64).collect();
    let want = ints.iter().enumerate().map(|(n, &x)| (n as u64 + 1) * x).sum::<u64>() as f64
        + floats.iter().enumerate().map(|(n, &x)| (n + 100) as f64 * x).sum::<f64>();
    // mov x16, #weigh (4 instructions); br x16, with the stack arguments where the caller put them.
    let f = weigh as *const () as u64;
    let code: Vec<u32> = (0..4).map(|n| [0xD2800010u32, 0xF2A00010, 0xF2C00010, 0xF2E00010][n] | ((f >> (16 * n)) as u32 & 0xFFFF) << 5)
        .chain([0xD61F0200]).collect();
    let (lo, hi) = (code.as_ptr() as u64, code.as_ptr() as u64 + 4 * code.len() as u64);
    let mut m = Machine::new(move |a| a >= lo && a < hi);
    let x: [u64; 8] = ints[..8].try_into().unwrap();
    let v: [u128; 8] = std::array::from_fn(|n| floats[n].to_bits() as u128);
    for _ in 0..3 {
        let r = m.call(lo, x, v, &ints[8..]).unwrap();
        assert_eq!(f64::from_bits(r.v0 as u64), want);
    }
}
