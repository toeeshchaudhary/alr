//! From-scratch ELF64 AArch64 shared-object loader.
//!
//! Scope (documented in REPORT.md):
//! * PT_LOAD segments are mapped at their link-time addresses plus load bias,
//!   so guest virtual addresses are identical to host virtual addresses
//!   (identity mapping). ET_DYN gets a fresh bias from `mmap`; ET_EXEC is
//!   mapped at its fixed `p_vaddr` with `MAP_FIXED_NOREPLACE`.
//! * Relocations: R_AARCH64_NONE, ABS64, ABS32, GLOB_DAT, JUMP_SLOT,
//!   RELATIVE, TLS_DTPMOD64, TLS_DTPREL64, TLS_TPREL64, plus DT_RELR packed
//!   relative relocations. TLSDESC and IRELATIVE are rejected with a clear
//!   error.
//! * DT_NEEDED dependencies are located through the namespace search paths,
//!   `TACHYON_LIB_PATH`, the library's own directory and a small default
//!   search list, then loaded recursively.
//! * Undefined symbols resolve through the dependency graph; as a last resort
//!   a host `dlsym(RTLD_DEFAULT, ...)` lookup is attempted (for thunked bionic
//!   symbols). Weak undefined symbols resolve to 0.
//! * DT_INIT / DT_INIT_ARRAY are collected (and returned to the bridge, which
//!   runs them through the active `Executor`).
//! * Per-page protections are computed from the union of all overlapping
//!   PT_LOAD flags, and PT_GNU_RELRO pages lose write permission.

use crate::loader::{Loader, TlsInfo};
use crate::namespace::{self, Namespace};
use crate::sys::{
    self, map_anon, map_file_over, map_fixed_noreplace, protect, unmap, PAGE_SIZE, PROT_EXEC, PROT_NONE,
    PROT_READ, PROT_WRITE,
};
use std::collections::HashMap;
use std::ffi::{c_int, c_void};
use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicPtr, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::Mutex;

// ELF constants
const ET_EXEC: u16 = 2;
const ET_DYN: u16 = 3;
const EM_AARCH64: u16 = 183;

const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PT_TLS: u32 = 7;
const PT_GNU_RELRO: u32 = 0x6474_e552;

const PF_X: u32 = 0x1;
const PF_W: u32 = 0x2;
const PF_R: u32 = 0x4;

const DT_NULL: i64 = 0;
const DT_NEEDED: i64 = 1;
const DT_PLTRELSZ: i64 = 2;
const DT_HASH: i64 = 4;
const DT_STRTAB: i64 = 5;
const DT_SYMTAB: i64 = 6;
const DT_RELA: i64 = 7;
const DT_RELASZ: i64 = 8;
const DT_RELAENT: i64 = 9;
const DT_STRSZ: i64 = 10;
const DT_SYMENT: i64 = 11;
const DT_INIT: i64 = 12;
const DT_SONAME: i64 = 14;
const DT_JMPREL: i64 = 23;
const DT_INIT_ARRAY: i64 = 25;
const DT_INIT_ARRAYSZ: i64 = 27;
const DT_PLTREL: i64 = 20;
const DT_GNU_HASH: i64 = 0x6ffffef5;
const DT_RELRSZ: i64 = 35;
/// Android packed relocations (`--pack-dyn-relocs=android`, "APS2"): DT_ANDROID_REL[A][SZ].
const DT_ANDROID_REL: i64 = 0x6000_000f;
const DT_ANDROID_RELSZ: i64 = 0x6000_0010;
const DT_ANDROID_RELA: i64 = 0x6000_0011;
const DT_ANDROID_RELASZ: i64 = 0x6000_0012;
const DT_RELR: i64 = 36;
const DT_RELRENT: i64 = 37;

const DT_RELA_TAG: u64 = 7;

// AArch64 relocation types
const R_AARCH64_NONE: u32 = 0;
const R_AARCH64_ABS64: u32 = 257;
const R_AARCH64_ABS32: u32 = 258;
const R_AARCH64_GLOB_DAT: u32 = 1025;
const R_AARCH64_JUMP_SLOT: u32 = 1026;
const R_AARCH64_RELATIVE: u32 = 1027;
const R_AARCH64_TLS_DTPMOD64: u32 = 1028;
const R_AARCH64_TLS_DTPREL64: u32 = 1029;
const R_AARCH64_TLS_TPREL64: u32 = 1030;
const R_AARCH64_TLSDESC: u32 = 1031;
const R_AARCH64_IRELATIVE: u32 = 1032;

const STB_LOCAL: u8 = 0;
const STB_WEAK: u8 = 2;
const STT_TLS: u8 = 6;

const SHN_UNDEF: u16 = 0;

#[derive(Clone, Debug)]
pub struct Phdr {
    pub p_type: u32,
    pub p_flags: u32,
    pub p_offset: u64,
    pub p_vaddr: u64,
    pub p_filesz: u64,
    pub p_memsz: u64,
    pub p_align: u64,
}

#[derive(Clone, Copy, Debug)]
struct Segment {
    start: u64,
    end: u64,
    flags: u32,
}

#[derive(Clone, Debug)]
struct Export {
    /// Absolute guest address for non-TLS symbols.
    addr: u64,
    is_tls: bool,
    /// Owning module TLS id (0 if the module has no TLS).
    modid: u64,
    /// TP-relative offset for TLS symbols.
    tp_offset: u64,
    /// Module-relative offset for TLS symbols (st_value).
    module_offset: u64,
}

#[derive(Clone, Debug)]
struct LibSnap {
    path: String,
    load_bias: u64,
    segments: Vec<Segment>,
    dynsym_addr: u64,
    dynstr_addr: u64,
    strsz: u64,
    sym_count: usize,
    tls: Option<TlsInfo>,
    needed_handles: Vec<usize>,
}

/// A guest (AArch64) module as reported to `dl_iterate_phdr`.
#[derive(Clone, Debug)]
pub struct GuestModule {
    pub base: u64,
    pub path: String,
    pub phdr: u64,
    pub phnum: u16,
}

static MODULES: Mutex<Vec<GuestModule>> = Mutex::new(Vec::new());

