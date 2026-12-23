//! JIT-native NEON (src/jit/neon.rs) vs qemu, and proof that it really is native.
mod common;
use common::{assemble, InterpBackend, JitBackend, SERIAL};
use tachyon_difftest::backend::{compare_states, Backend, QemuBackend};
use tachyon_difftest::gen::random_state;
use tachyon_difftest::rng::Rng;

fn lines() -> Vec<String> {
    let mut l: Vec<String> = Vec::new();
    let mut add = |s: String| l.push(s);
    let int = ["8b", "16b", "4h", "8h", "2s", "4s"];
    let wide = |a: &str| match a { "8b" | "16b" => "8h", "4h" | "8h" => "4s", _ => "2d" };
    let two = |a: &str| if matches!(a, "16b" | "8h" | "4s") { "2" } else { "" };
    for a in int {
        let (b, h) = (a.ends_with('b'), a.ends_with('h'));
        let (w, t) = (wide(a), two(a));
        for op in ["cmhi", "cmhs", "cmtst", "sabd", "uabd", "saba", "uaba"] { add(format!("{op} v3.{a}, v4.{a}, v5.{a}")); }
        if b || h { for op in ["sqadd", "uqadd", "sqsub", "uqsub", "urhadd"] { add(format!("{op} v3.{a}, v4.{a}, v5.{a}")); } }
        if !b { for op in ["mla", "mls", "addp"] { add(format!("{op} v3.{a}, v4.{a}, v5.{a}")); } }
        for op in ["saddl", "uaddl", "ssubl", "usubl", "umull", "umlal", "umlsl"] { add(format!("{op}{t} v3.{w}, v4.{a}, v5.{a}")); }
        for op in ["saddw", "uaddw", "ssubw", "usubw"] { add(format!("{op}{t} v3.{w}, v4.{w}, v5.{a}")); }
        if b || h { for op in ["smull", "smlal", "smlsl", "sabdl", "uabdl", "sabal", "uabal"] { add(format!("{op}{t} v3.{w}, v4.{a}, v5.{a}")); } }
        for op in ["neg", "abs"] { add(format!("{op} v3.{a}, v4.{a}")); }
        for op in ["cmeq", "cmgt", "cmge", "cmle", "cmlt"] { add(format!("{op} v3.{a}, v4.{a}, #0")); }
        add(format!("xtn{t} v3.{a}, v4.{w}"));
        for op in ["zip1", "zip2", "trn1", "trn2", "uzp1", "uzp2"] { add(format!("{op} v3.{a}, v4.{a}, v5.{a}")); }
        let bits = if b { 8 } else if h { 16 } else { 32 };
        for sh in [0, 1, 5, bits - 1] { for op in ["sshll", "ushll"] { add(format!("{op}{t} v3.{w}, v4.{a}, #{sh}")); } }
        for sh in [1, 2, 7, bits] {
            for op in ["shrn", "rshrn"] { add(format!("{op}{t} v3.{a}, v4.{w}, #{sh}")); }
            if b || h {
                for op in ["sqshrn", "uqshrn", "sqshrun"] { add(format!("{op}{t} v3.{a}, v4.{w}, #{sh}")); }
                if sh > 1 { for op in ["sqrshrn", "uqrshrn", "sqrshrun"] { add(format!("{op}{t} v3.{a}, v4.{w}, #{sh}")); } }
            }
            if !b { for op in ["sshr", "ushr", "ssra", "usra"] { add(format!("{op} v3.{a}, v4.{a}, #{sh}")); } }
        }
        if !b { for sh in [0, 1, 13] { add(format!("shl v3.{a}, v4.{a}, #{sh}")); } }
        add(format!("rev64 v3.{a}, v4.{a}"));
        if b || h { add(format!("rev32 v3.{a}, v4.{a}")); }
        if b {
            for op in ["rev16", "cnt", "mvn"] { add(format!("{op} v3.{a}, v4.{a}")); }
            for op in ["bit", "bif"] { add(format!("{op} v3.{a}, v4.{a}, v5.{a}")); }
            let p = if a == "8b" { "4h" } else { "8h" };
            for op in ["uaddlp", "uadalp"] { add(format!("{op} v3.{p}, v4.{a}")); }
            add(format!("uaddlv h3, v4.{a}"));
            add(format!("addv b3, v4.{a}"));
            for i in [1, 7] { add(format!("ext v3.{a}, v4.{a}, v5.{a}, #{i}")); }
        }
        if !b {
            let e = if h { "h" } else { "s" };
            for i in 0..if h { 8 } else { 4 } {
                for op in ["mul", "mla", "mls"] { add(format!("{op} v3.{a}, v4.{a}, v5.{e}[{i}]")); }
                for op in ["umull", "umlal", "umlsl"] { add(format!("{op}{t} v3.{w}, v4.{a}, v5.{e}[{i}]")); }
                if h { for op in ["smull", "smlal", "smlsl"] { add(format!("{op}{t} v3.{w}, v4.{a}, v5.{e}[{i}]")); } }
            }
        }
    }
    add("ext v3.16b, v4.16b, v5.16b, #13".into());
    add("addv s3, v4.4s".into());
    for op in ["cmhs v3.4s, v3.4s, v4.4s", "addp v3.2d, v4.2d, v5.2d", "cmtst v3.2d, v4.2d, v5.2d", "neg v3.2d, v4.2d", "cmlt v3.2d, v4.2d, #0",
               "ushr v3.2d, v4.2d, #9", "usra v3.2d, v4.2d, #64", "shl v3.2d, v4.2d, #63", "rev32 x3, x4", "mrs x3, TPIDR_EL0"] { add(op.into()); }
    for a in ["2s", "4s", "2d"] {
        for op in ["fmla", "fmls", "frecps", "frsqrts", "fmax", "fmin", "fmaxnm", "fminnm", "fcmeq", "fcmge", "fcmgt"] { add(format!("{op} v3.{a}, v4.{a}, v5.{a}")); }
        for op in ["fcmeq", "fcmge", "fcmgt", "fcmle", "fcmlt"] { add(format!("{op} v3.{a}, v4.{a}, #0.0")); }
        add(format!("fsqrt v3.{a}, v4.{a}"));
        for i in 0..if a == "2d" { 2 } else { 4 } {
            let e = if a == "2d" { "d" } else { "s" };
            for op in ["fmla", "fmls"] { add(format!("{op} v3.{a}, v4.{a}, v5.{e}[{i}]")); }
        }
        if a != "2d" { for op in ["scvtf", "ucvtf", "fcvtzs", "fcvtzu"] { add(format!("{op} v3.{a}, v4.{a}")); } }
    }
    for op in ["fmadd", "fmsub", "fnmadd", "fnmsub"] { for r in ["s", "d"] { add(format!("{op} {r}3, {r}4, {r}5, {r}6")); } }
    for a in ["8b", "16b", "4h", "8h", "2s", "4s"] {
        let (b, h) = (a.ends_with('b'), a.ends_with('h'));
        let (w, t, bits) = (wide(a), two(a), if b { 8 } else if h { 16 } else { 32 });
        for sh in [1, 2, bits / 2, bits - 1, bits] {
            for op in ["sshr", "ushr", "ssra", "usra", "srshr", "urshr", "srsra", "ursra"] { add(format!("{op} v3.{a}, v4.{a}, #{sh}")); }
        }
        for sh in [0, 1, 5, 7] { add(format!("shl v3.{a}, v4.{a}, #{sh}")); }
        if b || h { for op in ["sqxtn", "uqxtn", "sqxtun"] { add(format!("{op}{t} v3.{a}, v4.{w}")); } }
        let pairs = match a { "8b" => "4h", "16b" => "8h", "4h" => "2s", "8h" => "4s", "2s" => "1d", _ => "2d" };
        for op in ["uaddlp", "uadalp", "saddlp", "sadalp"] { add(format!("{op} v3.{pairs}, v4.{a}")); }
        if h {
            for op in ["sqdmulh", "sqrdmulh"] {
                add(format!("{op} v3.{a}, v4.{a}, v5.{a}"));
                for i in [0, 3, 4, 7] { add(format!("{op} v3.{a}, v4.{a}, v5.h[{i}]")); }
            }
        }
    }
    for a in ["2s", "4s", "2d"] { for op in ["ushl", "sshl"] { add(format!("{op} v3.{a}, v4.{a}, v5.{a}")); } }
    for op in ["cmhi", "cmhs"] { add(format!("{op} v3.2d, v4.2d, v5.2d")); }
    for op in ["fmax", "fmin", "fmaxnm", "fminnm"] { for r in ["s", "d"] { add(format!("{op} {r}3, {r}4, {r}5")); } }
    for r in ["s", "d"] { for x in ["w", "x"] { for op in ["ucvtf", "scvtf"] { add(format!("{op} {r}3, {x}4")); } } }
    for a in ["8b", "16b", "4h", "8h", "2s", "4s"] { for op in ["smaxp", "sminp", "umaxp", "uminp", "addp"] { add(format!("{op} v3.{a}, v4.{a}, v5.{a}")); } }
    for a in ["2s", "4s", "2d"] {
        for op in ["faddp", "fmaxp", "fminp", "fmaxnmp", "fminnmp", "fabd", "fdiv", "facge", "facgt"] { add(format!("{op} v3.{a}, v4.{a}, v5.{a}")); }
        for op in ["fabs", "fneg", "frintn", "frintm", "frintp", "frintz"] { add(format!("{op} v3.{a}, v4.{a}")); }
    }
    for r in ["s", "d"] {
        for op in ["frintn", "frintm", "frintp", "frintz", "scvtf", "ucvtf"] { add(format!("{op} {r}3, {r}4")); }
        for op in ["fnmul", "fabd"] { add(format!("{op} {r}3, {r}4, {r}5")); }
        for op in ["fmul", "fmla", "fmls"] { for i in 0..2 { add(format!("{op} {r}3, {r}4, v5.{r}[{i}]")); } }
        for x in ["w", "x"] { for op in ["fcvtzs", "fcvtzu", "fcvtms", "fcvtmu", "fcvtps", "fcvtpu", "fcvtns", "fcvtnu"] { add(format!("{op} {x}3, {r}4")); } }
        for c in ["eq", "gt", "mi", "ls", "vs"] { add(format!("fccmp {r}3, {r}4, #5, {c}")); add(format!("fccmpe {r}3, {r}4, #10, {c}")); }
    }
    for x in ["w", "x"] {
        for op in ["adc", "adcs", "sbc", "sbcs"] { add(format!("{op} {x}3, {x}4, {x}5")); add(format!("{op} {x}3, {x}3, {x}zr")); }
        add(format!("rev16 {x}3, {x}4"));
    }
    for a in ["8b", "16b"] { for n in 1..=4 { for op in ["tbl", "tbx"] {
        let regs = (0..n).map(|i| format!("v{}.16b", 4 + i)).collect::<Vec<_>>().join(", ");
        for idx in ["v9", "v3"] { add(format!("{op} v3.{a}, {{ {regs} }}, {idx}.{a}")); }
    } } }
    for op in ["aese", "aesd", "aesmc", "aesimc"] { add(format!("{op} v3.16b, v4.16b")); }
    for sh in [1, 33, 64] { for op in ["ushr", "sshr", "usra", "ssra"] { add(format!("{op} d3, d4, #{sh}")); } }
    for op in ["shl d3, d4, #7", "orr v3.4s, #255", "bic v3.8h, #3, lsl #8", "orr v3.2s, #1, lsl #8", "bic v3.4h, #255",
               "mrs x3, NZCV", "msr NZCV, x4"] { add(op.into()); }
    // Destination overlapping sources.
    for s in ["mla v3.8h, v3.8h, v3.8h", "uabd v3.16b, v4.16b, v3.16b", "trn1 v3.8h, v4.8h, v3.8h", "ushll2 v3.8h, v3.16b, #1",
              "sqrshrun2 v3.16b, v3.8h, #7", "fmla v3.4s, v3.4s, v3.4s", "ext v3.16b, v3.16b, v3.16b, #4", "bit v3.16b, v4.16b, v3.16b"] { add(s.into()); }
    l
}

