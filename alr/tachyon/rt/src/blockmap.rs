//! Guest PC -> host code lookup.
//!
//! Two structures live here:
//!
//! 1. [`BlockMap`]: a power-of-two open-addressed hash table with lock-free
//!    reads (Acquire loads, no locks, no allocation) and single-writer
//!    insert/remove. Deletion uses tombstones, so a reader never has to loop
//!    forever and concurrent insert/remove can only make a reader miss an entry
//!    (never return a torn one).
//!
//! 2. [`InlineCache`]: a tiny direct-mapped table meant to be probed directly
//!    by generated x86-64 code. Layout (documented for the code emitter):
//!
//!    ```text
//!    slot = base + idx * 16
//!    idx  = (((guest_pc >> 12) ^ (guest_pc >> 2)) & mask)
//!    [slot + 0] : u64 tag    (guest pc, 0 = empty)
//!    [slot + 8] : u64 target (host RX address to jmp to)
//!    ```
//!
//!    Writer protocol (single writer): tag=0; target=T; tag=pc.
//!    Reader protocol (generated code): double-check the tag.
//!
//!    ```text
//!    mov rax, [base + idx*16]          ; tag1
//!    cmp rax, r_pc
//!    jne miss
//!    mov rdx, [base + idx*16 + 8]      ; target
//!    mov rax, [base + idx*16]          ; tag2
//!    cmp rax, r_pc
//!    jne miss
//!    jmp rdx
//!    ```
//!
//!    The double tag check makes replacement safe without 16-byte atomics:
//!    the writer always clears the tag before changing the target.

use crate::RtError;
use core::sync::atomic::{AtomicU64, Ordering};

const EMPTY: u64 = u64::MAX;
const TOMB: u64 = u64::MAX - 1;

#[inline]
const fn hash64(v: u64) -> u64 {
    // Fibonacci-ish mix; cheap and good enough for 4-byte-aligned PCs.
    let x = v.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^ (x >> 29)
}

// ===========================================================================
// BlockMap
// ===========================================================================

pub struct BlockMap {
    keys: Box<[AtomicU64]>,
    vals: Box<[AtomicU64]>,
    mask: usize,
    shift: u32,
    live: AtomicU64,
    max_live: usize,
}

unsafe impl Send for BlockMap {}
unsafe impl Sync for BlockMap {}

impl BlockMap {
    /// `capacity` must be a power of two >= 8; at most `capacity / 2` live
    /// entries are allowed so probe chains stay short and EMPTY slots remain.
    pub fn new(capacity: usize) -> Result<Self, RtError> {
        if capacity < 8 || !capacity.is_power_of_two() {
            return Err(RtError::InvalidCapacity);
        }
        let mut keys = Vec::with_capacity(capacity);
        let mut vals = Vec::with_capacity(capacity);
        for _ in 0..capacity {
            keys.push(AtomicU64::new(EMPTY));
            vals.push(AtomicU64::new(0));
        }
        Ok(BlockMap {
            keys: keys.into_boxed_slice(),
            vals: vals.into_boxed_slice(),
            mask: capacity - 1,
            shift: 64 - capacity.trailing_zeros(),
            live: AtomicU64::new(0),
            max_live: capacity / 2,
        })
    }

