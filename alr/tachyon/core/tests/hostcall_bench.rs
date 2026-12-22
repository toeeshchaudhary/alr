//! Cost of a guest -> host call: `cargo test --release --test hostcall_bench -- --ignored --nocapture`
use tachyon_core::machine::{set_host_call_hook, Machine};

extern "C" fn host_add(a: u64, b: u64) -> u64 { a + b }

fn seconds(m: &mut Machine, code: &[u32], n: u64) -> f64 {
    let t = std::time::Instant::now();
    let r = m.call(code.as_ptr() as u64, [0, 0, n, host_add as usize as u64, 0, 0, 0, 0], [0; 8], &[]).unwrap();
    assert_eq!(r.x0, n);
    t.elapsed().as_secs_f64()
}

#[test]
#[ignore]
fn host_calls_per_second() {
    // stp x29,x30,[sp,#-48]!; stp x19,x20,[sp,#16]; mov x29,sp; mov x19,x2; mov x20,x3; mov x0,#0
    // 1: mov x1,#1; blr x20; subs x19,x19,#1; b.ne 1b; ldp x19,x20,[sp,#16]; ldp x29,x30,[sp],#48; ret
    let code: Vec<u32> = vec![0xA9BD7BFD, 0xA90153F3, 0x910003FD, 0xAA0203F3, 0xAA0303F4, 0xD2800000,
        0xD2800021, 0xD63F0280, 0xF1000673, 0x54FFFFA1, 0xA94153F3, 0xA8C37BFD, 0xD65F03C0];
    let (lo, hi) = (code.as_ptr() as u64, code.as_ptr() as u64 + 4 * code.len() as u64);
    let mut m = Machine::new(move |a| a >= lo && a < hi);
    let n = 5_000_000;
    seconds(&mut m, &code, 1000);
    let best = (0..5).map(|_| seconds(&mut m, &code, n)).fold(f64::MAX, f64::min);
    println!("host call: {:.1} ns", best / n as f64 * 1e9);
    set_host_call_hook(|_| false);
    let best = (0..5).map(|_| seconds(&mut m, &code, n)).fold(f64::MAX, f64::min);
    println!("with a hook that declines: {:.1} ns", best / n as f64 * 1e9);
}

/// A thread that ends leaves its translations to the next one.
#[test]
fn threads_reuse_translations() {
    // mov x0, #42; ret
    let code: Vec<u32> = vec![0xD2800540, 0xD65F03C0];
    let (lo, hi) = (code.as_ptr() as u64, code.as_ptr() as u64 + 8);
    let run = move || std::thread::spawn(move || {
        let mut m = Machine::new(move |a| a >= lo && a < hi);
        assert_eq!(m.call(lo, [0; 8], [0; 8], &[]).unwrap().x0, 42);
    }).join().unwrap();
    run();
    let before = tachyon_core::jit::jit_counters().1;
    for _ in 0..10 { run(); }
    assert_eq!(tachyon_core::jit::jit_counters().1, before);
}
