//! Executable code cache with a dual W^X mapping.
//!
//! The cache is backed by an anonymous file (`memfd_create`) that is mapped
//! twice: once `PROT_READ|PROT_WRITE` (the write alias) and once
//! `PROT_READ|PROT_EXEC` (the execute alias). Both mappings are `MAP_SHARED`
//! of the same memfd, so stores through the RW alias are immediately coherent
//! with fetches through the RX alias, while no mapping is ever simultaneously
//! writable and executable.
//!
//! Allocation is a lock-free bump allocator (single-writer convention) with
//! arbitrary power-of-two alignment. `flush` is a compiler/CPU barrier (x86-64
//! has coherent instruction caches); `reset` rewinds the bump pointer.

use crate::libc::*;
use crate::mem::{align_up_checked, PAGE_SIZE};
use crate::RtError;
use core::ffi::{c_char, c_int, c_void};
use core::sync::atomic::{fence, AtomicUsize, Ordering};

/// A slice of the code cache: write through `rw`, execute through `rx`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodeAlloc {
    pub offset: usize,
    pub len: usize,
    pub rw: *mut u8,
    pub rx: *mut u8,
}

unsafe impl Send for CodeAlloc {}
unsafe impl Sync for CodeAlloc {}

impl CodeAlloc {
    #[inline]
    pub fn rw_addr(&self) -> u64 {
        self.rw as u64
    }
    #[inline]
    pub fn rx_addr(&self) -> u64 {
        self.rx as u64
    }
}

/// A page of the large kind.
const LARGE: usize = 2 << 20;
/// Caches smaller than this do without large pages.
const LARGE_FROM: usize = 16 << 20;
const MADV_HUGEPAGE: c_int = 14;
const MADV_COLLAPSE: c_int = 25;

extern "C" {
    fn madvise(addr: *mut c_void, len: usize, advice: c_int) -> c_int;
}

/// Map all of `fd` where a large page may start.
unsafe fn map_aligned(len: usize, prot: c_int, fd: c_int) -> *mut c_void {
    const MAP_FIXED: c_int = 0x10;
    let failed = usize::MAX as *mut c_void;
    if len < LARGE_FROM {
        return mmap(core::ptr::null_mut(), len, prot, MAP_SHARED, fd, 0);
    }
    let room = mmap(core::ptr::null_mut(), len + LARGE, 0, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE, -1, 0);
    if room == failed || room.is_null() {
        return failed;
    }
    let start = (room as usize).next_multiple_of(LARGE);
    let end = room as usize + len + LARGE;
    if start > room as usize {
        munmap(room, start - room as usize);
    }
    if end > start + len {
        munmap((start + len) as *mut c_void, end - start - len);
    }
    let p = mmap(start as *mut c_void, len, prot, MAP_SHARED | MAP_FIXED, fd, 0);
    if p == failed {
        munmap(start as *mut c_void, len);
    }
    p
}

pub struct CodeCache {
    capacity: usize,
    base_rw: *mut u8,
    base_rx: *mut u8,
    fd: i32,
    dual: bool,
    cursor: AtomicUsize,
    /// What [`CodeCache::alloc_high`] has not handed out ends here.
    high: AtomicUsize,
    allocations: AtomicUsize,
}

unsafe impl Send for CodeCache {}
unsafe impl Sync for CodeCache {}

