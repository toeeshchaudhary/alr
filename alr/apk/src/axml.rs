//! Android binary XML (AXML) decoder — the format of AndroidManifest.xml inside an APK.
//!
//! Independent implementation of the AOSP `ResXMLTree` chunk format:
//! string pool, resource map, start/end element and CDATA chunks.

use serde::Serialize;

pub const ANDROID_NS: &str = "http://schemas.android.com/apk/res/android";

#[derive(Debug, Clone, Serialize)]
pub enum TypedValue {
    String(String),
    Int(i32),
    Bool(bool),
    Ref(u32),
    Float(f32),
    Other { data_type: u8, data: u32 },
}

#[derive(Debug, Clone, Serialize)]
pub struct Attr {
    pub ns: Option<String>,
    pub name: String,
    pub value: TypedValue,
}

#[derive(Debug, Clone, Serialize)]
pub struct Node {
    pub name: String,
    pub attrs: Vec<Attr>,
    pub children: Vec<Node>,
    pub text: Option<String>,
}

impl Node {
    /// Value of an attribute by local name, ignoring namespace. Also strips a leading
    /// `android:` prefix if present in the name.
    pub fn attr(&self, name: &str) -> Option<&TypedValue> {
        self.attrs
            .iter()
            .find(|a| a.name == name || a.name.strip_prefix("android:") == Some(name))
            .map(|a| &a.value)
    }

    pub fn attr_str(&self, name: &str) -> Option<String> {
        match self.attr(name)? {
            TypedValue::String(s) => Some(s.clone()),
            TypedValue::Int(i) => Some(i.to_string()),
            TypedValue::Bool(b) => Some(b.to_string()),
            TypedValue::Ref(r) => Some(format!("@0x{r:08x}")),
            _ => None,
        }
    }

    pub fn attr_i32(&self, name: &str) -> Option<i32> {
        match self.attr(name)? {
            TypedValue::Int(i) => Some(*i),
            TypedValue::Ref(r) => Some(*r as i32),
            TypedValue::String(s) => s.parse().ok(),
            _ => None,
        }
    }

    pub fn attr_bool(&self, name: &str) -> Option<bool> {
        match self.attr(name)? {
            TypedValue::Bool(b) => Some(*b),
            TypedValue::Int(i) => Some(*i != 0),
            TypedValue::String(s) => match s.as_str() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn attr_ref(&self, name: &str) -> Option<u32> {
        match self.attr(name)? {
            TypedValue::Ref(r) => Some(*r),
            _ => None,
        }
    }

    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.children.iter().filter(move |c| c.name == name)
    }

    pub fn find_child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }
}

struct StringPool {
    strings: Vec<String>,
}

