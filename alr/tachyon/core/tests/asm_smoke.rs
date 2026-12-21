mod common;

#[test]
fn integer_instructions_from_assembly_match_qemu() {
    let bad = common::check_asm(
        &["add x0, x1, x2, lsl #3", "adds w3, w4, w5, uxtb #2", "madd x6, x7, x8, x9", "ubfx x10, x11, #3, #17", "csinv w12, w13, w14, hi", "rbit x15, x16"],
        20,
        11,
    );
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