impl CodeCache {
    /// Create a code cache of `capacity` bytes (rounded up to a page).
    ///
    /// Tries the W^X dual-map via memfd first; if memfd is unavailable it
    /// falls back to a single RWX anonymous mapping (`is_dual()` returns false).
    pub fn new(capacity: usize) -> Result<Self, RtError> {
        let page = PAGE_SIZE;
        let capacity = align_up_checked(capacity.max(page), page).ok_or(RtError::OutOfMemory)?;
        let cap_u64 = capacity as u64;

        let mut fd: i32 = -1;
        let mut base_rw: *mut u8 = core::ptr::null_mut();
        let mut base_rx: *mut u8 = core::ptr::null_mut();
        let mut dual = false;

        unsafe {
            let name = b"tachyon-code\0";
            let f = memfd_create(name.as_ptr() as *const c_char, MFD_CLOEXEC);
            if f >= 0 {
                let mut ok = ftruncate(f, capacity as off_t) == 0;
                if ok {
                    let rw = map_aligned(capacity, PROT_READ | PROT_WRITE, f);
                    if rw == usize::MAX as *mut c_void || rw.is_null() {
                        ok = false;
                    } else {
                        let rx = map_aligned(capacity, PROT_READ | PROT_EXEC, f);
                        if rx == usize::MAX as *mut c_void || rx.is_null() {
                            munmap(rw, capacity);
                            ok = false;
                        } else {
                            base_rw = rw as *mut u8;
                            base_rx = rx as *mut u8;
                            fd = f;
                            dual = true;
                            if capacity >= LARGE_FROM {
                                // A program's hot code is spread over all of its translations: with small pages
                                // the processor keeps looking up where they are. The first page at each end
                                // stays small, because most threads need no more than that. Only advice.
                                for base in [rw, rx] {
                                    madvise((base as *mut u8).add(LARGE) as *mut c_void, capacity - 2 * LARGE, MADV_HUGEPAGE);
                                }
                            }
                        }
                    }
                }
                if !ok {
                    close(f);
                }
            }

            if !dual {
                let p = mmap(
                    core::ptr::null_mut(),
                    capacity,
                    PROT_READ | PROT_WRITE | PROT_EXEC,
                    MAP_PRIVATE | MAP_ANONYMOUS,
                    -1,
                    0,
                );
                if p == usize::MAX as *mut c_void || p.is_null() {
                    return Err(RtError::Os(errno()));
                }
                base_rw = p as *mut u8;
                base_rx = p as *mut u8;
                fd = -1;
                dual = false;
            }
        }

        let _ = cap_u64;
        Ok(CodeCache {
            capacity,
            base_rw,
            base_rx,
            fd,
            dual,
            cursor: AtomicUsize::new(0),
            high: AtomicUsize::new(capacity),
            allocations: AtomicUsize::new(0),
        })
    }

    #[inline]
    pub fn capacity(&self) -> usize {
        self.capacity
    }
    #[inline]
    pub fn cursor(&self) -> usize {
        self.cursor.load(Ordering::Acquire)
    }
    #[inline]
    pub fn remaining(&self) -> usize {
        self.high.load(Ordering::Acquire).saturating_sub(self.cursor())
    }
    /// True if the cache uses separate RW/RX aliases of a memfd (W^X).
    #[inline]
    pub fn is_dual(&self) -> bool {
        self.dual
    }
    #[inline]
    pub fn rw_base(&self) -> *mut u8 {
        self.base_rw
    }
    #[inline]
    pub fn rx_base(&self) -> *mut u8 {
        self.base_rx
    }
    #[inline]
    pub fn allocations(&self) -> usize {
        self.allocations.load(Ordering::Relaxed)
    }

