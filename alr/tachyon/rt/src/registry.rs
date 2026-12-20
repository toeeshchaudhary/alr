//! Block metadata registry and guest page table.
//!
//! [`BlockRegistry`] stores one [`BlockMeta`] per emitted block in a
//! pre-allocated array. Because the code cache is a bump allocator, host code
//! addresses increase monotonically, so the registry is sorted by host start
//! address and can be searched with a lock-free binary search to map a host
//! RIP back to a guest PC (used by the signal handler).
//!
//! [`PageTable`] maps guest page numbers to a per-page intrusive list of
//! block indices plus protection bookkeeping (whether we stripped PROT_WRITE
//! and the page's original protection). Reads are lock-free and signal-safe;
//! insertion/removal is single-writer.

use crate::RtError;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

// ===========================================================================
// Block registry
// ===========================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuestLocation {
    pub guest_pc: u64,
    pub host_start: u64,
    pub host_end: u64,
    /// Offset of the host RIP inside the block.
    pub offset: u64,
    pub block_index: usize,
    pub alive: bool,
}

pub struct BlockMeta {
    pub guest_pc: AtomicU64,
    pub host_start: AtomicU64,
    pub host_end: AtomicU64,
    pub alive: AtomicBool,
    /// Intrusive next pointer on the guest page's block list: block index + 1
    /// (0 = end of list).
    pub next_on_page: AtomicU64,
}

impl BlockMeta {
    fn new() -> Self {
        BlockMeta {
            guest_pc: AtomicU64::new(0),
            host_start: AtomicU64::new(0),
            host_end: AtomicU64::new(0),
            alive: AtomicBool::new(false),
            next_on_page: AtomicU64::new(0),
        }
    }
}

pub struct BlockRegistry {
    metas: Box<[BlockMeta]>,
    count: AtomicUsize,
}

unsafe impl Send for BlockRegistry {}
unsafe impl Sync for BlockRegistry {}

impl BlockRegistry {
    pub fn new(capacity: usize) -> Result<Self, RtError> {
        if capacity == 0 {
            return Err(RtError::InvalidCapacity);
        }
        let mut v = Vec::with_capacity(capacity);
        for _ in 0..capacity {
            v.push(BlockMeta::new());
        }
        Ok(BlockRegistry {
            metas: v.into_boxed_slice(),
            count: AtomicUsize::new(0),
        })
    }