    #[inline]
    pub fn capacity(&self) -> usize {
        self.keys.len()
    }
    #[inline]
    pub fn len(&self) -> usize {
        self.live.load(Ordering::Relaxed) as usize
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    fn start_index(&self, pc: u64) -> usize {
        ((hash64(pc >> 2) >> self.shift) as usize) & self.mask
    }

    /// Lock-free lookup. Returns the host code address (RX alias) for `pc`.
    #[inline]
    pub fn get(&self, pc: u64) -> Option<u64> {
        let mut i = self.start_index(pc);
        let cap = self.keys.len();
        for _ in 0..cap {
            let k = unsafe { self.keys.get_unchecked(i) }.load(Ordering::Acquire);
            if k == EMPTY {
                return None;
            }
            if k != TOMB && k == pc {
                let v = unsafe { self.vals.get_unchecked(i) }.load(Ordering::Acquire);
                return if v != 0 { Some(v) } else { None };
            }
            i = (i + 1) & self.mask;
        }
        None
    }

    /// Single-writer insert/replace. Returns Err(Full) if the load limit is hit.
    pub fn insert(&self, pc: u64, host_rx: u64) -> Result<(), RtError> {
        if pc == EMPTY || pc == TOMB {
            return Err(RtError::InvalidAddress);
        }
        if host_rx == 0 {
            return Err(RtError::InvalidAddress);
        }
        let cap = self.keys.len();
        let mut i = self.start_index(pc);
        let mut first_tomb: Option<usize> = None;
        for _ in 0..cap {
            let k = unsafe { self.keys.get_unchecked(i) }.load(Ordering::Acquire);
            if k == EMPTY {
                let live = self.live.load(Ordering::Relaxed);
                if live as usize >= self.max_live {
                    return Err(RtError::Full);
                }
                let slot = first_tomb.unwrap_or(i);
                // Write value before publishing the key.
                unsafe { self.vals.get_unchecked(slot) }.store(host_rx, Ordering::Relaxed);
                unsafe { self.keys.get_unchecked(slot) }.store(pc, Ordering::Release);
                self.live.store(live + 1, Ordering::Relaxed);
                return Ok(());
            }
            if k == TOMB {
                if first_tomb.is_none() {
                    first_tomb = Some(i);
                }
            } else if k == pc {
                // Replace value; key is already visible.
                unsafe { self.vals.get_unchecked(i) }.store(host_rx, Ordering::Release);
                return Ok(());
            }
            i = (i + 1) & self.mask;
        }
        // Table has no EMPTY slot (should not happen under load limit), but
        // a tombstone can still be reused.
        if let Some(slot) = first_tomb {
            let live = self.live.load(Ordering::Relaxed);
            if live as usize >= self.max_live {
                return Err(RtError::Full);
            }
            unsafe { self.vals.get_unchecked(slot) }.store(host_rx, Ordering::Relaxed);
            unsafe { self.keys.get_unchecked(slot) }.store(pc, Ordering::Release);
            self.live.store(live + 1, Ordering::Relaxed);
            return Ok(());
        }
        Err(RtError::Full)
    }

    /// Single-writer remove. Returns true if an entry was removed.
    pub fn remove(&self, pc: u64) -> bool {
        let cap = self.keys.len();
        let mut i = self.start_index(pc);
        for _ in 0..cap {
            let k = unsafe { self.keys.get_unchecked(i) }.load(Ordering::Acquire);
            if k == EMPTY {
                return false;
            }
            if k == pc {
                // Clear value first so a reader that sees the old key cannot
                // dereference a stale target; then mark the slot a tombstone.
                unsafe { self.vals.get_unchecked(i) }.store(0, Ordering::Release);
                unsafe { self.keys.get_unchecked(i) }.store(TOMB, Ordering::Release);
                self.live.fetch_sub(1, Ordering::Relaxed);
                // If the following slot is EMPTY the probe chain ends here, so
                // the tombstone can be reclaimed immediately.
                let next = (i + 1) & self.mask;
                if unsafe { self.keys.get_unchecked(next) }.load(Ordering::Acquire) == EMPTY {
                    unsafe { self.keys.get_unchecked(i) }.store(EMPTY, Ordering::Release);
                }
                return true;
            }
            i = (i + 1) & self.mask;
        }
        false
    }

    /// Clear all entries (single-writer; not safe with concurrent readers
    /// unless the caller knows they are stopped).
    pub fn clear(&self) {
        for k in self.keys.iter() {
            k.store(EMPTY, Ordering::Release);
        }
        for v in self.vals.iter() {
            v.store(0, Ordering::Release);
        }
        self.live.store(0, Ordering::Relaxed);
    }
}

// ===========================================================================
// InlineCache
// ===========================================================================

/// One direct-mapped inline cache slot. 16 bytes, 16-byte aligned.
/// Layout is part of the ABI with generated code: tag at +0, target at +8.
#[repr(C, align(16))]
pub struct InlineSlot {
    pub tag: AtomicU64,
    pub target: AtomicU64,
}

impl InlineSlot {
    const fn new() -> Self {
        InlineSlot {
            tag: AtomicU64::new(0),
            target: AtomicU64::new(0),
        }
    }
}

/// Slot index formula. Mirrored by generated code; must not change casually.
#[inline]
pub const fn inline_slot_index(pc: u64, mask: usize) -> usize {
    (((pc >> 12) ^ (pc >> 2)) as usize) & mask
}

#[repr(C, align(64))]
pub struct InlineCache {
    slots: Box<[InlineSlot]>,
    mask: usize,
}

unsafe impl Send for InlineCache {}
unsafe impl Sync for InlineCache {}

impl InlineCache {
    /// `capacity` (number of slots) must be a power of two >= 16.
    pub fn new(capacity: usize) -> Result<Self, RtError> {
        if capacity < 16 || !capacity.is_power_of_two() {
            return Err(RtError::InvalidCapacity);
        }
        let mut slots = Vec::with_capacity(capacity);
        for _ in 0..capacity {
            slots.push(InlineSlot::new());
        }
        Ok(InlineCache {
            slots: slots.into_boxed_slice(),
            mask: capacity - 1,
        })
    }

