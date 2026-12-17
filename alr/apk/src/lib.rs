//! `alr-apk`: APK container and format parsing for the Android Linux Runtime.
//!
//! Implements, from the PRD §8.2 / §12.1 inventory requirements:
//! - ZIP container (stored/deflated entries) and the APK Signing Block location
//! - binary XML manifest decoding (AXML)
//! - resource table string lookup (resources.arsc)
//! - ELF header + DT_NEEDED inspection for `lib/<abi>/*.so`
//! - DEX header/table/class/code parsing
//! - APK Signature Scheme v2/v3 verification (SHA-256 chunked digest, RSA PKCS#1 v1.5)
//! - manifest model, split validation and host-aware ABI selection

pub mod arsc;
pub mod axml;
pub mod dex;
pub mod elf;
pub mod model;
pub mod sig;
pub mod zip;

pub use model::{analyze_apk, analyze_package, ApkInfo, PackageSet};
