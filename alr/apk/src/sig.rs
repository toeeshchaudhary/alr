//! APK signature inspection: APK Signature Scheme v2/v3 block parsing with real
//! chunked-digest and RSA (PKCS#1 v1.5, SHA-256/SHA-512) verification, plus v1 presence
//! detection (PRD PKG-01: "valid signed fixtures install; tampered ... rejected").

use crate::zip::Zip;
use num_bigint::BigUint;
use serde::Serialize;
use sha2::{Digest, Sha256, Sha512};

pub const APK_SIG_BLOCK_MAGIC: &[u8; 16] = b"APK Sig Block 42";
pub const V2_BLOCK_ID: u32 = 0x7109871a;
pub const V3_BLOCK_ID: u32 = 0xf05368c0;

const ALG_RSA_PKCS1_SHA256: u32 = 0x0103;
const ALG_RSA_PKCS1_SHA512: u32 = 0x0104;
const ALG_RSA_PSS_SHA256: u32 = 0x0101;
const ALG_RSA_PSS_SHA512: u32 = 0x0102;
const ALG_ECDSA_SHA256: u32 = 0x0201;
const ALG_ECDSA_SHA512: u32 = 0x0202;
const ALG_DSA_SHA256: u32 = 0x0301;

pub fn algorithm_name(a: u32) -> &'static str {
    match a {
        ALG_RSA_PSS_SHA256 => "RSA-PSS-SHA256",
        ALG_RSA_PSS_SHA512 => "RSA-PSS-SHA512",
        ALG_RSA_PKCS1_SHA256 => "RSA-PKCS1-SHA256",
        ALG_RSA_PKCS1_SHA512 => "RSA-PKCS1-SHA512",
        ALG_ECDSA_SHA256 => "ECDSA-SHA256",
        ALG_ECDSA_SHA512 => "ECDSA-SHA512",
        ALG_DSA_SHA256 => "DSA-SHA256",
        _ => "unknown",
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SignerResult {
    pub algorithm: u32,
    pub algorithm_name: String,
    pub signature_ok: bool,
    pub pubkey_matches_cert: bool,
    pub digest_ok: bool,
    pub cert_sha256: String,
    pub cert_der_len: usize,
    #[serde(skip_serializing)]
    pub cert_der: Vec<u8>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SchemeResult {
    pub signers: Vec<SignerResult>,
    pub verified: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct VerifyReport {
    pub verified: bool,
    pub v1_present: bool,
    pub v1_files: Vec<String>,
    pub v1_cert_sha256: Vec<String>,
    pub v2: Option<SchemeResult>,
    pub v3: Option<SchemeResult>,
    pub notes: Vec<String>,
}

impl VerifyReport {
    pub fn signer_cert_sha256(&self) -> Vec<String> {
        let mut out = Vec::new();
        for s in [self.v2.as_ref(), self.v3.as_ref()].into_iter().flatten() {
            for signer in &s.signers {
                if !signer.cert_sha256.is_empty() && !out.contains(&signer.cert_sha256) {
                    out.push(signer.cert_sha256.clone());
                }
            }
        }
        if out.is_empty() {
            out = self.v1_cert_sha256.clone();
        }
        out
    }
}

fn u32le(d: &[u8], o: usize) -> Result<u32, String> {
    d.get(o..o + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| "sig: truncated u32".to_string())
}
fn u64le(d: &[u8], o: usize) -> Result<u64, String> {
    d.get(o..o + 8)
        .map(|s| u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
        .ok_or_else(|| "sig: truncated u64".to_string())
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

/// Locate the APK Signing Block and return (block_start, list of (id, value)).
fn signing_block(zip: &Zip) -> Option<(usize, Vec<(u32, &[u8])>)> {
    let cd = zip.cd_offset;
    if cd < 32 || zip.data.len() < cd + 22 {
        return None;
    }
    if &zip.data[cd - 16..cd] != APK_SIG_BLOCK_MAGIC {
        return None;
    }
    let size_footer = u64le(&zip.data, cd - 24).ok()?;
    let block_start = cd.checked_sub(size_footer as usize + 8)?;
    if block_start > cd {
        return None;
    }
    let size_header = u64le(&zip.data, block_start).ok()?;
    if size_header != size_footer {
        return None;
    }
    let mut pairs = Vec::new();
    let mut p = block_start + 8;
    let end = cd - 24;
    while p + 12 <= end {
        let len = u64le(&zip.data, p).ok()? as usize;
        if len < 4 || p + 8 + len > end {
            return None;
        }
        let id = u32le(&zip.data, p + 8).ok()?;
        pairs.push((id, &zip.data[p + 12..p + 8 + len]));
        p += 8 + len;
    }
    Some((block_start, pairs))
}

/// Chunked SHA-256 digest per the APK Signature Scheme v2 specification.
fn chunked_digest_sha256(sections: &[&[u8]]) -> Vec<u8> {
    const CHUNK: usize = 1024 * 1024;
    let mut chunk_digests: Vec<[u8; 32]> = Vec::new();
    for section in sections {
        let mut off = 0;
        if section.is_empty() {
            // Sections are allowed to be empty; no chunks for an empty section.
            continue;
        }
        while off < section.len() {
            let end = (off + CHUNK).min(section.len());
            let chunk = &section[off..end];
            let mut h = Sha256::new();
            h.update([0xa5u8]);
            h.update((chunk.len() as u32).to_le_bytes());
            h.update(chunk);
            chunk_digests.push(h.finalize().into());
            off = end;
        }
    }
    let mut h = Sha256::new();
    h.update([0x5au8]);
    h.update((chunk_digests.len() as u32).to_le_bytes());
    for d in &chunk_digests {
        h.update(d);
    }
    h.finalize().to_vec()
}

struct SliceReader<'a> {
    d: &'a [u8],
    p: usize,
}

impl<'a> SliceReader<'a> {
    fn new(d: &'a [u8]) -> Self {
        SliceReader { d, p: 0 }
    }
    fn remaining(&self) -> usize {
        self.d.len().saturating_sub(self.p)
    }
    fn u32(&mut self) -> Result<u32, String> {
        let v = u32le(self.d, self.p)?;
        self.p += 4;
        Ok(v)
    }
    fn lp(&mut self) -> Result<&'a [u8], String> {
        let len = self.u32()? as usize;
        if self.p + len > self.d.len() {
            return Err("sig: length-prefixed field overruns".into());
        }
        let out = &self.d[self.p..self.p + len];
        self.p += len;
        Ok(out)
    }
}

fn parse_scheme_block(value: &[u8], computed_digest: &[u8]) -> Result<SchemeResult, String> {
    let mut r = SliceReader::new(value);
    let signers_bytes = r.lp()?;
    let mut signers = Vec::new();
    let mut sr = SliceReader::new(signers_bytes);
    while sr.remaining() > 0 {
        let signer = sr.lp()?;
        let mut signer_r = SliceReader::new(signer);
        let signed_data = signer_r.lp()?;
        let signatures = signer_r.lp()?;
        let public_key = signer_r.lp()?;
        // v3 signers carry minSdk/maxSdk after public_key; ignore them.

        let mut sd = SliceReader::new(signed_data);
        let digests = sd.lp()?;
        let certificates = sd.lp()?;
        let _attributes = sd.lp()?;

        // certificates
        let mut cert_der: Vec<u8> = Vec::new();
        {
            let mut cr = SliceReader::new(certificates);
            if cr.remaining() > 0 {
                cert_der = cr.lp()?.to_vec();
            }
        }

        // signatures and digests, matched by algorithm id
        let mut parsed_sigs: Vec<(u32, Vec<u8>)> = Vec::new();
        {
            let mut sgr = SliceReader::new(signatures);
            while sgr.remaining() > 0 {
                let item = sgr.lp()?;
                let mut ir = SliceReader::new(item);
                let alg = ir.u32()?;
                let sig = ir.d[ir.p..].to_vec();
                parsed_sigs.push((alg, sig));
            }
        }
        let mut parsed_digests: Vec<(u32, Vec<u8>)> = Vec::new();
        {
            let mut dr = SliceReader::new(digests);
            while dr.remaining() > 0 {
                let item = dr.lp()?;
                let mut ir = SliceReader::new(item);
                let alg = ir.u32()?;
                let dig = ir.d[ir.p..].to_vec();
                parsed_digests.push((alg, dig));
            }
        }

        // verify every signature entry
        let mut all_ok = true;
        let mut signature_ok_any = false;
        let mut algorithm = 0u32;
        for (alg, sig) in &parsed_sigs {
            algorithm = *alg;
            let ok = verify_signature(public_key, *alg, signed_data, sig);
            if ok {
                signature_ok_any = true;
            } else {
                all_ok = false;
            }
        }
        let digest_ok = parsed_digests
            .iter()
            .any(|(alg, dig)| *alg == algorithm && dig.as_slice() == computed_digest);
        let pubkey_matches_cert = match spki_from_cert(&cert_der) {
            Some(spki) => spki == public_key,
            None => false,
        };
        let cert_sha256 = if cert_der.is_empty() {
            String::new()
        } else {
            hex(&Sha256::digest(&cert_der))
        };
        signers.push(SignerResult {
            algorithm,
            algorithm_name: algorithm_name(algorithm).to_string(),
            signature_ok: signature_ok_any && all_ok,
            pubkey_matches_cert,
            digest_ok,
            cert_sha256,
            cert_der_len: cert_der.len(),
            cert_der,
        });
    }
    let verified = !signers.is_empty()
        && signers
            .iter()
            .all(|s| s.signature_ok && s.digest_ok && s.pubkey_matches_cert);
    Ok(SchemeResult { signers, verified })
}

pub fn verify_apk(zip: &Zip) -> VerifyReport {
    let mut report = VerifyReport {
        verified: false,
        v1_present: false,
        v1_files: Vec::new(),
        v1_cert_sha256: Vec::new(),
        v2: None,
        v3: None,
        notes: Vec::new(),
    };

    // v1: JAR signature files
    for e in &zip.entries {
        if e.name.starts_with("META-INF/") {
            let upper = e.name.to_ascii_uppercase();
            if upper.ends_with(".RSA") || upper.ends_with(".DSA") || upper.ends_with(".EC") {
                report.v1_present = true;
                report.v1_files.push(e.name.clone());
            }
        }
    }
    if report.v1_present {
        report.notes.push(
            "v1 (JAR) signature detected; integrity of the whole file is covered by v2/v3 when present".into(),
        );
    }

    let sb = match signing_block(zip) {
        Some(v) => v,
        None => {
            if report.v1_present && report.v1_files.iter().any(|f| !f.is_empty()) {
                report.notes.push("no APK Signing Block (v2/v3) present; v1-only APK".into());
            } else {
                report.notes.push("no APK Signing Block".into());
            }
            return report;
        }
    };
    let (block_start, pairs) = sb;

    // Sections for the chunked digest: ZIP entries, central directory, EOCD (patched).
    let entries = &zip.data[..block_start];
    let cd = &zip.data[zip.cd_offset..zip.cd_offset + zip.cd_size];
    let eocd_len = zip.data.len() - zip.eocd_offset;
    let mut eocd = zip.data[zip.eocd_offset..].to_vec();
    if eocd.len() >= 20 {
        eocd[16..20].copy_from_slice(&(block_start as u32).to_le_bytes());
    }
    let _ = eocd_len;
    let digest = chunked_digest_sha256(&[entries, cd, &eocd]);

    for (id, value) in pairs {
        match id {
            V2_BLOCK_ID => match parse_scheme_block(value, &digest) {
                Ok(r) => {
                    if !r.verified {
                        report.notes.push("v2 verification failed".into());
                    }
                    report.v2 = Some(r);
                }
                Err(e) => report.notes.push(format!("v2 parse error: {e}")), // debug
            },
            V3_BLOCK_ID => match parse_scheme_block(value, &digest) {
                Ok(r) => {
                    if !r.verified {
                        report.notes.push("v3 verification failed".into());
                    }
                    report.v3 = Some(r);
                }
                Err(e) => report.notes.push(format!("v3 parse error: {e}")),
            },
            _ => {}
        }
    }

    report.verified = report.v2.as_ref().map(|v| v.verified).unwrap_or(false)
        || report.v3.as_ref().map(|v| v.verified).unwrap_or(false);
    report
}

// ---------------------------------------------------------------------------
// DER / RSA
// ---------------------------------------------------------------------------

struct Tlv<'a> {
    tag: u8,
    content: &'a [u8],
    raw: &'a [u8],
}

fn parse_tlv(d: &[u8]) -> Result<(Tlv<'_>, usize), String> {
    if d.len() < 2 {
        return Err("der: truncated".into());
    }
    let tag = d[0];
    let (len, header) = if d[1] & 0x80 == 0 {
        (d[1] as usize, 2usize)
    } else {
        let n = (d[1] & 0x7f) as usize;
        if n == 0 || n > 4 || d.len() < 2 + n {
            return Err("der: bad length".into());
        }
        let mut l = 0usize;
        for i in 0..n {
            l = (l << 8) | d[2 + i] as usize;
        }
        (l, 2 + n)
    };
    if header + len > d.len() {
        return Err("der: content overruns".into());
    }
    Ok((
        Tlv { tag, content: &d[header..header + len], raw: &d[..header + len] },
        header + len,
    ))
}

fn children(d: &[u8]) -> Result<Vec<Tlv<'_>>, String> {
    let mut out = Vec::new();
    let mut p = 0;
    while p < d.len() {
        let (t, used) = parse_tlv(&d[p..])?;
        out.push(t);
        p += used;
    }
    Ok(out)
}

/// Extract the DER-encoded SubjectPublicKeyInfo from an X.509 certificate.
fn spki_from_cert(cert_der: &[u8]) -> Option<&[u8]> {
    let (cert, _) = parse_tlv(cert_der).ok()?;
    if cert.tag != 0x30 {
        return None;
    }
    let cert_children = children(cert.content).ok()?;
    let tbs = cert_children.first()?;
    let tbs_children = children(tbs.content).ok()?;
    let mut idx = 0;
    if tbs_children.first().map(|t| t.tag) == Some(0xa0) {
        idx = 1;
    }
    // serial, signatureAlgorithm, issuer, validity, subject, subjectPublicKeyInfo
    let spki = tbs_children.get(idx + 5)?;
    Some(spki.raw)
}

/// DER-encoded SubjectPublicKeyInfo of an X.509 certificate (used by the fixture signer).
pub fn certificate_spki(cert_der: &[u8]) -> Option<Vec<u8>> {
    spki_from_cert(cert_der).map(|s| s.to_vec())
}

fn rsa_pkcs1_verify(spki: &[u8], alg: u32, msg: &[u8], sig: &[u8]) -> bool {
    let (seq, _) = match parse_tlv(spki) {
        Ok(v) => v,
        Err(_) => return false,
    };
    let seq_children = match children(seq.content) {
        Ok(v) => v,
        Err(_) => return false,
    };
    if seq_children.len() < 2 {
        return false;
    }
    let bitstring = &seq_children[1];
    if bitstring.tag != 0x03 || bitstring.content.is_empty() {
        return false;
    }
    let key_bytes = &bitstring.content[1..];
    let (rsa_seq, _) = match parse_tlv(key_bytes) {
        Ok(v) => v,
        Err(_) => return false,
    };
    let parts = match children(rsa_seq.content) {
        Ok(v) => v,
        Err(_) => return false,
    };
    if parts.len() < 2 || parts[0].tag != 0x02 || parts[1].tag != 0x02 {
        return false;
    }
    let n = BigUint::from_bytes_be(parts[0].content);
    let e = BigUint::from_bytes_be(parts[1].content);
    if n.bits() == 0 {
        return false;
    }
    let k = ((n.bits() + 7) / 8) as usize;
    let s = BigUint::from_bytes_be(sig);
    if s >= n {
        return false;
    }
    let m = s.modpow(&e, &n);
    let mut em = m.to_bytes_be();
    if em.len() > k {
        return false;
    }
    let mut padded = vec![0u8; k - em.len()];
    padded.append(&mut em);

    const SHA256_PREFIX: &[u8] = &[
        0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01,
        0x05, 0x00, 0x04, 0x20,
    ];
    const SHA512_PREFIX: &[u8] = &[
        0x30, 0x51, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03,
        0x05, 0x00, 0x04, 0x40,
    ];
    let (prefix, digest): (&[u8], Vec<u8>) = match alg {
        ALG_RSA_PKCS1_SHA256 => (SHA256_PREFIX, Sha256::digest(msg).to_vec()),
        ALG_RSA_PKCS1_SHA512 => (SHA512_PREFIX, Sha512::digest(msg).to_vec()),
        _ => return false,
    };
    let t_len = prefix.len() + digest.len();
    if k < t_len + 11 {
        return false;
    }
    let mut expected = Vec::with_capacity(k);
    expected.push(0x00);
    expected.push(0x01);
    expected.extend(std::iter::repeat(0xffu8).take(k - 3 - t_len));
    expected.push(0x00);
    expected.extend_from_slice(prefix);
    expected.extend_from_slice(&digest);
    padded == expected
}

fn verify_signature(spki: &[u8], alg: u32, msg: &[u8], sig: &[u8]) -> bool {
    match alg {
        ALG_RSA_PKCS1_SHA256 | ALG_RSA_PKCS1_SHA512 => rsa_pkcs1_verify(spki, alg, msg, sig),
        ALG_RSA_PSS_SHA256 | ALG_RSA_PSS_SHA512 => false, // not implemented in Phase 1
        ALG_ECDSA_SHA256 | ALG_ECDSA_SHA512 => false,
        ALG_DSA_SHA256 => false,
        _ => false,
    }
}