/// All guest libraries loaded so far (for `dl_iterate_phdr`).
pub fn guest_modules() -> Vec<GuestModule> {
    MODULES.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

impl LibSnap {
    fn contains(&self, addr: u64, len: u64) -> bool {
        let Some(end) = addr.checked_add(len) else {
            return false;
        };
        self.segments
            .iter()
            .any(|s| addr >= s.start && end <= s.end)
    }

    fn check(&self, addr: u64, len: u64) -> Result<(), String> {
        if self.contains(addr, len) {
            Ok(())
        } else {
            Err(format!(
                "{}: address {:#x}+{:#x} is outside mapped segments",
                self.path, addr, len
            ))
        }
    }
}

struct ElfLibrary {
    snap: LibSnap,
    exports: HashMap<String, Export>,
    init_funcs: Vec<u64>,
    map_addr: *mut u8,
    map_len: usize,
    missing_needed: Vec<String>,
}

// The mapping address is owned by this library and only unmapped on unload.
unsafe impl Send for ElfLibrary {}

struct ElfLoaderState {
    libs: HashMap<usize, Box<ElfLibrary>>,
    by_path: HashMap<String, usize>,
    by_soname: HashMap<String, usize>,
    next_modid: u64,
    next_tp_offset: u64,
    host_fallback: bool,
}

impl ElfLoaderState {
    fn new() -> Self {
        ElfLoaderState {
            libs: HashMap::new(),
            by_path: HashMap::new(),
            by_soname: HashMap::new(),
            next_modid: 1,
            next_tp_offset: 0,
            host_fallback: true,
        }
    }
}

/// Default loader: parses and maps AArch64 ELF64 shared objects itself.
pub struct ElfLoader {
    inner: Mutex<ElfLoaderState>,
    ranges: RangeTable,
}

/// Address ranges of loaded segments, readable without a lock: `contains_address` runs on every
/// guest -> host transition and inside signal handlers, where the interrupted code may hold
/// `inner`. Writers hold `inner`. A free slot has `end == 0`; slots are reused after unload.
struct RangeTable {
    slots: Box<[(AtomicU64, AtomicU64)]>,
    used: AtomicUsize,
    /// One byte per 4 KiB page, in lazily allocated leaves of 4 GiB: PAGE_NONE, PAGE_GUEST, or
    /// PAGE_MIXED where a segment ends inside the page and `slots` decide.
    pages: Box<[AtomicPtr<AtomicU8>]>,
}

const PAGE_NONE: u8 = 0;
const PAGE_GUEST: u8 = 1;
const PAGE_MIXED: u8 = 2;
const LEAF_PAGES: usize = 1 << 20;

impl RangeTable {
    const SLOTS: usize = 8192;

    fn new() -> Self {
        RangeTable {
            slots: (0..Self::SLOTS).map(|_| (AtomicU64::new(0), AtomicU64::new(0))).collect(),
            used: AtomicUsize::new(0),
            pages: (0..1 << 15).map(|_| AtomicPtr::new(std::ptr::null_mut())).collect(),
        }
    }

    /// The state byte for the page of `addr`; None outside user space or in an untouched leaf.
    fn page(&self, addr: u64) -> Option<&AtomicU8> {
        let leaf = self.pages.get((addr >> 32) as usize)?.load(Ordering::Acquire);
        // SAFETY: a non-null leaf has LEAF_PAGES bytes and lives as long as the table.
        (!leaf.is_null()).then(|| unsafe { &*leaf.add((addr >> 12) as usize & (LEAF_PAGES - 1)) })
    }

    /// Set the state of every page `[start, end)` touches. Writers are serialised by the caller.
    fn mark(&self, start: u64, end: u64, whole: u8) {
        let mut p = start & !0xFFF;
        while p < end {
            if let Some(l) = self.pages.get((p >> 32) as usize) {
                if l.load(Ordering::Relaxed).is_null() {
                    let leaf = Box::leak(vec![0u8; LEAF_PAGES].into_boxed_slice());
                    l.store(leaf.as_mut_ptr() as *mut AtomicU8, Ordering::Release);
                }
            }
            if let Some(b) = self.page(p) {
                let inside = p >= start && p + 0x1000 <= end;
                // A partly covered page may be shared with another segment, so it stays mixed.
                b.store(if inside { whole } else { PAGE_MIXED }, Ordering::Release);
            }
            p += 0x1000;
        }
    }

    fn add(&self, start: u64, end: u64) -> Result<(), String> {
        let used = self.used.load(Ordering::Relaxed);
        let i = (0..used).find(|&i| self.slots[i].1.load(Ordering::Relaxed) == 0).unwrap_or(used);
        let Some(slot) = self.slots.get(i) else {
            return Err("too many loaded segments".to_string());
        };
        slot.0.store(start, Ordering::Relaxed);
        slot.1.store(end, Ordering::Release);
        if i == used {
            self.used.store(used + 1, Ordering::Release);
        }
        self.mark(start, end, PAGE_GUEST);
        Ok(())
    }

    fn remove(&self, start: u64, end: u64) {
        for s in &self.slots[..self.used.load(Ordering::Relaxed)] {
            if s.0.load(Ordering::Relaxed) == start && s.1.load(Ordering::Relaxed) == end {
                self.mark(start, end, PAGE_NONE);
                s.1.store(0, Ordering::Release);
                return;
            }
        }
    }

    fn contains(&self, addr: u64) -> bool {
        match self.page(addr).map_or(PAGE_NONE, |b| b.load(Ordering::Acquire)) {
            PAGE_NONE => return false,
            PAGE_GUEST => return true,
            _ => {}
        }
        self.slots[..self.used.load(Ordering::Acquire)]
            .iter()
            .any(|s| addr < s.1.load(Ordering::Acquire) && addr >= s.0.load(Ordering::Relaxed))
    }
}

impl Drop for RangeTable {
    fn drop(&mut self) {
        for l in self.pages.iter_mut().map(|l| *l.get_mut()).filter(|l| !l.is_null()) {
            // SAFETY: leaked in `mark` as a boxed slice of LEAF_PAGES bytes.
            drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(l as *mut u8, LEAF_PAGES)) });
        }
    }
}

#[cfg(test)]
mod range_tests {
    use super::RangeTable;

    #[test]
    fn pages_agree_with_segments() {
        let t = RangeTable::new();
        let base = 0x7f42_ffff_e000; // crosses a leaf boundary
        t.add(base, base + 0x3000).unwrap();
        t.add(base + 0x3800, base + 0x5000).unwrap(); // starts inside a page
        t.add(base + 0x3000, base + 0x3400).unwrap(); // shares that page
        let expect = |list: &[(u64, bool)]| {
            for &(o, want) in list {
                assert_eq!(t.contains(base.wrapping_add(o)), want, "offset {o:#x}");
            }
        };
        expect(&[(u64::MAX, false), (0, true), (0x2fff, true), (0x3000, true), (0x33ff, true)]);
        expect(&[(0x3400, false), (0x37ff, false), (0x3800, true), (0x4fff, true), (0x5000, false)]);
        t.remove(base + 0x3000, base + 0x3400);
        expect(&[(0x3000, false), (0x3800, true), (0x2fff, true)]);
        t.remove(base, base + 0x3000);
        expect(&[(0, false), (0x2000, false), (0x4000, true)]);
        assert!(!t.contains(0) && !t.contains(u64::MAX));
    }
}

impl Default for ElfLoader {
    fn default() -> Self {
        Self::new()
    }
}

impl ElfLoader {
    pub fn new() -> Self {
        ElfLoader {
            inner: Mutex::new(ElfLoaderState::new()),
            ranges: RangeTable::new(),
        }
    }

    /// Disable or enable the host `dlsym(RTLD_DEFAULT)` fallback for
    /// unresolved symbols.
    pub fn set_host_fallback(&self, enabled: bool) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.host_fallback = enabled;
    }

    /// Number of libraries currently loaded by this loader.
    pub fn loaded_count(&self) -> usize {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.libs.len()
    }
}

// ---------------------------------------------------------------------------
// Raw memory helpers
// ---------------------------------------------------------------------------

unsafe fn read_u32_raw(addr: u64) -> u32 {
    std::ptr::read_unaligned(addr as *const u32)
}
unsafe fn read_u64_raw(addr: u64) -> u64 {
    std::ptr::read_unaligned(addr as *const u64)
}
unsafe fn write_u32_raw(addr: u64, v: u32) {
    std::ptr::write_unaligned(addr as *mut u32, v)
}
unsafe fn write_u64_raw(addr: u64, v: u64) {
    std::ptr::write_unaligned(addr as *mut u64, v)
}
unsafe fn read_u8_raw(addr: u64) -> u8 {
    *(addr as *const u8)
}

fn align_down(v: u64, a: u64) -> u64 {
    v & !(a - 1)
}
fn align_up(v: u64, a: u64) -> u64 {
    let a = if a == 0 { 1 } else { a };
    (v + a - 1) & !(a - 1)
}

// ---------------------------------------------------------------------------
// File parsing
// ---------------------------------------------------------------------------

