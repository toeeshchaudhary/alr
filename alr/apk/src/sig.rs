//! APK signature inspection: APK Signature Scheme v2/v3 block parsing with real
//! chunked-digest and RSA (PKCS#1 v1.5, SHA-256/SHA-512) verification, plus v1 presence
//! detection (PRD PKG-01: "valid signed fixtures install; tampered ... rejected").

use crate::zip::Zip;
use num_bigint::BigUint;
use serde::Serialize;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};

pub const APK_SIG_BLOCK_MAGIC: &[u8; 16] = b"APK Sig Block 42";
pub const V2_BLOCK_ID: u32 = 0x7109871a;
pub const V3_BLOCK_ID: u32 = 0xf05368c0;

const ALG_RSA_PKCS1_SHA256: u32 = 0x0103;
const ALG_RSA_PKCS1_SHA512: u32 = 0x0104;
/// Ours, for v1 signatures only; no signing block can ask for it.
const ALG_JAR_RSA_SHA1: u32 = u32::MAX;
const ALG_RSA_PSS_SHA256: u32 = 0x0101;
const ALG_RSA_PSS_SHA512: u32 = 0x0102;
const ALG_ECDSA_SHA256: u32 = 0x0201;
const ALG_ECDSA_SHA512: u32 = 0x0202;
const ALG_DSA_SHA256: u32 = 0x0301;
const ALG_VERITY_RSA_PKCS1_SHA256: u32 = 0x0421;
const ALG_VERITY_ECDSA_SHA256: u32 = 0x0423;
const ALG_VERITY_DSA_SHA256: u32 = 0x0425;

