#![allow(dead_code)]

use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use tachyon_x86emit::*;

pub struct Case {
    pub asm: String,
    pub bytes: Vec<u8>,
}

pub fn case(asm: impl Into<String>, f: impl FnOnce(&mut Code)) -> Case {
    let mut c = Code::new();
    f(&mut c);
    Case { asm: asm.into(), bytes: c.as_slice().to_vec() }
}

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Assemble lines with GNU as (Intel syntax) and return per-instruction bytes.
pub fn gas_batch(lines: &[String]) -> Vec<Vec<u8>> {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let base = std::env::temp_dir().join(format!(
        "tachyon_xe_{}_{}",
        std::process::id(),
        n
    ));
    let src = base.with_extension("s");
    let obj = base.with_extension("o");
    let mut content = String::from(".intel_syntax noprefix\n");
    for l in lines {
        content.push_str(l);
        content.push('\n');
    }
    fs::write(&src, content).expect("write asm temp");
    let as_out = Command::new("as")
        .arg("--64")
        .arg("-o")
        .arg(&obj)
        .arg(&src)
        .output()
        .expect("run GNU as");
    if !as_out.status.success() {
        let src_txt = fs::read_to_string(&src).unwrap_or_default();
        let _ = fs::remove_file(&src);
        let _ = fs::remove_file(&obj);
        panic!(
            "GNU as failed: {}\n--- asm ---\n{}",
            String::from_utf8_lossy(&as_out.stderr),
            src_txt
        );
    }
    let od = Command::new("objdump")
        .arg("-d")
        .arg("-M")
        .arg("intel")
        .arg("--insn-width=16")
        .arg(&obj)
        .output()
        .expect("run objdump");
    if !od.status.success() {
        let _ = fs::remove_file(&src);
        let _ = fs::remove_file(&obj);
        panic!("objdump failed: {}", String::from_utf8_lossy(&od.stderr));
    }
    let _ = fs::remove_file(&src);
    let _ = fs::remove_file(&obj);
    let text = String::from_utf8_lossy(&od.stdout);
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim_start();
        let Some(colon) = line.find(':') else { continue };
        let addr = &line[..colon];
        if addr.is_empty() || !addr.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let rest = &line[colon + 1..];
        let rest = rest.trim_start_matches(|c| c == '\t' || c == ' ');
        let Some(tab) = rest.find('\t') else { continue };
        let bytes_part = &rest[..tab];
        let text_part = rest[tab + 1..].trim();
        if text_part.is_empty() {
            continue;
        }
        let mut bytes = Vec::new();
        for tok in bytes_part.split_whitespace() {
            match u8::from_str_radix(tok, 16) {
                Ok(b) => bytes.push(b),
                Err(_) => break,
            }
        }
        if !bytes.is_empty() {
            out.push(bytes);
        }
    }
    out
}

/// Verify all cases against GNU as in one batch.
pub fn verify(cases: &[Case]) {
    assert!(!cases.is_empty());
    eprintln!("[verify] {} cases", cases.len());
    let lines: Vec<String> = cases.iter().map(|c| c.asm.clone()).collect();
    let expected = gas_batch(&lines);
    if expected.len() != cases.len() {
        let mut msg = format!(
            "gas produced {} instructions for {} cases\n",
            expected.len(),
            cases.len()
        );
        for (i, c) in cases.iter().enumerate() {
            msg.push_str(&format!("{:4} {}\n", i, c.asm));
        }
        panic!("{}", msg);
    }
    let mut failures = Vec::new();
    for (i, (c, exp)) in cases.iter().zip(expected.iter()).enumerate() {
        if c.bytes.as_slice() != exp.as_slice() {
            failures.push(format!(
                "case {}: `{}`\n  ours: {}\n  gas : {}",
                i,
                c.asm,
                hex(&c.bytes),
                hex(exp)
            ));
        }
    }
    if !failures.is_empty() {
        panic!(
            "{} / {} encodings differ from GNU as:\n{}",
            failures.len(),
            cases.len(),
            failures.join("\n")
        );
    }
}

pub fn hex(b: &[u8]) -> String {
    let mut s = String::new();
    for x in b {
        s.push_str(&format!("{:02x} ", x));
    }
    s
}

