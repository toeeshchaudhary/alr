//! Fixture APK generator for the ALR Phase 1 tests and demo.
//!
//! Builds real, signed APK files with no Android SDK: DEX bytecode, binary XML manifest,
//! resources.arsc, stored ZIP entries, an APK Signing Block v2 signature block (RSA
//! PKCS#1 v1.5 / SHA-256, signed with `openssl`), and real native libraries compiled
//! with the host `gcc` (plus a synthetic AArch64 ELF for the cross-ISA fixtures).
//!
//! Usage: alr-fixtures <output-dir>

use alr_apk::sig;
use sha1::Digest as _;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

// ---------------------------------------------------------------------------
// Checksums
// ---------------------------------------------------------------------------

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in data {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn u16v(v: u16) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}
fn u32v(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}
fn u64v(v: u64) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

// ---------------------------------------------------------------------------
// ZIP writer (stored entries)
// ---------------------------------------------------------------------------

fn build_zip_parts(entries: &[(String, Vec<u8>)]) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let mut local = Vec::new();
    let mut cd = Vec::new();
    for (name, body) in entries {
        let off = local.len() as u32;
        let crc = crc32(body);
        local.extend_from_slice(b"PK\x03\x04");
        local.extend_from_slice(&u16v(20)); // version needed
        local.extend_from_slice(&u16v(0)); // flags
        local.extend_from_slice(&u16v(0)); // method = stored
        local.extend_from_slice(&u16v(0)); // time
        local.extend_from_slice(&u16v(0)); // date
        local.extend_from_slice(&u32v(crc));
        local.extend_from_slice(&u32v(body.len() as u32));
        local.extend_from_slice(&u32v(body.len() as u32));
        local.extend_from_slice(&u16v(name.len() as u16));
        local.extend_from_slice(&u16v(0));
        local.extend_from_slice(name.as_bytes());
        local.extend_from_slice(body);

        cd.extend_from_slice(b"PK\x01\x02");
        cd.extend_from_slice(&u16v(20));
        cd.extend_from_slice(&u16v(20));
        cd.extend_from_slice(&u16v(0));
        cd.extend_from_slice(&u16v(0));
        cd.extend_from_slice(&u16v(0));
        cd.extend_from_slice(&u16v(0));
        cd.extend_from_slice(&u32v(crc));
        cd.extend_from_slice(&u32v(body.len() as u32));
        cd.extend_from_slice(&u32v(body.len() as u32));
        cd.extend_from_slice(&u16v(name.len() as u16));
        cd.extend_from_slice(&u16v(0));
        cd.extend_from_slice(&u16v(0));
        cd.extend_from_slice(&u16v(0));
        cd.extend_from_slice(&u16v(0));
        cd.extend_from_slice(&u32v(0));
        cd.extend_from_slice(&u32v(off));
        cd.extend_from_slice(name.as_bytes());
    }
    let cd_size = cd.len() as u32;
    let cd_offset = local.len() as u32;
    let mut eocd = Vec::new();
    eocd.extend_from_slice(b"PK\x05\x06");
    eocd.extend_from_slice(&u16v(0));
    eocd.extend_from_slice(&u16v(0));
    eocd.extend_from_slice(&u16v(entries.len() as u16));
    eocd.extend_from_slice(&u16v(entries.len() as u16));
    eocd.extend_from_slice(&u32v(cd_size));
    eocd.extend_from_slice(&u32v(cd_offset));
    eocd.extend_from_slice(&u16v(0));
    (local, cd, eocd)
}

fn chunked_digest_sha256(sections: &[&[u8]]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    const CHUNK: usize = 1024 * 1024;
    let mut digests: Vec<Vec<u8>> = Vec::new();
    for section in sections {
        if section.is_empty() {
            continue;
        }
        let mut off = 0;
        while off < section.len() {
            let end = (off + CHUNK).min(section.len());
            let chunk = &section[off..end];
            let mut h = Sha256::new();
            h.update([0xa5u8]);
            h.update((chunk.len() as u32).to_le_bytes());
            h.update(chunk);
            digests.push(h.finalize().to_vec());
            off = end;
        }
    }
    let mut h = Sha256::new();
    h.update([0x5au8]);
    h.update((digests.len() as u32).to_le_bytes());
    for d in &digests {
        h.update(d);
    }
    h.finalize().to_vec()
}

fn lp(bytes: &[u8]) -> Vec<u8> {
    let mut out = u32v(bytes.len() as u32);
    out.extend_from_slice(bytes);
    out
}

// ---------------------------------------------------------------------------
// Signer
// ---------------------------------------------------------------------------

struct Signer {
    dir: PathBuf,
    cert_der: Vec<u8>,
    spki_der: Vec<u8>,
    /// APK Signature Scheme algorithm id used to sign (0x0103 RSA-PKCS1-SHA256,
    /// 0x0101 RSA-PSS-SHA256, 0x0201 ECDSA-SHA256).
    alg: u32,
    pss: bool,
}

impl Signer {
    fn init(dir: &Path) -> Result<Signer, String> {
        Signer::init_with(dir, "rsa", 0x0103, false)
    }

    fn init_ec(dir: &Path) -> Result<Signer, String> {
        Signer::init_with(dir, "ec", 0x0201, false)
    }

    fn init_with(dir: &Path, key_kind: &str, alg: u32, pss: bool) -> Result<Signer, String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let key = dir.join("key.pem");
        let cert_pem = dir.join("cert.pem");
        let cert_der_path = dir.join("cert.der");
        if !key.exists() || !cert_pem.exists() {
            let mut args: Vec<String> = vec![
                "req".into(), "-x509".into(),
                "-keyout".into(), key.to_str().unwrap().into(),
                "-out".into(), cert_pem.to_str().unwrap().into(),
                "-days".into(), "3650".into(), "-nodes".into(),
                "-subj".into(), "/CN=ALR Fixture Signer/O=droidcompat".into(),
            ];
            if key_kind == "ec" {
                args.extend(["-newkey".into(), "ec".into(), "-pkeyopt".into(), "ec_paramgen_curve:prime256v1".into()]);
            } else {
                args.extend(["-newkey".into(), "rsa:2048".into()]);
            }
            let status = Command::new("openssl")
                .args(&args)
                .status()
                .map_err(|e| format!("openssl not runnable: {e}"))?;
            if !status.success() {
                return Err("openssl req failed".into());
            }
        }
        if !cert_der_path.exists() {
            let status = Command::new("openssl")
                .args([
                    "x509",
                    "-in",
                    cert_pem.to_str().unwrap(),
                    "-outform",
                    "DER",
                    "-out",
                    cert_der_path.to_str().unwrap(),
                ])
                .status()
                .map_err(|e| e.to_string())?;
            if !status.success() {
                return Err("openssl x509 failed".into());
            }
        }
        let cert_der = std::fs::read(&cert_der_path).map_err(|e| e.to_string())?;
        let spki_der = sig::certificate_spki(&cert_der)
            .ok_or("fixtures: could not extract SPKI from generated certificate")?;
        Ok(Signer { dir: dir.to_path_buf(), cert_der, spki_der, alg, pss })
    }

    fn sign(&self, data: &[u8]) -> Result<Vec<u8>, String> {
        let data_path = self.dir.join("signed_data.bin");
        let sig_path = self.dir.join("sig.bin");
        std::fs::write(&data_path, data).map_err(|e| e.to_string())?;
        let mut args: Vec<String> = vec!["dgst".into(), "-sha256".into()];
        if self.pss {
            args.extend([
                "-sigopt".into(), "rsa_padding_mode:pss".into(),
                "-sigopt".into(), "rsa_pss_saltlen:digest".into(),
            ]);
        }
        args.extend([
            "-sign".into(),
            self.dir.join("key.pem").to_str().unwrap().into(),
            "-out".into(),
            sig_path.to_str().unwrap().into(),
            data_path.to_str().unwrap().into(),
        ]);
        let status = Command::new("openssl")
            .args(&args)
            .status()
            .map_err(|e| e.to_string())?;
        if !status.success() {
            return Err("openssl dgst failed".into());
        }
        std::fs::read(&sig_path).map_err(|e| e.to_string())
    }
}

/// Build a v2-signed APK from prepared entries (stored ZIP).
fn build_signed_apk(entries: Vec<(String, Vec<u8>)>, signer: &Signer) -> Result<Vec<u8>, String> {
    let (local, cd, mut eocd) = build_zip_parts(&entries);
    let block_start = local.len();
    // Patch the EOCD central-directory offset for the digest to point at the signing block.
    eocd[16..20].copy_from_slice(&(block_start as u32).to_le_bytes());
    let digest = chunked_digest_sha256(&[&local, &cd, &eocd]);

    let alg = signer.alg;
    // v2 spec: digest record = alg u32 || length-prefixed digest bytes
    let digests = lp(&lp(&[u32v(alg), lp(&digest)].concat()));
    let certs = lp(&lp(&signer.cert_der));
    let attrs = lp(&[]);
    let signed_data = [digests, certs, attrs].concat();
    let signature = signer.sign(&signed_data)?;
    // signatures record = alg u32 || length-prefixed signature bytes
    let signatures_field = lp(&lp(&[u32v(alg), lp(&signature)].concat()));
    let signer_fields = [lp(&signed_data), signatures_field, lp(&signer.spki_der)].concat();
    // signers field = lp(sequence of lp(signer))
    let value = lp(&lp(&signer_fields));

    let mut pairs = Vec::new();
    pairs.extend_from_slice(&u64v((4 + value.len()) as u64));
    pairs.extend_from_slice(&u32v(0x7109_871a));
    pairs.extend_from_slice(&value);
    let block_size = (pairs.len() + 8 + 16) as u64;
    let mut block = Vec::new();
    block.extend_from_slice(&u64v(block_size));
    block.extend_from_slice(&pairs);
    block.extend_from_slice(&u64v(block_size));
    block.extend_from_slice(b"APK Sig Block 42");

    let cd_offset = (local.len() + block.len()) as u32;
    eocd[16..20].copy_from_slice(&cd_offset.to_le_bytes());
    let mut out = local;
    out.extend_from_slice(&block);
    out.extend_from_slice(&cd);
    out.extend_from_slice(&eocd);
    Ok(out)
}

// ---------------------------------------------------------------------------
// Binary XML (AXML) writer
// ---------------------------------------------------------------------------

