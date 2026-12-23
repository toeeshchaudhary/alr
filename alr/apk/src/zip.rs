//! Minimal, strict ZIP reader for APK containers (PRD 8.2: package parsing).
//!
//! Only what APKs use: stored and deflated entries, no ZIP64, no encryption.

use flate2::read::DeflateDecoder;
use std::io::Read;

#[derive(Debug, Clone)]
pub struct ZipEntry {
    pub name: String,
    pub method: u16,
    pub comp_size: u32,
    pub uncomp_size: u32,
    pub crc32: u32,
    pub local_offset: u32,
}

#[derive(Debug, Clone)]
pub struct Zip {
    pub data: Vec<u8>,
    pub entries: Vec<ZipEntry>,
    pub cd_offset: usize,
    pub cd_size: usize,
    pub eocd_offset: usize,
}

fn u16le(d: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([d[o], d[o + 1]])
}
fn u32le(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

impl Zip {
    pub fn open(path: &std::path::Path) -> Result<Zip, String> {
        let data = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        Zip::from_bytes(data)
    }

    pub fn from_bytes(data: Vec<u8>) -> Result<Zip, String> {
        if data.len() < 22 {
            return Err("zip: file too small".into());
        }
        // Scan backwards for End Of Central Directory, bounded by max comment size.
        let min = data.len().saturating_sub(22 + 0xffff);
        let mut eocd = None;
        let mut pos = data.len() - 22;
        loop {
            if &data[pos..pos + 4] == b"PK\x05\x06" {
                let comment_len = u16le(&data, pos + 20) as usize;
                if pos + 22 + comment_len == data.len() {
                    eocd = Some(pos);
                    break;
                }
            }
            if pos == min {
                break;
            }
            pos -= 1;
        }
        let eocd = eocd.ok_or("zip: end of central directory not found")?;
        let n_entries = u16le(&data, eocd + 10) as usize;
        let cd_size = u32le(&data, eocd + 12) as usize;
        let cd_offset = u32le(&data, eocd + 16) as usize;
        if n_entries == 0xffff || cd_offset == 0xffff_ffff || cd_size == 0xffff_ffff {
            return Err("zip: ZIP64 archives are not supported".into());
        }
        if cd_offset + cd_size > data.len() {
            return Err("zip: central directory out of bounds".into());
        }
        let mut entries = Vec::with_capacity(n_entries);
        let mut p = cd_offset;
        for i in 0..n_entries {
            if p + 46 > data.len() || &data[p..p + 4] != b"PK\x01\x02" {
                return Err(format!("zip: bad central directory entry {i}"));
            }
            let method = u16le(&data, p + 10);
            let crc32 = u32le(&data, p + 16);
            let comp_size = u32le(&data, p + 20);
            let uncomp_size = u32le(&data, p + 24);
            let name_len = u16le(&data, p + 28) as usize;
            let extra_len = u16le(&data, p + 30) as usize;
            let comment_len = u16le(&data, p + 32) as usize;
            let local_offset = u32le(&data, p + 42);
            if p + 46 + name_len > data.len() {
                return Err(format!("zip: entry {i} name out of bounds"));
            }
            let name = String::from_utf8_lossy(&data[p + 46..p + 46 + name_len]).into_owned();
            entries.push(ZipEntry { name, method, comp_size, uncomp_size, crc32, local_offset });
            p += 46 + name_len + extra_len + comment_len;
        }
        Ok(Zip { data, entries, cd_offset, cd_size, eocd_offset: eocd })
    }

    pub fn find(&self, name: &str) -> Option<&ZipEntry> {
        self.entries.iter().find(|e| e.name == name)
    }

    pub fn read(&self, name: &str) -> Result<Vec<u8>, String> {
        let e = self.find(name).ok_or_else(|| format!("zip: no entry {name}"))?;
        let lo = e.local_offset as usize;
        if lo + 30 > self.data.len() || &self.data[lo..lo + 4] != b"PK\x03\x04" {
            return Err(format!("zip: bad local header for {name}"));
        }
        let name_len = u16le(&self.data, lo + 26) as usize;
        let extra_len = u16le(&self.data, lo + 28) as usize;
        let start = lo + 30 + name_len + extra_len;
        let end = start + e.comp_size as usize;
        if end > self.data.len() {
            return Err(format!("zip: entry {name} data out of bounds"));
        }
        let raw = &self.data[start..end];
        let out = match e.method {
            0 => raw.to_vec(),
            8 => {
                let mut out = Vec::with_capacity(e.uncomp_size as usize);
                // No further than announced: what is read may not be verified yet.
                DeflateDecoder::new(raw)
                    .take(e.uncomp_size as u64 + 1)
                    .read_to_end(&mut out)
                    .map_err(|err| format!("zip: inflate failed for {name}: {err}"))?;
                out
            }
            m => return Err(format!("zip: unsupported compression method {m} for {name}")),
        };
        if out.len() != e.uncomp_size as usize {
            return Err(format!(
                "zip: size mismatch for {name}: expected {}, got {}",
                e.uncomp_size,
                out.len()
            ));
        }
        Ok(out)
    }

    pub fn names(&self) -> Vec<&str> {
        self.entries.iter().map(|e| e.name.as_str()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn le16(v: u16) -> [u8; 2] {
        v.to_le_bytes()
    }
    fn le32(v: u32) -> [u8; 4] {
        v.to_le_bytes()
    }

    /// Build a tiny stored-only ZIP with one entry.
    pub fn tiny_zip(name: &str, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let crc = crc32(body);
        // local header
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        out.extend_from_slice(&le32(crc));
        out.extend_from_slice(&le32(body.len() as u32));
        out.extend_from_slice(&le32(body.len() as u32));
        out.extend_from_slice(&le16(name.len() as u16));
        out.extend_from_slice(&le16(0));
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(body);
        let cd_off = out.len();
        out.extend_from_slice(b"PK\x01\x02");
        out.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        out.extend_from_slice(&le32(crc));
        out.extend_from_slice(&le32(body.len() as u32));
        out.extend_from_slice(&le32(body.len() as u32));
        out.extend_from_slice(&le16(name.len() as u16));
        out.extend_from_slice(&le16(0));
        out.extend_from_slice(&le16(0));
        out.extend_from_slice(&le16(0));
        out.extend_from_slice(&le16(0));
        out.extend_from_slice(&le32(0));
        out.extend_from_slice(&le32(0));
        out.extend_from_slice(name.as_bytes());
        let cd_size = out.len() - cd_off;
        out.extend_from_slice(b"PK\x05\x06");
        out.extend_from_slice(&[0, 0, 0, 0, 1, 0, 1, 0]);
        out.extend_from_slice(&le32(cd_size as u32));
        out.extend_from_slice(&le32(cd_off as u32));
        out.extend_from_slice(&le16(0));
        out
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb88320 } else { crc >> 1 };
            }
        }
        !crc
    }

    #[test]
    fn reads_stored_entry() {
        let z = Zip::from_bytes(tiny_zip("AndroidManifest.xml", b"hello")).unwrap();
        assert_eq!(z.read("AndroidManifest.xml").unwrap(), b"hello");
        assert!(z.read("missing").is_err());
    }

    #[test]
    fn rejects_truncated() {
        assert!(Zip::from_bytes(vec![0u8; 10]).is_err());
    }
}
