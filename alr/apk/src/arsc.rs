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
            // Two lengths, in characters (unused) and in bytes. From 128 on they take two bytes, high first.
            let mut blen = 0;
            for _ in 0..2 {
                blen = *d.get(p)? as usize;
                p += 1;
                if blen & 0x80 != 0 {
                    blen = (blen & 0x7f) << 8 | *d.get(p)? as usize;
                    p += 1;
                }
            }
            let bytes = d.get(p..p + blen)?;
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
    // A name may refer to another one (@string/app_name -> @string/name_release).
    let mut id = res_id;
    for _ in 0..8 {
        match resolve(arsc, id)? {
            Value::Reference(next) => id = next,
            Value::Text(s) => return Some(s),
        }
    }
    None
}

enum Value { Text(String), Reference(u32) }

fn resolve(arsc: &[u8], res_id: u32) -> Option<Value> {
    // The global value string pool immediately follows the table header.
    let global = parse_pool(arsc, u16le(arsc, 2)? as usize)?;
    let mut found = None;
    chunks(arsc, res_id, |chunk| {
        let Some((data_type, data)) = read_type_chunk(arsc, chunk, (res_id & 0xffff) as usize) else { return false };
        found = match data_type {
            0x03 => global.strings.get(data as usize).cloned().map(Value::Text),
            0x01 => Some(Value::Reference(data)),
            _ => Some(Value::Text(format!("@int:{}", data as i32))),
        };
        found.is_some()
    })?;
    found
}

/// Call `f` with where each type chunk that may hold `res_id` starts, until it says true.
fn chunks(arsc: &[u8], res_id: u32, mut f: impl FnMut(usize) -> bool) -> Option<()> {
    let type_id = ((res_id >> 16) & 0xff) as u8;
    if u16le(arsc, 0)? != 0x0002 {
        return None;
    }
    let total = u32le(arsc, 4)? as usize;
    let mut p = u16le(arsc, 2)? as usize;
    while p + 8 <= total {
        let csize = u32le(arsc, p + 4)? as usize;
        if csize == 0 {
            return None;
        }
        if u16le(arsc, p)? == 0x0200 && u32le(arsc, p + 8)? == res_id >> 24 {
            let mut q = p + u16le(arsc, p + 2)? as usize;
            while q + 8 <= p + csize {
                let tsize = u32le(arsc, q + 4)? as usize;
                if tsize == 0 {
                    break;
                }
                if u16le(arsc, q)? == 0x0201 && arsc.get(q + 8) == Some(&type_id) && f(q) {
                    return Some(());
                }
                q += tsize;
            }
        }
        p += csize;
    }
    Some(())
}

/// The whole table of a package, for looking up many resources.
pub struct Table { data: Vec<u8>, global: Pool }

/// One of the values a resource has for different screens.
pub struct Variant {
    /// Of the screen it is meant for, in dpi; 0 when it does not say, 0xfffe for any.
    pub density: u16,
    /// The lowest Android version it is for.
    pub sdk: u16,
    pub night: bool,
    /// As in Res_value.
    pub data_type: u8,
    pub data: u32,
}

impl Table {
    pub fn new(data: Vec<u8>) -> Option<Table> {
        let global = parse_pool(&data, u16le(&data, 2)? as usize)?;
        Some(Table { data, global })
    }

    pub fn string(&self, index: u32) -> Option<&str> { self.global.strings.get(index as usize).map(String::as_str) }

    pub fn variants(&self, res_id: u32) -> Vec<Variant> {
        let mut out = vec![];
        let d = &self.data;
        let _ = chunks(d, res_id, |chunk| {
            if let Some((data_type, data)) = read_type_chunk(d, chunk, (res_id & 0xffff) as usize) {
                let at = |o| u16le(d, chunk + 20 + o).unwrap_or(0);
                out.push(Variant { density: at(14), sdk: at(24), night: at(28) >> 8 & 0x30 == 0x20, data_type, data });
            }
            false
        });
        out
    }
}

/// Type and data of an entry's Res_value.
fn read_type_chunk(arsc: &[u8], chunk: usize, entry_id: usize) -> Option<(u8, u32)> {
    let header_size = u16le(arsc, chunk + 2)? as usize;
    let entry_count = u32le(arsc, chunk + 12)? as usize;
    let entries_start = u32le(arsc, chunk + 16)? as usize;
    let index = chunk + header_size;
    let off = match *arsc.get(chunk + 9)? {
        // FLAG_SPARSE: only the entries that exist, as (id, offset / 4)
        f if f & 1 != 0 => (0..entry_count).map(|i| index + i * 4)
            .find(|&p| u16le(arsc, p) == Some(entry_id as u16)).and_then(|p| u16le(arsc, p + 2))? as usize * 4,
        _ if entry_id >= entry_count => return None,
        // FLAG_OFFSET16
        f if f & 2 != 0 => match u16le(arsc, index + entry_id * 2)? { 0xffff => return None, o => o as usize * 4 },
        _ => match u32le(arsc, index + entry_id * 4)? { 0xffff_ffff => return None, o => o as usize },
    };
    let e = chunk + entries_start + off;
    let flags = u16le(arsc, e + 2)?;
    if flags & 0x0001 != 0 {
        // complex/bag entry: not needed for string lookups
        return None;
    }
    // ResTable_entry is 8 bytes; Res_value follows: size(2) res0(1) dataType(1) data(4)
    // FLAG_COMPACT: key(2) flags(1) dataType(1) data(4), nothing else.
    Some(if flags & 0x0008 != 0 {
        ((flags >> 8) as u8, u32le(arsc, e + 4)?)
    } else {
        (*arsc.get(e + 11)?, u32le(arsc, e + 12)?)
    })
}