    #[inline]
    pub fn capacity(&self) -> usize {
        self.slots.len()
    }
    #[inline]
    pub fn mask(&self) -> usize {
        self.mask
    }
    #[inline]
    pub fn slot_size() -> usize {
        16
    }
    /// Base pointer for generated code. Always 16-byte aligned (`InlineSlot`
    /// alignment guarantees `Box<[InlineSlot]>` is at least 16-byte aligned).
    #[inline]
    pub fn base_ptr(&self) -> *const InlineSlot {
        self.slots.as_ptr()
    }
    #[inline]
    pub fn base_addr(&self) -> u64 {
        self.slots.as_ptr() as u64
    }
    #[inline]
    pub fn index_of(&self, pc: u64) -> usize {
        inline_slot_index(pc, self.mask)
    }
    #[inline]
    pub fn slot(&self, idx: usize) -> &InlineSlot {
        unsafe { self.slots.get_unchecked(idx) }
    }

    /// Rust-side probe using the same double-tag protocol as generated code.
    #[inline]
    pub fn lookup(&self, pc: u64) -> Option<u64> {
        if pc == 0 {
            return None;
        }
        let idx = self.index_of(pc);
        let slot = self.slot(idx);
        let tag1 = slot.tag.load(Ordering::Acquire);
        if tag1 != pc {
            return None;
        }
        let target = slot.target.load(Ordering::Acquire);
        let tag2 = slot.tag.load(Ordering::Acquire);
        if tag2 == pc && target != 0 {
            Some(target)
        } else {
            None
        }
    }

    /// Single-writer insert/replace with the tag=0 / target / tag=pc protocol.
    #[inline]
    pub fn insert(&self, pc: u64, host_rx: u64) {
        if pc == 0 {
            return;
        }
        let idx = self.index_of(pc);
        let slot = self.slot(idx);
        slot.tag.store(0, Ordering::Release);
        slot.target.store(host_rx, Ordering::Release);
        slot.tag.store(pc, Ordering::Release);
    }

    /// Clear all slots that hold a tag on `page` (page-aligned guest address).
    /// Safe to call from a signal handler (atomics only).
    pub fn invalidate_page(&self, page: u64) {
        let page = page & !0xFFF;
        for slot in self.slots.iter() {
            let t = slot.tag.load(Ordering::Acquire);
            if t != 0 && (t & !0xFFF) == page {
                slot.tag.store(0, Ordering::Release);
            }
        }
    }