fn rd_u16(data: &[u8], off: usize) -> Option<u16> {
    let b = data.get(off..off + 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}
fn rd_u32(data: &[u8], off: usize) -> Option<u32> {
    let b = data.get(off..off + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}
fn rd_u64(data: &[u8], off: usize) -> Option<u64> {
    let b = data.get(off..off + 8)?;
    let mut a = [0u8; 8];
    a.copy_from_slice(b);
    Some(u64::from_le_bytes(a))
}

struct ParsedElf<'a> {
    e_type: u16,
    phoff: u64,
    phnum: u16,
    loads: Vec<Phdr>,
    dynamic: Option<Phdr>,
    tls: Option<Phdr>,
    relro: Option<Phdr>,
    file: &'a [u8],
}

fn parse_phdr(data: &[u8], off: usize) -> Result<Phdr, String> {
    let p_type = rd_u32(data, off).ok_or("truncated program header")?;
    let p_flags = rd_u32(data, off + 4).ok_or("truncated program header")?;
    let p_offset = rd_u64(data, off + 8).ok_or("truncated program header")?;
    let p_vaddr = rd_u64(data, off + 16).ok_or("truncated program header")?;
    let _p_paddr = rd_u64(data, off + 24).ok_or("truncated program header")?;
    let p_filesz = rd_u64(data, off + 32).ok_or("truncated program header")?;
    let p_memsz = rd_u64(data, off + 40).ok_or("truncated program header")?;
    let p_align = rd_u64(data, off + 48).ok_or("truncated program header")?;
    Ok(Phdr {
        p_type,
        p_flags,
        p_offset,
        p_vaddr,
        p_filesz,
        p_memsz,
        p_align,
    })
}

fn parse_elf(file: &[u8]) -> Result<ParsedElf<'_>, String> {
    if file.len() < 64 {
        return Err("ELF too small".to_string());
    }
    if &file[0..4] != b"\x7fELF" {
        return Err("not an ELF file (bad magic)".to_string());
    }
    if file[4] != 2 {
        return Err(format!("not ELF64 (EI_CLASS={})", file[4]));
    }
    if file[5] != 1 {
        return Err(format!("not little-endian (EI_DATA={})", file[5]));
    }
    if file[6] != 1 {
        return Err(format!("bad ELF version ({})", file[6]));
    }
    let e_type = rd_u16(file, 16).ok_or("truncated ELF header")?;
    if e_type != ET_DYN && e_type != ET_EXEC {
        return Err(format!(
            "unsupported ELF type {} (only ET_EXEC/ET_DYN)",
            e_type
        ));
    }
    let e_machine = rd_u16(file, 18).ok_or("truncated ELF header")?;
    if e_machine != EM_AARCH64 {
        return Err(format!(
            "unsupported ELF machine {} (expected EM_AARCH64={})",
            e_machine, EM_AARCH64
        ));
    }
    let e_phoff = rd_u64(file, 32).ok_or("truncated ELF header")?;
    let e_phentsize = rd_u16(file, 54).ok_or("truncated ELF header")?;
    let e_phnum = rd_u16(file, 56).ok_or("truncated ELF header")?;
    if e_phentsize != 56 {
        return Err(format!("unexpected e_phentsize {}", e_phentsize));
    }
    if e_phnum == 0 {
        return Err("ELF has no program headers".to_string());
    }
    let phoff = usize::try_from(e_phoff).map_err(|_| "e_phoff too large")?;
    let total = (e_phnum as usize)
        .checked_mul(56)
        .ok_or("program header table overflow")?;
    let end = phoff.checked_add(total).ok_or("program header overflow")?;
    if end > file.len() {
        return Err("program header table extends past end of file".to_string());
    }

    let mut loads = Vec::new();
    let mut dynamic = None;
    let mut tls = None;
    let mut relro = None;
    for i in 0..e_phnum as usize {
        let ph = parse_phdr(file, phoff + i * 56)?;
        match ph.p_type {
            PT_LOAD => {
                if ph.p_filesz > ph.p_memsz {
                    return Err(format!(
                        "PT_LOAD {} has p_filesz ({:#x}) > p_memsz ({:#x})",
                        i, ph.p_filesz, ph.p_memsz
                    ));
                }
                let fend = ph
                    .p_offset
                    .checked_add(ph.p_filesz)
                    .ok_or("PT_LOAD file range overflow")?;
                if fend > file.len() as u64 {
                    return Err(format!(
                        "PT_LOAD {} file range ({:#x}..{:#x}) past EOF ({:#x})",
                        i,
                        ph.p_offset,
                        fend,
                        file.len()
                    ));
                }
                loads.push(ph);
            }
            PT_DYNAMIC => dynamic = Some(ph),
            PT_TLS => tls = Some(ph),
            PT_GNU_RELRO => relro = Some(ph),
            _ => {}
        }
    }
    if loads.is_empty() {
        return Err("ELF has no PT_LOAD segments".to_string());
    }
    Ok(ParsedElf {
        phoff: e_phoff,
        phnum: e_phnum,
        e_type,
        loads,
        dynamic,
        tls,
        relro,
        file,
    })
}

struct Mapping {
    load_bias: u64,
    map_addr: *mut u8,
    map_len: usize,
    segments: Vec<Segment>,
}

/// Place the library in memory. Like Android's linker this maps the file, not a copy of it: a guest
/// may give pages back (`MADV_DONTNEED`) and expects the file's content in them afterwards, as
/// packers do with the code they protect.
fn map_elf(parsed: &ParsedElf<'_>, file: &fs::File) -> Result<Mapping, String> {
    let mut min_page = u64::MAX;
    let mut max_end = 0u64;
    for l in &parsed.loads {
        if l.p_memsz == 0 {
            continue;
        }
        let start = align_down(l.p_vaddr, PAGE_SIZE);
        let end = align_up(
            l.p_vaddr
                .checked_add(l.p_memsz)
                .ok_or("PT_LOAD vaddr overflow")?,
            PAGE_SIZE,
        );
        if start < min_page {
            min_page = start;
        }
        if end > max_end {
            max_end = end;
        }
    }
    if min_page == u64::MAX || max_end <= min_page {
        return Err("no non-empty PT_LOAD segments".to_string());
    }
    let span = max_end - min_page;
    let span_usize = usize::try_from(span).map_err(|_| "mapping too large")?;

    let prot = PROT_READ | PROT_WRITE;
    let mapped = match parsed.e_type {
        ET_DYN => map_anon(span_usize, prot)?,
        ET_EXEC => map_fixed_noreplace(min_page, span_usize, prot)?,
        _ => unreachable!(),
    };
    let map_addr = mapped;
    let map_len = span_usize;
    let load_bias = (map_addr as u64).wrapping_sub(min_page);

    // Whole pages come from the file, unless another segment shares the page or the file's offset does
    // not match the address. The rest is copied; then the bss tail is zeroed.
    let pages_of = |l: &Phdr| (align_down(l.p_vaddr, PAGE_SIZE), align_up(l.p_vaddr + l.p_memsz, PAGE_SIZE));
    let shared = |l: &Phdr, page: u64| {
        parsed.loads.iter().any(|o| {
            let (lo, hi) = pages_of(o);
            !std::ptr::eq(o, l) && o.p_memsz != 0 && lo <= page && page < hi
        })
    };
    for l in &parsed.loads {
        if l.p_memsz == 0 {
            continue;
        }
        let dest = load_bias + l.p_vaddr;
        let fstart = l.p_offset as usize;
        let flen = l.p_filesz as usize;
        unsafe {
            // [lo, hi): what the file is mapped for, as addresses in the library.
            let file_end = l.p_vaddr + l.p_filesz;
            let (mut lo, mut hi) = (align_down(l.p_vaddr, PAGE_SIZE), align_up(file_end, PAGE_SIZE));
            if shared(l, lo) {
                lo += PAGE_SIZE;
            }
            if hi > lo && shared(l, hi - PAGE_SIZE) {
                hi -= PAGE_SIZE;
            }
            let mapped = flen > 0
                && hi > lo
                && l.p_offset % PAGE_SIZE == l.p_vaddr % PAGE_SIZE
                && map_file_over(load_bias + lo, (hi - lo) as usize, file, l.p_offset + lo - l.p_vaddr, l.p_flags & PF_X != 0);
            // Copy the parts before and after the mapping, or everything.
            let (head, tail) = if mapped {
                (lo.saturating_sub(l.p_vaddr) as usize, file_end.saturating_sub(hi) as usize)
            } else {
                (flen, 0)
            };
            for (from, n) in [(0, head), (flen - tail, tail)] {
                let at = parsed.file.as_ptr().add(fstart + from);
                std::ptr::copy_nonoverlapping(at, (dest as *mut u8).add(from), n);
            }
            let bss = (l.p_memsz - l.p_filesz) as usize;
            if bss > 0 {
                std::ptr::write_bytes((dest + l.p_filesz) as *mut u8, 0, bss);
            }
        }
    }

    let mut segments = Vec::with_capacity(parsed.loads.len());
    for l in &parsed.loads {
        if l.p_memsz == 0 {
            continue;
        }
        let start = load_bias + l.p_vaddr;
        let end = start
            .checked_add(l.p_memsz)
            .ok_or("segment range overflow")?;
        segments.push(Segment {
            start,
            end,
            flags: l.p_flags,
        });
    }

    Ok(Mapping {
        load_bias,
        map_addr,
        map_len,
        segments,
    })
}

// ---------------------------------------------------------------------------
// Dynamic section
// ---------------------------------------------------------------------------