fn u16le(d: &[u8], o: usize) -> Result<u16, String> {
    d.get(o..o + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
        .ok_or_else(|| "axml: truncated u16".to_string())
}
fn u32le(d: &[u8], o: usize) -> Result<u32, String> {
    d.get(o..o + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| "axml: truncated u32".to_string())
}

/// A length in a UTF-8 pool: one byte, or from 128 on two, high first.
fn utf8_length(d: &[u8], p: &mut usize) -> Result<usize, String> {
    let mut byte = || { *p += 1; d.get(*p - 1).map(|b| *b as usize).ok_or("axml: truncated length") };
    let first = byte()?;
    Ok(if first & 0x80 != 0 { (first & 0x7f) << 8 | byte()? } else { first })
}

impl StringPool {
    fn parse(d: &[u8], start: usize) -> Result<StringPool, String> {
        let header_size = u16le(d, start + 2)? as usize;
        let chunk_size = u32le(d, start + 4)? as usize;
        let count = u32le(d, start + 8)? as usize;
        let flags = u32le(d, start + 16)?;
        let strings_start = u32le(d, start + 20)? as usize;
        let is_utf8 = flags & 0x100 != 0;
        let end = start + chunk_size;
        if end > d.len() {
            return Err("axml: string pool out of bounds".into());
        }
        let offsets_at = start + header_size;
        let data_base = start + strings_start;
        let mut strings = Vec::with_capacity(count);
        for i in 0..count {
            let off = u32le(d, offsets_at + i * 4)? as usize;
            let mut p = data_base + off;
            if p >= end {
                return Err("axml: string offset out of bounds".into());
            }
            let s = if is_utf8 {
                let _chars = utf8_length(d, &mut p)?;
                let byte_len = utf8_length(d, &mut p)?;
                let bytes = d.get(p..p + byte_len).ok_or("axml: utf8 string overrun")?;
                String::from_utf8_lossy(bytes).into_owned()
            } else {
                let mut len = u16le(d, p)? as usize;
                p += 2;
                if len & 0x8000 != 0 {
                    len = ((len & 0x7fff) << 16) | u16le(d, p)? as usize;
                    p += 2;
                }
                let mut units = Vec::with_capacity(len);
                for _ in 0..len {
                    units.push(u16le(d, p)?);
                    p += 2;
                }
                String::from_utf16_lossy(&units)
            };
            strings.push(s);
        }
        Ok(StringPool { strings })
    }

    fn get(&self, idx: u32) -> Option<&str> {
        if idx == 0xffff_ffff {
            None
        } else {
            self.strings.get(idx as usize).map(|s| s.as_str())
        }
    }
}

pub fn parse(data: &[u8]) -> Result<Node, String> {
    if data.len() < 8 {
        return Err("axml: too small".into());
    }
    let file_type = u16le(data, 0)?;
    if file_type != 0x0003 {
        return Err(format!("axml: not a binary XML document (type 0x{file_type:04x})"));
    }
    let header_size = u16le(data, 2)? as usize;
    let total = u32le(data, 4)? as usize;
    if total > data.len() {
        return Err("axml: declared size exceeds data".into());
    }
    let mut p = header_size;
    let mut pool: Option<StringPool> = None;
    let mut stack: Vec<Node> = Vec::new();
    let mut root: Option<Node> = None;

    while p + 8 <= total {
        let ctype = u16le(data, p)?;
        let csize = u32le(data, p + 4)? as usize;
        if csize == 0 {
            return Err("axml: zero-size chunk (corrupt)".into());
        }
        match ctype {
            0x0001 => pool = Some(StringPool::parse(data, p)?),
            0x0180 => {} // resource map: attribute resource ids, not needed for value extraction
            0x0102 => {
                let pool = pool.as_ref().ok_or("axml: element before string pool")?;
                let ns = u32le(data, p + 16)?;
                let name_idx = u32le(data, p + 20)?;
                let attr_start = u16le(data, p + 24)? as usize;
                let attr_size = u16le(data, p + 26)? as usize;
                let attr_count = u16le(data, p + 28)? as usize;
                let name = pool
                    .get(name_idx)
                    .ok_or("axml: element name index invalid")?
                    .to_string();
                let mut attrs = Vec::with_capacity(attr_count);
                let base = p + 16 + attr_start;
                for i in 0..attr_count {
                    let a = base + i * attr_size.max(20);
                    if a + 20 > total {
                        return Err("axml: attribute out of bounds".into());
                    }
                    let a_ns = u32le(data, a)?;
                    let a_name = u32le(data, a + 4)?;
                    let a_raw = u32le(data, a + 8)?;
                    let data_type = data[a + 15];
                    let attr_data = u32le(data, a + 16)?;
                    let attr_name = pool
                        .get(a_name)
                        .ok_or("axml: attribute name index invalid")?
                        .to_string();
                    let attr_ns = pool.get(a_ns).map(|s| s.to_string());
                    let value = match data_type {
                        0x03 => {
                            let idx = if a_raw != 0xffff_ffff { a_raw } else { attr_data };
                            TypedValue::String(
                                pool.get(idx).unwrap_or_default().to_string(),
                            )
                        }
                        0x10 | 0x11 => TypedValue::Int(attr_data as i32),
                        0x12 => TypedValue::Bool(attr_data != 0),
                        0x01 => TypedValue::Ref(attr_data),
                        0x04 => TypedValue::Float(f32::from_bits(attr_data)),
                        _ => TypedValue::Other { data_type, data: attr_data },
                    };
                    let value = if matches!(value, TypedValue::String(_)) {
                        value
                    } else if a_raw != 0xffff_ffff {
                        // Preserve the raw string when typed value is not a string.
                        match pool.get(a_raw) {
                            Some(s) => TypedValue::String(s.to_string()),
                            None => value,
                        }
                    } else {
                        value
                    };
                    attrs.push(Attr { ns: attr_ns, name: attr_name, value });
                }
                let node = Node {
                    name,
                    attrs,
                    children: Vec::new(),
                    text: None,
                };
                let _ = ns;
                stack.push(node);
            }
            0x0103 => {
                let node = stack.pop().ok_or("axml: unmatched end element")?;
                match stack.last_mut() {
                    Some(parent) => parent.children.push(node),
                    None => {
                        if root.is_some() {
                            return Err("axml: multiple root elements".into());
                        }
                        root = Some(node);
                    }
                }
            }
            0x0104 => {
                // CDATA: string index of the text at offset +16
                let pool = pool.as_ref().ok_or("axml: cdata before string pool")?;
                let idx = u32le(data, p + 16)?;
                if let Some(cur) = stack.last_mut() {
                    let txt = pool.get(idx).unwrap_or_default().to_string();
                    cur.text = Some(match cur.text.take() {
                        Some(t) => t + &txt,
                        None => txt,
                    });
                }
            }
            _ => {}
        }
        p += csize;
    }
    if !stack.is_empty() {
        return Err("axml: unclosed elements".into());
    }
    root.ok_or_else(|| "axml: document has no root element".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_utf8_strings() {
        for n in [5usize, 127, 128, 300, 20000] {
            let len = |n: usize| if n < 128 { vec![n as u8] } else { vec![0x80 | (n >> 8) as u8, n as u8] };
            let mut text = [len(n), len(n)].concat();
            text.extend(std::iter::repeat_n(b'x', n));
            text.push(0);
            let mut d = vec![1, 0, 28, 0];
            for v in [32 + text.len() as u32, 1, 0, 0x100, 32, 0, 0] { d.extend(v.to_le_bytes()); }
            d.extend(text);
            assert_eq!(StringPool::parse(&d, 0).unwrap().strings[0].len(), n);
        }
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse(&[1, 2, 3]).is_err());
        assert!(parse(&[0, 0, 8, 0, 8, 0, 0, 0]).is_err());
    }

    #[test]
    fn reads_typed_values() {
        // sanity check of attribute helpers via manually constructed node
        let n = Node {
            name: "manifest".into(),
            attrs: vec![
                Attr {
                    ns: Some(ANDROID_NS.into()),
                    name: "versionCode".into(),
                    value: TypedValue::Int(7),
                },
                Attr {
                    ns: Some(ANDROID_NS.into()),
                    name: "package".into(),
                    value: TypedValue::String("com.example".into()),
                },
            ],
            children: vec![],
            text: None,
        };
        assert_eq!(n.attr_i32("versionCode"), Some(7));
        assert_eq!(n.attr_str("package").as_deref(), Some("com.example"));
    }
}
