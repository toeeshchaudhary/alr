//! ELF header and dynamic-dependency inspection for native libraries inside APKs.
//! Implements the header/PT_DYNAMIC subset needed for ABI classification and inspection.

use serde::Serialize;

pub const EM_386: u16 = 3;
pub const EM_ARM: u16 = 40;
pub const EM_X86_64: u16 = 62;
pub const EM_AARCH64: u16 = 183;

#[derive(Debug, Clone, Serialize)]
pub struct ElfInfo {
    pub abi: String,
    pub class: u8, // 1 = 32-bit, 2 = 64-bit
    pub machine: u16,
    pub needed: Vec<String>,
    pub soname: Option<String>,
    pub has_dynamic: bool,
}

fn u16le(d: &[u8], o: usize) -> Option<u16> {
    d.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]]))
}
fn u32le(d: &[u8], o: usize) -> Option<u32> {
    d.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
fn u64le(d: &[u8], o: usize) -> Option<u64> {
    d.get(o..o + 8).map(|s| u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
}

pub fn abi_name(class: u8, machine: u16) -> String {
    match (class, machine) {
        (2, EM_X86_64) => "x86_64".into(),
        (2, EM_AARCH64) => "arm64-v8a".into(),
        (1, EM_ARM) => "armeabi-v7a".into(),
        (1, EM_386) => "x86".into(),
        (1, 8) => "mips".into(),
        (2, 8) => "mips64".into(),
        _ => format!("unknown(class={class},machine={machine})"),
    }
}

pub fn parse(data: &[u8]) -> Result<ElfInfo, String> {
    if data.len() < 52 || &data[0..4] != b"\x7fELF" {
        return Err("elf: bad magic".into());
    }
    let class = data[4];
    let endian = data[5];
    if endian != 1 {
        return Err("elf: only little-endian ELF supported".into());
    }
    let machine = u16le(data, 18).ok_or("elf: truncated header")?;
    let abi = abi_name(class, machine);
    let (phoff, phentsize, phnum) = if class == 2 {
        if data.len() < 64 {
            return Err("elf: truncated ELF64 header".into());
        }
        (
            u64le(data, 32).unwrap_or(0) as usize,
            u16le(data, 54).unwrap_or(0) as usize,
            u16le(data, 56).unwrap_or(0) as usize,
        )
    } else {
        (
            u32le(data, 28).unwrap_or(0) as usize,
            u16le(data, 42).unwrap_or(0) as usize,
            u16le(data, 44).unwrap_or(0) as usize,
        )
    };

    let mut needed = Vec::new();
    let mut soname = None;
    let mut has_dynamic = false;

    // Collect loadable segment mappings for vaddr->offset translation.
    let mut loads: Vec<(u64, u64, u64)> = Vec::new(); // (vaddr, memsz, offset)
    let mut dynamic: Option<(usize, usize)> = None; // (file offset, size)
    for i in 0..phnum {
        let ph = phoff + i * phentsize;
        if ph + phentsize > data.len() {
            break;
        }
        let (ptype, off, vaddr, filesz, memsz) = if class == 2 {
            (
                u32le(data, ph).unwrap_or(0),
                u64le(data, ph + 8).unwrap_or(0),
                u64le(data, ph + 16).unwrap_or(0),
                u64le(data, ph + 32).unwrap_or(0),
                u64le(data, ph + 40).unwrap_or(0),
            )
        } else {
            (
                u32le(data, ph).unwrap_or(0),
                u32le(data, ph + 4).unwrap_or(0) as u64,
                u32le(data, ph + 8).unwrap_or(0) as u64,
                u32le(data, ph + 16).unwrap_or(0) as u64,
                u32le(data, ph + 20).unwrap_or(0) as u64,
            )
        };
        match ptype {
            1 => loads.push((vaddr, memsz.max(filesz), off)),
            2 => dynamic = Some((off as usize, filesz as usize)),
            _ => {}
        }
    }

    if let Some((doff, dsize)) = dynamic {
        has_dynamic = true;
        let entsize = if class == 2 { 16 } else { 8 };
        let mut strtab_vaddr: Option<u64> = None;
        let mut strtab_size: Option<u64> = None;
        let mut needed_offs: Vec<u64> = Vec::new();
        let mut soname_off: Option<u64> = None;
        let mut p = doff;
        while p + entsize <= doff + dsize && p + entsize <= data.len() {
            let (tag, val) = if class == 2 {
                (u64le(data, p).unwrap_or(0), u64le(data, p + 8).unwrap_or(0))
            } else {
                (u32le(data, p).unwrap_or(0) as u64, u32le(data, p + 4).unwrap_or(0) as u64)
            };
            match tag {
                0 => break,
                1 => needed_offs.push(val),
                5 => strtab_vaddr = Some(val),
                10 => strtab_size = Some(val),
                14 => soname_off = Some(val),
                _ => {}
            }
            p += entsize;
        }
        if let Some(vaddr) = strtab_vaddr {
            let size = strtab_size.unwrap_or(0);
            // translate vaddr to file offset through PT_LOAD
            let mut str_off: Option<usize> = None;
            for (lv, lm, lo) in &loads {
                if vaddr >= *lv && vaddr < lv + lm {
                    str_off = Some((lo + (vaddr - lv)) as usize);
                    break;
                }
            }
            if str_off.is_none() && (vaddr as usize) < data.len() {
                str_off = Some(vaddr as usize);
            }
            if let Some(so) = str_off {
                let read_str = |rel: u64| -> Option<String> {
                    let s = so + rel as usize;
                    if s >= data.len() {
                        return None;
                    }
                    if size > 0 && rel >= size {
                        return None;
                    }
                    let end = data[s..].iter().position(|&b| b == 0)?;
                    Some(String::from_utf8_lossy(&data[s..s + end]).into_owned())
                };
                for rel in needed_offs {
                    if let Some(n) = read_str(rel) {
                        needed.push(n);
                    }
                }
                if let Some(rel) = soname_off {
                    soname = read_str(rel);
                }
            }
        }
    }

    Ok(ElfInfo { abi, class, machine, needed, soname, has_dynamic })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_elf() {
        assert!(parse(b"nope").is_err());
    }

    #[test]
    fn maps_abi_names() {
        assert_eq!(abi_name(2, EM_X86_64), "x86_64");
        assert_eq!(abi_name(2, EM_AARCH64), "arm64-v8a");
        assert_eq!(abi_name(1, EM_ARM), "armeabi-v7a");
    }
}


/// Dynamic symbol table of an ELF shared object (defined/exported + undefined imports).
#[derive(Debug, Clone, Default, Serialize)]
pub struct ElfSymbols {
    pub defined: Vec<String>,
    pub undefined: Vec<String>,
}

/// Parse SHT_DYNSYM and its linked string table.
pub fn symbols(data: &[u8]) -> Result<ElfSymbols, String> {
    if data.len() < 52 || &data[0..4] != b"\x7fELF" {
        return Err("elf: bad magic".into());
    }
    let class = data[4];
    let is64 = class == 2;
    let (shoff, shentsize, shnum, shstrndx) = if is64 {
        if data.len() < 64 {
            return Err("elf: truncated ELF64 header".into());
        }
        (
            u64le(data, 40).unwrap_or(0) as usize,
            u16le(data, 58).unwrap_or(0) as usize,
            u16le(data, 60).unwrap_or(0) as usize,
            u16le(data, 62).unwrap_or(0) as usize,
        )
    } else {
        (
            u32le(data, 32).unwrap_or(0) as usize,
            u16le(data, 46).unwrap_or(0) as usize,
            u16le(data, 48).unwrap_or(0) as usize,
            u16le(data, 50).unwrap_or(0) as usize,
        )
    };
    let _ = shstrndx;
    if shoff == 0 || shnum == 0 || shentsize == 0 {
        return Err("elf: no section headers".into());
    }
    let mut out = ElfSymbols::default();
    for i in 0..shnum {
        let sh = shoff + i * shentsize;
        if sh + shentsize > data.len() {
            break;
        }
        let sh_type = u32le(data, sh + 4).unwrap_or(0);
        if sh_type != 11 {
            // SHT_DYNSYM
            continue;
        }
        let (sec_off, sec_size, link, entsize) = if is64 {
            (
                u64le(data, sh + 24).unwrap_or(0) as usize,
                u64le(data, sh + 32).unwrap_or(0) as usize,
                u32le(data, sh + 40).unwrap_or(0) as usize,
                u64le(data, sh + 56).unwrap_or(0) as usize,
            )
        } else {
            (
                u32le(data, sh + 16).unwrap_or(0) as usize,
                u32le(data, sh + 20).unwrap_or(0) as usize,
                u32le(data, sh + 24).unwrap_or(0) as usize,
                u32le(data, sh + 36).unwrap_or(0) as usize,
            )
        };
        let entsize = if entsize == 0 { if is64 { 24 } else { 16 } } else { entsize };
        // linked strtab section
        let str_sh = shoff + link * shentsize;
        let (str_off, str_size) = if is64 {
            (
                u64le(data, str_sh + 24).unwrap_or(0) as usize,
                u64le(data, str_sh + 32).unwrap_or(0) as usize,
            )
        } else {
            (
                u32le(data, str_sh + 16).unwrap_or(0) as usize,
                u32le(data, str_sh + 20).unwrap_or(0) as usize,
            )
        };
        if sec_off + sec_size > data.len() || str_off + str_size > data.len() {
            return Err("elf: dynsym/strtab out of bounds".into());
        }
        let strtab = &data[str_off..str_off + str_size];
        let count = sec_size / entsize;
        for j in 0..count {
            let sym = sec_off + j * entsize;
            let st_name = u32le(data, sym).unwrap_or(0) as usize;
            let st_shndx = u16le(data, sym + 6).unwrap_or(0);
            if st_name == 0 || st_name >= strtab.len() {
                continue;
            }
            let end = strtab[st_name..].iter().position(|&b| b == 0).unwrap_or(0);
            if end == 0 {
                continue;
            }
            let name = String::from_utf8_lossy(&strtab[st_name..st_name + end]).into_owned();
            if st_shndx == 0 {
                out.undefined.push(name);
            } else {
                out.defined.push(name);
            }
        }
    }
    Ok(out)
}