#[derive(Default, Debug)]
struct DynInfo {
    strtab: u64,
    strsz: u64,
    symtab: u64,
    syment: u64,
    hash: u64,
    gnu_hash: u64,
    rela: u64,
    relasz: u64,
    relaent: u64,
    jmprel: u64,
    pltrelsz: u64,
    pltrel: u64,
    relrsz: u64,
    relr: u64,
    relrent: u64,
    /// Packed table address, size, and whether entries carry addends (ANDROID_RELA).
    android_rel: u64,
    android_relsz: u64,
    android_rela: bool,
    init: u64,
    init_array: u64,
    init_arraysz: u64,
    needed_offsets: Vec<u64>,
    soname_off: Option<u64>,
}

fn parse_dynamic(snap: &LibSnap, dynamic: &Phdr) -> Result<DynInfo, String> {
    let mut info = DynInfo::default();
    let addr = snap.load_bias + dynamic.p_vaddr;
    let size = dynamic.p_filesz;
    snap.check(addr, size)?;
    let mut off = 0u64;
    while off + 16 <= size {
        let tag = unsafe { read_u64_raw(addr + off) } as i64;
        let val = unsafe { read_u64_raw(addr + off + 8) };
        off += 16;
        if tag == DT_NULL {
            break;
        }
        match tag {
            DT_NEEDED => info.needed_offsets.push(val),
            DT_PLTRELSZ => info.pltrelsz = val,
            DT_HASH => info.hash = val,
            DT_STRTAB => info.strtab = val,
            DT_SYMTAB => info.symtab = val,
            DT_RELA => info.rela = val,
            DT_RELASZ => info.relasz = val,
            DT_RELAENT => info.relaent = val,
            DT_STRSZ => info.strsz = val,
            DT_SYMENT => info.syment = val,
            DT_INIT => info.init = val,
            DT_SONAME => info.soname_off = Some(val),
            DT_JMPREL => info.jmprel = val,
            DT_PLTREL => info.pltrel = val,
            DT_INIT_ARRAY => info.init_array = val,
            DT_INIT_ARRAYSZ => info.init_arraysz = val,
            DT_GNU_HASH => info.gnu_hash = val,
            DT_RELRSZ => info.relrsz = val,
            DT_RELR => info.relr = val,
            DT_RELRENT => info.relrent = val,
            DT_ANDROID_RELA => {
                info.android_rel = val;
                info.android_rela = true;
            }
            DT_ANDROID_REL => info.android_rel = val,
            DT_ANDROID_RELASZ | DT_ANDROID_RELSZ => info.android_relsz = val,
            _ => {}
        }
    }
    Ok(info)
}

fn validate_dyn(
    snap: &LibSnap,
    info: &DynInfo,
) -> Result<(u64, u64, u64), String> {
    // Returns (dynstr_addr, dynsym_addr, strsz)
    let dynstr_addr = if info.strtab != 0 && info.strsz != 0 {
        let a = snap.load_bias + info.strtab;
        snap.check(a, info.strsz)?;
        a
    } else {
        0
    };
    let dynsym_addr = if info.symtab != 0 {
        if info.syment != 0 && info.syment != 24 {
            return Err(format!("unexpected DT_SYMENT {}", info.syment));
        }
        let a = snap.load_bias + info.symtab;
        snap.check(a, 24)?;
        a
    } else {
        0
    };
    if info.symtab != 0 && (info.strtab == 0 || info.strsz == 0) {
        return Err("DT_SYMTAB present without DT_STRTAB/DT_STRSZ".to_string());
    }
    if info.rela != 0 && info.relasz != 0 {
        if info.relaent != 0 && info.relaent != 24 {
            return Err(format!("unexpected DT_RELAENT {}", info.relaent));
        }
        snap.check(snap.load_bias + info.rela, info.relasz)?;
    }
    if info.jmprel != 0 && info.pltrelsz != 0 {
        if info.pltrel != 0 && info.pltrel != DT_RELA_TAG {
            return Err(format!(
                "unsupported DT_PLTREL {} (only DT_RELA)",
                info.pltrel
            ));
        }
        snap.check(snap.load_bias + info.jmprel, info.pltrelsz)?;
    }
    if info.android_rel != 0 && info.android_relsz != 0 {
        snap.check(snap.load_bias + info.android_rel, info.android_relsz)?;
    }
    if info.relr != 0 && info.relrsz != 0 {
        if info.relrent != 0 && info.relrent != 8 {
            return Err(format!("unexpected DT_RELRENT {}", info.relrent));
        }
        snap.check(snap.load_bias + info.relr, info.relrsz)?;
    }
    if info.init_array != 0 && info.init_arraysz != 0 {
        if info.init_arraysz % 8 != 0 {
            return Err("DT_INIT_ARRAYSZ is not a multiple of 8".to_string());
        }
        snap.check(snap.load_bias + info.init_array, info.init_arraysz)?;
    }
    if info.hash != 0 {
        snap.check(snap.load_bias + info.hash, 8)?;
    }
    if info.gnu_hash != 0 {
        snap.check(snap.load_bias + info.gnu_hash, 16)?;
    }
    Ok((dynstr_addr, dynsym_addr, info.strsz))
}

fn read_c_str(
    snap: &LibSnap,
    str_base: u64,
    strsz: u64,
    off: u64,
) -> Result<String, String> {
    if off >= strsz {
        return Err(format!(
            "{}: string offset {:#x} out of range (strsz={:#x})",
            snap.path, off, strsz
        ));
    }
    let mut bytes = Vec::new();
    let mut pos = off;
    while pos < strsz {
        let b = unsafe { read_u8_raw(str_base + pos) };
        if b == 0 {
            return Ok(String::from_utf8_lossy(&bytes).into_owned());
        }
        bytes.push(b);
        pos += 1;
        if bytes.len() > 4096 {
            break;
        }
    }
    Err(format!(
        "{}: unterminated string at offset {:#x}",
        snap.path, off
    ))
}

fn count_symbols(snap: &LibSnap, info: &DynInfo) -> Result<usize, String> {
    if info.hash != 0 {
        let h = snap.load_bias + info.hash;
        snap.check(h, 8)?;
        let nchain = unsafe { read_u32_raw(h + 4) };
        return Ok(nchain as usize);
    }
    if info.gnu_hash != 0 {
        let h = snap.load_bias + info.gnu_hash;
        snap.check(h, 16)?;
        let nbuckets = unsafe { read_u32_raw(h) } as u64;
        let symoffset = unsafe { read_u32_raw(h + 4) } as u64;
        let bloom_size = unsafe { read_u32_raw(h + 8) } as u64;
        let buckets_addr = h + 16 + bloom_size * 8;
        let buckets_len = nbuckets * 4;
        snap.check(buckets_addr, buckets_len)?;
        let mut max_idx = 0u32;
        for i in 0..nbuckets {
            let v = unsafe { read_u32_raw(buckets_addr + i * 4) };
            if v > max_idx {
                max_idx = v;
            }
        }
        if max_idx == 0 {
            return Ok(symoffset as usize);
        }
        let chains_base = buckets_addr + buckets_len;
        let mut idx = max_idx as u64;
        if idx < symoffset {
            return Ok(symoffset as usize);
        }
        let mut guard = 0u64;
        loop {
            let chain_addr = chains_base + (idx - symoffset) * 4;
            snap.check(chain_addr, 4)?;
            let chain = unsafe { read_u32_raw(chain_addr) };
            if chain & 1 != 0 {
                break;
            }
            idx += 1;
            guard += 1;
            if guard > 1_000_000 {
                return Err("GNU hash chain too long".to_string());
            }
        }
        return Ok((idx + 1) as usize);
    }
    if info.strtab > info.symtab && info.symtab != 0 {
        let diff = info.strtab - info.symtab;
        if diff % 24 == 0 && diff / 24 < 1_000_000 {
            return Ok((diff / 24) as usize);
        }
    }
    Err("cannot determine dynamic symbol table size (no DT_HASH / DT_GNU_HASH)".to_string())
}

#[derive(Clone, Debug)]
struct Sym {
    name: String,
    bind: u8,
    typ: u8,
    shndx: u16,
    value: u64,
}

