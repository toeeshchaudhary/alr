//! Write a small AArch64 ELF fixture for the C harness.
//! Usage: cargo run --offline --example mkfixture -- /tmp/tachyon-fixture-arm64.so

use tachyon_bridge::testelf::{build_fixture, FixtureSpec, Symbol};

fn main() {
    let out = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "/tmp/tachyon-fixture-arm64.so".to_string());
    let spec = FixtureSpec {
        symbols: vec![
            Symbol::func("foo", 0),
            Symbol::func("JNI_OnLoad", 4),
            Symbol::object_data("data_sym", 0),
        ],
        ..Default::default()
    };
    let layout = build_fixture(&spec).expect("build fixture");
    std::fs::write(&out, &layout.bytes).expect("write fixture");
    println!("wrote {} ({} bytes)", out, layout.bytes.len());
}
