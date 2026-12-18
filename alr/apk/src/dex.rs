//! DEX file parser: header, string/type/proto/field/method tables, class definitions,
//! encoded methods and code items.
//!
//! This is the input format for the Phase 1 interpreter in `alr-runtime` (PRD 8.2: ART,
//! DEX verification/execution).

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct Proto {
    pub shorty: String,
    pub ret: String,
    pub params: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FieldId {
    pub class: String,
    pub type_desc: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct MethodId {
    pub class: String,
    pub name: String,
    pub proto: Proto,
}

impl MethodId {
    pub fn descriptor(&self) -> String {
        let params: Vec<&str> = self.proto.params.iter().map(|s| s.as_str()).collect();
        format!("{}.{}:{}({})", self.class, self.name, self.proto.ret, params.join(""))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Code {
    pub registers_size: u16,
    pub ins_size: u16,
    pub outs_size: u16,
    pub insns: Vec<u16>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EncodedMethod {
    pub method_idx: usize,
    pub access_flags: u32,
    pub code: Option<Code>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EncodedField {
    pub field_idx: usize,
    pub access_flags: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct ClassDef {
    pub class: String,
    pub access_flags: u32,
    pub superclass: Option<String>,
    pub interfaces: Vec<String>,
    pub source_file: Option<String>,
    pub static_fields: Vec<EncodedField>,
    pub instance_fields: Vec<EncodedField>,
    pub direct_methods: Vec<EncodedMethod>,
    pub virtual_methods: Vec<EncodedMethod>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Dex {
    pub version: String,
    pub strings: Vec<String>,
    pub types: Vec<String>,
    pub protos: Vec<Proto>,
    pub fields: Vec<FieldId>,
    pub methods: Vec<MethodId>,
    pub classes: Vec<ClassDef>,
}

fn u16le(d: &[u8], o: usize) -> Result<u16, String> {
    d.get(o..o + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
        .ok_or_else(|| format!("dex: truncated u16 at {o}"))
}
fn u32le(d: &[u8], o: usize) -> Result<u32, String> {
    d.get(o..o + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| format!("dex: truncated u32 at {o}"))
}

fn read_uleb128(d: &[u8], p: &mut usize) -> Result<u32, String> {
    let mut result = 0u32;
    let mut shift = 0;
    loop {
        let b = *d.get(*p).ok_or("dex: truncated uleb128")?;
        *p += 1;
        result |= ((b & 0x7f) as u32) << shift;
        if b & 0x80 == 0 {
            return Ok(result);
        }
        shift += 7;
        if shift > 28 {
            return Err("dex: uleb128 too long".into());
        }
    }
}

fn read_string_data(d: &[u8], off: usize) -> Result<String, String> {
    let mut p = off;
    let _utf16_len = read_uleb128(d, &mut p)?;
    let start = p;
    while p < d.len() && d[p] != 0 {
        p += 1;
    }
    if p >= d.len() {
        return Err("dex: unterminated string_data_item".into());
    }
    // The bytes are MUTF-8; for the ASCII subset used by descriptors/names this is identical
    // to UTF-8. Non-ASCII MUTF-8 (0xC0 0x80) is decoded on a best-effort basis.
    let mut out = String::new();
    let mut i = start;
    while i < p {
        let b = d[i];
        if b == 0xc0 && i + 1 < p && d[i + 1] == 0x80 {
            out.push('\0');
            i += 2;
        } else if b < 0x80 {
            out.push(b as char);
            i += 1;
        } else {
            // fall back to lossy utf-8 for the remaining multi-byte sequence
            let rest = &d[i..p];
            out.push_str(&String::from_utf8_lossy(rest));
            break;
        }
    }
    Ok(out)
}

impl Dex {
    pub fn parse(data: &[u8]) -> Result<Dex, String> {
        if data.len() < 0x70 || &data[0..4] != b"dex\n" || data[7] != 0 {
            return Err("dex: bad magic".into());
        }
        let version = String::from_utf8_lossy(&data[4..7]).into_owned();
        let file_size = u32le(data, 32)? as usize;
        if file_size > data.len() {
            return Err("dex: declared file_size exceeds data".into());
        }
        let string_ids_size = u32le(data, 56)? as usize;
        let string_ids_off = u32le(data, 60)? as usize;
        let type_ids_size = u32le(data, 64)? as usize;
        let type_ids_off = u32le(data, 68)? as usize;
        let proto_ids_size = u32le(data, 72)? as usize;
        let proto_ids_off = u32le(data, 76)? as usize;
        let field_ids_size = u32le(data, 80)? as usize;
        let field_ids_off = u32le(data, 84)? as usize;
        let method_ids_size = u32le(data, 88)? as usize;
        let method_ids_off = u32le(data, 92)? as usize;
        let class_defs_size = u32le(data, 96)? as usize;
        let class_defs_off = u32le(data, 100)? as usize;

        let mut strings = Vec::with_capacity(string_ids_size);
        for i in 0..string_ids_size {
            let off = u32le(data, string_ids_off + i * 4)? as usize;
            strings.push(read_string_data(data, off)?);
        }

        let mut types = Vec::with_capacity(type_ids_size);
        for i in 0..type_ids_size {
            let sidx = u32le(data, type_ids_off + i * 4)? as usize;
            types.push(
                strings
                    .get(sidx)
                    .cloned()
                    .ok_or_else(|| format!("dex: type {i} references missing string {sidx}"))?,
            );
        }

        let mut protos = Vec::with_capacity(proto_ids_size);
        for i in 0..proto_ids_size {
            // proto_id_item: shorty_idx u32, return_type_idx u16, pad u16, parameters_off u32
            let base = proto_ids_off + i * 12;
            let shorty_idx = u32le(data, base)? as usize;
            let ret_idx = u16le(data, base + 4)? as usize;
            let params_off = u32le(data, base + 8)? as usize;
            let mut params = Vec::new();
            if params_off != 0 {
                let n = u32le(data, params_off)? as usize;
                for j in 0..n {
                    let tidx = u16le(data, params_off + 4 + j * 2)? as usize;
                    params.push(
                        types
                            .get(tidx)
                            .cloned()
                            .ok_or("dex: proto param type index invalid")?,
                    );
                }
            }
            protos.push(Proto {
                shorty: strings.get(shorty_idx).cloned().unwrap_or_default(),
                ret: types.get(ret_idx).cloned().ok_or("dex: proto return type invalid")?,
                params,
            });
        }

        let mut fields = Vec::with_capacity(field_ids_size);
        for i in 0..field_ids_size {
            let base = field_ids_off + i * 8;
            let c = u16le(data, base)? as usize;
            let t = u16le(data, base + 2)? as usize;
            let n = u32le(data, base + 4)? as usize;
            fields.push(FieldId {
                class: types.get(c).cloned().ok_or("dex: field class invalid")?,
                type_desc: types.get(t).cloned().ok_or("dex: field type invalid")?,
                name: strings.get(n).cloned().ok_or("dex: field name invalid")?,
            });
        }

        let mut methods = Vec::with_capacity(method_ids_size);
        for i in 0..method_ids_size {
            let base = method_ids_off + i * 8;
            let c = u16le(data, base)? as usize;
            let p = u16le(data, base + 2)? as usize;
            let n = u32le(data, base + 4)? as usize;
            methods.push(MethodId {
                class: types.get(c).cloned().ok_or("dex: method class invalid")?,
                name: strings.get(n).cloned().ok_or("dex: method name invalid")?,
                proto: protos.get(p).cloned().ok_or("dex: method proto invalid")?,
            });
        }

        let mut classes = Vec::with_capacity(class_defs_size);
        for i in 0..class_defs_size {
            let base = class_defs_off + i * 32;
            let class_idx = u32le(data, base)? as usize;
            let access_flags = u32le(data, base + 4)?;
            let super_idx = u32le(data, base + 8)? as usize;
            let interfaces_off = u32le(data, base + 12)? as usize;
            let source_idx = u32le(data, base + 16)? as usize;
            let class_data_off = u32le(data, base + 24)? as usize;
            let class = types
                .get(class_idx)
                .cloned()
                .ok_or("dex: class_def class index invalid")?;
            let superclass = if super_idx == 0xffff_ffff {
                None
            } else {
                types.get(super_idx).cloned()
            };
            let source_file = if source_idx == 0xffff_ffff {
                None
            } else {
                strings.get(source_idx).cloned()
            };
            let mut interfaces = Vec::new();
            if interfaces_off != 0 {
                let n = u32le(data, interfaces_off)? as usize;
                for j in 0..n {
                    let tidx = u16le(data, interfaces_off + 4 + j * 2)? as usize;
                    if let Some(t) = types.get(tidx) {
                        interfaces.push(t.clone());
                    }
                }
            }
            let mut static_fields = Vec::new();
            let mut instance_fields = Vec::new();
            let mut direct_methods = Vec::new();
            let mut virtual_methods = Vec::new();
            if class_data_off != 0 {
                let mut p = class_data_off;
                let sf = read_uleb128(data, &mut p)? as usize;
                let inf = read_uleb128(data, &mut p)? as usize;
                let dm = read_uleb128(data, &mut p)? as usize;
                let vm = read_uleb128(data, &mut p)? as usize;
                let read_fields = |p: &mut usize, n: usize, out: &mut Vec<EncodedField>| -> Result<(), String> {
                    let mut idx = 0usize;
                    for _ in 0..n {
                        let diff = read_uleb128(data, p)? as usize;
                        let access = read_uleb128(data, p)?;
                        idx += diff;
                        out.push(EncodedField { field_idx: idx, access_flags: access });
                    }
                    Ok(())
                };
                read_fields(&mut p, sf, &mut static_fields)?;
                read_fields(&mut p, inf, &mut instance_fields)?;
                let read_methods = |p: &mut usize, n: usize, out: &mut Vec<EncodedMethod>| -> Result<(), String> {
                    let mut idx = 0usize;
                    for _ in 0..n {
                        let diff = read_uleb128(data, p)? as usize;
                        let access = read_uleb128(data, p)?;
                        let code_off = read_uleb128(data, p)? as usize;
                        idx += diff;
                        let code = if code_off != 0 {
                            Some(parse_code(data, code_off)?)
                        } else {
                            None
                        };
                        out.push(EncodedMethod { method_idx: idx, access_flags: access, code });
                    }
                    Ok(())
                };
                read_methods(&mut p, dm, &mut direct_methods)?;
                read_methods(&mut p, vm, &mut virtual_methods)?;
            }
            classes.push(ClassDef {
                class,
                access_flags,
                superclass,
                interfaces,
                source_file,
                static_fields,
                instance_fields,
                direct_methods,
                virtual_methods,
            });
        }

        Ok(Dex {
            version,
            strings,
            types,
            protos,
            fields,
            methods,
            classes,
        })
    }

    pub fn find_class(&self, descriptor: &str) -> Option<&ClassDef> {
        self.classes.iter().find(|c| c.class == descriptor)
    }

    /// Find a method implementation for `descriptor` (e.g. `Lcom/example/App;.onCreate:(...)V`).
    pub fn find_method(&self, class: &str, name: &str, proto_desc: &str) -> Option<(&EncodedMethod, &MethodId)> {
        let cd = self.find_class(class)?;
        for m in cd.direct_methods.iter().chain(cd.virtual_methods.iter()) {
            let id = self.methods.get(m.method_idx)?;
            let desc = format!("{}({})", id.proto.ret, id.proto.params.join(""));
            if id.name == name && desc == proto_desc {
                return Some((m, id));
            }
        }
        None
    }

    pub fn class_summary(&self) -> Vec<String> {
        self.classes.iter().map(|c| c.class.clone()).collect()
    }
}

fn parse_code(data: &[u8], off: usize) -> Result<Code, String> {
    let registers_size = u16le(data, off)?;
    let ins_size = u16le(data, off + 2)?;
    let outs_size = u16le(data, off + 4)?;
    let _tries_size = u16le(data, off + 6)?;
    let insns_size = u32le(data, off + 12)? as usize;
    // Try/catch metadata follows the instruction array; the phase-1 interpreter ignores
    // exception tables, but parsing/layout must not fail for DEX files that have them.
    let mut insns = Vec::with_capacity(insns_size);
    for i in 0..insns_size {
        insns.push(u16le(data, off + 16 + i * 2)?);
    }
    Ok(Code { registers_size, ins_size, outs_size, insns })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_bad_magic() {
        assert!(Dex::parse(&[0u8; 0x70]).is_err());
    }
}