fn read_symbol(snap: &LibSnap, idx: u32) -> Result<Sym, String> {
    let idx = idx as u64;
    if idx > 0x1000_0000 {
        return Err(format!("symbol index {} too large", idx));
    }
    let addr = snap
        .dynsym_addr
        .checked_add(idx * 24)
        .ok_or("symbol address overflow")?;
    snap.check(addr, 24)?;
    let st_name = unsafe { read_u32_raw(addr) } as u64;
    let st_info = unsafe { read_u8_raw(addr + 4) };
    let _st_other = unsafe { read_u8_raw(addr + 5) };
    let st_shndx = unsafe { read_u32_raw(addr + 6) } as u16;
    let st_value = unsafe { read_u64_raw(addr + 8) };
    let name = if st_name == 0 {
        String::new()
    } else {
        read_c_str(snap, snap.dynstr_addr, snap.strsz, st_name)?
    };
    Ok(Sym {
        name,
        bind: st_info >> 4,
        typ: st_info & 0xf,
        shndx: st_shndx,
        value: st_value,
    })
}

fn build_exports(snap: &LibSnap) -> Result<HashMap<String, Export>, String> {
    let mut exports = HashMap::new();
    if snap.sym_count == 0 || snap.dynsym_addr == 0 {
        return Ok(exports);
    }
    for i in 1..snap.sym_count as u32 {
        let sym = match read_symbol(snap, i) {
            Ok(s) => s,
            Err(_) => continue,
        };
        if sym.shndx == SHN_UNDEF || sym.name.is_empty() || sym.bind == STB_LOCAL {
            continue;
        }
        let exp = if sym.typ == STT_TLS {
            let Some(tls) = &snap.tls else {
                return Err(format!(
                    "{}: TLS symbol '{}' but no PT_TLS segment",
                    snap.path, sym.name
                ));
            };
            Export {
                addr: 0,
                is_tls: true,
                modid: tls.modid,
                tp_offset: tls.tp_offset.wrapping_add(sym.value),
                module_offset: sym.value,
            }
        } else {
            Export {
                addr: snap.load_bias.wrapping_add(sym.value),
                is_tls: false,
                modid: snap.tls.as_ref().map(|t| t.modid).unwrap_or(0),
                tp_offset: 0,
                module_offset: 0,
            }
        };
        exports.entry(sym.name).or_insert(exp);
    }
    Ok(exports)
}

// ---------------------------------------------------------------------------
// Symbol resolution
// ---------------------------------------------------------------------------

enum Resolved {
    Addr(u64),
    Tls {
        modid: u64,
        tp_offset: u64,
        module_offset: u64,
    },
}

fn resolve_in_graph<'a>(
    inner: &'a ElfLoaderState,
    start_handle: usize,
    name: &str,
) -> Option<(&'a Export, usize)> {
    let mut queue = std::collections::VecDeque::new();
    let mut visited = std::collections::HashSet::new();
    queue.push_back(start_handle);
    while let Some(h) = queue.pop_front() {
        if !visited.insert(h) {
            continue;
        }
        let Some(lib) = inner.libs.get(&h) else {
            continue;
        };
        if let Some(e) = lib.exports.get(name) {
            return Some((e, h));
        }
        for &n in &lib.snap.needed_handles {
            if !visited.contains(&n) {
                queue.push_back(n);
            }
        }
    }
    None
}

fn canonical_key(path: &str) -> String {
    fs::canonicalize(path)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| path.to_string())
}