enum XVal {
    Str(String),
    Int(i32),
    Bool(bool),
    Ref(u32),
}

struct XAttr {
    ns: Option<&'static str>,
    name: &'static str,
    val: XVal,
}

fn attr(ns: Option<&'static str>, name: &'static str, val: XVal) -> XAttr {
    XAttr { ns, name, val }
}

struct XElement {
    name: &'static str,
    attrs: Vec<XAttr>,
    children: Vec<XElement>,
}

struct Pool {
    strings: Vec<String>,
}

impl Pool {
    fn new() -> Pool {
        Pool { strings: Vec::new() }
    }
    fn intern(&mut self, s: &str) -> u32 {
        if let Some(i) = self.strings.iter().position(|x| x == s) {
            return i as u32;
        }
        self.strings.push(s.to_string());
        (self.strings.len() - 1) as u32
    }
    fn to_utf16_chunk(&self) -> Vec<u8> {
        let mut data = Vec::new();
        let mut offsets = Vec::new();
        for s in &self.strings {
            offsets.push(data.len() as u32);
            let units: Vec<u16> = s.encode_utf16().collect();
            data.extend_from_slice(&u16v(units.len() as u16));
            for u in units {
                data.extend_from_slice(&u16v(u));
            }
            data.extend_from_slice(&u16v(0));
        }
        while data.len() % 4 != 0 {
            data.push(0);
        }
        let header_size = 28u32;
        let strings_start = header_size + 4 * self.strings.len() as u32;
        let size = strings_start + data.len() as u32;
        let mut out = Vec::new();
        out.extend_from_slice(&u16v(0x0001));
        out.extend_from_slice(&u16v(header_size as u16));
        out.extend_from_slice(&u32v(size));
        out.extend_from_slice(&u32v(self.strings.len() as u32));
        out.extend_from_slice(&u32v(0)); // style count
        out.extend_from_slice(&u32v(0)); // flags: UTF-16
        out.extend_from_slice(&u32v(strings_start));
        out.extend_from_slice(&u32v(0)); // styles start
        for o in offsets {
            out.extend_from_slice(&u32v(o));
        }
        out.extend_from_slice(&data);
        out
    }
}

fn collect_element(pool: &mut Pool, el: &XElement) {
    pool.intern(el.name);
    for a in &el.attrs {
        if let Some(ns) = a.ns {
            pool.intern(ns);
        }
        pool.intern(a.name);
        if let XVal::Str(s) = &a.val {
            pool.intern(s);
        }
    }
    for c in &el.children {
        collect_element(pool, c);
    }
}

fn emit_element(pool: &mut Pool, el: &XElement, out: &mut Vec<u8>) {
    let name_idx = pool.intern(el.name);
    let mut chunk = Vec::new();
    chunk.extend_from_slice(&u16v(0x0102));
    chunk.extend_from_slice(&u16v(16)); // header size (node header 16)
    let attr_count = el.attrs.len() as u16;
    let total = 36 + 20 * el.attrs.len() as u32;
    chunk.extend_from_slice(&u32v(total));
    chunk.extend_from_slice(&u32v(1)); // line number
    chunk.extend_from_slice(&u32v(0xffff_ffff)); // comment
    chunk.extend_from_slice(&u32v(0xffff_ffff)); // ns
    chunk.extend_from_slice(&u32v(name_idx));
    chunk.extend_from_slice(&u16v(20)); // attributeStart
    chunk.extend_from_slice(&u16v(20)); // attributeSize
    chunk.extend_from_slice(&u16v(attr_count));
    chunk.extend_from_slice(&u16v(0)); // idIndex
    chunk.extend_from_slice(&u16v(0)); // classIndex
    chunk.extend_from_slice(&u16v(0)); // styleIndex
    for a in &el.attrs {
        let ns = match a.ns {
            Some(s) => pool.intern(s),
            None => 0xffff_ffff,
        };
        let name = pool.intern(a.name);
        let (raw, dtype, data) = match &a.val {
            XVal::Str(s) => {
                let i = pool.intern(s);
                (i, 0x03u8, i)
            }
            XVal::Int(v) => (0xffff_ffffu32, 0x10u8, *v as u32),
            XVal::Bool(b) => (0xffff_ffffu32, 0x12u8, if *b { 0xffff_ffff } else { 0 }),
            XVal::Ref(r) => (0xffff_ffffu32, 0x01u8, *r),
        };
        chunk.extend_from_slice(&u32v(ns));
        chunk.extend_from_slice(&u32v(name));
        chunk.extend_from_slice(&u32v(raw));
        chunk.extend_from_slice(&u16v(8));
        chunk.push(0);
        chunk.push(dtype);
        chunk.extend_from_slice(&u32v(data));
    }
    out.extend_from_slice(&chunk);
    for c in &el.children {
        emit_element(pool, c, out);
    }
    let mut end = Vec::new();
    end.extend_from_slice(&u16v(0x0103));
    end.extend_from_slice(&u16v(16));
    end.extend_from_slice(&u32v(24));
    end.extend_from_slice(&u32v(1));
    end.extend_from_slice(&u32v(0xffff_ffff));
    end.extend_from_slice(&u32v(0xffff_ffff));
    end.extend_from_slice(&u32v(name_idx));
    out.extend_from_slice(&end);
}

fn build_axml(root: &XElement) -> Vec<u8> {
    let mut pool = Pool::new();
    collect_element(&mut pool, root);
    let pool_chunk = pool.to_utf16_chunk();
    let mut body = Vec::new();
    emit_element(&mut pool, root, &mut body);
    let total = 8 + pool_chunk.len() + body.len();
    let mut out = Vec::new();
    out.extend_from_slice(&u16v(0x0003));
    out.extend_from_slice(&u16v(8));
    out.extend_from_slice(&u32v(total as u32));
    out.extend_from_slice(&pool_chunk);
    out.extend_from_slice(&body);
    out
}

// ---------------------------------------------------------------------------
// resources.arsc writer
// ---------------------------------------------------------------------------

/// Build a minimal resource table with a single string resource `string/app_name`.
fn build_arsc(pkg: &str, app_label: &str) -> Vec<u8> {
    let mut values = Pool::new();
    values.intern(app_label);
    let global_pool = values.to_utf16_chunk();

    // package chunk
    let mut type_names = Pool::new();
    type_names.intern("string");
    let type_pool = type_names.to_utf16_chunk();
    let mut key_names = Pool::new();
    key_names.intern("app_name");
    let key_pool = key_names.to_utf16_chunk();

    // typeSpec
    let mut type_spec = Vec::new();
    type_spec.extend_from_slice(&u16v(0x0202));
    type_spec.extend_from_slice(&u16v(16));
    type_spec.extend_from_slice(&u32v(20));
    type_spec.push(0x01); // id
    type_spec.push(0x00);
    type_spec.extend_from_slice(&u16v(0));
    type_spec.extend_from_slice(&u32v(1)); // entryCount
    type_spec.extend_from_slice(&u32v(0)); // flags

    // type chunk
    let config_size = 28u32;
    let header_size = 20 + config_size; // 48
    let entry_count = 1u32;
    let entries_start = header_size + 4 * entry_count; // 52
    let mut type_chunk = Vec::new();
    type_chunk.extend_from_slice(&u16v(0x0201));
    type_chunk.extend_from_slice(&u16v(header_size as u16));
    // Both ResTable_entry and its Res_value occupy eight bytes.
    type_chunk.extend_from_slice(&u32v(entries_start + 16));
    type_chunk.push(0x01); // id = string
    type_chunk.push(0x00); // flags
    type_chunk.extend_from_slice(&u16v(0));
    type_chunk.extend_from_slice(&u32v(entry_count));
    type_chunk.extend_from_slice(&u32v(entries_start));
    type_chunk.extend_from_slice(&u32v(config_size));
    type_chunk.resize(type_chunk.len() + config_size as usize - 4, 0);
    type_chunk.extend_from_slice(&u32v(0)); // entry offset[0] = 0
    // ResTable_entry
    type_chunk.extend_from_slice(&u16v(8)); // size
    type_chunk.extend_from_slice(&u16v(0)); // flags
    type_chunk.extend_from_slice(&u32v(0)); // key (index into key pool)
    // Res_value
    type_chunk.extend_from_slice(&u16v(8));
    type_chunk.push(0);
    type_chunk.push(0x03); // TYPE_STRING
    type_chunk.extend_from_slice(&u32v(0)); // global pool index

    let pkg_header_size = 288u32;
    let type_strings_off = pkg_header_size;
    let key_strings_off = type_strings_off + type_pool.len() as u32;
    let body_off = key_strings_off + key_pool.len() as u32;
    let pkg_size = body_off + type_spec.len() as u32 + type_chunk.len() as u32;

    let mut pkg_chunk = Vec::new();
    pkg_chunk.extend_from_slice(&u16v(0x0200));
    pkg_chunk.extend_from_slice(&u16v(pkg_header_size as u16));
    pkg_chunk.extend_from_slice(&u32v(pkg_size));
    pkg_chunk.extend_from_slice(&u32v(0x7f));
    let mut name_units: Vec<u16> = pkg.encode_utf16().collect();
    name_units.resize(128, 0);
    for u in name_units {
        pkg_chunk.extend_from_slice(&u16v(u));
    }
    pkg_chunk.extend_from_slice(&u32v(type_strings_off));
    pkg_chunk.extend_from_slice(&u32v(1)); // lastPublicType
    pkg_chunk.extend_from_slice(&u32v(key_strings_off));
    pkg_chunk.extend_from_slice(&u32v(1)); // lastPublicKey
    pkg_chunk.extend_from_slice(&u32v(0)); // typeIdOffset
    assert_eq!(pkg_chunk.len(), pkg_header_size as usize);
    pkg_chunk.extend_from_slice(&type_pool);
    pkg_chunk.extend_from_slice(&key_pool);
    pkg_chunk.extend_from_slice(&type_spec);
    pkg_chunk.extend_from_slice(&type_chunk);

    let total = 12 + global_pool.len() + pkg_chunk.len();
    let mut out = Vec::new();
    out.extend_from_slice(&u16v(0x0002));
    out.extend_from_slice(&u16v(12));
    out.extend_from_slice(&u32v(total as u32));
    out.extend_from_slice(&u32v(1)); // package count
    out.extend_from_slice(&global_pool);
    out.extend_from_slice(&pkg_chunk);
    out
}