pub fn algorithm_name(a: u32) -> &'static str {
    match a {
        ALG_RSA_PSS_SHA256 => "RSA-PSS-SHA256",
        ALG_RSA_PSS_SHA512 => "RSA-PSS-SHA512",
        ALG_RSA_PKCS1_SHA256 => "RSA-PKCS1-SHA256",
        ALG_RSA_PKCS1_SHA512 => "RSA-PKCS1-SHA512",
        ALG_ECDSA_SHA256 => "ECDSA-SHA256",
        ALG_ECDSA_SHA512 => "ECDSA-SHA512",
        ALG_DSA_SHA256 => "DSA-SHA256",
        ALG_VERITY_RSA_PKCS1_SHA256 => "VERITY-RSA-PKCS1-SHA256",
        ALG_VERITY_ECDSA_SHA256 => "VERITY-ECDSA-SHA256",
        ALG_VERITY_DSA_SHA256 => "VERITY-DSA-SHA256",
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
    /// Verified by a signature over the whole file, as everything newer than Android 7 has.
    pub fn whole_file(&self) -> bool { self.verified && (self.v2.is_some() || self.v3.is_some()) }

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

/// Chunked content digest per the APK Signature Scheme v2/v3 specification.
/// The hash primitive follows the signer's digest algorithm (SHA-256 or SHA-512).
fn chunked_digest(sections: &[&[u8]], sha512: bool) -> Vec<u8> {
    const CHUNK: usize = 1024 * 1024;
    let mut chunk_digests: Vec<Vec<u8>> = Vec::new();
    for section in sections {
        let mut off = 0;
        if section.is_empty() {
            // Sections are allowed to be empty; no chunks for an empty section.
            continue;
        }
        while off < section.len() {
            let end = (off + CHUNK).min(section.len());
            let chunk = &section[off..end];
            let mut buf = Vec::with_capacity(5 + chunk.len());
            buf.push(0xa5u8);
            buf.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
            buf.extend_from_slice(chunk);
            let d = if sha512 {
                Sha512::digest(&buf).to_vec()
            } else {
                Sha256::digest(&buf).to_vec()
            };
            chunk_digests.push(d);
            off = end;
        }
    }
    let mut buf = Vec::new();
    buf.push(0x5au8);
    buf.extend_from_slice(&(chunk_digests.len() as u32).to_le_bytes());
    for d in &chunk_digests {
        buf.extend_from_slice(d);
    }
    if sha512 {
        Sha512::digest(&buf).to_vec()
    } else {
        Sha256::digest(&buf).to_vec()
    }
}

#[allow(dead_code)]
fn chunked_digest_sha256(sections: &[&[u8]]) -> Vec<u8> {
    chunked_digest(sections, false)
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

fn is_chunked_digest_alg(alg: u32) -> bool {
    matches!(
        alg,
        ALG_RSA_PSS_SHA256
            | ALG_RSA_PSS_SHA512
            | ALG_RSA_PKCS1_SHA256
            | ALG_RSA_PKCS1_SHA512
            | ALG_ECDSA_SHA256
            | ALG_ECDSA_SHA512
            | ALG_DSA_SHA256
    )
}

fn is_sha512_digest_alg(alg: u32) -> bool {
    matches!(
        alg,
        ALG_RSA_PSS_SHA512 | ALG_RSA_PKCS1_SHA512 | ALG_ECDSA_SHA512
    )
}

fn parse_scheme_block(
    value: &[u8],
    computed_sha256: &[u8],
    computed_sha512: &[u8],
    is_v3: bool,
) -> Result<SchemeResult, String> {
    let mut r = SliceReader::new(value);
    let signers_bytes = r.lp()?;
    let mut signers = Vec::new();
    let mut sr = SliceReader::new(signers_bytes);
    while sr.remaining() > 0 {
        let signer = sr.lp()?;
        let mut signer_r = SliceReader::new(signer);
        let signed_data = signer_r.lp()?;
        if is_v3 {
            // v3 signer: signedData, minSdk (u32), maxSdk (u32), signatures, publicKey
            let _min_sdk = signer_r.u32()?;
            let _max_sdk = signer_r.u32()?;
        }
        let signatures = signer_r.lp()?;
        let public_key = signer_r.lp()?;
        // v3.1 (rotation) signers carry rotation-min-sdk-version + rotation attributes after
        // the public key; ignored here.

        let mut sd = SliceReader::new(signed_data);
        let digests = sd.lp()?;
        let certificates = sd.lp()?;
        if is_v3 {
            // v3 signed data: digests, certificates, minSdk (u32), maxSdk (u32), attributes
            let _min_sdk = sd.u32()?;
            let _max_sdk = sd.u32()?;
        }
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
                // record = alg u32 || length-prefixed signature bytes (APK Sig Scheme v2/v3 spec)
                let sig = ir.lp()?.to_vec();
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
                // record = alg u32 || length-prefixed digest bytes
                let dig = ir.lp()?.to_vec();
                parsed_digests.push((alg, dig));
            }
        }

        // Verify every signature entry (v2/v3 require all present signatures to verify).
        // Signature algorithm ids share the same signature primitives across the CHUNKED
        // and VERITY digest families (0x0xxx vs 0x04xx).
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
        // Digest: the chunked-sha256 digest family is computed here. A signer verifies when
        // at least one CHUNKED digest matches the computed digest (verity-only signers would
        // need the fs-verity Merkle root digest, which is not computed yet).
        let digest_ok = parsed_digests.iter().any(|(alg, dig)| {
            if !is_chunked_digest_alg(*alg) {
                return false;
            }
            let expected = if is_sha512_digest_alg(*alg) { computed_sha512 } else { computed_sha256 };
            dig.as_slice() == expected
        });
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
                match verify_v1(zip) {
                    Ok(cert) => { report.verified = true; report.v1_cert_sha256.push(cert); }
                    Err(e) => report.notes.push(format!("no v2/v3 signature, and v1: {e}")),
                }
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
    let sections = [entries, cd, eocd.as_slice()];
    let digest_sha256 = chunked_digest(&sections, false);
    let digest_sha512 = chunked_digest(&sections, true);

    for (id, value) in pairs {
        match id {
            V2_BLOCK_ID => match parse_scheme_block(value, &digest_sha256, &digest_sha512, false) {
                Ok(r) => {
                    if !r.verified {
                        report.notes.push("v2 verification failed".into());
                    }
                    report.v2 = Some(r);
                }
                Err(e) => report.notes.push(format!("v2 parse error: {e}")), // debug
            },
            V3_BLOCK_ID => match parse_scheme_block(value, &digest_sha256, &digest_sha512, true) {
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
    const SHA1_PREFIX: &[u8] = &[0x30, 0x21, 0x30, 0x09, 0x06, 0x05, 0x2b, 0x0e, 0x03, 0x02, 0x1a, 0x05, 0x00, 0x04, 0x14];
    let (prefix, digest): (&[u8], Vec<u8>) = match alg {
        ALG_JAR_RSA_SHA1 => (SHA1_PREFIX, Sha1::digest(msg).to_vec()),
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

/// What the one RSA signer of a JAR signed: the signature file, and the certificate it was signed with.
/// SHA-1 is only for old APKs (`old`); F-Droid's repositories use SHA-256 throughout.
fn jar_signer(zip: &Zip, old: bool, trusted: impl Fn(&str) -> bool) -> Result<(Vec<u8>, String), String> {
    let bad = |what: &str| what.to_string();
    let blocks: Vec<_> = zip.names().into_iter()
        .filter(|n| n.strip_prefix("META-INF/").is_some_and(|f| f.ends_with(".RSA") && !f.contains('/'))).collect();
    let block = *blocks.first().ok_or_else(|| bad("the JAR is not signed"))?;
    if old && blocks.len() > 1 { return Err(bad("more than one signer")); }
    let sf = zip.read(&format!("{}.SF", &block[..block.len() - 4]))?;
    let block = zip.read(block)?;
    // ContentInfo { oid, [0] SignedData { version, digests, content, [0] certificates, [1] crls?, signers } }
    let part = |t: &Tlv, i: usize| -> Result<Vec<u8>, String> {
        children(t.content)?.get(i).map(|c| c.raw.to_vec()).ok_or_else(|| bad("incomplete signature"))
    };
    let info = parse_tlv(&block)?.0;
    let wrapped = part(&info, 1)?;
    let data = part(&parse_tlv(&wrapped)?.0, 0)?;
    let data = children(parse_tlv(&data)?.0.content)?;
    let certs = data.iter().find(|t| t.tag == 0xa0).ok_or_else(|| bad("no certificate"))?;
    let signers = data.last().filter(|t| t.tag == 0x31).ok_or_else(|| bad("no signer"))?;
    let signers = children(signers.content)?;
    let [signer] = &signers[..] else { return Err(bad("expected one signer")) };
    // SignerInfo { version, issuer and serial, digest algorithm, signature algorithm, signature }.
    // With signed attributes ([0], fourth) the signature would cover those and not the file.
    let signer = children(signer.content)?;
    let (sha256, sha1) = ([0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01], [0x06, 0x05, 0x2b, 0x0e, 0x03, 0x02, 0x1a]);
    if signer.len() < 5 || signer[4].tag != 0x04 { return Err(bad("unsupported kind of signature")); }
    let alg = if signer[2].content.starts_with(&sha256) { ALG_RSA_PKCS1_SHA256 }
        else if old && signer[2].content.starts_with(&sha1) { ALG_JAR_RSA_SHA1 }
        else { return Err(bad("unsupported kind of signature")) };
    // The certificate is the one whose key made the signature.
    let mut known = false;
    for cert in children(certs.content)? {
        let id = hex(&Sha256::digest(cert.raw));
        if !trusted(&id) { continue; }
        known = true;
        let key = spki_from_cert(cert.raw).ok_or_else(|| bad("bad certificate"))?;
        if rsa_pkcs1_verify(key, alg, &sf, signer[4].content) { return Ok((sf, id)); }
    }
    Err(bad(if known { "the signature is wrong" } else { "signed with an unexpected key" }))
}

/// The sections of a manifest or signature file; the first is about the file itself. Long lines are folded.
fn jar_sections(text: &[u8]) -> Vec<Vec<(String, String)>> {
    let text = String::from_utf8_lossy(text).replace("\r\n", "\n").replace("\n ", "");
    text.split("\n\n").map(|s| s.lines().filter_map(|l| l.split_once(": "))
        .map(|(k, v)| (k.to_string(), v.to_string())).collect()).collect()
}

/// Whether a section vouches for `data`: at least one digest we know, and none of those wrong.
fn jar_digest_ok(section: &[(String, String)], suffix: &str, data: &[u8], old: bool) -> bool {
    let of = |key: &str| section.iter().find(|(k, _)| k.eq_ignore_ascii_case(&format!("{key}-{suffix}"))).map(|(_, v)| v);
    if let Some(v) = of("SHA-256") { return *v == base64(&Sha256::digest(data)); }
    old && of("SHA1").or_else(|| of("SHA-1")).is_some_and(|v| *v == base64(&Sha1::digest(data)))
}

/// The entry `name` of a JAR, if the certificate with this SHA-256 (lower-case hex) signed it.
pub fn read_signed_jar_entry(zip: &Zip, name: &str, cert_sha256: &str) -> Result<Vec<u8>, String> {
    let bad = |what: &str| format!("{name}: {what}");
    let (sf, _) = jar_signer(zip, false, |id| id == cert_sha256).map_err(|e| bad(&e))?;
    // The signature file vouches for the manifest, and that for the entry.
    let manifest = zip.read("META-INF/MANIFEST.MF")?;
    let content = zip.read(name)?;
    if !jar_digest_ok(&jar_sections(&sf)[0], "Digest-Manifest", &manifest, false) { return Err(bad("the manifest was changed")); }
    if !jar_sections(&manifest)[1..].iter().any(|s| s.first().is_some_and(|(k, v)| k == "Name" && v == name)
        && jar_digest_ok(s, "Digest", &content, false)) { return Err(bad("the content was changed")); }
    Ok(content)
}

/// APK signature scheme v1, for old apps that have nothing newer: one RSA signer who vouches for every file.
fn verify_v1(zip: &Zip) -> Result<String, String> {
    // Unlike v2 it covers the files and not the archive around them, so nothing may hide there.
    if !zip.data.starts_with(b"PK\x03\x04") { return Err("something comes before the archive".into()); }
    let mut names = std::collections::HashSet::new();
    if let Some(n) = zip.names().into_iter().find(|n| !names.insert(*n)) { return Err(format!("{n} is there twice")); }
    let (sf, cert) = jar_signer(zip, true, |_| true)?;
    let head = &jar_sections(&sf)[0];
    // Signers note here that a newer signature was there; without it, somebody took it out.
    if head.iter().any(|(k, _)| k.eq_ignore_ascii_case("X-Android-APK-Signed")) { return Err("its v2 signature was removed".into()); }
    let manifest = zip.read("META-INF/MANIFEST.MF")?;
    if !jar_digest_ok(head, "Digest-Manifest", &manifest, true) { return Err("the manifest was changed".into()); }
    let mut vouched = std::collections::HashMap::new();
    for s in jar_sections(&manifest).into_iter().skip(1) {
        let Some(name) = s.first().filter(|(k, _)| k == "Name").map(|(_, v)| v.clone()) else { continue };
        if vouched.insert(name.clone(), s).is_some() { return Err(format!("{name} is listed twice")); }
    }
    for name in zip.names() {
        let signature = name.strip_prefix("META-INF/").is_some_and(|f| !f.contains('/')
            && (f == "MANIFEST.MF" || [".SF", ".RSA", ".DSA", ".EC"].iter().any(|e| f.ends_with(e))));
        if signature || name.ends_with('/') { continue; }
        let section = vouched.get(name).ok_or_else(|| format!("{name} is not signed"))?;
        if !jar_digest_ok(section, "Digest", &zip.read(name)?, true) { return Err(format!("{name} was changed")); }
    }
    Ok(cert)
}

fn base64(data: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { SET[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    out
}

// ---------------------------------------------------------------------------
// RSA-PSS and ECDSA verification
// ---------------------------------------------------------------------------

fn hash_for_alg(alg: u32, msg: &[u8]) -> Option<Vec<u8>> {
    match alg {
        ALG_RSA_PKCS1_SHA256 | ALG_RSA_PSS_SHA256 | ALG_ECDSA_SHA256 => Some(Sha256::digest(msg).to_vec()),
        ALG_RSA_PKCS1_SHA512 | ALG_RSA_PSS_SHA512 | ALG_ECDSA_SHA512 => Some(Sha512::digest(msg).to_vec()),
        _ => None,
    }
}

fn digest_for_hash_len(hlen: usize, msg: &[u8]) -> Vec<u8> {
    if hlen == 32 {
        Sha256::digest(msg).to_vec()
    } else {
        Sha512::digest(msg).to_vec()
    }
}

fn mgf1(seed: &[u8], out_len: usize, hlen: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(out_len);
    let mut counter: u32 = 0;
    while out.len() < out_len {
        let mut input = seed.to_vec();
        input.extend_from_slice(&counter.to_be_bytes());
        let h = digest_for_hash_len(hlen, &input);
        out.extend_from_slice(&h);
        counter += 1;
    }
    out.truncate(out_len);
    out
}

/// Extract the RSA public key (n, e) from a DER SubjectPublicKeyInfo.
fn rsa_pubkey(spki: &[u8]) -> Option<(BigUint, BigUint)> {
    let (seq, _) = parse_tlv(spki).ok()?;
    let seq_children = children(seq.content).ok()?;
    if seq_children.len() < 2 || seq_children[1].tag != 0x03 {
        return None;
    }
    let key_bytes = &seq_children[1].content[1..];
    let (rsa_seq, _) = parse_tlv(key_bytes).ok()?;
    let parts = children(rsa_seq.content).ok()?;
    if parts.len() < 2 || parts[0].tag != 0x02 || parts[1].tag != 0x02 {
        return None;
    }
    Some((BigUint::from_bytes_be(parts[0].content), BigUint::from_bytes_be(parts[1].content)))
}

fn rsa_pss_verify(spki: &[u8], hash_alg: u32, msg: &[u8], sig: &[u8]) -> bool {
    let (n, e) = match rsa_pubkey(spki) {
        Some(v) => v,
        None => return false,
    };
    let mod_bits = n.bits() as usize;
    let em_bits = mod_bits - 1;
    let em_len = (em_bits + 7) / 8;
    let k = (mod_bits + 7) / 8;
    if sig.len() != k {
        return false;
    }
    let s = BigUint::from_bytes_be(sig);
    if s >= n {
        return false;
    }
    let m = s.modpow(&e, &n);
    let mut em = m.to_bytes_be();
    if em.len() > em_len {
        return false;
    }
    let mut padded = vec![0u8; em_len - em.len()];
    padded.append(&mut em);
    let em = padded;
    let hlen = match hash_alg {
        ALG_RSA_PSS_SHA256 => 32,
        ALG_RSA_PSS_SHA512 => 64,
        _ => return false,
    };
    if em_len < hlen + 2 || em[em_len - 1] != 0xbc {
        return false;
    }
    let db_len = em_len - hlen - 1;
    let masked_db = &em[..db_len];
    let h = &em[db_len..db_len + hlen];
    let unused_bits = 8 * em_len - em_bits;
    let mask_high = if unused_bits == 0 { 0xffu8 } else { (0xffu8) >> unused_bits };
    if masked_db[0] & !mask_high != 0 {
        return false;
    }
    let db_mask = mgf1(h, db_len, hlen);
    let mut db: Vec<u8> = masked_db.iter().zip(db_mask.iter()).map(|(a, b)| a ^ b).collect();
    db[0] &= mask_high;
    // DB = PS (0x00...) || 0x01 || salt
    let sep = match db.iter().position(|&b| b != 0) {
        Some(i) if db[i] == 0x01 => i,
        _ => return false,
    };
    let salt = &db[sep + 1..];
    let m_hash = match hash_for_alg(hash_alg, msg) {
        Some(v) => v,
        None => return false,
    };
    let mut m_prime = vec![0u8; 8];
    m_prime.extend_from_slice(&m_hash);
    m_prime.extend_from_slice(salt);
    let h_prime = digest_for_hash_len(hlen, &m_prime);
    h_prime == h
}

// --- ECDSA over prime curves (P-256, P-384) ---

struct Curve {
    p: BigUint,
    a: BigUint,
    gx: BigUint,
    gy: BigUint,
    n: BigUint,
    coord_bytes: usize,
}

fn big(hex: &str) -> BigUint {
    BigUint::parse_bytes(hex.as_bytes(), 16).unwrap()
}

fn curve_for_hash(hlen: usize) -> Option<Curve> {
    if hlen == 32 {
        // NIST P-256 (secp256r1)
        Some(Curve {
            p: big("ffffffff00000001000000000000000000000000ffffffffffffffffffffffff"),
            a: big("ffffffff00000001000000000000000000000000fffffffffffffffffffffffc"),
            gx: big("6b17d1f2e12c4247f8bce6e563a440f277037d812deb33a0f4a13945d898c296"),
            gy: big("4fe342e2fe1a7f9b8ee7eb4a7c0f9e162bce33576b315ececbb6406837bf51f5"),
            n: big("ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551"),
            coord_bytes: 32,
        })
    } else if hlen == 64 {
        // NIST P-384 (secp384r1)
        Some(Curve {
            p: big("fffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffeffffffff0000000000000000ffffffff"),
            a: big("fffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffeffffffff0000000000000000fffffffc"),
            gx: big("aa87ca22be8b05378eb1c71ef320ad746e1d3b628ba79b9859f741e082542a385502f25dbf55296c3a545e3872760ab7"),
            gy: big("3617de4a96262c6f5d9e98bf9292dc29f8f41dbd289a147ce9da3113b5f0b8c00a60b1ce1d7e819d7a431d7c90ea0e5f"),
            n: big("ffffffffffffffffffffffffffffffffffffffffffffffffc7634d81f4372ddf581a0db248b0a77aecec196accc52973"),
            coord_bytes: 48,
        })
    } else {
        None
    }
}

#[derive(Clone)]
struct Pt {
    x: BigUint,
    y: BigUint,
    inf: bool,
}

fn pt_add(c: &Curve, p1: &Pt, p2: &Pt) -> Pt {
    if p1.inf {
        return p2.clone();
    }
    if p2.inf {
        return p1.clone();
    }
    let p = &c.p;
    if p1.x == p2.x {
        if (&p1.y + &p2.y) % p == BigUint::from(0u32) {
            return Pt { x: BigUint::from(0u32), y: BigUint::from(0u32), inf: true };
        }
        // doubling
        let num = (BigUint::from(3u32) * &p1.x * &p1.x + &c.a) % p;
        let den = (BigUint::from(2u32) * &p1.y) % p;
        let den_inv = den.modpow(&(p - BigUint::from(2u32)), p);
        let lam = (num * den_inv) % p;
        let x3 = (&lam * &lam + p - (&p1.x * BigUint::from(2u32)) % p) % p;
        let y3 = (&lam * ((&p1.x + p - &x3) % p) + p - &p1.y) % p;
        return Pt { x: x3, y: y3, inf: false };
    }
    let num = (&p2.y + p - &p1.y) % p;
    let den = (&p2.x + p - &p1.x) % p;
    let den_inv = den.modpow(&(p - BigUint::from(2u32)), p);
    let lam = (num * den_inv) % p;
    let x3 = (&lam * &lam + p + p - &p1.x + p - &p2.x) % p;
    let y3 = (&lam * ((&p1.x + p - &x3) % p) + p - &p1.y) % p;
    Pt { x: x3, y: y3, inf: false }
}

fn pt_mul(c: &Curve, k: &BigUint, base: &Pt) -> Pt {
    let mut result = Pt { x: BigUint::from(0u32), y: BigUint::from(0u32), inf: true };
    let mut addend = base.clone();
    let mut kk = k.clone();
    while kk > BigUint::from(0u32) {
        if &kk & BigUint::from(1u32) == BigUint::from(1u32) {
            result = pt_add(c, &result, &addend);
        }
        addend = pt_add(c, &addend, &addend);
        kk >>= 1;
    }
    result
}

fn ecdsa_pubkey(spki: &[u8], curve: &Curve) -> Option<Pt> {
    let (seq, _) = parse_tlv(spki).ok()?;
    let seq_children = children(seq.content).ok()?;
    if seq_children.len() < 2 || seq_children[1].tag != 0x03 {
        return None;
    }
    let key = &seq_children[1].content[1..];
    if key.first() != Some(&0x04) || key.len() != 1 + 2 * curve.coord_bytes {
        return None;
    }
    let x = BigUint::from_bytes_be(&key[1..1 + curve.coord_bytes]);
    let y = BigUint::from_bytes_be(&key[1 + curve.coord_bytes..]);
    Some(Pt { x, y, inf: false })
}

fn ecdsa_verify(spki: &[u8], hash_alg: u32, msg: &[u8], sig: &[u8]) -> bool {
    let hlen = match hash_alg {
        ALG_ECDSA_SHA256 => 32,
        ALG_ECDSA_SHA512 => 64,
        _ => return false,
    };
    let curve = match curve_for_hash(hlen) {
        Some(c) => c,
        None => return false,
    };
    let q = match ecdsa_pubkey(spki, &curve) {
        Some(q) => q,
        None => return false,
    };
    // DER SEQUENCE { INTEGER r, INTEGER s }
    let (seq, _) = match parse_tlv(sig) {
        Ok(v) => v,
        Err(_) => return false,
    };
    if seq.tag != 0x30 {
        return false;
    }
    let parts = match children(seq.content) {
        Ok(p) => p,
        Err(_) => return false,
    };
    if parts.len() != 2 || parts[0].tag != 0x02 || parts[1].tag != 0x02 {
        return false;
    }
    let r = BigUint::from_bytes_be(parts[0].content);
    let s = BigUint::from_bytes_be(parts[1].content);
    let n = &curve.n;
    let zero = BigUint::from(0u32);
    if r == zero || s == zero || r >= *n || s >= *n {
        return false;
    }
    let z_full = match hash_for_alg(hash_alg, msg) {
        Some(v) => v,
        None => return false,
    };
    // truncate the hash to the order bit length
    let n_bits = n.bits() as usize;
    // ECDSA uses the leftmost n_bits of the hash.
    let bytes_needed = (n_bits + 7) / 8;
    let z = BigUint::from_bytes_be(&z_full[..bytes_needed.min(z_full.len())]);
    let w = s.modpow(&(n - BigUint::from(2u32)), n);
    let u1 = (&z * &w) % n;
    let u2 = (&r * &w) % n;
    // w in ECDSA is s^-1 mod n; for prime-order n, s^(n-2) mod n == s^-1
    let g = Pt { x: curve.gx.clone(), y: curve.gy.clone(), inf: false };
    let p1 = pt_mul(&curve, &u1, &g);
    let p2 = pt_mul(&curve, &u2, &q);
    let sum = pt_add(&curve, &p1, &p2);
    if sum.inf {
        return false;
    }
    (&sum.x % n) == r
}

fn verify_signature(spki: &[u8], alg: u32, msg: &[u8], sig: &[u8]) -> bool {
    match alg {
        ALG_RSA_PKCS1_SHA256 => rsa_pkcs1_verify(spki, ALG_RSA_PKCS1_SHA256, msg, sig),
        ALG_RSA_PKCS1_SHA512 => rsa_pkcs1_verify(spki, ALG_RSA_PKCS1_SHA512, msg, sig),
        ALG_VERITY_RSA_PKCS1_SHA256 => rsa_pkcs1_verify(spki, ALG_RSA_PKCS1_SHA256, msg, sig),
        ALG_VERITY_ECDSA_SHA256 => ecdsa_verify(spki, ALG_ECDSA_SHA256, msg, sig),
        ALG_RSA_PSS_SHA256 => rsa_pss_verify(spki, ALG_RSA_PSS_SHA256, msg, sig),
        ALG_RSA_PSS_SHA512 => rsa_pss_verify(spki, ALG_RSA_PSS_SHA512, msg, sig),
        ALG_ECDSA_SHA256 => ecdsa_verify(spki, ALG_ECDSA_SHA256, msg, sig),
        ALG_ECDSA_SHA512 => ecdsa_verify(spki, ALG_ECDSA_SHA512, msg, sig),
        ALG_DSA_SHA256 => false,
        _ => false,
    }
}
