//! JIT-native ccmp/ccmn, extended-register add/sub, rbit, fmov gpr<->fp, FP register-offset
//! loads/stores vs qemu (x9 = scratch page address).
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
        let mut lines = vec!["movz x9, #0x60, lsl #16", "add x9, x9, #0x100"];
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
fn conditional_compare() {
    let mut v: Vec<Vec<String>> = Vec::new();
    for cond in ["eq", "ne", "cs", "cc", "mi", "pl", "vs", "vc", "hi", "ls", "ge", "lt", "gt", "le", "al"] {
        for nzcv in [0, 5, 10, 15] {
            v.push(vec![
                "cmp x0, x1".into(),
                format!("ccmp x2, x3, #{nzcv}, {cond}"),
                "cset x4, hs".into(),
                "cset x5, eq".into(),
                "cset x6, mi".into(),
                "cset x7, vs".into(),
            ]);
        }
    }
    v.push(vec!["cmp x0, x1".into(), "ccmp w2, #7, #3, ne".into(), "ccmn x3, #31, #8, eq".into(), "ccmn w4, w5, #1, lt".into(), "cset x6, hi".into()]);
    v.push(vec!["subs x0, x1, x2".into(), "ccmp x3, x4, #0, hi".into(), "ccmp x5, x6, #2, ge".into(), "cset x7, cc".into()]);
    let refs: Vec<Vec<&str>> = v.iter().map(|s| s.iter().map(|x| x.as_str()).collect()).collect();
    let seqs: Vec<&[&str]> = refs.iter().map(|s| s.as_slice()).collect();
    check(&seqs, 30, 41);
}

#[test]
fn extended_register_arith() {
    let mut v: Vec<Vec<String>> = Vec::new();
    for op in ["add", "adds", "sub", "subs"] {
        for ext in ["uxtb", "uxth", "uxtw", "uxtx", "sxtb", "sxth", "sxtw", "sxtx"] {
            for amt in [0, 1, 4] {
                let r = if ext.ends_with('x') { "x2" } else { "w2" };
                v.push(vec![format!("{op} x0, x1, {r}, {ext} #{amt}")].into_iter().chain([ "cset x5, cs".to_string(), "cset x6, vs".to_string()]).collect());
            }
        }
    }
    v.push(vec!["add x0, sp, w2, uxtw #2".into(), "add x4, sp, x3, uxtx #1".into(), "sub x5, sp, w3, sxtw".into()]);
    v.push(vec!["cmp x1, w2, sxtw".into(), "cset x0, lt".into(), "cmn w1, w2, uxtb #2".into(), "cset x3, mi".into()]);
    v.push(vec!["add w0, w1, w2, uxtb #3".into(), "sub w3, w4, w5, sxth #2".into()]);
    let refs: Vec<Vec<&str>> = v.iter().map(|s| s.iter().map(|x| x.as_str()).collect()).collect();
    let seqs: Vec<&[&str]> = refs.iter().map(|s| s.as_slice()).collect();
    check(&seqs, 20, 42);
}

#[test]
fn rbit_and_fmov() {
    check(
        &[
            &["rbit x0, x1", "rbit w2, w3", "rbit x4, x4"],
            &["rbit w0, w0", "rbit x5, xzr"],
            &["fmov x0, d1", "fmov w2, s3", "fmov d4, x5", "fmov s6, w7", "fmov x8, d4", "fmov w10, s6"],
            &["fmov d0, xzr", "fmov s1, wzr", "fmov x2, d0"],
            &["ldr q0, [x9]", "fmov d0, x1", "fmov x2, d0", "str q0, [x9, #16]"],
        ],
        40,
        43,
    );
}

#[test]
fn fp_register_offset_loads_and_stores() {
    check(
        &[
            &["mov x10, #3", "ldr b0, [x9, x10]", "ldr h1, [x9, x10, lsl #1]", "ldr s2, [x9, x10, lsl #2]", "ldr d3, [x9, x10, lsl #3]", "ldr q4, [x9, x10, lsl #4]"],
            &["mov x10, #5", "str b0, [x9, x10]", "str h1, [x9, x10, lsl #1]", "str s2, [x9, x10, lsl #2]", "str d3, [x9, x10, lsl #3]", "str q4, [x9, x10, lsl #4]", "ldr q5, [x9, #32]"],
            &["mov w10, #-2", "ldr d0, [x9, w10, sxtw #3]", "ldr s1, [x9, w10, sxtw]", "mov w11, #4", "ldr q2, [x9, w11, uxtw #4]"],
        ],
        40,
        44,
    );
}

#[test]
fn fmov_immediate() {
    check(
        &[
            &["fmov s1, #1.0"],
            &["fmov d2, #-2.5"],
            &["fmov s3, #0.125", "fmov d4, #31.0"],
            &["fmov d5, #-0.5", "fmov s5, #8.0"],
        ],
        8,
        0x1f0a,
    );
}