// ---------------------------------------------------------------------------
// DEX writer
// ---------------------------------------------------------------------------

#[derive(Clone)]
#[allow(dead_code)]
enum Op {
    ConstString(u8, String),
    Const4(u8, i8),
    Const32(u8, i32),
    SGetObject { dst: u8, class: String, name: String, ty: String },
    Invoke { kind: u8, args: Vec<u8>, class: String, name: String, params: Vec<String>, ret: String },
    MoveResult(u8),
    MoveResultObj(u8),
    ReturnVoid,
}

#[derive(Clone)]
struct MethodSpec {
    class: String,
    name: String,
    params: Vec<String>,
    ret: String,
    access: u32,
    virtual_: bool,
    code: Option<(u16, u16, Vec<Op>)>, // registers_size, ins_size, ops
}

#[derive(Clone)]
struct ClassSpec {
    name: String,
    super_name: Option<String>,
    access: u32,
    source_file: Option<String>,
    methods: Vec<MethodSpec>,
}

fn shorty_char(desc: &str) -> char {
    match desc.chars().next().unwrap_or('V') {
        'L' => 'L',
        '[' => 'L',
        other => other,
    }
}

fn uleb128(mut v: u32, out: &mut Vec<u8>) {
    loop {
        let mut b = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
}

fn utf16_order(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn build_dex(classes: &[ClassSpec]) -> Vec<u8> {
    // ---- pass 1: collect strings, types, protos, methods
    let mut strings: Vec<String> = Vec::new();
    let add_str = |strings: &mut Vec<String>, s: &str| {
        if !strings.iter().any(|x| x == s) {
            strings.push(s.to_string());
        }
    };
    let mut proto_keys: Vec<(Vec<String>, String)> = Vec::new();
    let mut method_keys: Vec<(String, String, Vec<String>, String)> = Vec::new();
    let mut field_keys: Vec<(String, String, String)> = Vec::new();
    let add_field = |fields: &mut Vec<(String, String, String)>, class: &str, name: &str, ty: &str| {
        let key = (class.to_string(), ty.to_string(), name.to_string());
        if !fields.contains(&key) {
            fields.push(key);
        }
    };
    let add_proto = |protos: &mut Vec<(Vec<String>, String)>, params: &[String], ret: &str| {
        let key = (params.to_vec(), ret.to_string());
        if !protos.contains(&key) {
            protos.push(key);
        }
    };
    let add_method = |methods: &mut Vec<(String, String, Vec<String>, String)>,
                          class: &str,
                          name: &str,
                          params: &[String],
                          ret: &str| {
        let key = (class.to_string(), name.to_string(), params.to_vec(), ret.to_string());
        if !methods.contains(&key) {
            methods.push(key);
        }
    };

    for c in classes {
        add_str(&mut strings, &c.name);
        if let Some(s) = &c.super_name {
            add_str(&mut strings, s);
        }
        if let Some(sf) = &c.source_file {
            add_str(&mut strings, sf);
        }
        for m in &c.methods {
            add_str(&mut strings, &m.name);
            add_str(&mut strings, &m.ret);
            for p in &m.params {
                add_str(&mut strings, p);
            }
            add_proto(&mut proto_keys, &m.params, &m.ret);
            add_method(&mut method_keys, &m.class, &m.name, &m.params, &m.ret);
            if let Some((_, _, ops)) = &m.code {
                for op in ops {
                    if let Op::ConstString(_, s) = op {
                        add_str(&mut strings, s);
                    }
                    if let Op::SGetObject { class, name, ty, .. } = op {
                        add_str(&mut strings, class);
                        add_str(&mut strings, name);
                        add_str(&mut strings, ty);
                        add_field(&mut field_keys, class, name, ty);
                    }
                    if let Op::Invoke { class, name, params, ret, .. } = op {
                        add_str(&mut strings, class);
                        add_str(&mut strings, name);
                        add_str(&mut strings, ret);
                        for p in params {
                            add_str(&mut strings, p);
                        }
                        add_proto(&mut proto_keys, params, ret);
                        add_method(&mut method_keys, class, name, params, ret);
                    }
                }
            }
        }
    }
    // shorty strings for protos
    for (params, ret) in &proto_keys {
        let mut shorty = String::new();
        shorty.push(shorty_char(ret));
        for p in params {
            shorty.push(shorty_char(p));
        }
        add_str(&mut strings, &shorty);
    }
    for (class, ty, _) in &field_keys {
        add_str(&mut strings, class);
        add_str(&mut strings, ty);
    }
    // types = all descriptors appearing as class/super/params/ret
    let mut types: Vec<String> = Vec::new();
    let add_type = |types: &mut Vec<String>, s: &str| {
        if !types.iter().any(|x| x == s) {
            types.push(s.to_string());
        }
    };
    for c in classes {
        add_type(&mut types, &c.name);
        if let Some(s) = &c.super_name {
            add_type(&mut types, s);
        }
    }
    for (params, ret) in &proto_keys {
        add_type(&mut types, ret);
        for p in params {
            add_type(&mut types, p);
        }
    }
    for (class, ty, _name) in &field_keys {
        add_type(&mut types, class);
        add_type(&mut types, ty);
    }
    for (class, _, params, ret) in &method_keys {
        add_str(&mut strings, class);
        add_str(&mut strings, ret);
        for p in params {
            add_str(&mut strings, p);
        }
        add_type(&mut types, class);
        add_type(&mut types, ret);
        for p in params {
            add_type(&mut types, p);
        }
    }

    // sort string_ids by UTF-16 code points
    strings.sort_by(|a, b| utf16_order(a).cmp(&utf16_order(b)));
    let sidx = |s: &str| -> u16 { strings.iter().position(|x| x == s).unwrap() as u16 };

    // type_ids sorted by string index (= descriptor order)
    types.sort_by_key(|t| sidx(t));
    let tidx = |t: &str| -> u16 { types.iter().position(|x| x == t).unwrap() as u16 };

    // proto_ids sorted by (return type idx, params type idx)
    let mut protos: Vec<(String, Vec<String>, String)> = proto_keys
        .iter()
        .map(|(params, ret)| {
            let mut shorty = String::new();
            shorty.push(shorty_char(ret));
            for p in params {
                shorty.push(shorty_char(p));
            }
            (shorty, params.clone(), ret.clone())
        })
        .collect();
    protos.sort_by_key(|(_, params, ret)| {
        let r = tidx(ret);
        let ps: Vec<u16> = params.iter().map(|p| tidx(p)).collect();
        (r, ps)
    });
    let pidx = |params: &[String], ret: &str| -> u16 {
        protos
            .iter()
            .position(|(_, pp, r)| pp == params && r == ret)
            .unwrap() as u16
    };

    // method_ids sorted by (class_idx, name_idx, proto_idx)
    let mut methods: Vec<(String, String, Vec<String>, String)> = method_keys.clone();
    methods.sort_by_key(|(class, name, params, ret)| (tidx(class), sidx(name), pidx(params, ret)));
    let midx = |class: &str, name: &str, params: &[String], ret: &str| -> u16 {
        methods
            .iter()
            .position(|(c, n, p, r)| c == class && n == name && p == params && r == ret)
            .unwrap() as u16
    };

    // ---- pass 2: layout
    let header_size = 0x70usize;
    let string_ids_off = header_size;
    let type_ids_off = string_ids_off + 4 * strings.len();
    let proto_ids_off = type_ids_off + 4 * types.len();
    let field_ids_off = proto_ids_off + 12 * protos.len();
    let mut fields: Vec<(String, String, String)> = field_keys.clone();
    fields.sort_by_key(|(class, ty, name)| (tidx(class), sidx(name), tidx(ty)));
    let fidx = |class: &str, name: &str, ty: &str| -> u16 {
        fields
            .iter()
            .position(|(c, t, n)| c == class && t == ty && n == name)
            .unwrap() as u16
    };
    let method_ids_off = field_ids_off + 8 * fields.len();
    let class_defs_off = method_ids_off + 8 * methods.len();
    let mut pos = class_defs_off + 32 * classes.len();
    while pos % 4 != 0 {
        pos += 1;
    }
    let data_off = pos;
    let mut data: Vec<u8> = Vec::new();
    let base = data_off; // absolute offset of data[0]

    // string_data_items
    let mut string_data_off = Vec::with_capacity(strings.len());
    for s in &strings {
        string_data_off.push((base + data.len()) as u32);
        let units: Vec<u16> = s.encode_utf16().collect();
        uleb128(units.len() as u32, &mut data);
        for u in units {
            if u == 0 {
                data.push(0xc0);
                data.push(0x80);
            } else if u < 0x80 {
                data.push(u as u8);
            } else {
                // not produced by fixtures (ASCII only)
                data.push(u as u8);
            }
        }
        data.push(0);
    }
    while (base + data.len()) % 4 != 0 {
        data.push(0);
    }

    // type_lists for protos with params
    let mut proto_params_off = vec![0u32; protos.len()];
    for (i, (_, params, _)) in protos.iter().enumerate() {
        if params.is_empty() {
            continue;
        }
        while (base + data.len()) % 4 != 0 {
            data.push(0);
        }
        proto_params_off[i] = (base + data.len()) as u32;
        data.extend_from_slice(&u32v(params.len() as u32));
        for p in params {
            data.extend_from_slice(&u16v(tidx(p)));
        }
        while data.len() % 4 != 0 {
            data.push(0);
        }
    }

    // code_items (one per concrete defined method), and remember offsets
    let mut code_offsets: BTreeMap<String, u32> = BTreeMap::new();
    let method_key = |m: &MethodSpec| -> String {
        format!("{}->{}({}){}", m.class, m.name, m.params.join(""), m.ret)
    };
    for c in classes {
        for m in &c.methods {
            let Some((regs, ins, ops)) = &m.code else { continue };
            while (base + data.len()) % 4 != 0 {
                data.push(0);
            }
            let mut insns: Vec<u16> = Vec::new();
            for op in ops {
                match op {
                    Op::ConstString(v, s) => {
                        insns.push(0x001a | ((*v as u16) << 8));
                        insns.push(sidx(s));
                    }
                    Op::Const4(v, n) => {
                        insns.push(0x0012 | ((*v as u16) << 8) | (((*n as u16) & 0xf) << 12));
                    }
                    Op::Const32(v, val) => {
                        // const vAA, #+BBBBBBBB (31i): two following code units
                        insns.push(0x0014 | ((*v as u16) << 8));
                        let bits = *val as u32;
                        insns.push((bits & 0xffff) as u16);
                        insns.push((bits >> 16) as u16);
                    }
                    Op::SGetObject { dst, class, name, ty } => {
                        insns.push(0x0062 | ((*dst as u16) << 8));
                        insns.push(fidx(class, name, ty));
                    }
                    Op::MoveResult(v) => insns.push(0x000a | ((*v as u16) << 8)),
                    Op::MoveResultObj(v) => insns.push(0x000c | ((*v as u16) << 8)),
                    Op::ReturnVoid => insns.push(0x000e),
                    Op::Invoke { kind, args, class, name, params, ret } => {
                        assert!(args.len() <= 5);
                        let count = args.len() as u16;
                        let g = if args.len() == 5 { args[4] as u16 } else { 0 };
                        insns.push(*kind as u16 | (g << 8) | (count << 12));
                        insns.push(midx(class, name, params, ret));
                        let c0 = args.first().copied().unwrap_or(0) as u16;
                        let c1 = args.get(1).copied().unwrap_or(0) as u16;
                        let c2 = args.get(2).copied().unwrap_or(0) as u16;
                        let c3 = args.get(3).copied().unwrap_or(0) as u16;
                        insns.push(c0 | (c1 << 4) | (c2 << 8) | (c3 << 12));
                    }
                }
            }
            code_offsets.insert(method_key(m), (base + data.len()) as u32);
            data.extend_from_slice(&u16v(*regs));
            data.extend_from_slice(&u16v(*ins));
            data.extend_from_slice(&u16v(5)); // outs_size (>= max invoke arg count)
            data.extend_from_slice(&u16v(0)); // tries_size
            data.extend_from_slice(&u32v(0)); // debug_info_off
            data.extend_from_slice(&u32v(insns.len() as u32));
            for i in insns {
                data.extend_from_slice(&u16v(i));
            }
        }
    }

    // class_data_items
    let mut class_data_off = Vec::with_capacity(classes.len());
    for c in classes {
        // ensure 4-byte alignment is not required, but keep it for tidiness
        class_data_off.push((base + data.len()) as u32);
        let mut direct: Vec<&MethodSpec> = Vec::new();
        let mut virt: Vec<&MethodSpec> = Vec::new();
        for m in &c.methods {
            let idx = midx(&m.class, &m.name, &m.params, &m.ret);
            if m.virtual_ {
                virt.push(m);
            } else {
                direct.push(m);
            }
            let _ = idx;
        }
        let key_of = |m: &MethodSpec| -> u16 { midx(&m.class, &m.name, &m.params, &m.ret) };
        direct.sort_by_key(|m| key_of(m));
        virt.sort_by_key(|m| key_of(m));
        uleb128(0, &mut data);
        uleb128(0, &mut data);
        uleb128(direct.len() as u32, &mut data);
        uleb128(virt.len() as u32, &mut data);
        for (list, out_target) in [(direct, false), (virt, true)] {
            let mut prev: u16 = 0;
            for m in list {
                let idx = key_of(m);
                uleb128((idx - prev) as u32, &mut data);
                uleb128(m.access, &mut data);
                let off = if out_target || m.code.is_some() {
                    code_offsets.get(&method_key(m)).copied().unwrap_or(0)
                } else {
                    0
                };
                uleb128(off, &mut data);
                prev = idx;
            }
        }
    }

    // map_list
    while (base + data.len()) % 4 != 0 {
        data.push(0);
    }
    let map_off = (base + data.len()) as u32;
    // (type, count, offset) entries sorted by offset
    let mut map_entries: Vec<(u16, u32, u32)> = Vec::new();
    map_entries.push((0x0000, 1, 0)); // header
    if !strings.is_empty() {
        map_entries.push((0x0001, strings.len() as u32, string_ids_off as u32));
    }
    if !types.is_empty() {
        map_entries.push((0x0002, types.len() as u32, type_ids_off as u32));
    }
    if !protos.is_empty() {
        map_entries.push((0x0003, protos.len() as u32, proto_ids_off as u32));
    }
    if !fields.is_empty() {
        map_entries.push((0x0004, fields.len() as u32, field_ids_off as u32));
    }
    if !methods.is_empty() {
        map_entries.push((0x0005, methods.len() as u32, method_ids_off as u32));
    }
    if !classes.is_empty() {
        map_entries.push((0x0006, classes.len() as u32, class_defs_off as u32));
    }
    if !strings.is_empty() {
        map_entries.push((0x2002, strings.len() as u32, string_data_off[0]));
    }
    // type_lists
    let type_lists: Vec<u32> = proto_params_off.iter().copied().filter(|o| *o != 0).collect();
    if !type_lists.is_empty() {
        map_entries.push((0x1001, type_lists.len() as u32, type_lists[0]));
    }
    // code items
    let codes: Vec<u32> = code_offsets.values().copied().collect();
    if !codes.is_empty() {
        map_entries.push((0x2001, codes.len() as u32, *codes.iter().min().unwrap()));
    }
    // class_data items
    if !class_data_off.is_empty() {
        map_entries.push((0x2000, class_data_off.len() as u32, class_data_off[0]));
    }
    map_entries.push((0x1000, 1, map_off));
    map_entries.sort_by_key(|e| e.2);
    data.extend_from_slice(&u32v(map_entries.len() as u32));
    for (t, count, off) in map_entries {
        data.extend_from_slice(&u16v(t));
        data.extend_from_slice(&u16v(0));
        data.extend_from_slice(&u32v(count));
        data.extend_from_slice(&u32v(off));
    }

    let file_size = data_off + data.len();
    let mut out = Vec::with_capacity(file_size);
    out.extend_from_slice(b"dex\n035\0");
    out.extend_from_slice(&u32v(0)); // checksum placeholder
    out.extend_from_slice(&[0u8; 20]); // signature placeholder
    out.extend_from_slice(&u32v(file_size as u32));
    out.extend_from_slice(&u32v(header_size as u32));
    out.extend_from_slice(&u32v(0x1234_5678)); // endian tag
    out.extend_from_slice(&u32v(0)); // link_size
    out.extend_from_slice(&u32v(0)); // link_off
    out.extend_from_slice(&u32v(map_off));
    out.extend_from_slice(&u32v(strings.len() as u32));
    out.extend_from_slice(&u32v(string_ids_off as u32));
    out.extend_from_slice(&u32v(types.len() as u32));
    out.extend_from_slice(&u32v(type_ids_off as u32));
    out.extend_from_slice(&u32v(protos.len() as u32));
    out.extend_from_slice(&u32v(proto_ids_off as u32));
    out.extend_from_slice(&u32v(fields.len() as u32));
    out.extend_from_slice(&u32v(if fields.is_empty() { 0 } else { field_ids_off as u32 }));
    out.extend_from_slice(&u32v(methods.len() as u32));
    out.extend_from_slice(&u32v(method_ids_off as u32));
    out.extend_from_slice(&u32v(classes.len() as u32));
    out.extend_from_slice(&u32v(class_defs_off as u32));
    out.extend_from_slice(&u32v(data.len() as u32));
    out.extend_from_slice(&u32v(data_off as u32));
    assert_eq!(out.len(), header_size);

    for s in &strings {
        out.extend_from_slice(&u32v(string_data_off[sidx(s) as usize]));
    }
    for t in &types {
        out.extend_from_slice(&u32v(sidx(t) as u32));
    }
    for (i, (shorty, params, ret)) in protos.iter().enumerate() {
        // proto_id_item: shorty_idx u32, return_type_idx u16, pad u16, parameters_off u32
        out.extend_from_slice(&u32v(sidx(shorty) as u32));
        out.extend_from_slice(&u16v(tidx(ret)));
        out.extend_from_slice(&u16v(0));
        out.extend_from_slice(&u32v(proto_params_off[i]));
        let _ = params;
    }
    for (class, ty, name) in &fields {
        out.extend_from_slice(&u16v(tidx(class)));
        out.extend_from_slice(&u16v(tidx(ty)));
        out.extend_from_slice(&u32v(sidx(name) as u32));
    }
    for (class, name, params, ret) in &methods {
        out.extend_from_slice(&u16v(tidx(class)));
        out.extend_from_slice(&u16v(pidx(params, ret)));
        out.extend_from_slice(&u32v(sidx(name) as u32));
        let _ = name;
    }
    for (i, c) in classes.iter().enumerate() {
        // class_def_item: class_idx u16, pad u16, access_flags u32, superclass_idx u16,
        // pad u16, interfaces_off, source_file_idx, annotations_off, class_data_off,
        // static_values_off
        out.extend_from_slice(&u16v(tidx(&c.name)));
        out.extend_from_slice(&u16v(0));
        out.extend_from_slice(&u32v(c.access));
        match &c.super_name {
            Some(s) => {
                out.extend_from_slice(&u16v(tidx(s)));
                out.extend_from_slice(&u16v(0));
            }
            None => {
                out.extend_from_slice(&u16v(0xffff));
                out.extend_from_slice(&u16v(0));
            }
        }
        out.extend_from_slice(&u32v(0)); // interfaces_off
        match &c.source_file {
            Some(sf) => out.extend_from_slice(&u32v(sidx(sf) as u32)),
            None => out.extend_from_slice(&u32v(0xffff_ffff)),
        }
        out.extend_from_slice(&u32v(0)); // annotations_off
        out.extend_from_slice(&u32v(class_data_off[i]));
        out.extend_from_slice(&u32v(0)); // static_values_off
    }
    out.extend_from_slice(&data);
    assert_eq!(out.len(), file_size);

    // signature (SHA-1 over bytes[32..]) and checksum (adler32 over bytes[12..])
    let digest = sha1::Sha1::digest(&out[32..]);
    out[12..32].copy_from_slice(&digest);
    let checksum = adler32(&out[12..]);
    out[8..12].copy_from_slice(&checksum.to_le_bytes());
    out
}

// ---------------------------------------------------------------------------
// Minimal ELF for non-host ABIs
// ---------------------------------------------------------------------------

fn synthetic_aarch64_so(libname: &str) -> Vec<u8> {
    let _ = libname;
    let mut out = vec![0u8; 64];
    out[0..4].copy_from_slice(b"\x7fELF");
    out[4] = 2; // ELFCLASS64
    out[5] = 1; // little endian
    out[6] = 1; // version
    out[16..18].copy_from_slice(&3u16.to_le_bytes()); // ET_DYN
    out[18..20].copy_from_slice(&183u16.to_le_bytes()); // EM_AARCH64
    out[20..24].copy_from_slice(&1u32.to_le_bytes());
    // e_phoff=64, no program headers
    out[32..40].copy_from_slice(&64u64.to_le_bytes());
    out[52..54].copy_from_slice(&64u16.to_le_bytes()); // e_ehsize
    out[54..56].copy_from_slice(&56u16.to_le_bytes()); // e_phentsize
    out[56..58].copy_from_slice(&0u16.to_le_bytes()); // e_phnum
    out
}

// ---------------------------------------------------------------------------
// Manifest builders
// ---------------------------------------------------------------------------

fn build_manifest(
    package: &str,
    version_code: i32,
    version_name: &str,
    label_ref: u32,
    extra_permissions: &[&str],
    activity: &str,
    split: Option<&str>,
) -> Vec<u8> {
    use XVal::*;
    let ns = Some("http://schemas.android.com/apk/res/android");
    let mut manifest_attrs = vec![
        attr(None, "package", Str(package.to_string())),
        attr(ns, "versionCode", Int(version_code)),
        attr(ns, "versionName", Str(version_name.to_string())),
    ];
    if let Some(sp) = split {
        manifest_attrs.push(attr(None, "split", Str(sp.to_string())));
    }
    let mut children = vec![XElement {
        name: "uses-sdk",
        attrs: vec![
            attr(ns, "minSdkVersion", Int(34)),
            attr(ns, "targetSdkVersion", Int(36)),
        ],
        children: vec![],
    }];
    for p in extra_permissions {
        children.push(XElement {
            name: "uses-permission",
            attrs: vec![attr(ns, "name", Str(p.to_string()))],
            children: vec![],
        });
    }
    let mut app_children = Vec::new();
    if !activity.is_empty() {
        app_children.push(XElement {
            name: "activity",
            attrs: vec![
                attr(ns, "name", Str(activity.to_string())),
                attr(ns, "exported", Bool(true)),
            ],
            children: vec![XElement {
                name: "intent-filter",
                attrs: vec![],
                children: vec![
                    XElement {
                        name: "action",
                        attrs: vec![attr(ns, "name", Str("android.intent.action.MAIN".into()))],
                        children: vec![],
                    },
                    XElement {
                        name: "category",
                        attrs: vec![attr(
                            ns,
                            "name",
                            Str("android.intent.category.LAUNCHER".into()),
                        )],
                        children: vec![],
                    },
                ],
            }],
        });
    }
    children.push(XElement {
        name: "application",
        attrs: vec![
            attr(ns, "label", Ref(label_ref)),
            attr(ns, "debuggable", Bool(false)),
        ],
        children: app_children,
    });
    let root = XElement { name: "manifest", attrs: manifest_attrs, children };
    build_axml(&root)
}

// ---------------------------------------------------------------------------
// Native library source
// ---------------------------------------------------------------------------

const HELLO_C: &str = r#"
typedef struct JNIEnv_ { void** functions; } JNIEnv_;
typedef struct JavaVM_ { void** functions; } JavaVM_;

int JNI_OnLoad(JavaVM_* vm, void* reserved) {
    (void)vm; (void)reserved;
    return 0x00010006; /* JNI_VERSION_1_6 */
}

void* Java_@@CLASS@@_stringFromJNI(JNIEnv_* env, void* thiz) {
    (void)thiz;
    typedef void* (*new_string_utf_t)(JNIEnv_*, const char*);
    new_string_utf_t nsu = (new_string_utf_t)env->functions[167]; /* NewStringUTF */
    return nsu(env, "hello from native JNI");
}
"#;

fn compile_native(dir: &Path, class_sym: &str, out_name: &str) -> Result<Vec<u8>, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let src = dir.join(format!("{class_sym}.c"));
    let obj = dir.join(out_name);
    std::fs::write(&src, HELLO_C.replace("@@CLASS@@", class_sym)).map_err(|e| e.to_string())?;
    // Freestanding: no libc dependency, so the same .so loads under both the host glibc
    // loader (interpreter engine) and Android's Bionic linker inside the sysroot (ART).
    let status = Command::new("gcc")
        .args(["-shared", "-fPIC", "-O2", "-nostdlib", "-fno-stack-protector", "-o"])
        .arg(&obj)
        .arg(&src)
        .status()
        .map_err(|e| format!("gcc not runnable: {e}"))?;
    if !status.success() {
        return Err(format!("gcc failed building {out_name}"));
    }
    std::fs::read(&obj).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Fixture definitions
// ---------------------------------------------------------------------------

fn compile_native_nostdlib(dir: &Path, class_sym: &str, out_name: &str) -> Result<Vec<u8>, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let src = dir.join(format!("{class_sym}.c"));
    let obj = dir.join(out_name);
    std::fs::write(&src, HELLO_C.replace("@@CLASS@@", class_sym)).map_err(|e| e.to_string())?;
    let status = Command::new("gcc")
        .args([
            "-shared", "-fPIC", "-O2", "-nostdlib", "-fno-stack-protector",
            "-Wl,-soname,libhello.so", "-o",
        ])
        .arg(&obj)
        .arg(&src)
        .status()
        .map_err(|e| format!("gcc not runnable: {e}"))?;
    if !status.success() {
        return Err(format!("gcc failed building {out_name} (nostdlib)"));
    }
    std::fs::read(&obj).map_err(|e| e.to_string())
}

fn dex_canvas() -> Vec<u8> {
    let class = "Lcom/example/canvas/MainActivity;".to_string();
    let activity_super = "Landroid/app/Activity;".to_string();
    let canvas = "Lalr/Canvas;".to_string();
    let methods = vec![
        MethodSpec {
            class: class.clone(),
            name: "<init>".into(),
            params: vec![],
            ret: "V".into(),
            access: 0x10001,
            virtual_: false,
            code: Some((
                1,
                1,
                vec![
                    Op::Invoke {
                        kind: 0x70,
                        args: vec![0],
                        class: activity_super.clone(),
                        name: "<init>".into(),
                        params: vec![],
                        ret: "V".into(),
                    },
                    Op::ReturnVoid,
                ],
            )),
        },
        MethodSpec {
            class: class.clone(),
            name: "onCreate".into(),
            params: vec!["Landroid/os/Bundle;".into()],
            ret: "V".into(),
            access: 0x0001,
            virtual_: true,
            code: Some((
                8,
                2,
                vec![
                    Op::Invoke {
                        kind: 0x6f,
                        args: vec![6, 7],
                        class: activity_super.clone(),
                        name: "onCreate".into(),
                        params: vec!["Landroid/os/Bundle;".into()],
                        ret: "V".into(),
                    },
                    // background fill
                    Op::Const32(0, 0xFF101418u32 as i32),
                    Op::Invoke {
                        kind: 0x71,
                        args: vec![0],
                        class: canvas.clone(),
                        name: "fill".into(),
                        params: vec!["I".into()],
                        ret: "V".into(),
                    },
                    // accent bar
                    Op::Const32(0, 40),
                    Op::Const32(1, 150),
                    Op::Const32(2, 440),
                    Op::Const32(3, 230),
                    Op::Const32(4, 0xFFFF4D00u32 as i32),
                    Op::Invoke {
                        kind: 0x71,
                        args: vec![0, 1, 2, 3, 4],
                        class: canvas.clone(),
                        name: "rect".into(),
                        params: vec!["I".into(), "I".into(), "I".into(), "I".into(), "I".into()],
                        ret: "V".into(),
                    },
                    // headline text
                    Op::ConstString(0, "HELLO FROM ANDROID CANVAS".into()),
                    Op::Const32(1, 60),
                    Op::Const32(2, 80),
                    Op::Const32(3, 0xFFFFFFFFu32 as i32),
                    Op::Invoke {
                        kind: 0x71,
                        args: vec![0, 1, 2, 3],
                        class: canvas.clone(),
                        name: "text".into(),
                        params: vec!["Ljava/lang/String;".into(), "I".into(), "I".into(), "I".into()],
                        ret: "V".into(),
                    },
                    // second line in white under the bar? keep headline + status line
                    Op::ConstString(0, "ALR CANVAS BRIDGE".into()),
                    Op::Const32(1, 60),
                    Op::Const32(2, 100),
                    Op::Const32(3, 0xFFCCCCCCu32 as i32),
                    Op::Invoke {
                        kind: 0x71,
                        args: vec![0, 1, 2, 3],
                        class: canvas.clone(),
                        name: "text".into(),
                        params: vec!["Ljava/lang/String;".into(), "I".into(), "I".into(), "I".into()],
                        ret: "V".into(),
                    },
                    Op::ReturnVoid,
                ],
            )),
        },
    ];
    build_dex(&[ClassSpec {
        name: class,
        super_name: Some(activity_super),
        access: 0x0001,
        source_file: Some("MainActivity.java".into()),
        methods,
    }])
}

/// Cross-compile a freestanding AArch64 JNI library with the cached clang wrapper
/// (`scripts/fetch-arm64-cross.sh`). Returns None when no cross compiler is available.
fn compile_native_arm64(dir: &Path, class_sym: &str, out_name: &str) -> Option<Vec<u8>> {
    let cc = std::env::var("ALR_ARM64_CC").ok().filter(|p| Path::new(p).exists()).unwrap_or_else(|| {
        format!("{}/.cache/alr/qemu/cross/arm64-clang", std::env::var("HOME").unwrap_or_default())
    });
    if !Path::new(&cc).exists() {
        return None;
    }
    std::fs::create_dir_all(dir).ok()?;
    let src = dir.join(format!("{class_sym}.arm64.c"));
    let obj = dir.join(out_name);
    std::fs::write(&src, HELLO_C.replace("@@CLASS@@", class_sym)).ok()?;
    let status = Command::new(&cc)
        .args(["-shared", "-fPIC", "-O2", "-fno-stack-protector", "-Wl,-soname,libhello.so", "-o"])
        .arg(&obj)
        .arg(&src)
        .status()
        .ok()?;
    if !status.success() {
        eprintln!("alr-fixtures: warning: arm64 cross compile failed for {out_name}");
        return None;
    }
    std::fs::read(&obj).ok()
}

fn dex_integ() -> Vec<u8> {
    let class = "Lcom/example/integ/MainActivity;".to_string();
    let activity_super = "Landroid/app/Activity;".to_string();
    let canvas = "Lalr/Canvas;".to_string();
    let notify = "Lalr/Notify;".to_string();
    let clip = "Lalr/Clip;".to_string();
    let methods = vec![
        MethodSpec {
            class: class.clone(),
            name: "<init>".into(),
            params: vec![],
            ret: "V".into(),
            access: 0x10001,
            virtual_: false,
            code: Some((
                1,
                1,
                vec![
                    Op::Invoke {
                        kind: 0x70,
                        args: vec![0],
                        class: activity_super.clone(),
                        name: "<init>".into(),
                        params: vec![],
                        ret: "V".into(),
                    },
                    Op::ReturnVoid,
                ],
            )),
        },
        MethodSpec {
            class: class.clone(),
            name: "onCreate".into(),
            params: vec!["Landroid/os/Bundle;".into()],
            ret: "V".into(),
            access: 0x0001,
            virtual_: true,
            code: Some((
                8,
                2,
                vec![
                    Op::Invoke {
                        kind: 0x6f,
                        args: vec![6, 7],
                        class: activity_super.clone(),
                        name: "onCreate".into(),
                        params: vec!["Landroid/os/Bundle;".into()],
                        ret: "V".into(),
                    },
                    // background + accent bar + text via the Canvas stub
                    Op::Const32(0, 0xFF0B1220u32 as i32),
                    Op::Invoke { kind: 0x71, args: vec![0], class: canvas.clone(), name: "fill".into(), params: vec!["I".into()], ret: "V".into() },
                    Op::Const32(0, 30),
                    Op::Const32(1, 110),
                    Op::Const32(2, 450),
                    Op::Const32(3, 250),
                    Op::Const32(4, 0xFF2E7D32u32 as i32),
                    Op::Invoke { kind: 0x71, args: vec![0, 1, 2, 3, 4], class: canvas.clone(), name: "rect".into(), params: vec!["I".into(), "I".into(), "I".into(), "I".into(), "I".into()], ret: "V".into() },
                    Op::ConstString(0, "ALR INTEGRATION APP".into()),
                    Op::Const32(1, 50),
                    Op::Const32(2, 50),
                    Op::Const32(3, 0xFFFFFFFFu32 as i32),
                    Op::Invoke { kind: 0x71, args: vec![0, 1, 2, 3], class: canvas.clone(), name: "text".into(), params: vec!["Ljava/lang/String;".into(), "I".into(), "I".into(), "I".into()], ret: "V".into() },
                    // log line
                    Op::ConstString(0, "alr".into()),
                    Op::ConstString(1, "integration app running".into()),
                    Op::Invoke { kind: 0x71, args: vec![0, 1], class: "Landroid/util/Log;".into(), name: "i".into(), params: vec!["Ljava/lang/String;".into(), "Ljava/lang/String;".into()], ret: "I".into() },
                    // desktop notification bridge
                    Op::ConstString(0, "ALR Integration".into()),
                    Op::ConstString(1, "Hello from the Android app".into()),
                    Op::Invoke { kind: 0x71, args: vec![0, 1], class: notify, name: "post".into(), params: vec!["Ljava/lang/String;".into(), "Ljava/lang/String;".into()], ret: "V".into() },
                    // clipboard bridge
                    Op::ConstString(0, "copied from Android app".into()),
                    Op::Invoke { kind: 0x71, args: vec![0], class: clip, name: "copy".into(), params: vec!["Ljava/lang/String;".into()], ret: "V".into() },
                    // forged bridge lines (printed by the app without the host token): the
                    // manager must reject them
                    Op::ConstString(0, "alr".into()),
                    Op::ConstString(1, "ALRCANVAS fill 0xff000000".into()),
                    Op::Invoke { kind: 0x71, args: vec![0, 1], class: "Landroid/util/Log;".into(), name: "i".into(), params: vec!["Ljava/lang/String;".into(), "Ljava/lang/String;".into()], ret: "I".into() },
                    Op::ConstString(0, "alr".into()),
                    Op::ConstString(1, "ALRNOTIFY forged|forged body".into()),
                    Op::Invoke { kind: 0x71, args: vec![0, 1], class: "Landroid/util/Log;".into(), name: "i".into(), params: vec!["Ljava/lang/String;".into(), "Ljava/lang/String;".into()], ret: "I".into() },
                    Op::ReturnVoid,
                ],
            )),
        },
    ];
    build_dex(&[ClassSpec {
        name: class,
        super_name: Some(activity_super),
        access: 0x0001,
        source_file: Some("MainActivity.java".into()),
        methods,
    }])
}

fn dex_hello(pkg_class: &str) -> Vec<u8> {
    // class descriptor e.g. Lcom/example/hello/MainActivity;
    let class = format!("L{pkg_class};");
    let activity_super = "Landroid/app/Activity;".to_string();
    let methods = vec![
        MethodSpec {
            class: class.clone(),
            name: "<init>".into(),
            params: vec![],
            ret: "V".into(),
            access: 0x10001,
            virtual_: false,
            code: Some((
                1,
                1,
                vec![Op::Invoke {
                    kind: 0x70, // invoke-direct
                    args: vec![0],
                    class: activity_super.clone(),
                    name: "<init>".into(),
                    params: vec![],
                    ret: "V".into(),
                }, Op::ReturnVoid],
            )),
        },
        MethodSpec {
            class: class.clone(),
            name: "onCreate".into(),
            params: vec!["Landroid/os/Bundle;".into()],
            ret: "V".into(),
            access: 0x0001,
            virtual_: true,
            code: Some((
                4,
                2,
                vec![
                    Op::Invoke {
                        kind: 0x6f, // invoke-super
                        args: vec![2, 3],
                        class: activity_super.clone(),
                        name: "onCreate".into(),
                        params: vec!["Landroid/os/Bundle;".into()],
                        ret: "V".into(),
                    },
                    Op::ConstString(0, "alr".into()),
                    Op::ConstString(1, format!("hello from DEX ({pkg_class})")),
                    Op::Invoke {
                        kind: 0x71, // invoke-static
                        args: vec![0, 1],
                        class: "Landroid/util/Log;".into(),
                        name: "i".into(),
                        params: vec!["Ljava/lang/String;".into(), "Ljava/lang/String;".into()],
                        ret: "I".into(),
                    },
                    Op::MoveResult(0),
                    Op::ReturnVoid,
                ],
            )),
        },
    ];
    build_dex(&[ClassSpec {
        name: class,
        super_name: Some(activity_super),
        access: 0x0001,
        source_file: Some("MainActivity.java".into()),
        methods,
    }])
}

fn dex_native(pkg_class: &str, lib_name: &str) -> Vec<u8> {
    let class = format!("L{pkg_class};");
    let activity_super = "Landroid/app/Activity;".to_string();
    let methods = vec![
        MethodSpec {
            class: class.clone(),
            name: "<init>".into(),
            params: vec![],
            ret: "V".into(),
            access: 0x10001,
            virtual_: false,
            code: Some((
                1,
                1,
                vec![
                    Op::Invoke {
                        kind: 0x70,
                        args: vec![0],
                        class: activity_super.clone(),
                        name: "<init>".into(),
                        params: vec![],
                        ret: "V".into(),
                    },
                    Op::ReturnVoid,
                ],
            )),
        },
        MethodSpec {
            class: class.clone(),
            name: "onCreate".into(),
            params: vec!["Landroid/os/Bundle;".into()],
            ret: "V".into(),
            access: 0x0001,
            virtual_: true,
            code: Some((
                4,
                2,
                vec![
                    Op::Invoke {
                        kind: 0x6f, // invoke-super Activity.onCreate(Bundle)
                        args: vec![2, 3],
                        class: activity_super.clone(),
                        name: "onCreate".into(),
                        params: vec!["Landroid/os/Bundle;".into()],
                        ret: "V".into(),
                    },
                    Op::ConstString(0, lib_name.into()),
                    Op::Invoke {
                        kind: 0x71,
                        args: vec![0],
                        class: "Ljava/lang/System;".into(),
                        name: "loadLibrary".into(),
                        params: vec!["Ljava/lang/String;".into()],
                        ret: "V".into(),
                    },
                    Op::Invoke {
                        kind: 0x6e, // invoke-virtual: native method on this
                        args: vec![2],
                        class: class.clone(),
                        name: "stringFromJNI".into(),
                        params: vec![],
                        ret: "Ljava/lang/String;".into(),
                    },
                    Op::MoveResultObj(1),
                    Op::ConstString(0, "alr".into()),
                    Op::Invoke {
                        kind: 0x71,
                        args: vec![0, 1],
                        class: "Landroid/util/Log;".into(),
                        name: "i".into(),
                        params: vec!["Ljava/lang/String;".into(), "Ljava/lang/String;".into()],
                        ret: "I".into(),
                    },
                    Op::MoveResult(0),
                    Op::ReturnVoid,
                ],
            )),
        },
        MethodSpec {
            class: class.clone(),
            name: "stringFromJNI".into(),
            params: vec![],
            ret: "Ljava/lang/String;".into(),
            access: 0x0101, // public native
            virtual_: true,
            code: None,
        },
    ];
    build_dex(&[ClassSpec {
        name: class,
        super_name: Some(activity_super),
        access: 0x0001,
        source_file: Some("MainActivity.java".into()),
        methods,
    }])
}

fn manifest_mf(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    use sha2::Digest;
    let mut s = String::from("Manifest-Version: 1.0\r\nCreated-By: alr-fixtures\r\n\r\n");
    for (name, body) in entries {
        let d = sha2::Sha256::digest(body);
        let b64 = base64(&d);
        s.push_str(&format!("Name: {name}\r\nSHA-256-Digest: {b64}\r\n\r\n"));
    }
    s.into_bytes()
}

fn base64(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

fn write_file(dir: &Path, name: &str, data: &[u8]) -> Result<(), String> {
    let p = dir.join(name);
    std::fs::write(&p, data).map_err(|e| format!("write {}: {e}", p.display()))
}

fn apk_with_entries(entries: Vec<(String, Vec<u8>)>, signer: &Signer) -> Result<Vec<u8>, String> {
    let mut with_mf = entries;
    let mf = manifest_mf(&with_mf);
    with_mf.insert(0, ("META-INF/MANIFEST.MF".into(), mf));
    build_signed_apk(with_mf, signer)
}

fn main() {
    let out = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("fixtures"));
    if let Err(e) = run(&out) {
        eprintln!("alr-fixtures: {e}");
        std::process::exit(1);
    }
    println!("fixtures written to {}", out.display());
    for (name, desc) in [
        ("hello-dex.apk", "DEX-only app com.example.hello (label @string/app_name -> Hello DEX)"),
        ("hello-draw.apk", "Canvas app com.example.canvas (alr.Canvas draw-command Surface bridge)"),
        ("hello-integ.apk", "Integration app com.example.integ (Canvas + Log + Notify + Clip bridges)"),
        ("hello-native.apk", "DEX + x86_64 native lib + synthetic arm64 lib (com.example.nativeapp)"),
        ("arm64-only.apk", "ARM64-only APK (com.example.armonly, DEX Activity + synthetic arm64 lib)"),
        ("arm64-native.apk", "ARM64-only APK with real cross-compiled arm64 JNI .so (needs arm64 cross clang)"),
        ("split-base.apk", "base APK of split set com.example.splitapp (no native libs)"),
        ("split_config.x86_64.apk", "split config split for x86_64 of com.example.splitapp"),
        ("hello-dex-v2.apk", "com.example.hello versionCode 2 (update fixture, same signer)"),
        ("hello-dex-other.apk", "com.example.hello signed by a second key (signature mismatch fixture)"),
        ("PropInit.dex", "DEX loading libpropinit.so (Bionic /dev/__properties__ bootstrap helper)"),
        ("FrameworkProbe.dex", "DEX calling real framework android.util.Log.i (app_process64 spike)"),
        ("HelloMain.dex", "standalone DEX with Hello.main() — runnable by real ART dalvikvm64"),
        ("HelloJni.dex", "standalone DEX that System.loadLibrary's a JNI library (real ART JNI path)"),
        ("jni/libhello.so", "freestanding (no libc) x86_64 JNI library for the real ART/Bionic spike"),
        ("hello-ecdsa.apk", "APK signed with APK Signature Scheme v2 ECDSA-P256-SHA256"),
        ("hello-pss.apk", "APK signed with APK Signature Scheme v2 RSA-PSS-SHA256"),
        ("tampered.apk", "hello-dex.apk with a mutated DEX string -> v2 digest must fail"),
        ("unsigned.apk", "hello-dex-like APK without signing block"),
    ] {
        println!("  {name:<26} {desc}");
    }
}

fn run(out: &Path) -> Result<(), String> {
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let signer = Signer::init(&out.join("signing"))?;
    let native_dir = out.join("native-build");

    let ns = Some("http://schemas.android.com/apk/res/android");

    // --- hello-dex.apk
    {
        let label_ref = 0x7f01_0000u32;
        let manifest = build_manifest(
            "com.example.hello",
            1,
            "1.0",
            label_ref,
            &["android.permission.INTERNET"],
            "com.example.hello.MainActivity",
            None,
        );
        let arsc = build_arsc("com.example.hello", "Hello DEX");
        let dex = dex_hello("com/example/hello/MainActivity");
        let apk = apk_with_entries(
            vec![
                ("AndroidManifest.xml".into(), manifest),
                ("resources.arsc".into(), arsc),
                ("classes.dex".into(), dex),
            ],
            &signer,
        )?;
        write_file(out, "hello-dex.apk", &apk)?;
        let _ = ns;
    }

    // --- hello-draw.apk: Activity that draws through the alr.Canvas stub (Surface bridge)
    {
        let manifest = build_manifest(
            "com.example.canvas",
            1,
            "1.0",
            0x7f01_0000u32,
            &[],
            "com.example.canvas.MainActivity",
            None,
        );
        let arsc = build_arsc("com.example.canvas", "Canvas App");
        let dex = dex_canvas();
        let apk = apk_with_entries(
            vec![
                ("AndroidManifest.xml".into(), manifest),
                ("resources.arsc".into(), arsc),
                ("classes.dex".into(), dex),
            ],
            &signer,
        )?;
        write_file(out, "hello-draw.apk", &apk)?;
    }

    // --- hello-integ.apk: Canvas + Log + Notify + Clip bridges
    {
        let manifest = build_manifest(
            "com.example.integ",
            1,
            "1.0",
            0x7f01_0000u32,
            &["android.permission.POST_NOTIFICATIONS"],
            "com.example.integ.MainActivity",
            None,
        );
        let arsc = build_arsc("com.example.integ", "Integration App");
        let dex = dex_integ();
        let apk = apk_with_entries(
            vec![
                ("AndroidManifest.xml".into(), manifest),
                ("resources.arsc".into(), arsc),
                ("classes.dex".into(), dex),
            ],
            &signer,
        )?;
        write_file(out, "hello-integ.apk", &apk)?;
    }

    // --- hello-native.apk (x86_64 + arm64 placeholder)
    {
        let label_ref = 0x7f01_0000u32;
        let manifest = build_manifest(
            "com.example.nativeapp",
            7,
            "2.3.1",
            label_ref,
            &["android.permission.INTERNET", "android.permission.CAMERA"],
            "com.example.nativeapp.MainActivity",
            None,
        );
        let arsc = build_arsc("com.example.nativeapp", "Hello Native");
        let dex = dex_native("com/example/nativeapp/MainActivity", "nativeapp");
        let so = compile_native(&native_dir, "com_example_nativeapp_MainActivity", "libnativeapp.so")?;
        let arm = synthetic_aarch64_so("libnativeapp.so");
        let apk = apk_with_entries(
            vec![
                ("AndroidManifest.xml".into(), manifest),
                ("resources.arsc".into(), arsc),
                ("classes.dex".into(), dex),
                ("lib/x86_64/libnativeapp.so".into(), so),
                ("lib/arm64-v8a/libnativeapp.so".into(), arm),
            ],
            &signer,
        )?;
        write_file(out, "hello-native.apk", &apk)?;
    }

    // --- arm64-only.apk
    {
        let label_ref = 0x7f01_0000u32;
        let manifest = build_manifest(
            "com.example.armonly",
            3,
            "3.0",
            label_ref,
            &[],
            "com.example.armonly.MainActivity",
            None,
        );
        let arsc = build_arsc("com.example.armonly", "ARM Only");
        // DEX-only Activity logging through the framework stub (the synthetic ARM64 .so
        // keeps the package ARM64-only for ABI/DBT selection; arm64 JNI needs a cross C
        // compiler which is not installed here).
        let dex = dex_hello("com/example/armonly/MainActivity");
        let arm = synthetic_aarch64_so("libarmonly.so");
        let apk = apk_with_entries(
            vec![
                ("AndroidManifest.xml".into(), manifest),
                ("resources.arsc".into(), arsc),
                ("classes.dex".into(), dex),
                ("lib/arm64-v8a/libarmonly.so".into(), arm),
            ],
            &signer,
        )?;
        write_file(out, "arm64-only.apk", &apk)?;
    }

    // --- arm64-native.apk: ARM64-only APK with a real translated JNI .so (needs cross clang)
    if let Some(so) = compile_native_arm64(&native_dir, "com_example_arm64native_MainActivity", "libarm64native.so") {
        let manifest = build_manifest(
            "com.example.arm64native",
            1,
            "1.0",
            0x7f01_0000u32,
            &[],
            "com.example.arm64native.MainActivity",
            None,
        );
        let arsc = build_arsc("com.example.arm64native", "ARM64 Native");
        let dex = dex_native("com/example/arm64native/MainActivity", "arm64native");
        let apk = apk_with_entries(
            vec![
                ("AndroidManifest.xml".into(), manifest),
                ("resources.arsc".into(), arsc),
                ("classes.dex".into(), dex),
                ("lib/arm64-v8a/libarm64native.so".into(), so),
            ],
            &signer,
        )?;
        write_file(out, "arm64-native.apk", &apk)?;
    }

    // --- split set
    {
        let label_ref = 0x7f01_0000u32;
        let base_manifest = build_manifest(
            "com.example.splitapp",
            11,
            "1.1",
            label_ref,
            &[],
            "com.example.splitapp.MainActivity",
            None,
        );
        let arsc = build_arsc("com.example.splitapp", "Split App");
        let dex = dex_native("com/example/splitapp/MainActivity", "splitapp");
        let base = apk_with_entries(
            vec![
                ("AndroidManifest.xml".into(), base_manifest),
                ("resources.arsc".into(), arsc),
                ("classes.dex".into(), dex),
            ],
            &signer,
        )?;
        write_file(out, "split-base.apk", &base)?;

        let split_manifest = build_manifest(
            "com.example.splitapp",
            11,
            "1.1",
            0u32,
            &[],
            "",
            Some("config.x86_64"),
        );
        let so = compile_native(&native_dir, "com_example_splitapp_MainActivity", "libsplitapp.so")?;
        let split_apk = apk_with_entries(
            vec![
                ("AndroidManifest.xml".into(), split_manifest),
                ("lib/x86_64/libsplitapp.so".into(), so),
            ],
            &signer,
        )?;
        write_file(out, "split_config.x86_64.apk", &split_apk)?;
    }

    // --- hello-dex-v2.apk (same signer, versionCode 2) and hello-dex-other.apk (different signer)
    {
        let label_ref = 0x7f01_0000u32;
        let manifest = build_manifest(
            "com.example.hello",
            2,
            "2.0",
            label_ref,
            &["android.permission.INTERNET"],
            "com.example.hello.MainActivity",
            None,
        );
        let arsc = build_arsc("com.example.hello", "Hello DEX");
        let dex = dex_hello("com/example/hello/MainActivity");
        let apk = apk_with_entries(
            vec![
                ("AndroidManifest.xml".into(), manifest),
                ("resources.arsc".into(), arsc),
                ("classes.dex".into(), dex),
            ],
            &signer,
        )?;
        write_file(out, "hello-dex-v2.apk", &apk)?;

        let signer2 = Signer::init(&out.join("signing2"))?;
        let manifest_v1 = build_manifest(
            "com.example.hello",
            1,
            "1.0",
            0x7f01_0000u32,
            &["android.permission.INTERNET"],
            "com.example.hello.MainActivity",
            None,
        );
        let arsc2 = build_arsc("com.example.hello", "Hello DEX");
        let dex2 = dex_hello("com/example/hello/MainActivity");
        let apk2 = apk_with_entries(
            vec![
                ("AndroidManifest.xml".into(), manifest_v1),
                ("resources.arsc".into(), arsc2),
                ("classes.dex".into(), dex2),
            ],
            &signer2,
        )?;
        write_file(out, "hello-dex-other.apk", &apk2)?;
    }

    // --- PropInit.dex: loads libpropinit.so whose JNI_OnLoad boots the Bionic property area
    {
        let class = "LPropInit;".to_string();
        let methods = vec![MethodSpec {
            class: class.clone(),
            name: "main".into(),
            params: vec!["[Ljava/lang/String;".into()],
            ret: "V".into(),
            access: 0x0009,
            virtual_: false,
            code: Some((
                3,
                1,
                vec![
                    Op::ConstString(1, "propinit".into()),
                    Op::Invoke {
                        kind: 0x71,
                        args: vec![1],
                        class: "Ljava/lang/System;".into(),
                        name: "loadLibrary".into(),
                        params: vec!["Ljava/lang/String;".into()],
                        ret: "V".into(),
                    },
                    Op::ReturnVoid,
                ],
            )),
        }];
        let dex = build_dex(&[ClassSpec {
            name: class,
            super_name: Some("Ljava/lang/Object;".into()),
            access: 0x0001,
            source_file: Some("PropInit.java".into()),
            methods,
        }]);
        write_file(out, "PropInit.dex", &dex)?;
    }

    // --- FrameworkProbe.dex: calls the REAL framework android.util.Log.i (via app_process64)
    {
        let class = "LProbe;".to_string();
        let methods = vec![MethodSpec {
            class: class.clone(),
            name: "main".into(),
            params: vec!["[Ljava/lang/String;".into()],
            ret: "V".into(),
            access: 0x0009,
            virtual_: false,
            code: Some((
                3,
                1,
                vec![
                    Op::ConstString(1, "android_runtime".into()),
                    Op::Invoke {
                        kind: 0x71,
                        args: vec![1],
                        class: "Ljava/lang/System;".into(),
                        name: "loadLibrary".into(),
                        params: vec!["Ljava/lang/String;".into()],
                        ret: "V".into(),
                    },
                    Op::ConstString(1, "ALRProbe".into()),
                    Op::ConstString(2, "real framework.jar Log.i via libandroid_runtime JNI on Android 16 ART".into()),
                    Op::Invoke {
                        kind: 0x71,
                        args: vec![1, 2],
                        class: "Landroid/util/Log;".into(),
                        name: "i".into(),
                        params: vec!["Ljava/lang/String;".into(), "Ljava/lang/String;".into()],
                        ret: "I".into(),
                    },
                    Op::ReturnVoid,
                ],
            )),
        }];
        let dex = build_dex(&[ClassSpec {
            name: class,
            super_name: Some("Ljava/lang/Object;".into()),
            access: 0x0001,
            source_file: Some("Probe.java".into()),
            methods,
        }]);
        write_file(out, "FrameworkProbe.dex", &dex)?;
    }

    // --- HelloMain.dex: standalone DEX (no Android framework) executable by real ART
    {
        let class = "LHello;".to_string();
        let methods = vec![MethodSpec {
            class: class.clone(),
            name: "main".into(),
            params: vec!["[Ljava/lang/String;".into()],
            ret: "V".into(),
            access: 0x0009, // public static
            virtual_: false,
            code: Some((
                3,
                1,
                vec![
                    Op::SGetObject {
                        dst: 1,
                        class: "Ljava/lang/System;".into(),
                        name: "out".into(),
                        ty: "Ljava/io/PrintStream;".into(),
                    },
                    Op::ConstString(2, "hello from real ART on Linux (Android 16 dalvikvm64)".into()),
                    Op::Invoke {
                        kind: 0x6e,
                        args: vec![1, 2],
                        class: "Ljava/io/PrintStream;".into(),
                        name: "println".into(),
                        params: vec!["Ljava/lang/String;".into()],
                        ret: "V".into(),
                    },
                    Op::ReturnVoid,
                ],
            )),
        }];
        let dex = build_dex(&[ClassSpec {
            name: class,
            super_name: Some("Ljava/lang/Object;".into()),
            access: 0x0001,
            source_file: Some("Hello.java".into()),
            methods,
        }]);
        write_file(out, "HelloMain.dex", &dex)?;
    }

    // --- HelloJni.dex + libhello-bionic.so: standalone DEX that loads a freestanding
    // JNI library via System.loadLibrary and prints the native result. Runnable on the
    // real Android 16 ART + Bionic linker from the extracted sysroot (alr art --lib).
    {
        let class = "LHello;".to_string();
        let methods = vec![
            MethodSpec {
                class: class.clone(),
                name: "main".into(),
                params: vec!["[Ljava/lang/String;".into()],
                ret: "V".into(),
                access: 0x0009,
                virtual_: false,
                code: Some((
                    4,
                    1,
                    vec![
                        Op::ConstString(1, "hello".into()),
                        Op::Invoke {
                            kind: 0x71,
                            args: vec![1],
                            class: "Ljava/lang/System;".into(),
                            name: "loadLibrary".into(),
                            params: vec!["Ljava/lang/String;".into()],
                            ret: "V".into(),
                        },
                        Op::Invoke {
                            kind: 0x71,
                            args: vec![],
                            class: "LHello;".into(),
                            name: "stringFromJNI".into(),
                            params: vec![],
                            ret: "Ljava/lang/String;".into(),
                        },
                        Op::MoveResultObj(2),
                        Op::SGetObject {
                            dst: 1,
                            class: "Ljava/lang/System;".into(),
                            name: "out".into(),
                            ty: "Ljava/io/PrintStream;".into(),
                        },
                        Op::Invoke {
                            kind: 0x6e,
                            args: vec![1, 2],
                            class: "Ljava/io/PrintStream;".into(),
                            name: "println".into(),
                            params: vec!["Ljava/lang/String;".into()],
                            ret: "V".into(),
                        },
                        Op::ReturnVoid,
                    ],
                )),
            },
            MethodSpec {
                class: class.clone(),
                name: "stringFromJNI".into(),
                params: vec![],
                ret: "Ljava/lang/String;".into(),
                access: 0x0109, // public static native
                virtual_: false,
                code: None,
            },
        ];
        let dex = build_dex(&[ClassSpec {
            name: class,
            super_name: Some("Ljava/lang/Object;".into()),
            access: 0x0001,
            source_file: Some("Hello.java".into()),
            methods,
        }]);
        write_file(out, "HelloJni.dex", &dex)?;
        let so = compile_native_nostdlib(&native_dir, "Hello", "libhello.so")?;
        std::fs::create_dir_all(out.join("jni")).map_err(|e| e.to_string())?;
        write_file(out, "jni/libhello.so", &so)?;
    }

    // --- ECDSA-P256 signed APK and RSA-PSS signed APK (alternate v2 signature schemes)
    {
        let ecdsa_signer = Signer::init_ec(&out.join("signing-ec"))?;
        let manifest = build_manifest(
            "com.example.helloecdsa",
            1,
            "1.0",
            0x7f01_0000u32,
            &["android.permission.INTERNET"],
            "com.example.helloecdsa.MainActivity",
            None,
        );
        let arsc = build_arsc("com.example.helloecdsa", "ECDSA App");
        let dex = dex_hello("com/example/helloecdsa/MainActivity");
        let apk = apk_with_entries(
            vec![
                ("AndroidManifest.xml".into(), manifest),
                ("resources.arsc".into(), arsc),
                ("classes.dex".into(), dex),
            ],
            &ecdsa_signer,
        )?;
        write_file(out, "hello-ecdsa.apk", &apk)?;

        let pss_signer = Signer::init_with(&out.join("signing-pss"), "rsa", 0x0101, true)?;
        let manifest = build_manifest(
            "com.example.hellopss",
            1,
            "1.0",
            0x7f01_0000u32,
            &["android.permission.INTERNET"],
            "com.example.hellopss.MainActivity",
            None,
        );
        let arsc = build_arsc("com.example.hellopss", "PSS App");
        let dex = dex_hello("com/example/hellopss/MainActivity");
        let apk = apk_with_entries(
            vec![
                ("AndroidManifest.xml".into(), manifest),
                ("resources.arsc".into(), arsc),
                ("classes.dex".into(), dex),
            ],
            &pss_signer,
        )?;
        write_file(out, "hello-pss.apk", &apk)?;
    }

    // --- tampered.apk
    {
        let mut apk = std::fs::read(out.join("hello-dex.apk")).map_err(|e| e.to_string())?;
        let needle = b"hello from DEX (com/example/hello/MainActivity)";
        if let Some(pos) = apk.windows(needle.len()).position(|w| w == needle) {
            let at = pos + needle.len() - 1;
            apk[at] = if apk[at] == b')' { b'!' } else { b')' };
        } else {
            return Err("tamper: could not locate DEX string in hello-dex.apk".into());
        }
        write_file(out, "tampered.apk", &apk)?;
    }

    // --- unsigned.apk
    {
        let label_ref = 0x7f01_0000u32;
        let manifest = build_manifest(
            "com.example.unsigned",
            1,
            "1.0",
            label_ref,
            &[],
            "com.example.hello.MainActivity",
            None,
        );
        let arsc = build_arsc("com.example.unsigned", "Unsigned App");
        let dex = dex_hello("com/example/hello/MainActivity");
        let (local, cd, eocd) = build_zip_parts(&[
            ("AndroidManifest.xml".into(), manifest),
            ("resources.arsc".into(), arsc),
            ("classes.dex".into(), dex),
        ]);
        let mut apk = local;
        apk.extend_from_slice(&cd);
        apk.extend_from_slice(&eocd);
        write_file(out, "unsigned.apk", &apk)?;
    }

    Ok(())
}