    #[inline]
    pub fn capacity(&self) -> usize {
        self.metas.len()
    }
    #[inline]
    pub fn len(&self) -> usize {
        self.count.load(Ordering::Acquire)
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub fn get(&self, idx: usize) -> &BlockMeta {
        unsafe { self.metas.get_unchecked(idx) }
    }

    /// Append a block record. Single-writer; returns None when full.
    pub fn push(&self, guest_pc: u64, host_start: u64, host_end: u64) -> Option<usize> {
        let idx = self.count.load(Ordering::Relaxed);
        if idx >= self.metas.len() {
            return None;
        }
        let meta = &self.metas[idx];
        meta.guest_pc.store(guest_pc, Ordering::Relaxed);
        meta.host_start.store(host_start, Ordering::Relaxed);
        meta.host_end.store(host_end, Ordering::Relaxed);
        meta.alive.store(true, Ordering::Relaxed);
        meta.next_on_page.store(0, Ordering::Relaxed);
        // Publish the fully initialized record.
        self.count.store(idx + 1, Ordering::Release);
        Some(idx)
    }

    /// Lock-free binary search for the block containing `host_rip`.
    ///
    /// Manipulates only atomics, so it is safe from a signal handler.
    pub fn find_host(&self, host_rip: u64) -> Option<GuestLocation> {
        let n = self.count.load(Ordering::Acquire);
        if n == 0 {
            return None;
        }
        // Find last index with host_start <= host_rip.
        let mut lo = 0usize;
        let mut hi = n;
        while lo < hi {
            let mid = (lo + hi) / 2;
            let start = self.metas[mid].host_start.load(Ordering::Relaxed);
            if start <= host_rip {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        if lo == 0 {
            return None;
        }
        let idx = lo - 1;
        let meta = &self.metas[idx];
        let start = meta.host_start.load(Ordering::Relaxed);
        let end = meta.host_end.load(Ordering::Relaxed);
        if host_rip >= start && host_rip < end {
            Some(GuestLocation {
                guest_pc: meta.guest_pc.load(Ordering::Relaxed),
                host_start: start,
                host_end: end,
                offset: host_rip - start,
                block_index: idx,
                alive: meta.alive.load(Ordering::Acquire),
            })
        } else {
            None
        }
    }

    /// Reset the append cursor (used when the code cache is reset).
    pub fn reset(&self) {
        self.count.store(0, Ordering::Release);
    }

    /// Roll back the most recent push (single-writer rollback on error).
    pub fn rollback_push(&self, idx: usize) {
        debug_assert!(idx + 1 == self.count.load(Ordering::Relaxed));
        self.count.store(idx, Ordering::Release);
    }
}

// ===========================================================================
// Page table
// ===========================================================================

const PAGE_EMPTY: u64 = u64::MAX;
const PAGE_TOMB: u64 = u64::MAX - 1;

/// Bit 0 of `flags`: the page has PROT_WRITE stripped by us.
pub const PAGE_FLAG_PROTECTED: u64 = 1;
/// Original protection stored in bits 4..7.
pub const PAGE_PROT_SHIFT: u32 = 4;
pub const PAGE_PROT_MASK: u64 = 0xF;

pub struct PageEntry {
    /// Guest page number (`addr >> 12`).
    pub key: AtomicU64,
    /// Head of the intrusive block list (block index + 1; 0 = empty).
    pub head: AtomicU64,
    /// bit0: protected; bits 4..7: original PROT_* bits.
    pub flags: AtomicU64,
}

impl PageEntry {
    const fn new() -> Self {
        PageEntry {
            key: AtomicU64::new(PAGE_EMPTY),
            head: AtomicU64::new(0),
            flags: AtomicU64::new(0),
        }
    }

    #[inline]
    pub fn orig_prot(&self) -> i32 {
        ((self.flags.load(Ordering::Acquire) >> PAGE_PROT_SHIFT) & PAGE_PROT_MASK) as i32
    }
    #[inline]
    pub fn is_protected(&self) -> bool {
        self.flags.load(Ordering::Acquire) & PAGE_FLAG_PROTECTED != 0
    }
    #[inline]
    pub fn set_meta(&self, orig_prot: i32, protected: bool) {
        let v = ((orig_prot as u64 & PAGE_PROT_MASK) << PAGE_PROT_SHIFT)
            | if protected { PAGE_FLAG_PROTECTED } else { 0 };
        self.flags.store(v, Ordering::Release);
    }
    #[inline]
    pub fn clear_protected(&self) {
        self.flags.fetch_and(!PAGE_FLAG_PROTECTED, Ordering::AcqRel);
    }
    /// Clear the entry and mark its slot as a tombstone.
    #[inline]
    pub fn mark_tomb(&self) {
        self.head.store(0, Ordering::Relaxed);
        self.flags.store(0, Ordering::Relaxed);
        self.key.store(PAGE_TOMB, Ordering::Release);
    }
}

pub struct PageTable {
    entries: Box<[PageEntry]>,
    mask: usize,
    shift: u32,
}

unsafe impl Send for PageTable {}
unsafe impl Sync for PageTable {}

impl PageTable {
    /// `capacity` must be a power of two >= 8.
    pub fn new(capacity: usize) -> Result<Self, RtError> {
        if capacity < 8 || !capacity.is_power_of_two() {
            return Err(RtError::InvalidCapacity);
        }
        let mut v = Vec::with_capacity(capacity);
        for _ in 0..capacity {
            v.push(PageEntry::new());
        }
        Ok(PageTable {
            entries: v.into_boxed_slice(),
            mask: capacity - 1,
            shift: 64 - capacity.trailing_zeros(),
        })
    }

    #[inline]
    pub fn capacity(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    fn start_index(&self, page_num: u64) -> usize {
        let h = page_num.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        ((h >> self.shift) as usize) & self.mask
    }

    /// Lock-free lookup by page number. Signal-handler safe.
    #[inline]
    pub fn find(&self, page_num: u64) -> Option<&PageEntry> {
        let mut i = self.start_index(page_num);
        let cap = self.entries.len();
        for _ in 0..cap {
            let e = unsafe { self.entries.get_unchecked(i) };
            let k = e.key.load(Ordering::Acquire);
            if k == PAGE_EMPTY {
                return None;
            }
            if k != PAGE_TOMB && k == page_num {
                return Some(e);
            }
            i = (i + 1) & self.mask;
        }
        None
    }

    /// Single-writer find-or-insert. Returns (entry, newly_inserted).
    pub fn find_or_insert(&self, page_num: u64) -> Option<(&PageEntry, bool)> {
        if page_num == PAGE_EMPTY || page_num == PAGE_TOMB {
            return None;
        }
        let cap = self.entries.len();
        let mut i = self.start_index(page_num);
        let mut first_tomb: Option<usize> = None;
        for _ in 0..cap {
            let e = unsafe { self.entries.get_unchecked(i) };
            let k = e.key.load(Ordering::Acquire);
            if k == PAGE_EMPTY {
                let slot = first_tomb.unwrap_or(i);
                let e = unsafe { self.entries.get_unchecked(slot) };
                e.head.store(0, Ordering::Relaxed);
                e.flags.store(0, Ordering::Relaxed);
                e.key.store(page_num, Ordering::Release);
                return Some((e, true));
            }
            if k == PAGE_TOMB {
                if first_tomb.is_none() {
                    first_tomb = Some(i);
                }
            } else if k == page_num {
                return Some((e, false));
            }
            i = (i + 1) & self.mask;
        }
        if let Some(slot) = first_tomb {
            let e = unsafe { self.entries.get_unchecked(slot) };
            e.head.store(0, Ordering::Relaxed);
            e.flags.store(0, Ordering::Relaxed);
            e.key.store(page_num, Ordering::Release);
            return Some((e, true));
        }
        None
    }

    /// Live entries iteration (cold path; e.g. reset).
    pub fn for_each_live(&self, mut f: impl FnMut(u64, &PageEntry)) {
        for e in self.entries.iter() {
            let k = e.key.load(Ordering::Acquire);
            if k != PAGE_EMPTY && k != PAGE_TOMB {
                f(k, e);
            }
        }
    }

    /// Clear all slots (single-writer).
    pub fn clear(&self) {
        for e in self.entries.iter() {
            e.key.store(PAGE_EMPTY, Ordering::Release);
            e.head.store(0, Ordering::Relaxed);
            e.flags.store(0, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_host_lookup() {
        let r = BlockRegistry::new(64).unwrap();
        let b0 = r.push(0x1000, 0x10000, 0x10020).unwrap();
        let b1 = r.push(0x2000, 0x10020, 0x10080).unwrap();
        let b2 = r.push(0x3000, 0x10100, 0x10110).unwrap();
        assert_eq!(b0, 0);
        assert_eq!(b1, 1);
        assert_eq!(b2, 2);
        assert_eq!(r.len(), 3);
        assert_eq!(r.find_host(0x10000).unwrap().guest_pc, 0x1000);
        assert_eq!(r.find_host(0x1001f).unwrap().guest_pc, 0x1000);
        assert_eq!(r.find_host(0x1001f).unwrap().offset, 0x1f);
        assert_eq!(r.find_host(0x10020).unwrap().guest_pc, 0x2000);
        assert_eq!(r.find_host(0x1007f).unwrap().offset, 0x5f);
        assert_eq!(r.find_host(0x10100).unwrap().guest_pc, 0x3000);
        assert_eq!(r.find_host(0x10110), None);
        assert_eq!(r.find_host(0xffff), None);
        // Mark dead: still maps back (code still exists), but alive=false
        r.get(1).alive.store(false, Ordering::Release);
        let loc = r.find_host(0x10030).unwrap();
        assert!(!loc.alive);
        assert_eq!(loc.guest_pc, 0x2000);
        // reset
        r.reset();
        assert_eq!(r.len(), 0);
        assert_eq!(r.find_host(0x10000), None);
        // capacity
        let r = BlockRegistry::new(2).unwrap();
        assert!(r.push(1, 10, 20).is_some());
        assert!(r.push(2, 20, 30).is_some());
        assert!(r.push(3, 30, 40).is_none());
    }

    #[test]
    fn page_table_basic() {
        let pt = PageTable::new(64).unwrap();
        assert!(pt.find(0x1234).is_none());
        let (e, new) = pt.find_or_insert(0x1234).unwrap();
        assert!(new);
        assert_eq!(e.key.load(Ordering::Acquire), 0x1234);
        e.set_meta(0b011, true);
        assert_eq!(e.orig_prot(), 0b011);
        assert!(e.is_protected());
        let (e2, new2) = pt.find_or_insert(0x1234).unwrap();
        assert!(!new2);
        assert_eq!(e2.orig_prot(), 0b011);
        // Many pages including collisions
        for p in 0x2000u64..0x2000 + 40 {
            let (_e, _) = pt.find_or_insert(p).unwrap();
        }
        for p in 0x2000u64..0x2000 + 40 {
            assert!(pt.find(p).is_some(), "missing page {p:#x}");
        }
        // Remove/TOMB and reinsert
        let e = pt.find(0x1234).unwrap();
        e.flags.store(0, Ordering::Relaxed);
        e.key.store(PAGE_TOMB, Ordering::Release);
        assert!(pt.find(0x1234).is_none());
        let (_, new3) = pt.find_or_insert(0x1234).unwrap();
        assert!(new3);
        assert!(pt.find(0x1234).is_some());
        // for_each_live count
        let mut count = 0;
        pt.for_each_live(|_k, _e| count += 1);
        assert_eq!(count, 41);
        pt.clear();
        assert!(pt.find(0x1234).is_none());
        let mut count = 0;
        pt.for_each_live(|_k, _e| count += 1);
        assert_eq!(count, 0);
    }
}
