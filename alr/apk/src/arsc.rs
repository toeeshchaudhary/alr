//! Minimal Android resource table (resources.arsc) reader.
//!
//! Resolves string resources by resource id (e.g. `@string/app_name` referenced from the
//! binary manifest). Structure implemented: ResTable_header -> global value string pool ->
//! package chunk -> type chunk -> entry -> Res_value (TYPE_STRING indexes the global pool).

fn u16le(d: &[u8], o: usize) -> Option<u16> {
    d.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]]))
}
fn u32le(d: &[u8], o: usize) -> Option<u32> {
    d.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

struct Pool {
    strings: Vec<String>,
}

fn parse_pool(d: &[u8], start: usize) -> Option<Pool> {
    if u16le(d, start)? != 0x0001 {
        return None;
    }
    let header_size = u16le(d, start + 2)? as usize;
    let chunk_size = u32le(d, start + 4)? as usize;
    let count = u32le(d, start + 8)? as usize;
    let flags = u32le(d, start + 16)?;
    let strings_start = u32le(d, start + 20)? as usize;
    let utf8 = flags & 0x100 != 0;
    let end = start + chunk_size;
    let mut strings = Vec::with_capacity(count);
    for i in 0..count {
        let off = u32le(d, start + header_size + i * 4)? as usize;
        let mut p = start + strings_start + off;
        if p >= end {
            return None;
        }
        let s = if utf8 {
            // character length (unused)
            let mut shift = 0;
            loop {
                let b = *d.get(p)?;
                p += 1;
                if b & 0x80 == 0 {
                    break;
                }
                shift += 7;
                if shift > 28 {
                    return None;
                }
            }
            let mut blen = 0u32;
            let mut shift = 0;
            loop {
                let b = *d.get(p)?;
                p += 1;
                blen |= ((b & 0x7f) as u32) << shift;
                shift += 7;
                if b & 0x80 == 0 {
                    break;
                }
                if shift > 28 {
                    return None;
                }
            }
            let bytes = d.get(p..p + blen as usize)?;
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
    Some(Pool { strings })
}

/// Resolve a resource id (0xPPTTEEEE) to a string value.
pub fn resolve_string(arsc: &[u8], res_id: u32) -> Option<String> {
    let pkg_id = ((res_id >> 24) & 0xff) as u32;
    let type_id = ((res_id >> 16) & 0xff) as u8;
    let entry_id = (res_id & 0xffff) as usize;
    if u16le(arsc, 0)? != 0x0002 {
        return None;
    }
    let header_size = u16le(arsc, 2)? as usize;
    let total = u32le(arsc, 4)? as usize;
    // The global value string pool immediately follows the table header.
    let global = parse_pool(arsc, header_size)?;
    let mut p = header_size;
    while p + 8 <= total {
        let ctype = u16le(arsc, p)?;
        let csize = u32le(arsc, p + 4)? as usize;
        if csize == 0 {
            return None;
        }
        if ctype == 0x0200 {
            let id = u32le(arsc, p + 8)?;
            if id == pkg_id {
                let ph = u16le(arsc, p + 2)? as usize;
                let mut q = p + ph;
                let pend = p + csize;
                while q + 8 <= pend {
                    let ttype = u16le(arsc, q)?;
                    let tsize = u32le(arsc, q + 4)? as usize;
                    if tsize == 0 {
                        break;
                    }
                    if ttype == 0x0201 && arsc.get(q + 8) == Some(&type_id) {
                        if let Some(v) = read_type_chunk(arsc, q, entry_id, &global) {
                            return Some(v);
                        }
                    }
                    q += tsize;
                }
            }
        }
        p += csize;
    }
    None
}

fn read_type_chunk(arsc: &[u8], chunk: usize, entry_id: usize, global: &Pool) -> Option<String> {
    let header_size = u16le(arsc, chunk + 2)? as usize;
    let entry_count = u32le(arsc, chunk + 12)? as usize;
    let entries_start = u32le(arsc, chunk + 16)? as usize;
    if entry_id >= entry_count {
        return None;
    }
    let off = u32le(arsc, chunk + header_size + entry_id * 4)?;
    if off == 0xffff_ffff {
        return None;
    }
    let e = chunk + entries_start + off as usize;
    let flags = u16le(arsc, e + 2)?;
    if flags & 0x0001 != 0 {
        // complex/bag entry: not needed for string lookups
        return None;
    }
    // ResTable_entry is 8 bytes; Res_value follows: size(2) res0(1) dataType(1) data(4)
    let data_type = *arsc.get(e + 11)?;
    let data = u32le(arsc, e + 12)?;
    if data_type == 0x03 {
        global.strings.get(data as usize).cloned()
    } else {
        Some(format!("@int:{}", data as i32))
    }
}