    /// Clear every slot (cold path).
    pub fn clear(&self) {
        for slot in self.slots.iter() {
            slot.tag.store(0, Ordering::Release);
            slot.target.store(0, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    #[test]
    fn blockmap_basic_and_collisions() {
        let m = BlockMap::new(64).unwrap();
        assert_eq!(m.get(0x1000), None);
        // Insert many PCs (some collide in the table but all must be found).
        let pcs: Vec<u64> = (0..24).map(|i| 0x400000u64 + i * 0x100).collect();
        for (i, &pc) in pcs.iter().enumerate() {
            m.insert(pc, 0x10000 + i as u64 * 16).unwrap();
        }
        assert_eq!(m.len(), 24);
        for (i, &pc) in pcs.iter().enumerate() {
            assert_eq!(m.get(pc), Some(0x10000 + i as u64 * 16));
        }
        assert_eq!(m.get(0x999999), None);
        // Replace
        m.insert(pcs[3], 0xABCDEF).unwrap();
        assert_eq!(m.get(pcs[3]), Some(0xABCDEF));
        assert_eq!(m.len(), 24);
        // Remove and lookups on both existing and absent keys still work
        assert!(m.remove(pcs[5]));
        assert_eq!(m.get(pcs[5]), None);
        assert!(!m.remove(pcs[5]));
        for (i, &pc) in pcs.iter().enumerate() {
            if i == 5 {
                continue;
            }
            assert_eq!(m.get(pc), Some(if i == 3 { 0xABCDEF } else { 0x10000 + i as u64 * 16 }));
        }
        // Re-insert the removed key (tombstone reuse)
        m.insert(pcs[5], 0x12345).unwrap();
        assert_eq!(m.get(pcs[5]), Some(0x12345));
        assert_eq!(m.len(), 24);
        // Fill to capacity/2 then Full
        let mut pc = 0x800000u64;
        while m.insert(pc, 0x5555).is_ok() {
            pc += 0x100;
        }
        assert!(m.len() <= 32);
        assert_eq!(m.insert(pc, 0x5555), Err(RtError::Full));
        // Existing key still replaceable at full load
        m.insert(pcs[0], 0x7777).unwrap();
        assert_eq!(m.get(pcs[0]), Some(0x7777));
        // clear
        m.clear();
        assert_eq!(m.len(), 0);
        assert_eq!(m.get(pcs[0]), None);
    }

    #[test]
    fn blockmap_many_insert_remove_churn() {
        let m = BlockMap::new(1024).unwrap();
        for round in 0..50u64 {
            for i in 0..40u64 {
                let pc = 0x100000 + round * 0x10000 + i * 4;
                m.insert(pc, 0x9000 + i).unwrap();
            }
            for i in 0..40u64 {
                let pc = 0x100000 + round * 0x10000 + i * 4;
                assert_eq!(m.get(pc), Some(0x9000 + i));
                assert!(m.remove(pc));
            }
        }
        assert_eq!(m.len(), 0);
    }

    #[test]
    fn blockmap_concurrent_reader_single_writer() {
        let m = Arc::new(BlockMap::new(2048).unwrap());
        let stop = Arc::new(AtomicBool::new(false));
        let n = 300u64;
        let mut readers = Vec::new();
        for _ in 0..3 {
            let m = m.clone();
            let stop = stop.clone();
            readers.push(std::thread::spawn(move || {
                let mut found = 0u64;
                while !stop.load(Ordering::Relaxed) {
                    for i in 0..n {
                        let pc = 0x200000 + i * 0x40;
                        if let Some(v) = m.get(pc) {
                            assert_eq!(v, 0xC000 + i);
                            found += 1;
                        }
                    }
                }
                found
            }));
        }
        for i in 0..n {
            m.insert(0x200000 + i * 0x40, 0xC000 + i).unwrap();
        }
        // Let readers observe entries, then remove half while they run.
        std::thread::sleep(std::time::Duration::from_millis(10));
        for i in (0..n).step_by(2) {
            assert!(m.remove(0x200000 + i * 0x40));
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        stop.store(true, Ordering::Relaxed);
        let total: u64 = readers.into_iter().map(|h| h.join().unwrap()).sum();
        assert!(total > 0);
        // Final state
        for i in 0..n {
            let pc = 0x200000 + i * 0x40;
            if i % 2 == 0 {
                assert_eq!(m.get(pc), None);
            } else {
                assert_eq!(m.get(pc), Some(0xC000 + i));
            }
        }
    }

    #[test]
    fn inline_cache_layout_and_protocol() {
        let c = InlineCache::new(64).unwrap();
        assert_eq!(c.mask(), 63);
        assert_eq!(InlineCache::slot_size(), 16);
        assert_eq!(c.base_addr() % 16, 0);
        assert_eq!(core::mem::size_of::<InlineSlot>(), 16);
        assert_eq!(core::mem::offset_of!(InlineSlot, tag), 0);
        assert_eq!(core::mem::offset_of!(InlineSlot, target), 8);
        // Index formula properties
        assert_eq!(inline_slot_index(0x401000, 63), inline_slot_index(0x401000, 63));
        assert!(inline_slot_index(0x401000, 63) < 64);
        // Insert/lookup
        c.insert(0x401000, 0x700000);
        assert_eq!(c.lookup(0x401000), Some(0x700000));
        assert_eq!(c.lookup(0x401004), None);
        assert_eq!(c.lookup(0), None);
        // Index formula matches Rust probe: directly poke raw slot
        let idx = c.index_of(0x401000);
        assert_eq!(idx, inline_slot_index(0x401000, 63));
        let raw = unsafe { &*c.base_ptr().add(idx) };
        assert_eq!(raw.tag.load(Ordering::Acquire), 0x401000);
        assert_eq!(raw.target.load(Ordering::Acquire), 0x700000);
        // Collision overwrites the slot
        let collide = {
            let mut x = 0x800000u64;
            while c.index_of(x) != idx || x == 0x401000 {
                x += 4;
            }
            x
        };
        c.insert(collide, 0x800000);
        assert_eq!(c.index_of(collide), idx);
        assert_eq!(c.lookup(collide), Some(0x800000));
        assert_eq!(c.lookup(0x401000), None);
        // Invalidate page
        c.insert(0x402008, 0x900000);
        let other_page = {
            let mut x = 0x500000u64;
            while c.index_of(x) == c.index_of(0x402008) {
                x += 4;
            }
            x
        };
        c.insert(other_page, 0xA00000);
        c.invalidate_page(0x402000);
        assert_eq!(c.lookup(0x402008), None);
        assert_eq!(c.lookup(other_page), Some(0xA00000));
        c.clear();
        assert_eq!(c.lookup(other_page), None);
    }

    #[test]
    fn inline_cache_matches_generated_code_hash() {
        // The documented formula: ((pc >> 12) ^ (pc >> 2)) & mask
        for pc in [0x1000u64, 0x7f1234567000, 0x401234, 0xdeadbeef000] {
            let mask = 0xFFFusize;
            let a = inline_slot_index(pc, mask);
            let b = (((pc >> 12) ^ (pc >> 2)) as usize) & mask;
            assert_eq!(a, b);
        }
    }
}
