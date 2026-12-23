//! JIT-native acquire/release, exclusives and spin hints vs qemu (x9 = scratch page address).
mod common;
use common::{assemble, InterpBackend, JitBackend, SERIAL};
use tachyon_difftest::backend::{compare_states, Backend, QemuBackend};
use tachyon_difftest::gen::random_state;
use tachyon_difftest::rng::Rng;

fn check(seqs: &[&[&str]], cases: usize, seed: u64) {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    InterpBackend::shared();
    let qemu = QemuBackend::new().unwrap();
    let jit = JitBackend;
    let mut rng = Rng::new(seed);
    let mut bad = Vec::new();
    for seq in seqs {
        let mut lines = vec!["movz x9, #0x60, lsl #16", "add x9, x9, #0x100", "add x10, x9, #8"];
        lines.extend_from_slice(seq);
        let words = assemble(&lines);
        for c in 0..cases {
            let st = random_state(&mut rng);
            let d = compare_states(&qemu.run(&st, &words), &jit.run(&st, &words));
            if !d.is_empty() {
                bad.push(format!("{seq:?} case {c}: {}", d.join("; ")));
                break;
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn acquire_release_match_qemu() {
    check(
        &[
            &["str x2, [x9]", "ldar x0, [x9]", "ldar w1, [x9]", "ldarb w3, [x9]", "ldarh w4, [x9]"],
            &["stlr x2, [x9]", "ldr x0, [x9]", "stlr w3, [x9, #0]", "ldr x1, [x9]"],
            &["stlrb w2, [x9]", "ldr x0, [x9]", "stlrh w3, [x10]", "ldr x1, [x10]"],
            &["stlr xzr, [x9]", "ldr x0, [x9]", "ldar xzr, [x9]"],
            &["isb", "dmb ish", "isb", "mov x0, #7"],
        ],
        40,
        31,
    );
}

#[test]
fn exclusives_match_qemu() {
    check(
        &[
            // success paths, all sizes and acquire/release variants
            &["ldxr x0, [x9]", "stxr w1, x2, [x9]", "ldr x3, [x9]"],
            &["ldaxr x0, [x9]", "stlxr w1, x2, [x9]", "ldr x3, [x9]"],
            &["ldxr w0, [x9]", "stxr w1, w2, [x9]", "ldr x3, [x9]"],
            &["ldaxr w0, [x9]", "stlxr w1, w2, [x9]", "ldr x3, [x9]"],
            &["ldxrb w0, [x9]", "stxrb w1, w2, [x9]", "ldr x3, [x9]"],
            &["ldaxrb w0, [x9]", "stlxrb w1, w2, [x9]", "ldr x3, [x9]"],
            &["ldxrh w0, [x9]", "stxrh w1, w2, [x9]", "ldr x3, [x9]"],
            &["ldaxrh w0, [x9]", "stlxrh w1, w2, [x9]", "ldr x3, [x9]"],
            // failure paths
            &["stxr w1, x2, [x9]", "ldr x3, [x9]"],                          // no monitor armed
            &["ldxr x0, [x9]", "stxr w1, x2, [x10]", "ldr x3, [x10]"],       // different address
            &["ldxr x0, [x9]", "clrex", "stxr w1, x2, [x9]", "ldr x3, [x9]"], // clrex
            &["ldxr w0, [x9]", "stxr w1, w2, [x9]", "stxr w4, w2, [x9]"],    // monitor consumed
            &["ldxr x0, [x9]", "eor x5, x0, #0xff", "str x5, [x9]", "stxr w1, x2, [x9]", "ldr x3, [x9]"],
            &["ldxr w0, [x9]", "stxr w1, wzr, [x9]", "ldr x3, [x9]"],
            // retry loop shape used by atomics: fetch_add
            &["ldaxr x0, [x9]", "add x4, x0, #5", "stlxr w1, x4, [x9]", "cbnz w1, #-12", "ldr x3, [x9]"],
        ],
        40,
        32,
    );
}

#[test]
fn lse_atomics_match_qemu() {
    check(
        &[
            &["str x2, [x9]", "ldsetal x0, x0, [x9]", "ldr x3, [x9]"],
            &["str x2, [x9]", "ldsetal x4, x5, [x9]", "ldr x3, [x9]"],
            &["str x2, [x9]", "ldset w0, w0, [x9]", "ldr x3, [x9]"],
            &["str x2, [x9]", "ldclral x0, x0, [x9]", "ldr x3, [x9]"],
            &["str x2, [x9]", "ldaddal x0, x0, [x9]", "ldr x3, [x9]"],
            &["str x2, [x9]", "ldaddal w0, w0, [x9]", "ldr x3, [x9]"],
            &["str x2, [x9]", "ldeoral x0, x1, [x9]", "ldr x3, [x9]"],
            &["str x2, [x9]", "swpal x0, x0, [x9]", "ldr x3, [x9]"],
            &["str x2, [x9]", "swpal x4, x5, [x9]", "ldr x3, [x9]"],
            &["str x2, [x9]", "ldumaxal x4, x5, [x9]", "ldr x3, [x9]"],
            &["str x2, [x9]", "ldsmin w4, w5, [x9]", "ldr x3, [x9]"],
            &["str x2, [x9]", "ldsetalb w0, w0, [x9]", "ldr x3, [x9]"],
            &["str x2, [x9]", "ldaddalh w4, w5, [x9]", "ldr x3, [x9]"],
            &["str x2, [x9]", "ldset x4, xzr, [x9]", "ldr x3, [x9]"],
            // CAS: hit and miss, register aliasing
            &["str x2, [x9]", "mov x0, x2", "casal x0, x4, [x9]", "ldr x3, [x9]"],
            &["str x2, [x9]", "casal x0, x4, [x9]", "ldr x3, [x9]"],
            &["str x2, [x9]", "mov w0, w2", "casal w0, w4, [x9]", "ldr x3, [x9]"],
            &["str x2, [x9]", "mov x0, x2", "casal x0, x0, [x9]", "ldr x3, [x9]"],
            &["str x2, [x9]", "casalb w0, w4, [x9]", "ldr x3, [x9]"],
            &["stp x2, x3, [x9]", "mov x0, x2", "mov x1, x3", "caspal x0, x1, x4, x5, [x9]", "ldp x6, x7, [x9]"],
            &["stp x2, x3, [x9]", "caspal x0, x1, x4, x5, [x9]", "ldp x6, x7, [x9]"],
        ],
        40,
        37,
    );
}

#[test]
fn bitscan_popcount_match_qemu() {
    check(
        &[
            &["clz x0, x2", "clz w1, w3", "clz x4, xzr", "clz w5, wzr"],
            &["rbit x0, x2", "clz x0, x0", "rbit w1, w3", "clz w1, w1"],
            &["fmov d0, x2", "cnt v0.8b, v0.8b", "uaddlv h0, v0.8b", "fmov w0, s0"],
            &["fmov d1, x3", "cnt v1.8b, v1.8b", "addv b1, v1.8b", "umov w1, v1.b[0]"],
            &["dup v2.2d, x2", "cnt v2.16b, v2.16b", "uaddlv h2, v2.16b", "fmov w2, s2"],
            &["ror x0, x2, #13", "ror w1, w3, #31", "eor w4, w3, w2, ror #7"],
            &["bfxil w0, w2, #3, #9", "bfxil x1, x3, #60, #4"],
            &["cmp x2, x3", "csinv x0, x2, xzr, ls", "csinv w1, w3, wzr, ne", "csinv x4, xzr, x2, eq"],
            &["cmp w2, #5", "ccmp w3, #3, #4, eq", "cset w0, ne", "ccmp x2, x3, #2, lo", "cset x1, hs"],
            &["fmov d0, x2", "fmov d1, x3", "ext v2.8b, v0.8b, v1.8b, #3", "fmov x4, d2"],
        ],
        60,
        41,
    );
}

/// Load/store-exclusive pairs must be one atomic operation: threads increment a {counter, tag}
/// pair (the head of a tagged lock-free stack), and no increment may be lost or torn.
#[test]
fn exclusive_pairs_are_atomic_under_contention() {
    const THREADS: u64 = 4;
    const ROUNDS: u64 = 100_000;
    #[repr(align(16))]
    struct Pair([u64; 2]);
    // x0 = pair, x1 = rounds; the tag must always equal the counter.
    // Branch offsets are numeric: `assemble` does not resolve labels.
    let wide = [
        "ldaxp x2, x3, [x0]",      // 0
        "cmp x2, x3",              // 1
        "b.ne #36",                // 2 -> 11
        "add x4, x2, #1",          // 3
        "add x5, x3, #1",          // 4
        "stlxp w6, x4, x5, [x0]",  // 5
        "cbnz w6, #-24",           // 6 -> 0
        "subs x1, x1, #1",         // 7
        "b.ne #-32",               // 8 -> 0
        "mov x0, #0",              // 9
        "ret",                     // 10
        // A torn read is an error only if the store-exclusive that validates it succeeds.
        "stxp w6, x2, x3, [x0]",   // 11
        "cbnz w6, #-48",           // 12 -> 0
        "mov x0, #1",              // 13
        "ret",                     // 14
    ];
    let narrow: Vec<String> = wide.iter().map(|l| {
        if l.contains("xp ") { l.replace("x2, x3", "w2, w3").replace("x4, x5", "w4, w5") } else { l.to_string() }
    }).collect();
    let narrow: Vec<&str> = narrow.iter().map(|s| s.as_str()).collect();
    for (lines, is_wide) in [(&wide[..], true), (&narrow[..], false)] {
        let code = assemble(lines);
        let (lo, hi) = (code.as_ptr() as u64, code.as_ptr() as u64 + code.len() as u64 * 4);
        for interp in [false, true] {
            let mut pair = Pair([0; 2]);
            let at = &mut pair as *mut Pair as u64;
            let torn: u64 = std::thread::scope(|s| {
                let hs: Vec<_> = (0..THREADS).map(|_| s.spawn(move || {
                    let mut m = tachyon_core::Machine::new(move |a| a >= lo && a < hi);
                    m.use_interpreter(interp);
                    m.call(lo, [at, ROUNDS, 0, 0, 0, 0, 0, 0], [0; 8], &[]).unwrap().x0
                })).collect();
                hs.into_iter().map(|h| h.join().unwrap()).sum()
            });
            let got = unsafe { std::ptr::read_volatile(&pair.0) };
            let want = THREADS * ROUNDS;
            let want = if is_wide { [want, want] } else { [want | want << 32, 0] };
            assert_eq!((torn, got), (0, want), "wide={is_wide} interp={interp}");
        }
    }
}

#[test]
fn pairs_and_compare_and_swap_match_qemu() {
    let seqs: &[&[&str]] = &[
        &["stp x2, x3, [x9]", "ldxp x4, x5, [x9]", "stxp w6, x7, x8, [x9]", "ldp x10, x11, [x9]"],
        &["stp x2, x3, [x9]", "ldaxp x4, x5, [x9]", "stlxp w6, x7, xzr, [x9]", "ldp x10, x11, [x9]", "stxp w12, x7, x8, [x9]"],
        &["stp x2, x3, [x9]", "ldxp w4, w5, [x9]", "stxp w6, w7, w8, [x9]", "ldp x10, x11, [x9]"],
        &["stp x2, x3, [x9]", "ldxp x4, x5, [x9]", "str x7, [x9, #8]", "stxp w6, x7, x8, [x9]", "ldp x10, x11, [x9]"],
        &["str x2, [x9]", "mov x4, x2", "casal x4, x5, [x9]", "ldr x3, [x9]"],
        &["str x2, [x9]", "casal x4, x5, [x9]", "ldr x3, [x9]"],
        &["str x2, [x9]", "mov x4, x2", "cas w4, w5, [x9]", "ldr x3, [x9]"],
        &["str x2, [x9]", "cas w4, w5, [x9]", "ldr x3, [x9]"],
        &["str x2, [x9]", "ldclral x4, x5, [x9]", "ldr x3, [x9]"],
        &["str x2, [x9]", "swpab w4, w5, [x9]", "swpalh w4, w6, [x9]", "ldr x3, [x9]"],
        &["str x2, [x9]", "ldaddb w4, w5, [x9]", "ldaddalh w4, w6, [x9]", "ldr x3, [x9]"],
        &["str x2, [x9]", "casalb w4, w5, [x9]", "mov x4, x2", "casb w4, w5, [x9]", "ldr x3, [x9]", "mov x4, x3", "cash w4, w5, [x9]", "ldr x3, [x9]"],
        &["str x2, [x9]", "ldclr w4, w5, [x9]", "ldr x3, [x9]"],
        &["str x2, [x9]", "ldeor x4, x5, [x9]", "ldeor w4, w6, [x9]", "ldr x3, [x9]"],
        &["str x2, [x9]", "ldset x4, xzr, [x9]", "ldset w5, w5, [x9]", "ldr x3, [x9]"],
    ];
    check(seqs, 40, 33);
}