/// Values that sit on the edges floating-point conversions and min/max care about.
const EDGE: [u32; 20] = [
    0, 0x8000_0000, 0x3f80_0000, 0xbf80_0000, 0x3f00_0000, 0xbf00_0000, 0x4eff_ffff, 0x4f00_0000, 0xcf00_0000, 0xcf00_0001,
    0x4f7f_ffff, 0x4f80_0000, 0x7f80_0000, 0xff80_0000, 0x0080_0000, 0x0000_0001, 0x7f7f_ffff, 0x4048_f5c3, 0xc2c8_0000, 0x3400_0000,
];

#[test]
fn native_neon_matches_qemu() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    InterpBackend::shared();
    let qemu = QemuBackend::new().unwrap();
    let mut rng = Rng::new(77);
    let all = lines();
    let words = assemble(&all.iter().map(|s| s.as_str()).collect::<Vec<_>>());
    let mut bad = Vec::new();
    // TACHYON_SHARD=i/n runs every n-th instruction: each case starts a qemu.
    let shard = std::env::var("TACHYON_SHARD").unwrap_or_else(|_| "0/1".into());
    let (i, n) = shard.split_once('/').map(|(a, b)| (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap())).unwrap();
    for (l, w) in all.iter().zip(&words).skip(i).step_by(n) {
        if l.starts_with("mrs x3, TPIDR") { continue } // qemu's thread pointer is its own
        for c in 0..12 {
            let mut st = random_state(&mut rng);
            if c % 3 != 0 {
                st.fpcr = 0;
                for v in st.v.iter_mut() {
                    *v = (0..4).fold(0, |a, _| {
                        let r = rng.next_u64();
                        let x = if c % 3 == 1 { EDGE[r as usize % EDGE.len()] } else { ((r as u32 % 4001) as f32 / 16.0 - 100.0).to_bits() };
                        a << 32 | x as u128
                    });
                }
            }
            let want = qemu.run(&st, &[*w]);
            // The JIT folds MXCSR into FPSR: drop what this test's own arithmetic left there.
            unsafe { std::arch::asm!("ldmxcsr [{}]", in(reg) &0x1f80u32) };
            let d = compare_states(&want, &JitBackend.run(&st, &[*w]));
            if !d.is_empty() {
                let i = compare_states(&want, &InterpBackend::shared().run(&st, &[*w]));
                bad.push(format!("`{l}` ({w:08x}) fpcr {:x} case {c}: {} (interpreter: {i:?})", st.fpcr, d.join("; ")));
                break;
            }
        }
    }
    assert!(bad.is_empty(), "{} of {} differ:\n{}", bad.len(), all.len(), bad.join("\n"));
}