fn find_dependency(
    inner: &ElfLoaderState,
    requesting_path: &str,
    ns: *mut Namespace,
    name: &str,
) -> Option<String> {
    if name.contains('/') {
        if Path::new(name).is_file() {
            return Some(name.to_string());
        }
        return None;
    }
    let mut dirs: Vec<String> = Vec::new();
    if let Some(parent) = Path::new(requesting_path).parent() {
        let p = parent.to_string_lossy().into_owned();
        if !p.is_empty() {
            dirs.push(p);
        }
    }
    if !ns.is_null() {
        dirs.extend(namespace::search_paths(ns));
        dirs.extend(namespace::linked_search_paths(ns, name));
    }
    if let Ok(env_paths) = std::env::var("TACHYON_LIB_PATH") {
        dirs.extend(
            env_paths
                .split(':')
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string()),
        );
    }
    for d in [
        "/system/lib64/arm64",
        "/vendor/lib64/arm64",
        "/system/lib64",
        "/vendor/lib64",
    ] {
        dirs.push(d.to_string());
    }
    for dir in dirs {
        let candidate = Path::new(&dir).join(name);
        if candidate.is_file() {
            let _ = inner; // silence unused in builds where the map is not needed
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Relocations
// ---------------------------------------------------------------------------

fn apply_relocations(
    inner: &ElfLoaderState,
    snap: &LibSnap,
    handle: usize,
    info: &DynInfo,
) -> Result<(), String> {
    let layout = RelocLayout {
        snap,
        handle,
        host_fallback: inner.host_fallback,
    };
    // Bionic's order: packed relocations first, then RELA/JMPREL and RELR.
    if info.android_rel != 0 && info.android_relsz > 0 {
        layout.apply_packed(inner, snap.load_bias + info.android_rel, info.android_relsz, info.android_rela)?;
    }
    if info.rela != 0 && info.relasz > 0 {
        let addr = snap.load_bias + info.rela;
        layout.apply_table(inner, addr, info.relasz)?;
    }
    if info.jmprel != 0 && info.pltrelsz > 0 {
        let addr = snap.load_bias + info.jmprel;
        layout.apply_table(inner, addr, info.pltrelsz)?;
    }
    if info.relr != 0 && info.relrsz > 0 {
        layout.apply_relr(info)?;
    }
    Ok(())
}

struct RelocLayout<'a> {
    snap: &'a LibSnap,
    handle: usize,
    host_fallback: bool,
}

impl<'a> RelocLayout<'a> {
    fn resolve_symbol(
        &self,
        inner: &ElfLoaderState,
        sym_idx: u32,
    ) -> Result<Option<(Sym, Resolved)>, String> {
        if sym_idx == 0 {
            return Ok(None);
        }
        let sym = read_symbol(self.snap, sym_idx)?;
        let resolved = if sym.shndx != SHN_UNDEF {
            if sym.typ == STT_TLS {
                let tls = self.snap.tls.as_ref().ok_or_else(|| {
                    format!(
                        "{}: TLS symbol '{}' with no PT_TLS",
                        self.snap.path, sym.name
                    )
                })?;
                Resolved::Tls {
                    modid: tls.modid,
                    tp_offset: tls.tp_offset.wrapping_add(sym.value),
                    module_offset: sym.value,
                }
            } else {
                Resolved::Addr(self.snap.load_bias.wrapping_add(sym.value))
            }
        } else if let Some((exp, _)) = resolve_in_graph(inner, self.handle, &sym.name) {
            if exp.is_tls {
                Resolved::Tls {
                    modid: exp.modid,
                    tp_offset: exp.tp_offset,
                    module_offset: exp.module_offset,
                }
            } else {
                Resolved::Addr(exp.addr)
            }
        } else if let Some(addr) = crate::symbol_override(&sym.name) {
            // Translator-provided replacement (callback wrappers, ABI-layout adapters).
            Resolved::Addr(addr)
        } else if self.host_fallback && sym.typ != STT_TLS {
            let host = sys::host_dlsym(&sym.name);
            if host != 0 {
                Resolved::Addr(host)
            } else if sym.bind == STB_WEAK {
                Resolved::Addr(0)
            } else {
                return Err(format!(
                    "{}: unresolved symbol '{}' (relocation)",
                    self.snap.path, sym.name
                ));
            }
        } else if sym.bind == STB_WEAK || sym.name.is_empty() {
            Resolved::Addr(0)
        } else {
            return Err(format!(
                "{}: unresolved symbol '{}' (relocation)",
                self.snap.path, sym.name
            ));
        };
        Ok(Some((sym, resolved)))
    }

    fn apply_table(
        &self,
        inner: &ElfLoaderState,
        table_addr: u64,
        size: u64,
    ) -> Result<(), String> {
        let count = size / 24;
        for i in 0..count {
            let e = table_addr + i * 24;
            self.snap.check(e, 24)?;
            let r_offset = unsafe { read_u64_raw(e) };
            let r_info = unsafe { read_u64_raw(e + 8) };
            let r_addend = unsafe { read_u64_raw(e + 16) } as i64;
            let r_type = (r_info & 0xffff_ffff) as u32;
            let r_sym = (r_info >> 32) as u32;
            self.apply_one(inner, r_offset, r_type, r_sym, r_addend)?;
        }
        Ok(())
    }

    /// Android packed ("APS2") relocations: SLEB128 groups that may share an offset delta,
    /// `r_info` or addend (bionic `packed_reloc_iterator`). REL tables carry no addend: the
    /// implicit addend is the word already at the target.
    fn apply_packed(&self, inner: &ElfLoaderState, table: u64, size: u64, rela: bool) -> Result<(), String> {
        let bytes = unsafe { std::slice::from_raw_parts(table as *const u8, size as usize) };
        decode_aps2(bytes, |r_offset, r_info, r_addend| {
            let r_type = (r_info & 0xffff_ffff) as u32;
            let r_sym = (r_info >> 32) as u32;
            let addend = if rela {
                r_addend
            } else {
                let t = self.snap.load_bias.wrapping_add(r_offset);
                self.snap.check(t, 8)?;
                unsafe { read_u64_raw(t) as i64 }
            };
            self.apply_one(inner, r_offset, r_type, r_sym, addend)
        })
        .map_err(|e| format!("{}: packed relocations: {e}", self.snap.path))
    }

    fn apply_one(
        &self,
        inner: &ElfLoaderState,
        r_offset: u64,
        r_type: u32,
        r_sym: u32,
        r_addend: i64,
    ) -> Result<(), String> {
        let addend = r_addend as u64;
        let target = self
            .snap
            .load_bias
            .checked_add(r_offset)
            .ok_or("relocation target overflow")?;
        if r_type == R_AARCH64_NONE {
            return Ok(());
        }
        let width: u64 = if r_type == R_AARCH64_ABS32 { 4 } else { 8 };

        if r_type == R_AARCH64_RELATIVE {
            self.snap.check(target, 8)?;
            let val = self.snap.load_bias.wrapping_add(addend);
            unsafe { write_u64_raw(target, val) };
            return Ok(());
        }

        if r_type == R_AARCH64_TLSDESC {
            return Err(format!(
                "{}: R_AARCH64_TLSDESC relocation is not implemented",
                self.snap.path
            ));
        }
        if r_type == R_AARCH64_IRELATIVE {
            return Err(format!(
                "{}: R_AARCH64_IRELATIVE relocation is not implemented",
                self.snap.path
            ));
        }

        let resolved = self.resolve_symbol(inner, r_sym)?;

        let value: u64 = match r_type {
            R_AARCH64_ABS64 | R_AARCH64_GLOB_DAT | R_AARCH64_JUMP_SLOT => match &resolved {
                None => addend,
                Some((_, Resolved::Addr(a))) => a.wrapping_add(addend),
                Some((sym, Resolved::Tls { module_offset, .. })) => {
                    // Non-TLS relocation against a TLS symbol: use module offset.
                    let _ = sym;
                    module_offset.wrapping_add(addend)
                }
            },
            R_AARCH64_ABS32 => match &resolved {
                None => addend,
                Some((_, Resolved::Addr(a))) => a.wrapping_add(addend),
                Some((_, Resolved::Tls { module_offset, .. })) => {
                    module_offset.wrapping_add(addend)
                }
            },
            R_AARCH64_TLS_DTPMOD64 => {
                let modid = match &resolved {
                    None => self.snap.tls.as_ref().map(|t| t.modid).unwrap_or(0),
                    Some((_, Resolved::Tls { modid, .. })) => *modid,
                    Some((sym, Resolved::Addr(_))) => {
                        // Symbol resolved as plain address: use its owning
                        // module id if we can find it, else the TLS symbol
                        // falls back to this module.
                        let _ = sym;
                        resolve_in_graph(inner, self.handle, &sym.name)
                            .map(|(e, _)| e.modid)
                            .unwrap_or(0)
                    }
                };
                modid.wrapping_add(addend)
            }
            R_AARCH64_TLS_DTPREL64 => match &resolved {
                None => addend,
                Some((_, Resolved::Tls { module_offset, .. })) => {
                    module_offset.wrapping_add(addend)
                }
                Some((sym, Resolved::Addr(_))) => sym.value.wrapping_add(addend),
            },
            R_AARCH64_TLS_TPREL64 => match &resolved {
                None => self
                    .snap
                    .tls
                    .as_ref()
                    .map(|t| t.tp_offset)
                    .unwrap_or(0)
                    .wrapping_add(addend),
                Some((_, Resolved::Tls { tp_offset, .. })) => tp_offset.wrapping_add(addend),
                Some((sym, Resolved::Addr(_))) => {
                    let base = resolve_in_graph(inner, self.handle, &sym.name)
                        .and_then(|(e, _)| {
                            if e.is_tls {
                                Some(e.tp_offset)
                            } else {
                                None
                            }
                        })
                        .unwrap_or_else(|| {
                            self.snap
                                .tls
                                .as_ref()
                                .map(|t| t.tp_offset)
                                .unwrap_or(0)
                        });
                    base.wrapping_add(addend)
                }
            },
            other => {
                return Err(format!(
                    "{}: unsupported relocation type {} at {:#x}",
                    self.snap.path, other, target
                ));
            }
        };

        self.snap.check(target, width)?;
        unsafe {
            if width == 4 {
                write_u32_raw(target, value as u32);
            } else {
                write_u64_raw(target, value);
            }
        }
        Ok(())
    }

    fn apply_relr(&self, info: &DynInfo) -> Result<(), String> {
        let entry = if info.relrent == 0 { 8 } else { info.relrent };
        if entry != 8 {
            return Err(format!("unsupported DT_RELRENT {}", entry));
        }
        let base = self.snap.load_bias + info.relr;
        let words = info.relrsz / 8;
        let mut where_addr = 0u64;
        for i in 0..words {
            let w_addr = base + i * 8;
            self.snap.check(w_addr, 8)?;
            let word = unsafe { read_u64_raw(w_addr) };
            if word & 1 == 0 {
                where_addr = self.snap.load_bias.wrapping_add(word);
                self.snap.check(where_addr, 8)?;
                let v = unsafe { read_u64_raw(where_addr) };
                unsafe { write_u64_raw(where_addr, v.wrapping_add(self.snap.load_bias)) };
                where_addr = where_addr.wrapping_add(8);
            } else {
                let mut bitmap = word >> 1;
                let mut addr = where_addr;
                while bitmap != 0 {
                    if bitmap & 1 != 0 {
                        self.snap.check(addr, 8)?;
                        let v = unsafe { read_u64_raw(addr) };
                        unsafe { write_u64_raw(addr, v.wrapping_add(self.snap.load_bias)) };
                    }
                    bitmap >>= 1;
                    addr = addr.wrapping_add(8);
                }
                where_addr = where_addr.wrapping_add(63 * 8);
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Page protections
// ---------------------------------------------------------------------------

fn flags_to_prot(flags: u32) -> i32 {
    let mut p = PROT_NONE;
    if flags & PF_R != 0 {
        p |= PROT_READ;
    }
    if flags & PF_W != 0 {
        p |= PROT_WRITE;
    }
    if flags & PF_X != 0 {
        p |= PROT_EXEC;
    }
    p
}

fn apply_protections(
    mapping: &Mapping,
    relro: Option<&Phdr>,
) -> Result<(), String> {
    let min_page = align_down(mapping.segments.iter().map(|s| s.start).min().unwrap_or(0), PAGE_SIZE);
    let max_end = align_up(
        mapping.segments.iter().map(|s| s.end).max().unwrap_or(0),
        PAGE_SIZE,
    );
    if max_end <= min_page {
        return Ok(());
    }
    let pages = ((max_end - min_page) / PAGE_SIZE) as usize;
    let mut prots = vec![PROT_NONE as u8; pages];
    for s in &mapping.segments {
        let first = ((align_down(s.start, PAGE_SIZE) - min_page) / PAGE_SIZE) as usize;
        let last = ((align_up(s.end, PAGE_SIZE) - min_page) / PAGE_SIZE) as usize;
        let p = flags_to_prot(s.flags);
        for slot in prots.iter_mut().take(last.min(pages)).skip(first) {
            *slot |= p as u8;
        }
    }
    if let Some(r) = relro {
        let start = align_down(mapping.load_bias + r.p_vaddr, PAGE_SIZE);
        // Mirror the linker's behaviour: only whole pages before the end of the
        // RELRO range become read-only.
        let end = align_down(
            mapping.load_bias + r.p_vaddr + r.p_memsz,
            PAGE_SIZE,
        );
        if end > start && start >= min_page {
            let first = ((start - min_page) / PAGE_SIZE) as usize;
            let last = (((end - min_page) / PAGE_SIZE) as usize).min(pages);
            for slot in prots.iter_mut().take(last).skip(first) {
                *slot &= !(PROT_WRITE as u8);
            }
        }
    }
    // mprotect runs of equal protection.
    let mut i = 0usize;
    while i < pages {
        let p = prots[i];
        let mut j = i + 1;
        while j < pages && prots[j] == p {
            j += 1;
        }
        let addr = (min_page + (i as u64) * PAGE_SIZE) as *mut u8;
        let len = ((j - i) as u64 * PAGE_SIZE) as usize;
        protect(addr, len, p as i32)?;
        i = j;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Load / unload
// ---------------------------------------------------------------------------

impl ElfLoader {
    fn load_inner(
        &self,
        inner: &mut ElfLoaderState,
        path: &str,
        ns: *mut Namespace,
        depth: usize,
    ) -> Result<usize, String> {
        if depth > 32 {
            return Err(format!("dependency depth exceeded while loading {}", path));
        }
        let key = canonical_key(path);
        if let Some(h) = inner.by_path.get(&key) {
            return Ok(*h);
        }
        let cannot = |e| format!("cannot read {}: {}", path, e);
        let mut on_disk = fs::File::open(path).map_err(cannot)?;
        let mut file = Vec::new();
        on_disk.read_to_end(&mut file).map_err(cannot)?;
        let parsed = parse_elf(&file)?;
        let mapping = map_elf(&parsed, &on_disk)?;
        {
            // Program headers live in the first PT_LOAD's file range (offset 0 in practice).
            let first = parsed.loads.first();
            let phdr = match first {
                Some(l) if parsed.phoff >= l.p_offset => {
                    mapping.load_bias.wrapping_add(l.p_vaddr).wrapping_add(parsed.phoff - l.p_offset)
                }
                _ => mapping.load_bias.wrapping_add(parsed.phoff),
            };
            MODULES.lock().unwrap_or_else(|e| e.into_inner()).push(GuestModule {
                base: mapping.load_bias,
                path: path.to_string(),
                phdr,
                phnum: parsed.phnum,
            });
        }

        let result = (|| -> Result<usize, String> {
            let base_snap = LibSnap {
                path: path.to_string(),
                load_bias: mapping.load_bias,
                segments: mapping.segments.clone(),
                dynsym_addr: 0,
                dynstr_addr: 0,
                strsz: 0,
                sym_count: 0,
                tls: None,
                needed_handles: Vec::new(),
            };

            // TLS module allocation.
            let tls = if let Some(tls_ph) = &parsed.tls {
                if tls_ph.p_memsz > 0 {
                    let align = if tls_ph.p_align == 0 {
                        1
                    } else {
                        tls_ph.p_align
                    };
                    if !align.is_power_of_two() {
                        return Err(format!("PT_TLS alignment {} is not a power of two", align));
                    }
                    if tls_ph.p_filesz > 0 {
                        base_snap.check(
                            mapping.load_bias + tls_ph.p_vaddr,
                            tls_ph.p_filesz,
                        )?;
                    }
                    let tp_offset = align_up(inner.next_tp_offset, align);
                    inner.next_tp_offset = tp_offset.wrapping_add(tls_ph.p_memsz);
                    let modid = inner.next_modid;
                    inner.next_modid += 1;
                    Some(TlsInfo {
                        modid,
                        tp_offset,
                        size: tls_ph.p_memsz,
                        align,
                        image_addr: mapping.load_bias + tls_ph.p_vaddr,
                        image_size: tls_ph.p_filesz,
                    })
                } else {
                    None
                }
            } else {
                None
            };

            // Dynamic section.
            let mut dyn_info = DynInfo::default();
            let mut dynstr_addr = 0u64;
            let mut dynsym_addr = 0u64;
            let mut strsz = 0u64;
            let mut sym_count = 0usize;
            if let Some(dynamic_ph) = &parsed.dynamic {
                dyn_info = parse_dynamic(&base_snap, dynamic_ph)?;
                let (ds, sym, sz) = validate_dyn(&base_snap, &dyn_info)?;
                dynstr_addr = ds;
                dynsym_addr = sym;
                strsz = sz;
                if dyn_info.symtab != 0 {
                    sym_count = count_symbols(&base_snap, &dyn_info)?;
                }
            }

            let mut needed = Vec::new();
            let mut soname = None;
            if dynstr_addr != 0 {
                for off in &dyn_info.needed_offsets {
                    needed.push(read_c_str(&base_snap, dynstr_addr, strsz, *off)?);
                }
                if let Some(off) = dyn_info.soname_off {
                    soname = Some(read_c_str(&base_snap, dynstr_addr, strsz, off)?);
                }
            }

            let snap = LibSnap {
                path: path.to_string(),
                load_bias: mapping.load_bias,
                segments: mapping.segments.clone(),
                dynsym_addr,
                dynstr_addr,
                strsz,
                sym_count,
                tls,
                needed_handles: Vec::new(),
            };

            let exports = build_exports(&snap)?;

            let lib = Box::new(ElfLibrary {
                snap: snap.clone(),
                exports,
                init_funcs: Vec::new(),
                map_addr: mapping.map_addr,
                map_len: mapping.map_len,
                missing_needed: Vec::new(),
            });
            let handle = (&*lib as *const ElfLibrary) as usize;
            for s in &lib.snap.segments {
                self.ranges.add(s.start, s.end)?;
                crate::code_mapped(s.start, s.end);
            }
            inner.libs.insert(handle, lib);
            inner.by_path.insert(key.clone(), handle);
            if let Some(sn) = &soname {
                inner.by_soname.entry(sn.clone()).or_insert(handle);
            }
            if let Some(base_name) = Path::new(path).file_name() {
                inner
                    .by_soname
                    .entry(base_name.to_string_lossy().into_owned())
                    .or_insert(handle);
            }

            // Load DT_NEEDED dependencies.
            let mut needed_handles = Vec::new();
            let mut missing = Vec::new();
            for dep in &needed {
                if let Some(existing) = inner.by_soname.get(dep).copied() {
                    if !needed_handles.contains(&existing) {
                        needed_handles.push(existing);
                    }
                    continue;
                }
                match find_dependency(inner, path, ns, dep) {
                    Some(dep_path) => {
                        // A dependency that is not an AArch64 ELF is a native (host) system
                        // library (liblog, libandroid, libEGL, ...): open it natively and let
                        // guest imports resolve to the host implementation.
                        if sys::elf_machine(&dep_path).is_some_and(|m| m != EM_AARCH64) {
                            // By name first: the search path has ALR's replacements before the platform's.
                            let _ = sys::host_dlopen(dep) || sys::host_dlopen(&dep_path);
                            continue;
                        }
                        let h = self.load_inner(inner, &dep_path, ns, depth + 1)?;
                        if !needed_handles.contains(&h) {
                            needed_handles.push(h);
                        }
                    }
                    None => {
                        // Not in any guest search path: maybe a native system library.
                        if !sys::host_dlopen(dep) {
                            missing.push(dep.clone());
                        }
                    }
                }
            }
            if let Some(lib) = inner.libs.get_mut(&handle) {
                lib.snap.needed_handles = needed_handles.clone();
                lib.missing_needed = missing;
            }

            // Apply relocations using an immutable snapshot of the loader.
            if parsed.dynamic.is_some() {
                apply_relocations(inner, &snap, handle, &dyn_info)?;
            }

            // Collect init functions after relocation.
            let mut init_funcs = Vec::new();
            if dyn_info.init != 0 {
                init_funcs.push(mapping.load_bias.wrapping_add(dyn_info.init));
            }
            if dyn_info.init_array != 0 && dyn_info.init_arraysz > 0 {
                let arr = mapping.load_bias + dyn_info.init_array;
                let count = dyn_info.init_arraysz / 8;
                for i in 0..count {
                    let a = arr + i * 8;
                    snap.check(a, 8)?;
                    let f = unsafe { read_u64_raw(a) };
                    if f != 0 && f != u64::MAX {
                        init_funcs.push(f);
                    }
                }
            }
            if let Some(lib) = inner.libs.get_mut(&handle) {
                lib.init_funcs = init_funcs;
            }

            apply_protections(&mapping, parsed.relro.as_ref())?;
            Ok(handle)
        })();

        match result {
            Ok(h) => Ok(h),
            Err(e) => {
                // Clean up if the library was registered, otherwise unmap.
                if let Some(slot) = inner.libs.keys().copied().find(|h| {
                    inner
                        .libs
                        .get(h)
                        .map(|l| l.map_addr == mapping.map_addr && l.map_len == mapping.map_len)
                        .unwrap_or(false)
                }) {
                    let _ = self.remove_lib(inner, slot);
                } else {
                    let _ = unmap(mapping.map_addr, mapping.map_len);
                }
                Err(e)
            }
        }
    }

    fn remove_lib(
        &self,
        inner: &mut ElfLoaderState,
        handle: usize,
    ) -> Result<(), String> {
        let Some(lib) = inner.libs.remove(&handle) else {
            return Err(format!("unknown library handle {:#x}", handle));
        };
        inner.by_path.retain(|_, v| *v != handle);
        inner.by_soname.retain(|_, v| *v != handle);
        for s in &lib.snap.segments {
            self.ranges.remove(s.start, s.end);
        }
        let res = unmap(lib.map_addr, lib.map_len);
        drop(lib);
        res
    }

    fn handle_to_key(handle: *mut c_void) -> usize {
        handle as usize
    }
}

impl Loader for ElfLoader {
    fn load(&self, path: &str, _flag: c_int, ns: *mut Namespace) -> Result<*mut c_void, String> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let h = self.load_inner(&mut inner, path, ns, 0)?;
        Ok(h as *mut c_void)
    }

    fn unload(&self, handle: *mut c_void) -> Result<(), String> {
        if handle.is_null() {
            return Err("null library handle".to_string());
        }
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        self.remove_lib(&mut inner, Self::handle_to_key(handle))
    }

    fn resolve(&self, handle: *mut c_void, name: &str) -> Option<u64> {
        if handle.is_null() {
            return None;
        }
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let h = Self::handle_to_key(handle);
        inner.libs.get(&h)?;
        if let Some((exp, _)) = resolve_in_graph(&inner, h, name) {
            if exp.is_tls {
                return Some(exp.tp_offset);
            }
            return Some(exp.addr);
        }
        None
    }

    /// Constructors still to run for `handle`: its guest dependencies' first (post-order over
    /// DT_NEEDED), then its own. Each library's list is handed out once, as Bionic runs a
    /// library's constructors exactly once however often it is loaded: a second `dlopen` or
    /// `System.loadLibrary` of a loaded library must not re-run them.
    fn init_functions(&self, handle: *mut c_void) -> Vec<u64> {
        if handle.is_null() {
            return Vec::new();
        }
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        fn visit(libs: &mut HashMap<usize, Box<ElfLibrary>>, h: usize, seen: &mut Vec<usize>, out: &mut Vec<u64>) {
            if seen.contains(&h) {
                return;
            }
            seen.push(h);
            let Some(deps) = libs.get(&h).map(|l| l.snap.needed_handles.clone()) else { return };
            for d in deps {
                visit(libs, d, seen, out);
            }
            if let Some(l) = libs.get_mut(&h) {
                out.append(&mut l.init_funcs);
            }
        }
        let mut out = Vec::new();
        visit(&mut inner.libs, Self::handle_to_key(handle), &mut Vec::new(), &mut out);
        out
    }

    fn contains_address(&self, addr: u64) -> bool {
        self.ranges.contains(addr)
    }

    fn tls_info(&self, handle: *mut c_void) -> Option<TlsInfo> {
        if handle.is_null() {
            return None;
        }
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner
            .libs
            .get(&Self::handle_to_key(handle))
            .and_then(|l| l.snap.tls.clone())
    }

    fn path(&self, handle: *mut c_void) -> Option<String> {
        if handle.is_null() {
            return None;
        }
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner
            .libs
            .get(&Self::handle_to_key(handle))
            .map(|l| l.snap.path.clone())
    }
}

/// Decode an Android "APS2" packed relocation table, calling `f(r_offset, r_info, r_addend)`
/// for each entry.
pub(crate) fn decode_aps2(
    bytes: &[u8],
    mut f: impl FnMut(u64, u64, i64) -> Result<(), String>,
) -> Result<(), String> {
    const BY_INFO: i64 = 1;
    const BY_OFFSET_DELTA: i64 = 2;
    const BY_ADDEND: i64 = 4;
    const HAS_ADDEND: i64 = 8;
    if bytes.len() < 4 || &bytes[..4] != b"APS2" {
        return Err("missing APS2 magic".into());
    }
    let mut pos = 4usize;
    let mut sleb = || -> Result<i64, String> {
        let mut result: i64 = 0;
        let mut shift = 0u32;
        loop {
            let b = *bytes.get(pos).ok_or("truncated table")?;
            pos += 1;
            if shift < 64 {
                result |= ((b & 0x7f) as i64) << shift;
            }
            shift += 7;
            if b & 0x80 == 0 {
                if shift < 64 && b & 0x40 != 0 {
                    result |= -1i64 << shift;
                }
                return Ok(result);
            }
        }
    };
    let count = sleb()?;
    if count < 0 {
        return Err("negative relocation count".into());
    }
    let mut r_offset = sleb()? as u64;
    let (mut r_info, mut r_addend) = (0u64, 0i64);
    let mut done = 0i64;
    while done < count {
        let group = sleb()?;
        if group <= 0 || group > count - done {
            return Err(format!("bad group size {group}"));
        }
        let flags = sleb()?;
        let delta = if flags & BY_OFFSET_DELTA != 0 { sleb()? as u64 } else { 0 };
        if flags & BY_INFO != 0 {
            r_info = sleb()? as u64;
        }
        if flags & HAS_ADDEND != 0 && flags & BY_ADDEND != 0 {
            r_addend = r_addend.wrapping_add(sleb()?);
        } else if flags & HAS_ADDEND == 0 {
            r_addend = 0;
        }
        for _ in 0..group {
            r_offset = r_offset.wrapping_add(if flags & BY_OFFSET_DELTA != 0 { delta } else { sleb()? as u64 });
            if flags & BY_INFO == 0 {
                r_info = sleb()? as u64;
            }
            if flags & HAS_ADDEND != 0 && flags & BY_ADDEND == 0 {
                r_addend = r_addend.wrapping_add(sleb()?);
            }
            f(r_offset, r_info, r_addend)?;
        }
        done += group;
    }
    Ok(())
}

#[cfg(test)]
mod aps2_tests {
    use super::decode_aps2;

    fn sleb(mut v: i64, out: &mut Vec<u8>) {
        loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            let done = (v == 0 && b & 0x40 == 0) || (v == -1 && b & 0x40 != 0);
            out.push(if done { b } else { b | 0x80 });
            if done {
                break;
            }
        }
    }

    #[test]
    fn grouped_and_ungrouped_entries() {
        let mut t = b"APS2".to_vec();
        for v in [5, 0x1000] {
            sleb(v, &mut t); // count, initial offset
        }
        // Group 1: 3 RELATIVE relocs, offset delta 8, shared info, per-entry addends.
        for v in [3, 1 | 2 | 8, 8, 0x403, 0x10, 0x10, -0x8] {
            sleb(v, &mut t);
        }
        // Group 2: 2 entries, explicit offsets and infos, no addend.
        for v in [2, 0, 0x20, (7i64 << 32) | 0x401, 0x8, (9i64 << 32) | 0x402] {
            sleb(v, &mut t);
        }
        let mut got = Vec::new();
        decode_aps2(&t, |o, i, a| {
            got.push((o, i, a));
            Ok(())
        })
        .unwrap();
        assert_eq!(
            got,
            vec![
                (0x1008, 0x403, 0x10),
                (0x1010, 0x403, 0x20),
                (0x1018, 0x403, 0x18),
                (0x1038, (7 << 32) | 0x401, 0),
                (0x1040, (9 << 32) | 0x402, 0),
            ]
        );
    }

    #[test]
    fn rejects_garbage() {
        assert!(decode_aps2(b"APS1", |_, _, _| Ok(())).is_err());
        assert!(decode_aps2(b"APS2\x05", |_, _, _| Ok(())).is_err());
    }
}