    /// Bump-allocate `size` bytes with `align` (power of two).
    ///
    /// Lock-free CAS loop, but only a single writer is expected; concurrent
    /// callers still get non-overlapping ranges.
    pub fn alloc(&self, size: usize, align: usize) -> Option<CodeAlloc> {
        if align == 0 || !align.is_power_of_two() {
            return None;
        }
        let size = size.max(1);
        loop {
            let cur = self.cursor.load(Ordering::Acquire);
            let start = align_up_checked(cur, align)?;
            let end = start.checked_add(size)?;
            if end > self.high.load(Ordering::Acquire) {
                return None;
            }
            match self.cursor.compare_exchange_weak(
                cur,
                end,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    self.allocations.fetch_add(1, Ordering::Relaxed);
                    if cur < LARGE && end >= LARGE && self.dual && self.capacity >= LARGE_FROM {
                        // More than most threads need: the small pages at the start become a large one too.
                        // SAFETY: moves the contents, which stay where they are for everyone who uses them.
                        unsafe { madvise(self.base_rx as *mut c_void, LARGE, MADV_COLLAPSE) };
                    }
                    let rw = unsafe { self.base_rw.add(start) };
                    let rx = unsafe { self.base_rx.add(start) };
                    return Some(CodeAlloc {
                        offset: start,
                        len: size,
                        rw,
                        rx,
                    });
                }
                Err(_) => continue,
            }
        }
    }

    /// Allocate `size` bytes from the other end, for code that seldom runs: it would only take up
    /// room in the instruction cache between code that does. For a single writer.
    pub fn alloc_high(&self, size: usize) -> Option<CodeAlloc> {
        let start = self.high.load(Ordering::Acquire).checked_sub(size)?;
        if start < self.cursor() {
            return None;
        }
        self.high.store(start, Ordering::Release);
        self.allocations.fetch_add(1, Ordering::Relaxed);
        Some(CodeAlloc { offset: start, len: size, rw: unsafe { self.base_rw.add(start) }, rx: unsafe { self.base_rx.add(start) } })
    }

    /// Copy `bytes` into the cache at `offset` through the RW alias.
    /// Does not flush; call `flush` / `flush_range` before executing.
    pub fn write(&self, offset: usize, bytes: &[u8]) -> Option<()> {
        let end = offset.checked_add(bytes.len())?;
        if end > self.capacity {
            return None;
        }
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), self.base_rw.add(offset), bytes.len());
        }
        Some(())
    }

    /// Copy `bytes` at `offset` and issue a flush barrier.
    pub fn write_and_flush(&self, offset: usize, bytes: &[u8]) -> Option<()> {
        self.write(offset, bytes)?;
        self.flush();
        Some(())
    }

    /// Pointer into the RW alias at `offset`.
    #[inline]
    pub fn rw_ptr(&self, offset: usize) -> *mut u8 {
        debug_assert!(offset <= self.capacity);
        unsafe { self.base_rw.add(offset) }
    }

    /// Pointer into the RX alias at `offset`.
    #[inline]
    pub fn rx_ptr(&self, offset: usize) -> *mut u8 {
        debug_assert!(offset <= self.capacity);
        unsafe { self.base_rx.add(offset) }
    }

    /// Translate an RX address back to the cache offset, if inside the cache.
    #[inline]
    pub fn offset_of_rx(&self, addr: u64) -> Option<usize> {
        let base = self.base_rx as u64;
        let off = addr.wrapping_sub(base);
        if off < self.capacity as u64 {
            Some(off as usize)
        } else {
            None
        }
    }

    #[inline]
    pub fn contains_rx(&self, addr: u64) -> bool {
        self.offset_of_rx(addr).is_some()
    }

    /// Instruction-cache / memory ordering barrier. On x86-64 instruction
    /// fetch is coherent with data stores, so a SeqCst fence suffices.
    #[inline]
    pub fn flush(&self) {
        fence(Ordering::SeqCst);
        core::hint::spin_loop();
    }

    /// Flush a specific range (kept for API symmetry with non-x86 hosts).
    #[inline]
    pub fn flush_range(&self, _offset: usize, _len: usize) {
        self.flush();
    }

    /// Rewind the bump pointer to 0. Does not zero the backing pages; the
    /// caller is responsible for invalidating any code pointers into the cache.
    pub fn reset(&self) {
        self.reset_to(0);
    }

    /// Free everything from `alloc_high`, and rewind the bump pointer to `offset` (e.g. keep a reserved prologue
    /// area such as the trampoline stubs while freeing everything after it).
    pub fn reset_to(&self, offset: usize) {
        let offset = offset.min(self.capacity);
        self.cursor.store(offset, Ordering::Release);
        self.high.store(self.capacity, Ordering::Release);
        self.allocations.store(0, Ordering::Relaxed);
        self.flush();
    }
}

