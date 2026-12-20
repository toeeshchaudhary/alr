//! Tiny ELF64 AArch64 fixture builder used by unit/integration tests and the
//! C harness. Not intended for production use.

use std::collections::HashMap;

pub const R_AARCH64_NONE: u32 = 0;
pub const R_AARCH64_ABS64: u32 = 257;
pub const R_AARCH64_ABS32: u32 = 258;
pub const R_AARCH64_GLOB_DAT: u32 = 1025;
pub const R_AARCH64_JUMP_SLOT: u32 = 1026;
pub const R_AARCH64_RELATIVE: u32 = 1027;
pub const R_AARCH64_TLS_DTPMOD64: u32 = 1028;
pub const R_AARCH64_TLS_DTPREL64: u32 = 1029;
pub const R_AARCH64_TLS_TPREL64: u32 = 1030;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SymPlace {
    Text(u64),
    Rodata(u64),
    Data(u64),
    Tls(u64),
    Undefined,
}

#[derive(Clone, Debug)]
pub struct Symbol {
    pub name: String,
    pub place: SymPlace,
    pub size: u64,
    pub weak: bool,
    pub st_type: u8,
}

impl Symbol {
    pub fn func(name: &str, text_off: u64) -> Self {
        Symbol {
            name: name.into(),
            place: SymPlace::Text(text_off),
            size: 0,
            weak: false,
            st_type: 2,
        }
    }
    pub fn object_data(name: &str, data_off: u64) -> Self {
        Symbol {
            name: name.into(),
            place: SymPlace::Data(data_off),
            size: 8,
            weak: false,
            st_type: 1,
        }
    }
    pub fn object_rodata(name: &str, rodata_off: u64) -> Self {
        Symbol {
            name: name.into(),
            place: SymPlace::Rodata(rodata_off),
            size: 8,
            weak: false,
            st_type: 1,
        }
    }
    pub fn tls(name: &str, offset: u64, size: u64) -> Self {
        Symbol {
            name: name.into(),
            place: SymPlace::Tls(offset),
            size,
            weak: false,
            st_type: 6,
        }
    }
    pub fn undefined(name: &str) -> Self {
        Symbol {
            name: name.into(),
            place: SymPlace::Undefined,
            size: 0,
            weak: false,
            st_type: 0,
        }
    }
    pub fn undefined_weak(name: &str) -> Self {
        Symbol {
            name: name.into(),
            place: SymPlace::Undefined,
            size: 0,
            weak: true,
            st_type: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub enum RelocPlace {
    Data(u64),
    Rodata(u64),
    Text(u64),
}

#[derive(Clone, Debug)]
pub struct Reloc {
    pub place: RelocPlace,
    pub r_type: u32,
    pub sym: Option<String>,
    pub addend: i64,
}

impl Reloc {
    pub fn data(off: u64, r_type: u32, sym: Option<&str>, addend: i64) -> Self {
        Reloc {
            place: RelocPlace::Data(off),
            r_type,
            sym: sym.map(|s| s.to_string()),
            addend,
        }
    }
}

#[derive(Clone, Debug)]
pub struct TlsSpec {
    pub image: Vec<u8>,
    pub memsz: u64,
    pub align: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HashMode {
    SysV,
    GnuOnly,
    Both,
}

#[derive(Clone, Debug)]
pub struct FixtureSpec {
    /// `Some(vaddr)` => ET_EXEC mapped at that fixed page-aligned address.
    /// `None` => ET_DYN.
    pub exec_vaddr: Option<u64>,
    pub text: Vec<u8>,
    pub rodata: Vec<u8>,
    pub data: Vec<u8>,
    pub tls: Option<TlsSpec>,
    pub symbols: Vec<Symbol>,
    pub needed: Vec<String>,
    pub soname: Option<String>,
    pub relocs: Vec<Reloc>,
    pub plt_relocs: Vec<Reloc>,
    pub init_symbols: Vec<String>,
    pub dt_init: Option<String>,
    pub hash_mode: HashMode,
    /// Data offsets whose 8-byte slots should be relativized through DT_RELR.
    pub relr_slots: Vec<u64>,
    /// DT_RELR bitmap groups: `(first slot data offset, bitmap)`. Emits a
    /// direct address word for the first slot followed by a bitmap word whose
    /// bit `i` relativizes the slot at `first_offset + 8*(i+1)`.
    pub relr_bitmap_groups: Vec<(u64, u64)>,
    /// Optional PT_GNU_RELRO (data-relative offset, length).
    pub relro: Option<(u64, u64)>,
}

impl Default for FixtureSpec {
    fn default() -> Self {
        FixtureSpec {
            exec_vaddr: None,
            text: vec![0xD5, 0x03, 0x20, 0x1F], // nop; just marker bytes
            rodata: vec![0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF, 0x11, 0x22],
            data: vec![0u8; 64],
            tls: None,
            symbols: Vec::new(),
            needed: Vec::new(),
            soname: None,
            relocs: Vec::new(),
            plt_relocs: Vec::new(),
            init_symbols: Vec::new(),
            dt_init: None,
            hash_mode: HashMode::SysV,
            relr_slots: Vec::new(),
            relr_bitmap_groups: Vec::new(),
            relro: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct FixtureLayout {
    pub bytes: Vec<u8>,
    pub text_vaddr: u64,
    pub rodata_vaddr: u64,
    pub data_vaddr: u64,
    pub tls_vaddr: Option<u64>,
    /// Link-time st_value for every defined symbol (vaddr for non-TLS, TLS
    /// block offset for TLS symbols).
    pub symbol_values: HashMap<String, u64>,
    pub reloc_count: usize,
    pub plt_reloc_count: usize,
    pub init_array_vaddr: Option<u64>,
}

const PH_LEN: usize = 56;

fn align_up(v: u64, a: u64) -> u64 {
    (v + a - 1) & !(a - 1)
}

fn gnu_hash(name: &[u8]) -> u32 {
    let mut h: u32 = 5381;
    for &c in name {
        h = h.wrapping_mul(33).wrapping_add(c as u32);
    }
    h
}

struct Offsets {
    tls_off: u64,
    init_off: u64,
    dynstr_off: u64,
    dynstr_len: u64,
    dynsym_off: u64,
    sysv_off: u64,
    sysv_len: u64,
    gnu_off: u64,
    gnu_len: u64,
    rela_off: u64,
    rela_len: u64,
    plt_off: u64,
    plt_len: u64,
    relr_off: u64,
    relr_len: u64,
    dyn_off: u64,
    dyn_len: u64,
    total: u64,
}

pub fn build_fixture(spec: &FixtureSpec) -> Result<FixtureLayout, String> {
    let exec = spec.exec_vaddr.is_some();
    let base_vaddr = spec.exec_vaddr.unwrap_or(0);
    if base_vaddr % 4096 != 0 {
        return Err("exec_vaddr must be page aligned".into());
    }
    let phnum = 3 + 1 + if spec.tls.is_some() { 1 } else { 0 }
        + if spec.relro.is_some() { 1 } else { 0 };
    let phdr_len = (64 + phnum * PH_LEN) as u64;

    // Symbol ordering: index 0 null; then all defined symbols; then undefined.
    let mut defined: Vec<&Symbol> = Vec::new();
    let mut undefined: Vec<&Symbol> = Vec::new();
    for s in &spec.symbols {
        match s.place {
            SymPlace::Undefined => undefined.push(s),
            _ => defined.push(s),
        }
    }
    let ordered: Vec<&Symbol> = defined.iter().chain(undefined.iter()).copied().collect();
    let mut sym_index: HashMap<&str, u32> = HashMap::new();
    for (i, s) in ordered.iter().enumerate() {
        if sym_index.insert(s.name.as_str(), (i + 1) as u32).is_some() {
            return Err(format!("duplicate symbol '{}'", s.name));
        }
    }
    let total_syms = ordered.len() + 1;
    let n_defined = defined.len();

    // dynstr
    let mut dynstr = vec![0u8];
    let mut str_off: HashMap<String, u32> = HashMap::new();
    let add_str = |s: &str, buf: &mut Vec<u8>| -> u32 {
        let off = buf.len() as u32;
        buf.extend_from_slice(s.as_bytes());
        buf.push(0);
        off
    };
    let mut needed_offs = Vec::new();
    for n in &spec.needed {
        needed_offs.push(add_str(n, &mut dynstr));
    }
    let soname_off = spec.soname.as_ref().map(|s| add_str(s, &mut dynstr));
    for s in &ordered {
        let o = add_str(&s.name, &mut dynstr);
        str_off.insert(s.name.clone(), o);
    }
    let dynstr_len = dynstr.len() as u64;

    let dynsym_len = (total_syms as u64) * 24;
    let sysv_len = if spec.hash_mode == HashMode::GnuOnly {
        0
    } else {
        8 + 4 + (total_syms as u64) * 4
    };
    let gnu_len = if spec.hash_mode == HashMode::SysV {
        0
    } else {
        16 + 8 + 4 + (n_defined as u64) * 4
    };

    let init_count = spec.init_symbols.len() as u64;
    let rela_count = (spec.relocs.len() as u64) + init_count;
    let plt_count = spec.plt_relocs.len() as u64;
    let relr_count = (spec.relr_slots.len() as u64) + 2 * (spec.relr_bitmap_groups.len() as u64);

    // Dynamic entry count.
    let mut dyn_entries: u64 = 1; // DT_NULL
    dyn_entries += spec.needed.len() as u64;
    if spec.soname.is_some() {
        dyn_entries += 1;
    }
    dyn_entries += 4; // STRTAB, STRSZ, SYMTAB, SYMENT
    if sysv_len > 0 {
        dyn_entries += 1;
    }
    if gnu_len > 0 {
        dyn_entries += 1;
    }
    if rela_count > 0 {
        dyn_entries += 3;
    }
    if plt_count > 0 {
        dyn_entries += 3;
    }
    if relr_count > 0 {
        dyn_entries += 3;
    }
    if init_count > 0 {
        dyn_entries += 2;
    }
    if spec.dt_init.is_some() {
        dyn_entries += 1;
    }
    let dyn_len = dyn_entries * 16;

    // Section offsets within the data segment.
    let mut cur = align_up(spec.data.len() as u64, 8);
    let tls_off = cur;
    let tls_image_len = spec.tls.as_ref().map(|t| t.image.len() as u64).unwrap_or(0);
    cur = align_up(cur + tls_image_len, 8);
    let init_off = cur;
    cur = align_up(cur + init_count * 8, 8);
    let dynstr_off = cur;
    cur = align_up(cur + dynstr_len, 8);
    let dynsym_off = cur;
    cur = align_up(cur + dynsym_len, 8);
    let sysv_off = cur;
    cur = align_up(cur + sysv_len, 8);
    let gnu_off = cur;
    cur = align_up(cur + gnu_len, 8);
    let rela_off = cur;
    cur = align_up(cur + rela_count * 24, 8);
    let plt_off = cur;
    cur = align_up(cur + plt_count * 24, 8);
    let relr_off = cur;
    cur = align_up(cur + relr_count * 8, 8);
    let dyn_off = cur;
    cur = align_up(cur + dyn_len, 8);
    let total_data = cur.max(1);

    let offsets = Offsets {
        tls_off,
        init_off,
        dynstr_off,
        dynstr_len,
        dynsym_off,
        sysv_off,
        sysv_len,
        gnu_off,
        gnu_len,
        rela_off,
        rela_len: rela_count * 24,
        plt_off,
        plt_len: plt_count * 24,
        relr_off,
        relr_len: relr_count * 8,
        dyn_off,
        dyn_len,
        total: total_data,
    };

    // Virtual addresses.
    let text_vaddr = base_vaddr + phdr_len;
    let text_filesz = phdr_len + spec.text.len() as u64;
    let rodata_vaddr = align_up(base_vaddr + text_filesz, 4096);
    let rodata_len = spec.rodata.len() as u64;
    let data_vaddr = align_up(rodata_vaddr + rodata_len, 4096);
    let tls_vaddr = spec.tls.as_ref().map(|_| data_vaddr + offsets.tls_off);

    // Symbol values.
    let mut symbol_values = HashMap::new();
    for s in &ordered {
        let value = match s.place {
            SymPlace::Text(o) => text_vaddr + o,
            SymPlace::Rodata(o) => rodata_vaddr + o,
            SymPlace::Data(o) => data_vaddr + o,
            SymPlace::Tls(o) => o,
            SymPlace::Undefined => 0,
        };
        symbol_values.insert(s.name.clone(), value);
    }

    // ---- data buffer ----
    let mut data = vec![0u8; offsets.total as usize];
    data[..spec.data.len()].copy_from_slice(&spec.data);
    if let Some(t) = &spec.tls {
        let o = offsets.tls_off as usize;
        data[o..o + t.image.len()].copy_from_slice(&t.image);
    }
    // dynstr
    {
        let o = offsets.dynstr_off as usize;
        data[o..o + dynstr.len()].copy_from_slice(&dynstr);
    }
    // dynsym
    {
        let o = offsets.dynsym_off as usize;
        for (i, s) in ordered.iter().enumerate() {
            let e = o + (i + 1) * 24;
            let name_off = *str_off.get(&s.name).unwrap();
            data[e..e + 4].copy_from_slice(&name_off.to_le_bytes());
            let bind: u8 = if s.weak { 2 } else { 1 };
            data[e + 4] = (bind << 4) | (s.st_type & 0xf);
            // st_shndx
            let shndx: u16 = match s.place {
                SymPlace::Undefined => 0,
                SymPlace::Tls(_) => 2,
                _ => 1,
            };
            data[e + 6..e + 8].copy_from_slice(&shndx.to_le_bytes());
            let value = symbol_values[&s.name];
            data[e + 8..e + 16].copy_from_slice(&value.to_le_bytes());
            data[e + 16..e + 24].copy_from_slice(&s.size.to_le_bytes());
        }
    }
    // SysV hash
    if offsets.sysv_len > 0 {
        let o = offsets.sysv_off as usize;
        let nbucket: u32 = 1;
        let nchain = total_syms as u32;
        data[o..o + 4].copy_from_slice(&nbucket.to_le_bytes());
        data[o + 4..o + 8].copy_from_slice(&nchain.to_le_bytes());
        let buckets = o + 8;
        let chains = buckets + 4;
        if n_defined > 0 {
            data[buckets..buckets + 4].copy_from_slice(&1u32.to_le_bytes());
            for i in 0..n_defined {
                let idx = i + 1;
                let next: u32 = if i + 1 < n_defined { (idx + 1) as u32 } else { 0 };
                data[chains + idx * 4..chains + idx * 4 + 4]
                    .copy_from_slice(&next.to_le_bytes());
            }
        }
    }
    // GNU hash
    if offsets.gnu_len > 0 {
        let o = offsets.gnu_off as usize;
        let nbuckets: u32 = 1;
        let symoffset: u32 = 1;
        let bloom_size: u32 = 1;
        let bloom_shift: u32 = 6;
        data[o..o + 4].copy_from_slice(&nbuckets.to_le_bytes());
        data[o + 4..o + 8].copy_from_slice(&symoffset.to_le_bytes());
        data[o + 8..o + 12].copy_from_slice(&bloom_size.to_le_bytes());
        data[o + 12..o + 16].copy_from_slice(&bloom_shift.to_le_bytes());
        let bloom_word = o + 16;
        let buckets = bloom_word + 8;
        let chains = buckets + 4;
        let mut bloom: u64 = 0;
        for (i, s) in defined.iter().enumerate() {
            let h = gnu_hash(s.name.as_bytes());
            bloom |= 1u64 << (h % 64);
            bloom |= 1u64 << ((h >> bloom_shift) % 64);
            let ci = chains + i * 4;
            let mut ch = h & !1u32;
            if i + 1 == defined.len() {
                ch |= 1;
            }
            data[ci..ci + 4].copy_from_slice(&ch.to_le_bytes());
        }
        data[bloom_word..bloom_word + 8].copy_from_slice(&bloom.to_le_bytes());
        let bval: u32 = if defined.is_empty() { 0 } else { 1 };
        data[buckets..buckets + 4].copy_from_slice(&bval.to_le_bytes());
    }

    // Relocations (normal + init array RELATIVE relocs appended).
    let mut relocs = spec.relocs.clone();
    for (i, sym_name) in spec.init_symbols.iter().enumerate() {
        let val = *symbol_values
            .get(sym_name)
            .ok_or_else(|| format!("init symbol '{}' not found", sym_name))?;
        relocs.push(Reloc {
            place: RelocPlace::Data(offsets.init_off + (i as u64) * 8),
            r_type: R_AARCH64_RELATIVE,
            sym: None,
            addend: val as i64,
        });
    }
    let write_rela = |buf: &mut [u8], base: usize, relocs: &[Reloc]| -> Result<(), String> {
        for (i, r) in relocs.iter().enumerate() {
            let e = base + i * 24;
            let r_offset = match r.place {
                RelocPlace::Data(o) => data_vaddr + o,
                RelocPlace::Rodata(o) => rodata_vaddr + o,
                RelocPlace::Text(o) => text_vaddr + o,
            };
            let mut r_sym = match &r.sym {
                None => 0u32,
                Some(n) => *sym_index
                    .get(n.as_str())
                    .ok_or_else(|| format!("reloc symbol '{}' not found", n))?,
            };
            let mut addend = r.addend;
            if r.r_type == R_AARCH64_RELATIVE && r.sym.is_some() {
                // Convenience: RELATIVE with a named symbol uses its
                // link-time value as the addend.
                let n = r.sym.as_ref().unwrap();
                addend = *symbol_values
                    .get(n)
                    .ok_or_else(|| format!("relative reloc symbol '{}' not found", n))?
                    as i64;
                r_sym = 0;
            }
            let r_info = ((r_sym as u64) << 32) | (r.r_type as u64);
            buf[e..e + 8].copy_from_slice(&r_offset.to_le_bytes());
            buf[e + 8..e + 16].copy_from_slice(&r_info.to_le_bytes());
            buf[e + 16..e + 24].copy_from_slice(&(addend as u64).to_le_bytes());
        }
        Ok(())
    };
    write_rela(&mut data, offsets.rela_off as usize, &relocs)?;
    write_rela(&mut data, offsets.plt_off as usize, &spec.plt_relocs)?;

    // DT_RELR table.
    if offsets.relr_len > 0 {
        let o = offsets.relr_off as usize;
        let mut wi = 0usize;
        for slot in &spec.relr_slots {
            let word = data_vaddr + *slot; // aligned 8 -> low bit 0
            data[o + wi * 8..o + wi * 8 + 8].copy_from_slice(&word.to_le_bytes());
            wi += 1;
        }
        for (first, bitmap) in &spec.relr_bitmap_groups {
            let word = data_vaddr + *first;
            data[o + wi * 8..o + wi * 8 + 8].copy_from_slice(&word.to_le_bytes());
            wi += 1;
            let bm = (*bitmap << 1) | 1;
            data[o + wi * 8..o + wi * 8 + 8].copy_from_slice(&bm.to_le_bytes());
            wi += 1;
        }
        debug_assert_eq!(wi as u64, relr_count);
    }

    // dynamic table
    {
        let o = offsets.dyn_off as usize;
        let mut cur = o;
        let mut push = |tag: i64, val: u64| {
            data[cur..cur + 8].copy_from_slice(&tag.to_le_bytes());
            data[cur + 8..cur + 16].copy_from_slice(&val.to_le_bytes());
            cur += 16;
        };
        for off in &needed_offs {
            push(1, *off as u64);
        }
        if let Some(off) = soname_off {
            push(14, off as u64);
        }
        push(5, data_vaddr + offsets.dynstr_off); // DT_STRTAB
        push(10, offsets.dynstr_len); // DT_STRSZ
        push(6, data_vaddr + offsets.dynsym_off); // DT_SYMTAB
        push(11, 24); // DT_SYMENT
        if offsets.sysv_len > 0 {
            push(4, data_vaddr + offsets.sysv_off);
        }
        if offsets.gnu_len > 0 {
            push(0x6ffffef5, data_vaddr + offsets.gnu_off);
        }
        if offsets.rela_len > 0 {
            push(7, data_vaddr + offsets.rela_off);
            push(8, offsets.rela_len);
            push(9, 24);
        }
        if offsets.plt_len > 0 {
            push(23, data_vaddr + offsets.plt_off);
            push(2, offsets.plt_len);
            push(20, 7);
        }
        if offsets.relr_len > 0 {
            push(36, data_vaddr + offsets.relr_off);
            push(35, offsets.relr_len);
            push(37, 8);
        }
        if init_count > 0 {
            push(25, data_vaddr + offsets.init_off);
            push(27, init_count * 8);
        }
        if let Some(name) = &spec.dt_init {
            let v = *symbol_values
                .get(name)
                .ok_or_else(|| format!("dt_init symbol '{}' not found", name))?;
            push(12, v);
        }
        push(0, 0);
        debug_assert_eq!(cur - o, offsets.dyn_len as usize);
    }

    // ---- file assembly ----
    let data_file_off = (data_vaddr - base_vaddr) as usize;
    let rodata_file_off = (rodata_vaddr - base_vaddr) as usize;
    let text_file_off = phdr_len as usize;
    let total_file = data_file_off + data.len();
    let mut file = vec![0u8; total_file];
    // copy data first (covers any overlap with rodata/text pages? offsets are
    // page separated so no overlap)
    file[data_file_off..data_file_off + data.len()].copy_from_slice(&data);
    if !spec.rodata.is_empty() {
        file[rodata_file_off..rodata_file_off + spec.rodata.len()]
            .copy_from_slice(&spec.rodata);
    }
    if !spec.text.is_empty() {
        file[text_file_off..text_file_off + spec.text.len()].copy_from_slice(&spec.text);
    }

    // ELF header
    file[0..4].copy_from_slice(b"\x7fELF");
    file[4] = 2; // ELFCLASS64
    file[5] = 1; // LSB
    file[6] = 1; // version
    file[16..18].copy_from_slice(&(if exec { 2u16 } else { 3u16 }).to_le_bytes());
    file[18..20].copy_from_slice(&183u16.to_le_bytes());
    file[20..24].copy_from_slice(&1u32.to_le_bytes());
    file[32..40].copy_from_slice(&64u64.to_le_bytes()); // e_phoff
    file[52..54].copy_from_slice(&64u16.to_le_bytes());
    file[54..56].copy_from_slice(&56u16.to_le_bytes());
    file[56..58].copy_from_slice(&(phnum as u16).to_le_bytes());

    let mut ph = |idx: usize, p_type: u32, flags: u32, off: u64, vaddr: u64, filesz: u64, memsz: u64, align: u64| {
        let o = 64 + idx * PH_LEN;
        file[o..o + 4].copy_from_slice(&p_type.to_le_bytes());
        file[o + 4..o + 8].copy_from_slice(&flags.to_le_bytes());
        file[o + 8..o + 16].copy_from_slice(&off.to_le_bytes());
        file[o + 16..o + 24].copy_from_slice(&vaddr.to_le_bytes());
        file[o + 24..o + 32].copy_from_slice(&vaddr.to_le_bytes());
        file[o + 32..o + 40].copy_from_slice(&filesz.to_le_bytes());
        file[o + 40..o + 48].copy_from_slice(&memsz.to_le_bytes());
        file[o + 48..o + 56].copy_from_slice(&align.to_le_bytes());
    };
    let mut pi = 0usize;
    // text segment (headers + text)
    ph(
        pi,
        1,
        4 | 1,
        0,
        base_vaddr,
        phdr_len + spec.text.len() as u64,
        phdr_len + spec.text.len() as u64,
        4096,
    );
    pi += 1;
    ph(
        pi,
        1,
        4,
        rodata_file_off as u64,
        rodata_vaddr,
        rodata_len,
        rodata_len,
        4096,
    );
    pi += 1;
    ph(
        pi,
        1,
        4 | 2,
        data_file_off as u64,
        data_vaddr,
        total_data,
        total_data,
        4096,
    );
    pi += 1;
    ph(
        pi,
        2,
        4 | 2,
        (data_file_off as u64) + offsets.dyn_off,
        data_vaddr + offsets.dyn_off,
        offsets.dyn_len,
        offsets.dyn_len,
        8,
    );
    pi += 1;
    if let Some(t) = &spec.tls {
        ph(
            pi,
            7,
            4,
            (data_file_off as u64) + offsets.tls_off,
            data_vaddr + offsets.tls_off,
            t.image.len() as u64,
            t.memsz,
            t.align.max(1),
        );
        pi += 1;
    }
    if let Some((ro, rlen)) = spec.relro {
        ph(
            pi,
            0x6474_e552,
            4,
            (data_file_off as u64) + ro,
            data_vaddr + ro,
            rlen,
            rlen,
            1,
        );
        pi += 1;
    }
    debug_assert_eq!(pi, phnum);

    Ok(FixtureLayout {
        bytes: file,
        text_vaddr,
        rodata_vaddr,
        data_vaddr,
        tls_vaddr,
        symbol_values,
        reloc_count: relocs.len(),
        plt_reloc_count: spec.plt_relocs.len(),
        init_array_vaddr: if init_count > 0 {
            Some(data_vaddr + offsets.init_off)
        } else {
            None
        },
    })
}

/// Convenience: copy of a symbol's link-time value.
pub fn sym(layout: &FixtureLayout, name: &str) -> u64 {
    *layout.symbol_values.get(name).unwrap_or(&0)
}