pub const R64_NAMES: [&str; 16] = [
    "rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi",
    "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15",
];
pub const R32_NAMES: [&str; 16] = [
    "eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi",
    "r8d", "r9d", "r10d", "r11d", "r12d", "r13d", "r14d", "r15d",
];
pub const R16_NAMES: [&str; 16] = [
    "ax", "cx", "dx", "bx", "sp", "bp", "si", "di",
    "r8w", "r9w", "r10w", "r11w", "r12w", "r13w", "r14w", "r15w",
];
pub const R8_NAMES: [&str; 16] = [
    "al", "cl", "dl", "bl", "spl", "bpl", "sil", "dil",
    "r8b", "r9b", "r10b", "r11b", "r12b", "r13b", "r14b", "r15b",
];
pub const XMM_NAMES: [&str; 16] = [
    "xmm0", "xmm1", "xmm2", "xmm3", "xmm4", "xmm5", "xmm6", "xmm7",
    "xmm8", "xmm9", "xmm10", "xmm11", "xmm12", "xmm13", "xmm14", "xmm15",
];
pub const YMM_NAMES: [&str; 16] = [
    "ymm0", "ymm1", "ymm2", "ymm3", "ymm4", "ymm5", "ymm6", "ymm7",
    "ymm8", "ymm9", "ymm10", "ymm11", "ymm12", "ymm13", "ymm14", "ymm15",
];

pub fn r64_n(i: u8) -> R64 { R64(i) }
pub fn r32_n(i: u8) -> R32 { R32(i) }
pub fn r16_n(i: u8) -> R16 { R16(i) }
pub fn r8_n(i: u8) -> R8 { R8(i) }
pub fn xmm_n(i: u8) -> Xmm { Xmm(i) }
pub fn ymm_n(i: u8) -> Ymm { Ymm(i) }

pub fn mem_cases() -> Vec<(String, Mem)> {
    vec![
        ("[rax]".into(), Mem::base(R64::RAX)),
        ("[rbp]".into(), Mem::base(R64::RBP)),
        ("[rsp]".into(), Mem::base(R64::RSP)),
        ("[r12]".into(), Mem::base(R64::R12)),
        ("[r13]".into(), Mem::base(R64::R13)),
        ("[r15+0x7f]".into(), Mem::base_disp(R64::R15, 0x7f)),
        ("[rax-0x80]".into(), Mem::base_disp(R64::RAX, -0x80)),
        ("[rbx+0x12345678]".into(), Mem::base_disp(R64::RBX, 0x12345678)),
        ("[rax+rcx*2]".into(), Mem::base_index(R64::RAX, R64::RCX, 2)),
        ("[r12+r13*4+8]".into(), Mem::base_index_disp(R64::R12, R64::R13, 4, 8)),
        ("[r8+r9*8-8]".into(), Mem::base_index_disp(R64::R8, R64::R9, 8, -8)),
        ("[r12+r12*1]".into(), Mem::base_index(R64::R12, R64::R12, 1)),
        ("[rcx*4+0x1234]".into(), Mem::index(R64::RCX, 4).with_disp(0x1234)),
        ("[rip+0x1234]".into(), Mem::rip(0x1234)),
        ("[0x12345678]".into(), Mem::abs(0x12345678)),
    ]
}

/// Assemble a complete Intel-syntax program (may contain labels and
/// directives) and return the raw `.text` bytes.
pub fn gas_binary(asm_body: &str) -> Vec<u8> {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let base = std::env::temp_dir().join(format!(
        "tachyon_xe_full_{}_{}",
        std::process::id(),
        n
    ));
    let src = base.with_extension("s");
    let obj = base.with_extension("o");
    let bin = base.with_extension("bin");
    let content = format!(".intel_syntax noprefix\n.text\n{}\n", asm_body);
    fs::write(&src, content).expect("write asm temp");
    let as_out = Command::new("as")
        .arg("--64")
        .arg("-o").arg(&obj)
        .arg(&src)
        .output()
        .expect("run GNU as");
    if !as_out.status.success() {
        let src_txt = fs::read_to_string(&src).unwrap_or_default();
        let _ = fs::remove_file(&src);
        let _ = fs::remove_file(&obj);
        panic!(
            "GNU as failed: {}\n--- asm ---\n{}",
            String::from_utf8_lossy(&as_out.stderr),
            src_txt
        );
    }
    let oc = Command::new("objcopy")
        .arg("-O").arg("binary")
        .arg("--only-section=.text")
        .arg(&obj)
        .arg(&bin)
        .output()
        .expect("run objcopy");
    if !oc.status.success() {
        panic!("objcopy failed: {}", String::from_utf8_lossy(&oc.stderr));
    }
    let bytes = fs::read(&bin).unwrap_or_default();
    let _ = fs::remove_file(&src);
    let _ = fs::remove_file(&obj);
    let _ = fs::remove_file(&bin);
    bytes
}