#[test]
fn neon_is_compiled_not_interpreted() {
    if !std::arch::is_x86_feature_detected!("fma") || !std::arch::is_x86_feature_detected!("sse4.2") { return }
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    InterpBackend::shared();
    let all = lines();
    let words = assemble(&all.iter().map(|s| s.as_str()).collect::<Vec<_>>());
    let mut st = random_state(&mut Rng::new(5));
    st.fpcr = 0;
    st.x[4] = 12345;
    for (i, v) in st.v.iter_mut().enumerate() { *v = 0x3f80_0000_3f80_0000_3f80_0000_3f80_0000 + ((i as u128) << 70); }
    tachyon_core::jit::set_fallback_stats(true);
    for w in &words { JitBackend.run(&st, &[*w]); }
    tachyon_core::jit::set_fallback_stats(false);
    let seen: Vec<u32> = tachyon_core::jit::fallback_report(usize::MAX).iter().map(|e| e.1).collect();
    // Left to the interpreter: 64-bit arithmetic shifts, which SSE does not have.
    let rare = |l: &str| ["saddlp v3.1d", "sadalp v3.1d", "saddlp v3.2d", "sadalp v3.2d", "sshl v3.2d"].iter().any(|p| l.starts_with(p));
    let slow: Vec<&String> = all.iter().zip(&words).filter(|(l, w)| seen.contains(w) && !rare(l)).map(|(l, _)| l).collect();
    assert!(slow.is_empty(), "interpreted: {slow:?}");
}