#[test]
fn vector_fp_arith() {
    check(
        &[
            &["fadd v1.4s, v2.4s, v3.4s"],
            &["fsub v1.2d, v2.2d, v3.2d"],
            &["fmul v4.4s, v5.4s, v6.4s"],
            &["fmul v4.2d, v5.2d, v6.2d"],
            &["fdiv v7.4s, v8.4s, v9.4s"],
            &["fdiv v7.2d, v8.2d, v9.2d"],
            &["fadd v10.2s, v11.2s, v12.2s"],
            &["fmul v10.2s, v10.2s, v10.2s"],
            &["fsub v13.2s, v14.2s, v15.2s"],
            &["movi v1.4s, #0x80, lsl #24", "fmul v2.4s, v2.4s, v1.4s", "fadd v3.4s, v2.4s, v3.4s"],
            &["cmp x1, x2", "fcsel s3, s4, s5, ne"],
            &["cmp x1, x2", "fcsel d3, d4, d5, lt"],
            &["cmp x3, x3", "fcsel s6, s7, s8, eq"],
            &["cmp x1, x2", "fcsel d9, d9, d10, hi"],
            &["cmp x1, x2", "fcsel s9, s10, s9, ge"],
            &["faddp s1, v2.2s"],
            &["faddp d1, v2.2d"],
            &["faddp d3, v3.2d"],
            &["fmov v1.4s, #1.0", "fdiv v2.4s, v1.4s, v0.4s", "faddp s3, v2.2s"],
            &["fmul v4.4s, v5.4s, v6.s[0]"],
            &["fmul v4.4s, v5.4s, v6.s[3]"],
            &["fmul v4.2s, v5.2s, v6.s[1]"],
            &["fmul v4.2d, v5.2d, v6.d[0]"],
            &["fmul v4.2d, v5.2d, v6.d[1]"],
            &["fmul v4.4s, v4.4s, v4.s[2]"],
            &["fmul v20.4s, v21.4s, v31.s[1]"],
            // Inf - Inf, 0 * Inf and denormal inputs go through the slow path/exception flags.
            &["fmov v1.4s, #1.0", "fdiv v2.4s, v1.4s, v0.4s", "fsub v3.4s, v2.4s, v2.4s"],
            &["movi v5.2d, #0xffffffff00000000", "fmul v6.4s, v5.4s, v5.4s"],
        ],
        300,
        0x5e11,
    );
}

#[test]
fn crc32_family() {
    check(
        &[
            &["crc32b w1, w2, w3"],
            &["crc32h w1, w2, w3"],
            &["crc32w w1, w2, w3"],
            &["crc32x w1, w2, x3"],
            &["crc32cb w4, w5, w6"],
            &["crc32ch w4, w5, w6"],
            &["crc32cw w4, w5, w6"],
            &["crc32cx w4, w5, x6"],
            &["crc32x w0, w0, x0", "crc32cx w1, w0, x1"],
        ],
        200,
        0xc2c3,
    );
}

/// What `__clear_cache` (compiler-rt / libgcc) executes after generating code: read CTR_EL0 for the
/// line sizes, clean the D-cache and invalidate the I-cache by address. None of it may fault.
#[test]
fn cache_maintenance_sequence_does_not_fault() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    InterpBackend::shared();
    let mut rng = Rng::new(0xcac4e);
    let words = assemble(&[
        "movz x9, #0x60, lsl #16",
        "add x9, x9, #0x100",
        "mrs x0, ctr_el0",
        "dc cvau, x9",
        "dsb ish",
        "ic ivau, x9",
        "dsb ish",
        "isb",
        "dc cvac, x9",
        "dc civac, x9",
    ]);
    for backend in [InterpBackend::shared() as &dyn Backend, &JitBackend as &dyn Backend] {
        let st = random_state(&mut rng);
        let out = backend.run(&st, &words); // a fault panics inside the backend
        let ctr = out.x[0];
        // DminLine/IminLine (log2 words) must be sane for loops that step by the line size.
        assert!((ctr & 0xF) >= 2 && ((ctr >> 16) & 0xF) >= 2 && ctr != 0, "CTR_EL0 = {ctr:#x}");
    }
}

#[test]
fn lse_cas_casp_ldapr() {
    // x9 = scratch (16-byte aligned); seed memory, then compare-and-swap with random expected/new values,
    // sometimes with the expected value equal to memory so both outcomes occur.
    let setup = ["movz x9, #0x60, lsl #16", "ldr x10, [x9]", "ldr x11, [x9, #8]"];
    let mut cases: Vec<Vec<&str>> = Vec::new();
    for body in [
        &["casb w1, w2, [x9]"][..], &["cash w1, w2, [x9]"], &["cas w1, w2, [x9]"], &["cas x1, x2, [x9]"],
        &["casab w1, w2, [x9]"], &["casalh w1, w2, [x9]"], &["casl x1, x2, [x9]"], &["casal w1, w2, [x9]"],
        &["mov x1, x10", "cas x1, x2, [x9]"],                 // expected == memory: swap succeeds
        &["mov w1, w10", "cas w1, w2, [x9]"],
        &["mov x4, x10", "mov x5, x11", "casp x4, x5, x2, x3, [x9]"],        // success
        &["casp x4, x5, x2, x3, [x9]"],                                       // (almost surely) failure
        &["mov w4, w10", "lsr x12, x10, #32", "mov w5, w12", "casp w4, w5, w2, w3, [x9]"],
        &["caspal x6, x7, x2, x3, [x9]"],
        &["ldaprb w1, [x9]"], &["add x13, x9, #2", "ldaprh w1, [x13]"], &["add x13, x9, #4", "ldapr w1, [x13]"], &["ldapr x1, [x9]"],
    ] {
        let mut v: Vec<&str> = setup.to_vec();
        v.extend_from_slice(body);
        cases.push(v);
    }
    let refs: Vec<&[&str]> = cases.iter().map(|v| v.as_slice()).collect();
    check(&refs, 100, 0xca5);
}