/// Where a [`CodeCache`] is, for [`CacheMap::unshare`].
#[derive(Clone, Copy, PartialEq)]
pub struct CacheMap {
    fd: i32,
    rw: usize,
    rx: usize,
    capacity: usize,
}

impl CodeCache {
    pub fn map(&self) -> CacheMap {
        CacheMap { fd: self.fd, rw: self.base_rw as usize, rx: self.base_rx as usize, capacity: self.capacity }
    }
}

impl CacheMap {
    /// In the child of a fork: the two processes would write into the same file. Put a copy in its place,
    /// at the same addresses. False when that fails.
    ///
    /// # Safety
    /// Nothing may write to or run from the cache meanwhile, in the parent either.
    pub unsafe fn unshare(&self) -> bool {
        if self.fd < 0 {
            return true; // a private mapping
        }
        const SEEK_DATA: c_int = 3;
        const SEEK_HOLE: c_int = 4;
        const MAP_FIXED: c_int = 0x10;
        let failed = usize::MAX as *mut c_void;
        let len = self.capacity;
        let new = memfd_create(c"tachyon-code".as_ptr(), MFD_CLOEXEC);
        if new < 0 || ftruncate(new, len as off_t) != 0 {
            return false;
        }
        let copy = mmap(core::ptr::null_mut(), len, PROT_READ | PROT_WRITE, MAP_SHARED, new, 0);
        if copy == failed {
            return false;
        }
        // Only the parts in use: the file is mostly holes.
        let mut at = lseek(self.fd, 0, SEEK_DATA);
        while at >= 0 {
            let end = lseek(self.fd, at, SEEK_HOLE);
            if end <= at {
                return false;
            }
            let (from, n) = (at as usize, (end - at) as usize);
            core::ptr::copy_nonoverlapping((self.rw + from) as *const u8, (copy as *mut u8).add(from), n);
            at = lseek(self.fd, end, SEEK_DATA);
        }
        munmap(copy, len);
        let placed = [(self.rw, PROT_WRITE), (self.rx, PROT_EXEC)].iter().all(|&(base, prot)| {
            mmap(base as *mut c_void, len, PROT_READ | prot, MAP_SHARED | MAP_FIXED, new, 0) != failed
        });
        const O_CLOEXEC: c_int = 0o2000000;
        let kept = dup3(new, self.fd, O_CLOEXEC) == self.fd;
        close(new);
        placed && kept
    }
}

