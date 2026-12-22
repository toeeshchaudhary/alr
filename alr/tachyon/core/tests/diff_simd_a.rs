mod common;

fn run(lines: &[String], cases: usize, seed: u64) {
    let refs: Vec<&str> = lines.iter().map(|s| s.as_str()).collect();
    let bad = common::check_asm(&refs, cases, seed);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn three_same_integer() {
    let ops = [
        "add", "sub", "mul", "mla", "mls", "and", "orr", "eor", "bic", "orn", "bsl",
        "bit", "bif", "cmeq", "cmgt", "cmge", "cmhi", "cmhs", "cmtst", "smax", "smin",
        "umax", "umin", "sabd", "uabd", "saba", "uaba", "shadd", "uhadd", "shsub",
        "uhsub", "srhadd", "urhadd", "sqadd", "uqadd", "sqsub", "uqsub", "sshl", "ushl",
        "srshl", "urshl", "sqshl", "uqshl", "sqrshl", "uqrshl", "addp", "smaxp", "sminp",
        "umaxp", "uminp", "sqdmulh", "sqrdmulh", "sqrdmlah", "sqrdmlsh",
    ];
    let mut lines = Vec::new();
    let bitwise = ["and", "orr", "eor", "bic", "orn", "bsl", "bit", "bif"];
    for op in ops {
        if bitwise.contains(&op) {
            lines.push(format!("{op} v0.8b, v1.8b, v2.8b"));
            lines.push(format!("{op} v0.16b, v1.16b, v2.16b"));
            continue;
        }
        if ["sqdmulh", "sqrdmulh", "sqrdmlah", "sqrdmlsh"].contains(&op) {
            for arr in ["4h", "8h", "2s", "4s"] {
                lines.push(format!("{op} v0.{arr}, v1.{arr}, v2.{arr}"));
            }
            continue;
        }
        if op == "pmul" {
            continue;
        }
        for arr in ["8b", "16b", "4h", "8h", "2s", "4s"] {
            lines.push(format!("{op} v0.{arr}, v1.{arr}, v2.{arr}"));
        }
        if ["add", "sub", "cmeq", "cmgt", "cmge", "cmhi", "cmhs", "cmtst", "sqadd",
            "uqadd", "sqsub", "uqsub", "sshl", "ushl", "srshl", "urshl", "sqshl", "uqshl",
            "sqrshl", "uqrshl"].contains(&op) {
            lines.push(format!("{op} v0.2d, v1.2d, v2.2d"));
        }
    }
    run(&lines, 6, 101);
}

#[test]
fn three_same_scalar_integer() {
    let lines: Vec<String> = [
        "add d0, d1, d2",
        "sub d0, d1, d2",
        "cmeq d0, d1, d2",
        "cmgt d0, d1, d2",
        "cmge d0, d1, d2",
        "cmhi d0, d1, d2",
        "cmhs d0, d1, d2",
        "cmtst d0, d1, d2",
        "sqadd d0, d1, d2",
        "uqadd d0, d1, d2",
        "sqsub d0, d1, d2",
        "uqsub d0, d1, d2",
        "sshl d0, d1, d2",
        "ushl d0, d1, d2",
        "srshl d0, d1, d2",
        "urshl d0, d1, d2",
        "sqshl d0, d1, d2",
        "uqshl d0, d1, d2",
        "sqrshl d0, d1, d2",
        "uqrshl d0, d1, d2",
        "sqdmulh h0, h1, h2",
        "sqrdmulh h0, h1, h2",
        "sqdmulh s0, s1, s2",
        "sqrdmulh s0, s1, s2",
        "sqrdmlah h0, h1, h2",
        "sqrdmlsh h0, h1, h2",
        "sqrdmlah s0, s1, s2",
        "sqrdmlsh s0, s1, s2",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    run(&lines, 8, 102);
}

#[test]
fn two_reg_misc_integer() {
    let mut lines = Vec::new();
    for op in ["rev64", "rev32", "rev16"] {
        let arrs: &[&str] = match op {
            "rev64" => &["8b", "16b", "4h", "8h", "2s", "4s"],
            "rev32" => &["8b", "16b", "4h", "8h"],
            _ => &["8b", "16b"],
        };
        for a in arrs {
            lines.push(format!("{op} v0.{a}, v1.{a}"));
        }
    }
    for a in ["8b", "16b"] {
        lines.push(format!("rbit v0.{a}, v1.{a}"));
        lines.push(format!("mvn v0.{a}, v1.{a}"));
        lines.push(format!("cnt v0.{a}, v1.{a}"));
    }
    for op in ["saddlp", "uaddlp"] {
        for a in ["4h", "8h", "2s", "4s", "1d", "2d"] {
            if a == "1d" {
                lines.push(format!("{op} v0.1d, v1.2s"));
            } else {
                lines.push(format!("{op} v0.{a}, v1.{}", match a {
                    "4h" => "8b", "8h" => "16b", "2s" => "4h", "4s" => "8h", _ => "4s",
                }));
            }
        }
    }
    for op in ["sadalp", "uadalp"] {
        for a in ["4h", "8h", "2s", "4s", "1d", "2d"] {
            if a == "1d" {
                lines.push(format!("{op} v0.1d, v1.2s"));
            } else {
                lines.push(format!("{op} v0.{a}, v1.{}", match a {
                    "4h" => "8b", "8h" => "16b", "2s" => "4h", "4s" => "8h", _ => "4s",
                }));
            }
        }
    }
    for op in ["clz", "cls"] {
        for a in ["8b", "16b", "4h", "8h", "2s", "4s"] {
            lines.push(format!("{op} v0.{a}, v1.{a}"));
        }
    }
    for op in ["sqabs", "sqneg", "abs", "neg", "suqadd", "usqadd"] {
        for a in ["8b", "16b", "4h", "8h", "2s", "4s", "2d"] {
            lines.push(format!("{op} v0.{a}, v1.{a}"));
        }
    }
    for op in ["cmgt", "cmge", "cmeq", "cmle", "cmlt"] {
        for a in ["8b", "16b", "4h", "8h", "2s", "4s", "2d"] {
            lines.push(format!("{op} v0.{a}, v1.{a}, #0"));
        }
    }
    for (op, dst) in [("xtn", "8b"), ("xtn2", "16b")] {
        lines.push(format!("{op} v0.{dst}, v1.8h"));
    }
    lines.push("xtn v0.4h, v1.4s".into());
    lines.push("xtn2 v0.8h, v1.4s".into());
    lines.push("xtn v0.2s, v1.2d".into());
    for op in ["sqxtn", "uqxtn", "sqxtun"] {
        lines.push(format!("{op} v0.8b, v1.8h"));
        lines.push(format!("{op}2 v0.16b, v1.8h"));
        lines.push(format!("{op} v0.4h, v1.4s"));
        lines.push(format!("{op}2 v0.8h, v1.4s"));
        lines.push(format!("{op} v0.2s, v1.2d"));
    }
    lines.push("shll v0.8h, v1.8b, #8".into());
    lines.push("shll v0.4s, v1.4h, #16".into());
    lines.push("shll v0.2d, v1.2s, #32".into());
    lines.push("shll2 v0.8h, v1.16b, #8".into());
    lines.push("shll2 v0.4s, v1.8h, #16".into());
    lines.push("shll2 v2.2d, v2.4s, #32".into());
    run(&lines, 6, 103);
}

#[test]
fn three_diff_integer() {
    let mut lines = Vec::new();
    let widen: &[(&str, &str, &str, &str)] = &[
        ("8h", "8b", "8h", "16b"),
        ("4s", "4h", "4s", "8h"),
        ("2d", "2s", "2d", "4s"),
    ];
    for op in ["saddl", "uaddl", "ssubl", "usubl", "sabdl", "uabdl", "smull", "umull",
               "smlal", "umlal", "smlsl", "umlsl", "sabal", "uabal"] {
        for (d, s, _, sfull) in widen {
            lines.push(format!("{op} v0.{d}, v1.{s}, v2.{s}"));
            lines.push(format!("{op}2 v0.{d}, v1.{sfull}, v2.{sfull}"));
        }
    }
    for op in ["saddw", "uaddw", "ssubw", "usubw"] {
        for (d, s, _, sfull) in widen {
            lines.push(format!("{op} v0.{d}, v1.{d}, v2.{s}"));
            lines.push(format!("{op}2 v0.{d}, v1.{d}, v2.{sfull}"));
        }
    }
    for op in ["addhn", "raddhn", "subhn", "rsubhn"] {
        lines.push(format!("{op} v0.8b, v1.8h, v2.8h"));
        lines.push(format!("{op}2 v0.16b, v1.8h, v2.8h"));
        lines.push(format!("{op} v0.4h, v1.4s, v2.4s"));
        lines.push(format!("{op}2 v0.8h, v1.4s, v2.4s"));
        lines.push(format!("{op} v0.2s, v1.2d, v2.2d"));
    }
    for op in ["sqdmlal", "sqdmlsl", "sqdmull"] {
        for (d, s, _, sfull) in &widen[1..] {
            lines.push(format!("{op} v0.{d}, v1.{s}, v2.{s}"));
            lines.push(format!("{op}2 v0.{d}, v1.{sfull}, v2.{sfull}"));
        }
    }
    // pmull
    lines.push("pmull v0.8h, v1.8b, v2.8b".into());
    lines.push("pmull2 v0.8h, v1.16b, v2.16b".into());
    lines.push("pmull v0.1q, v1.1d, v2.1d".into());
    lines.push("pmull2 v0.1q, v1.2d, v2.2d".into());
    run(&lines, 6, 104);
}

#[test]
fn shift_imm_integer() {
    let mut lines = Vec::new();
    // regular shifts by small/legal immediate
    let arrs = ["8b", "16b", "4h", "8h", "2s", "4s", "2d"];
    for op in ["sshr", "ushr", "ssra", "usra", "srshr", "urshr", "srsra", "ursra",
               "sri", "shl", "sli"] {
        for a in arrs {
            if a == "2d" && matches!(op, "shl" | "sli") {
                lines.push(format!("{op} v0.{a}, v1.{a}, #7"));
            } else if a == "2d" {
                lines.push(format!("{op} v0.{a}, v1.{a}, #7"));
            } else {
                lines.push(format!("{op} v0.{a}, v1.{a}, #3"));
            }
        }
    }
    for op in ["sqshl", "uqshl", "sqshlu"] {
        for a in arrs {
            if op == "sqshlu" && a == "2d" {
                lines.push(format!("{op} v0.{a}, v1.{a}, #3"));
            } else {
                lines.push(format!("{op} v0.{a}, v1.{a}, #3"));
            }
        }
    }
    for op in ["shrn", "rshrn", "sqshrn", "sqrshrn", "uqshrn", "uqrshrn", "sqshrun", "sqrshrun"] {
        lines.push(format!("{op} v0.8b, v1.8h, #3"));
        lines.push(format!("{op}2 v0.16b, v1.8h, #3"));
        lines.push(format!("{op} v0.4h, v1.4s, #3"));
        lines.push(format!("{op}2 v0.8h, v1.4s, #3"));
        lines.push(format!("{op} v0.2s, v1.2d, #3"));
    }
    for op in ["sshll", "ushll"] {
        lines.push(format!("{op} v0.8h, v1.8b, #3"));
        lines.push(format!("{op}2 v0.8h, v1.16b, #3"));
        lines.push(format!("{op} v0.4s, v1.4h, #3"));
        lines.push(format!("{op}2 v0.4s, v1.8h, #3"));
        lines.push(format!("{op} v0.2d, v1.2s, #3"));
        lines.push(format!("{op}2 v0.2d, v1.4s, #3"));
    }
    run(&lines, 6, 105);
}

#[test]
fn shift_scalar_integer() {
    let lines: Vec<String> = [
        "sshr d0, d1, #7", "ushr d0, d1, #7", "ssra d0, d1, #7", "usra d0, d1, #7",
        "srshr d0, d1, #7", "urshr d0, d1, #7", "srsra d0, d1, #7", "ursra d0, d1, #7",
        "sri d0, d1, #7", "shl d0, d1, #7", "sli d0, d1, #7",
        "sqshl b0, b1, #3", "sqshl h0, h1, #3", "sqshl s0, s1, #3", "sqshl d0, d1, #3",
        "uqshl b0, b1, #3", "uqshl h0, h1, #3", "uqshl s0, s1, #3", "uqshl d0, d1, #3",
        "sqshlu b0, b1, #3", "sqshlu h0, h1, #3", "sqshlu s0, s1, #3", "sqshlu d0, d1, #3",
        "sqshrun b0, h1, #3", "sqrshrun b0, h1, #3", "sqshrn b0, h1, #3", "sqrshrn b0, h1, #3",
        "uqshrn b0, h1, #3", "uqrshrn b0, h1, #3",
        "sqshrn h0, s1, #3", "sqrshrn h0, s1, #3", "uqshrn h0, s1, #3", "uqrshrn h0, s1, #3",
        "sqshrn s0, d1, #3", "sqrshrn s0, d1, #3", "uqshrn s0, d1, #3", "uqrshrn s0, d1, #3",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    run(&lines, 8, 106);
}

#[test]
fn across_and_pair_integer() {
    let mut lines = Vec::new();
    for op in ["addv", "smaxv", "umaxv", "sminv", "uminv", "saddlv", "uaddlv"] {
        for a in ["8b", "16b", "4h", "8h", "4s"] {
            if op == "addv" && a == "2d" { continue; }
            let dst = match op {
                "saddlv" | "uaddlv" => match a { "8b" | "16b" => "h", "4h" | "8h" => "s", _ => "d" },
                _ => match a { "8b" => "b", "16b" => "b", "4h" | "8h" => "h", _ => "s" },
            };
            lines.push(format!("{op} {dst}0, v1.{a}"));
        }
    }
    lines.push("addp d0, v1.2d".into());
    // dot
    lines.push("sdot v0.2s, v1.8b, v2.8b".into());
    lines.push("sdot v0.4s, v1.16b, v2.16b".into());
    lines.push("udot v0.2s, v1.8b, v2.8b".into());
    lines.push("udot v0.4s, v1.16b, v2.16b".into());
    run(&lines, 6, 107);
}

#[test]
fn three_same_fp() {
    let mut lines = Vec::new();
    let ops = ["fadd", "fsub", "fmul", "fdiv", "fmax", "fmin", "fmaxnm", "fminnm",
               "fmla", "fmls", "faddp", "fabd", "fmaxp", "fminp", "fmaxnmp", "fminnmp",
               "fcmeq", "fcmge", "fcmgt", "facge", "facgt", "frecps", "frsqrts", "fmulx"];
    for op in ops {
        for arr in ["4h", "8h", "2s", "4s", "2d"] {
            lines.push(format!("{op} v0.{arr}, v1.{arr}, v2.{arr}"));
        }
    }
    // scalar forms available in the AdvSIMD scalar three-same space
    for op in ["fabd", "fcmeq", "fcmge", "fcmgt", "facge", "facgt", "frecps", "frsqrts", "fmulx"] {
        for r in ["h", "s", "d"] {
            lines.push(format!("{op} {r}0, {r}1, {r}2"));
        }
    }
    run(&lines, 5, 201);
}

#[test]
fn two_reg_fp() {
    let mut lines = Vec::new();
    for op in ["fabs", "fneg", "fsqrt", "frecpe", "frsqrte", "frintn", "frintp", "frintm",
               "frintz", "frinta", "frintx", "frinti", "fcvtns", "fcvtnu", "fcvtps", "fcvtpu",
               "fcvtms", "fcvtmu", "fcvtzs", "fcvtzu", "fcvtas", "fcvtau", "scvtf", "ucvtf"] {
        for arr in ["4h", "8h", "2s", "4s", "2d"] {
            lines.push(format!("{op} v0.{arr}, v1.{arr}"));
        }
    }
    for op in ["urecpe", "ursqrte"] {
        lines.push(format!("{op} v0.2s, v1.2s"));
        lines.push(format!("{op} v0.4s, v1.4s"));
    }
    for op in ["fcmgt", "fcmge", "fcmeq", "fcmle", "fcmlt"] {
        for arr in ["4h", "8h", "2s", "4s", "2d"] {
            lines.push(format!("{op} v0.{arr}, v1.{arr}, #0.0"));
        }
    }
    // scalar AdvSIMD-only forms
    for op in ["frecpe", "frsqrte", "frecpx"] {
        for r in ["h", "s", "d"] {
            lines.push(format!("{op} {r}0, {r}1"));
        }
    }
    run(&lines, 5, 202);
}

#[test]
fn fp_convert() {
    let lines: Vec<String> = [
        "fcvtn v0.4h, v1.4s", "fcvtn2 v0.8h, v1.4s",
        "fcvtn v0.2s, v1.2d", "fcvtn2 v0.4s, v1.2d",
        "fcvtl v0.4s, v1.4h", "fcvtl2 v0.4s, v1.8h",
        "fcvtl v0.2d, v1.2s", "fcvtl2 v0.2d, v1.4s",
        "fcvtxn v0.2s, v1.2d", "fcvtxn2 v0.4s, v1.2d",
        "fcvtxn s0, d1",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    run(&lines, 10, 203);
}

#[test]
fn fixed_conv_shift() {
    let mut lines = Vec::new();
    for op in ["scvtf", "ucvtf", "fcvtzs", "fcvtzu"] {
        for (arr, sh) in [("4h", 3), ("8h", 7), ("2s", 5), ("4s", 12), ("2d", 20)] {
            lines.push(format!("{op} v0.{arr}, v1.{arr}, #{sh}"));
        }
        lines.push(format!("{op} h0, h1, #3"));
        lines.push(format!("{op} s0, s1, #5"));
        lines.push(format!("{op} d0, d1, #20"));
        lines.push(format!("{op} h0, h1, #16"));
        lines.push(format!("{op} s0, s1, #32"));
        lines.push(format!("{op} d0, d1, #64"));
    }
    run(&lines, 8, 204);
}

#[test]
fn across_fp_and_scalar_pair() {
    let mut lines = Vec::new();
    for op in ["fmaxv", "fminv", "fmaxnmv", "fminnmv"] {
        lines.push(format!("{op} s0, v1.4s"));
        lines.push(format!("{op} h0, v1.4h"));
        lines.push(format!("{op} h0, v1.8h"));
    }
    for op in ["faddp", "fmaxp", "fminp", "fmaxnmp", "fminnmp"] {
        lines.push(format!("{op} s0, v1.2s"));
        lines.push(format!("{op} d0, v1.2d"));
        lines.push(format!("{op} h0, v1.2h"));
    }
    run(&lines, 6, 205);
}

#[test]
fn by_element_ops() {
    let mut lines = Vec::new();
    for op in ["fmla", "fmls", "fmul", "fmulx"] {
        lines.push(format!("{op} v0.4h, v1.4h, v2.h[3]"));
        lines.push(format!("{op} v0.8h, v1.8h, v2.h[7]"));
        lines.push(format!("{op} v0.2s, v1.2s, v2.s[1]"));
        lines.push(format!("{op} v0.4s, v1.4s, v2.s[3]"));
        lines.push(format!("{op} v0.2d, v1.2d, v2.d[1]"));
        lines.push(format!("{op} s0, s1, v2.s[2]"));
        lines.push(format!("{op} d0, d1, v2.d[0]"));
    }
    for op in ["mla", "mls", "mul"] {
        lines.push(format!("{op} v0.4h, v1.4h, v2.h[3]"));
        lines.push(format!("{op} v0.8h, v1.8h, v2.h[7]"));
        lines.push(format!("{op} v0.2s, v1.2s, v2.s[1]"));
        lines.push(format!("{op} v0.4s, v1.4s, v2.s[3]"));
    }
    for op in ["smlal", "umlal", "smlsl", "umlsl", "smull", "umull"] {
        lines.push(format!("{op} v0.4s, v1.4h, v2.h[3]"));
        lines.push(format!("{op}2 v0.4s, v1.8h, v2.h[3]"));
        lines.push(format!("{op} v0.2d, v1.2s, v2.s[1]"));
        lines.push(format!("{op}2 v0.2d, v1.4s, v2.s[1]"));
    }
    for op in ["sqdmlal", "sqdmlsl", "sqdmull"] {
        lines.push(format!("{op} v0.4s, v1.4h, v2.h[3]"));
        lines.push(format!("{op}2 v0.4s, v1.8h, v2.h[3]"));
        lines.push(format!("{op} v0.2d, v1.2s, v2.s[1]"));
        lines.push(format!("{op} s0, h1, v2.h[3]"));
        lines.push(format!("{op} d0, s1, v2.s[1]"));
    }
    for op in ["sqdmulh", "sqrdmulh", "sqrdmlah", "sqrdmlsh"] {
        lines.push(format!("{op} v0.4h, v1.4h, v2.h[2]"));
        lines.push(format!("{op} v0.8h, v1.8h, v2.h[5]"));
        lines.push(format!("{op} v0.2s, v1.2s, v2.s[1]"));
        lines.push(format!("{op} v0.4s, v1.4s, v2.s[3]"));
    }
    lines.push("sdot v0.2s, v1.8b, v2.4b[1]".into());
    lines.push("sdot v0.4s, v1.16b, v2.4b[2]".into());
    lines.push("udot v0.2s, v1.8b, v2.4b[0]".into());
    lines.push("udot v0.4s, v1.16b, v2.4b[3]".into());
    run(&lines, 6, 206);
}

#[test]
fn extra_scalar_and_edge() {
    let mut lines = Vec::new();
    // Scalar AdvSIMD two-register FP forms
    for op in ["fcvtns", "fcvtnu", "fcvtps", "fcvtpu", "fcvtms", "fcvtmu", "fcvtzs",
               "fcvtzu", "fcvtas", "fcvtau", "scvtf", "ucvtf"] {
        for r in ["h", "s", "d"] {
            lines.push(format!("{op} {r}0, {r}1"));
        }
    }
    for op in ["fcmgt", "fcmge", "fcmeq", "fcmle", "fcmlt"] {
        for r in ["h", "s", "d"] {
            lines.push(format!("{op} {r}0, {r}1, #0.0"));
        }
    }
    // scalar integer-by-element operations
    for op in ["sqdmulh", "sqrdmulh", "sqrdmlah", "sqrdmlsh"] {
        lines.push(format!("{op} h0, h1, v2.h[3]"));
        lines.push(format!("{op} s0, s1, v2.s[1]"));
    }
    // scalar sqrdmlah FP16-space encoding (if selected by llvm)
    lines.push("sqrdmlah h0, h1, h2".into());
    // dot by element with high index on the 64-bit form
    lines.push("sdot v0.2s, v1.8b, v2.4b[2]".into());
    lines.push("udot v0.2s, v1.8b, v2.4b[3]".into());
    // fixed-point edge shifts
    for op in ["scvtf", "ucvtf", "fcvtzs", "fcvtzu"] {
        for sh in [1, 8, 10, 11, 14, 15, 16] {
            lines.push(format!("{op} v0.4h, v1.4h, #{sh}"));
        }
        for sh in [1, 16, 23, 24, 25, 31, 32] {
            lines.push(format!("{op} v0.2s, v1.2s, #{sh}"));
        }
        for sh in [1, 52, 53, 63, 64] {
            lines.push(format!("{op} v0.2d, v1.2d, #{sh}"));
        }
    }
    // scalar shift edge amounts
    for sh in [1, 2, 4, 8] {
        lines.push(format!("sqshrn b0, h1, #{sh}"));
        lines.push(format!("uqshrn b0, h1, #{sh}"));
        lines.push(format!("sqrshrun b0, h1, #{sh}"));
    }
    for sh in [1, 8, 15] {
        lines.push(format!("sshll v0.4s, v1.4h, #{sh}"));
    }
    for sh in [1, 8, 16] {
        lines.push(format!("shrn v0.4h, v1.4s, #{sh}"));
    }
    lines.push("addp d0, v1.2d".into());
    run(&lines, 8, 301);
}

#[test]
fn urecpe_ursqrte_random() {
    let mut lines = Vec::new();
    for arr in ["2s", "4s"] {
        lines.push(format!("urecpe v0.{arr}, v1.{arr}"));
        lines.push(format!("ursqrte v0.{arr}, v1.{arr}"));
    }
    run(&lines, 40, 302);
}

#[test]
fn neon_streams_filtered() {
    use tachyon_a64::{decode, Insn};
    use tachyon_difftest::backend::{compare_states, Backend, QemuBackend};
    use tachyon_difftest::gen::{gen_stream, random_state, Category};
    use tachyon_difftest::rng::Rng;
    let _g = common::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let qemu = QemuBackend::new().expect("qemu");
    let interp = common::InterpBackend::shared();
    let mut rng = Rng::new(4242);
    let mut tested = 0usize;
    let mut owned_words = 0usize;
    for i in 0..250 {
        let mut st = random_state(&mut rng);
        let words = gen_stream(&mut rng, Category::Neon, &mut st, 10);
        let keep: Vec<u32> = words
            .into_iter()
            .filter(|&w| matches!(
                decode(w),
                Insn::SimdThreeSame { .. }
                    | Insn::SimdThreeSameFp { .. }
                    | Insn::SimdTwoReg { .. }
                    | Insn::SimdFpTwoReg { .. }
                    | Insn::SimdFpConvert { .. }
                    | Insn::SimdThreeDiff { .. }
                    | Insn::SimdShiftImm { .. }
                    | Insn::SimdScalarShiftImm { .. }
                    | Insn::SimdAcross { .. }
                    | Insn::SimdAcrossFp { .. }
                    | Insn::SimdScalarAddp { .. }
                    | Insn::SimdScalarPair { .. }
                    | Insn::SimdByElement { .. }
                    | Insn::SimdDot { .. }
                    | Insn::SimdPmull { .. }
            ))
            .collect();
        if keep.is_empty() {
            continue;
        }
        let want = qemu.run(&st, &keep);
        let got = interp.run(&st, &keep);
        let d = compare_states(&want, &got);
        if !d.is_empty() {
            let ws: Vec<String> = keep.iter().map(|w| format!("{w:08x}")).collect();
            panic!("Neon stream {i} mismatch words={ws:?}\n  {}", d.join("\n  "));
        }
        tested += 1;
        owned_words += keep.len();
    }
    assert!(tested >= 200, "only {tested} streams had owned instructions");
    eprintln!("neon streams: {tested} streams, {owned_words} owned instructions matched qemu");
}

#[test]
fn missing_scalar_and_misc() {
    let mut lines = Vec::new();
    lines.push("pmul v0.8b, v1.8b, v2.8b".into());
    lines.push("pmul v0.16b, v1.16b, v2.16b".into());
    // scalar two-register misc
    for op in ["suqadd", "usqadd", "sqabs", "sqneg"] {
        for r in ["b", "h", "s", "d"] {
            lines.push(format!("{op} {r}0, {r}1"));
        }
    }
    for op in ["cmgt", "cmge", "cmeq", "cmle", "cmlt", "abs", "neg"] {
        lines.push(format!("{op} d0, d1, #0").replace("d0, d1, #0", if op=="abs"||op=="neg" {"d0, d1"} else {"d0, d1, #0"}));
    }
    lines.push("sqxtn b0, h1".into());
    lines.push("uqxtn b0, h1".into());
    lines.push("sqxtn h0, s1".into());
    lines.push("uqxtn h0, s1".into());
    lines.push("sqxtn s0, d1".into());
    lines.push("sqxtun b0, h1".into());
    lines.push("sqxtun h0, s1".into());
    // scalar three-different saturating doubling widening
    lines.push("sqdmlal s0, h1, h2".into());
    lines.push("sqdmlsl s0, h1, h2".into());
    lines.push("sqdmull s0, h1, h2".into());
    lines.push("sqdmlal d0, s1, s2".into());
    lines.push("sqdmull d0, s1, s2".into());
    // scalar fixed conversions of p16 forms edge
    lines.push("scvtf h0, h1, #1".into());
    lines.push("ucvtf h0, h1, #16".into());
    lines.push("fcvtzs h0, h1, #1".into());
    lines.push("fcvtzu h0, h1, #16".into());
    run(&lines, 8, 401);
}

#[test]
fn stress_fp_and_fixed() {
    let mut lines = Vec::new();
    for line in [
        "fmla v0.4s, v1.4s, v2.4s", "fmls v0.8h, v1.8h, v2.8h",
        "fadd v0.2s, v1.2s, v2.2s", "fsub v0.2d, v1.2d, v2.2d",
        "fmul v0.4s, v1.4s, v2.4s", "fdiv v0.4h, v1.4h, v2.4h",
        "fmax v0.4s, v1.4s, v2.4s", "fminnm v0.2d, v1.2d, v2.2d",
        "fmaxnm v0.8h, v1.8h, v2.8h", "frecps v0.4s, v1.4s, v2.4s",
        "frsqrts v0.2d, v1.2d, v2.2d", "fmulx v0.4s, v1.4s, v2.4s",
        "fabd v0.4h, v1.4h, v2.4h", "fsqrt v0.4s, v1.4s",
        "fsqrt v0.2d, v1.2d", "frecpe v0.8h, v1.8h",
        "frsqrte v0.4s, v1.4s", "frintn v0.4s, v1.4s",
        "frinta v0.2d, v1.2d", "frintx v0.4h, v1.4h",
        "fcvtn v0.4h, v1.4s", "fcvtl v0.4s, v1.4h",
        "fcvtl v0.2d, v1.2s", "fcvtxn v0.2s, v1.2d",
        "fcvtxn s0, d1", "fcvtzs v0.4s, v1.4s",
        "fcvtns v0.8h, v1.8h", "fcvtas v0.2d, v1.2d",
        "scvtf v0.4s, v1.4s", "ucvtf v0.8h, v1.8h",
        "scvtf v0.4h, v1.4h, #5", "ucvtf v0.4s, v1.4s, #13",
        "fcvtzs v0.4h, v1.4h, #7", "fcvtzu v0.2d, v1.2d, #40",
        "scvtf d0, d1, #33", "fcvtzs s0, s1, #17",
        "fcmge v0.4s, v1.4s, v2.4s", "fcmgt v0.2d, v1.2d, v2.2d",
        "facgt v0.8h, v1.8h, v2.8h", "fcmeq v0.4s, v1.4s, v2.4s",
        "frecpx s0, s1", "frecpx d0, d1", "frecpx h0, h1",
        "urecpe v0.4s, v1.4s", "ursqrte v0.4s, v1.4s",
    ] {
        lines.push(line.to_string());
    }
    run(&lines, 30, 402);
}

#[test]
fn stress_by_element() {
    let lines: Vec<String> = [
        "fmla v0.4s, v1.4s, v2.s[3]", "fmls v0.8h, v1.8h, v2.h[7]",
        "fmul v0.2d, v1.2d, v2.d[1]", "fmulx v0.4h, v1.4h, v2.h[2]",
        "mla v0.8h, v1.8h, v2.h[6]", "mls v0.4s, v1.4s, v2.s[2]",
        "mul v0.4h, v1.4h, v2.h[1]", "smlal v0.4s, v1.4h, v2.h[5]",
        "umlal2 v0.2d, v1.4s, v2.s[3]", "smull v0.2d, v1.2s, v2.s[1]",
        "sqdmlal v0.4s, v1.4h, v2.h[7]", "sqdmull2 v0.2d, v1.4s, v2.s[2]",
        "sqdmulh v0.8h, v1.8h, v2.h[4]", "sqrdmulh v0.4s, v1.4s, v2.s[1]",
        "sqrdmlah v0.4s, v1.4s, v2.s[3]", "sqrdmlsh v0.8h, v1.8h, v2.h[0]",
        "sdot v0.4s, v1.16b, v2.4b[1]", "udot v0.2s, v1.8b, v2.4b[2]",
        "sdot v0.2s, v1.8b, v2.4b[3]", "sqdmull s0, h1, v2.h[3]",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    run(&lines, 25, 403);
}

#[test]
fn custom_fpcr_fz16_and_dn() {
    use tachyon_difftest::backend::{compare_states, Backend, QemuBackend};
    use tachyon_difftest::gen::random_state;
    use tachyon_difftest::rng::Rng;
    let _g = common::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let qemu = QemuBackend::new().expect("qemu");
    let interp = common::InterpBackend::shared();
    let asm_lines = [
        "fadd v0.8h, v1.8h, v2.8h", "fsub v0.8h, v1.8h, v2.8h",
        "fmul v0.8h, v1.8h, v2.8h", "fdiv v0.8h, v1.8h, v2.8h",
        "fsqrt v0.8h, v1.8h", "fmla v0.8h, v1.8h, v2.8h",
        "frecpe v0.8h, v1.8h", "frsqrte v0.8h, v1.8h",
        "fcvtn v0.4h, v1.4s", "fcvtl v0.4s, v1.4h",
        "fcvtns v0.8h, v1.8h", "scvtf v0.8h, v1.8h",
        "scvtf v0.4h, v1.4h, #3", "fcvtzs v0.4h, v1.4h, #3",
        "fmax v0.8h, v1.8h, v2.8h", "fminnm v0.8h, v1.8h, v2.8h",
        "fmulx v0.8h, v1.8h, v2.8h", "frecpx h0, h1",
        "fadd v0.4s, v1.4s, v2.4s", "fmul v0.2d, v1.2d, v2.2d",
        "fcvtn v0.4h, v1.4s", "fcvtl v0.2d, v1.2s",
    ];
    let words = common::assemble(&asm_lines);
    let mut rng = Rng::new(999);
    let mut bad = 0;
    for line_idx in 0..asm_lines.len() {
        for c in 0..15 {
            let mut st = random_state(&mut rng);
            let rm = (rng.below(4)) as u64;
            let mut fpcr = rm << 22;
            if rng.chance(1, 2) { fpcr |= 1 << 24; }
            if rng.chance(1, 2) { fpcr |= 1 << 25; }
            if rng.chance(1, 2) { fpcr |= 1 << 19; }
            st.fpcr = fpcr;
            let want = qemu.run(&st, &[words[line_idx]]);
            let got = interp.run(&st, &[words[line_idx]]);
            let d = compare_states(&want, &got);
            if !d.is_empty() {
                bad += 1;
                if bad <= 10 {
                    eprintln!("`{}` c{c} fpcr={:x}: {}", asm_lines[line_idx], fpcr, d.join("; "));
                }
            }
        }
    }
    assert_eq!(bad, 0, "{bad} custom fpcr cases differ");
}