impl Drop for CodeCache {
    fn drop(&mut self) {
        unsafe {
            if self.dual {
                munmap(self.base_rw as *mut c_void, self.capacity);
                munmap(self.base_rx as *mut c_void, self.capacity);
                if self.fd >= 0 {
                    close(self.fd);
                }
            } else {
                munmap(self.base_rw as *mut c_void, self.capacity);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dual_map_writes_visible_through_rx() {
        let cache = CodeCache::new(PAGE_SIZE * 4).unwrap();
        assert!(cache.is_dual(), "expected memfd dual map on Linux");
        let a = cache.alloc(16, 16).unwrap();
        assert_eq!(a.offset, 0);
        assert_ne!(a.rw as u64, a.rx as u64);
        cache.write_and_flush(a.offset, &[1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
        // Reading through RX alias must observe the bytes written via RW.
        let rx_bytes = unsafe { core::slice::from_raw_parts(a.rx, 8) };
        assert_eq!(rx_bytes, &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(cache.contains_rx(a.rx as u64));
        assert_eq!(cache.offset_of_rx(a.rx as u64), Some(0));
    }

    #[test]
    fn alignment_and_exhaustion() {
        let cache = CodeCache::new(PAGE_SIZE).unwrap();
        let a = cache.alloc(1, 16).unwrap();
        assert_eq!(a.offset, 0);
        let b = cache.alloc(8, 32).unwrap();
        assert_eq!(b.offset, 32);
        assert_eq!(b.rx as u64, cache.rx_base() as u64 + 32);
        let c = cache.alloc(16, 8).unwrap();
        assert_eq!(c.offset, 40);
        assert_eq!(cache.alloc(0, 3), None); // non-power-of-two align
        let rem = cache.remaining();
        let d = cache.alloc(rem, 1).unwrap();
        assert_eq!(d.offset + rem, PAGE_SIZE);
        assert!(cache.alloc(1, 1).is_none());
        // reset lets us reuse from offset 0
        cache.reset();
        assert_eq!(cache.cursor(), 0);
        let e = cache.alloc(16, 16).unwrap();
        assert_eq!(e.offset, 0);
        // write bounds checks
        assert!(cache.write(PAGE_SIZE - 4, &[0; 8]).is_none());
        assert!(cache.write(PAGE_SIZE - 8, &[0; 8]).is_some());
        assert!(cache.write(0, &[0; 4]).is_some());
        assert!(cache.write(PAGE_SIZE, &[]).is_some());
        assert!(cache.write(PAGE_SIZE + 1, &[]).is_none());
    }

    #[test]
    fn execute_hand_written_function() {
        // extern "C" fn(u64) -> u64 { let x = arg; x * x + 7 }
        //   mov rax, rdi        48 89 f8
        //   imul rax, rdi       48 0f af c7
        //   add rax, 7          48 83 c0 07
        //   ret                 c3
        let code = [0x48u8, 0x89, 0xf8, 0x48, 0x0f, 0xaf, 0xc7, 0x48, 0x83, 0xc0, 0x07, 0xc3];
        let cache = CodeCache::new(PAGE_SIZE).unwrap();
        let a = cache.alloc(code.len(), 16).unwrap();
        cache.write_and_flush(a.offset, &code).unwrap();
        let f: extern "C" fn(u64) -> u64 = unsafe { core::mem::transmute(a.rx as usize) };
        assert_eq!(f(0), 7);
        assert_eq!(f(3), 16);
        assert_eq!(f(10), 107);
        assert_eq!(f(u64::MAX), u64::MAX.wrapping_mul(u64::MAX).wrapping_add(7));

        // Rewrite through RW alias, execute new code (add 100 instead of square)
        //   lea rax, [rdi + 100]  48 8d 47 64
        //   ret                   c3
        let code2 = [0x48u8, 0x8d, 0x47, 0x64, 0xc3];
        cache.write_and_flush(a.offset, &code2).unwrap();
        assert_eq!(f(5), 105);
    }

    #[test]
    fn large_cache_keeps_its_contents_across_page_sizes() {
        let cache = CodeCache::new(LARGE_FROM).unwrap();
        assert_eq!((cache.rx_base() as usize | cache.rw_base() as usize) % LARGE, 0);
        let mut parts = Vec::new();
        while let Some(a) = cache.alloc(100_000, 16) {
            let v = parts.len() as u8;
            cache.write(a.offset, &vec![v; a.len]).unwrap();
            parts.push(a);
        }
        assert!(parts.len() > 160);
        for (i, a) in parts.iter().enumerate() {
            let got = unsafe { core::slice::from_raw_parts(a.rx, a.len) };
            assert!(got.iter().all(|&b| b == i as u8), "part {i}");
        }
        let smaps = std::fs::read_to_string("/proc/self/smaps").unwrap();
        let mut mine = false;
        for l in smaps.lines() {
            if l.contains("tachyon-code") { mine = l.contains(" r-xs ") }
            if mine && l.starts_with("ShmemPmdMapped") { println!("{l}") }
        }
    }
}
