//! Runtime facade tying together the code cache, block maps, page tracking,
//! signal handling and trampoline.

use crate::blockmap::{BlockMap, InlineCache};
use crate::codecache::CodeCache;
use crate::libc::*;
use crate::mem::{page_protection, PAGE_MASK, PAGE_SIZE};
use crate::registry::{
    BlockRegistry, GuestLocation, PageEntry, PageTable, PAGE_FLAG_PROTECTED, PAGE_PROT_MASK,
    PAGE_PROT_SHIFT,
};
use crate::signal::{self, FaultHook, SignalState};
use crate::trampoline::Trampoline;
use crate::RtError;
use core::sync::atomic::{AtomicU64, Ordering};

/// Return value of a [`FaultHook`]: fault handled, resume.
pub const FAULT_HANDLED: i32 = 0;
/// Return value of a [`FaultHook`]: chain to the previous signal handler.
pub const FAULT_FALLBACK: i32 = 1;

// ---------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct RuntimeConfig {
    /// Virtual size of the executable code cache (sparse; memfd pages are
    /// only allocated when written).
    pub cache_size: usize,
    /// Power-of-two capacity of the guest pc -> host code hash table.
    pub blockmap_capacity: usize,
    /// Maximum number of block metadata records (one per emitted block).
    pub registry_capacity: usize,
    /// Power-of-two capacity of the guest page table (pages with blocks).
    pub page_table_capacity: usize,
    /// Power-of-two number of direct-mapped inline cache slots.
    pub inline_capacity: usize,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        RuntimeConfig {
            cache_size: 64 * 1024 * 1024,
            blockmap_capacity: 1 << 18,
            registry_capacity: 1 << 18,
            page_table_capacity: 1 << 14,
            inline_capacity: 4096,
        }
    }
}

// ---------------------------------------------------------------------------
// Stats
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct Stats {
    pub blocks_added: AtomicU64,
    pub blocks_invalidated: AtomicU64,
    pub page_invalidations: AtomicU64,
    pub pages_write_protected: AtomicU64,
    pub pages_unprotected: AtomicU64,
    pub faults_total: AtomicU64,
    pub guest_write_faults: AtomicU64,
    pub hook_faults: AtomicU64,
    pub fallback_faults: AtomicU64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StatsSnapshot {
    pub blocks_added: u64,
    pub blocks_invalidated: u64,
    pub page_invalidations: u64,
    pub pages_write_protected: u64,
    pub pages_unprotected: u64,
    pub faults_total: u64,
    pub guest_write_faults: u64,
    pub hook_faults: u64,
    pub fallback_faults: u64,
}

impl Stats {
    pub fn snapshot(&self) -> StatsSnapshot {
        StatsSnapshot {
            blocks_added: self.blocks_added.load(Ordering::Relaxed),
            blocks_invalidated: self.blocks_invalidated.load(Ordering::Relaxed),
            page_invalidations: self.page_invalidations.load(Ordering::Relaxed),
            pages_write_protected: self.pages_write_protected.load(Ordering::Relaxed),
            pages_unprotected: self.pages_unprotected.load(Ordering::Relaxed),
            faults_total: self.faults_total.load(Ordering::Relaxed),
            guest_write_faults: self.guest_write_faults.load(Ordering::Relaxed),
            hook_faults: self.hook_faults.load(Ordering::Relaxed),
            fallback_faults: self.fallback_faults.load(Ordering::Relaxed),
        }
    }

    fn reset(&self) {
        self.blocks_added.store(0, Ordering::Relaxed);
        self.blocks_invalidated.store(0, Ordering::Relaxed);
        self.page_invalidations.store(0, Ordering::Relaxed);
        self.pages_write_protected.store(0, Ordering::Relaxed);
        self.pages_unprotected.store(0, Ordering::Relaxed);
        self.faults_total.store(0, Ordering::Relaxed);
        self.guest_write_faults.store(0, Ordering::Relaxed);
        self.hook_faults.store(0, Ordering::Relaxed);
        self.fallback_faults.store(0, Ordering::Relaxed);
    }
}

// ---------------------------------------------------------------------------
// RuntimeCore (stable address; pointed to by the signal handler)
// ---------------------------------------------------------------------------

pub struct RuntimeCore {
    pub cache: CodeCache,
    pub blocks: BlockMap,
    pub registry: BlockRegistry,
    pub pages: PageTable,
    pub inline: InlineCache,
    pub trampoline: Trampoline,
    /// Code-cache cursor just past the trampoline stubs; blocks start here
    /// and `reset` rewinds the cache to this offset without clobbering them.
    trampoline_end: usize,
    pub signal: SignalState,
    pub stats: Stats,
}

impl RuntimeCore {
    fn new(cfg: RuntimeConfig) -> Result<Self, RtError> {
        let cache = CodeCache::new(cfg.cache_size)?;
        let trampoline = Trampoline::emit(&cache)?;
        let trampoline_end = cache.cursor();
        let blocks = BlockMap::new(cfg.blockmap_capacity)?;
        let registry = BlockRegistry::new(cfg.registry_capacity)?;
        let pages = PageTable::new(cfg.page_table_capacity)?;
        let inline = InlineCache::new(cfg.inline_capacity)?;
        Ok(RuntimeCore {
            cache,
            blocks,
            registry,
            pages,
            inline,
            trampoline,
            trampoline_end,
            signal: SignalState::new(),
            stats: Stats::default(),
        })
    }

    /// Ensure the guest page containing `pc` has a page-table entry and, if
    /// writable, is write-protected.
    fn ensure_page_tracked(&self, pc: u64) -> Result<(), RtError> {
        let page = pc & PAGE_MASK;
        let page_num = page >> 12;
        let (entry, is_new) = self
            .pages
            .find_or_insert(page_num)
            .ok_or(RtError::PageTableFull)?;
        if !is_new {
            return Ok(());
        }
        let orig = match page_protection(page) {
            Some(p) => p,
            None => {
                entry.mark_tomb();
                return Err(RtError::Unmapped);
            }
        };
        if orig & PROT_WRITE != 0 {
            // Publish protected flag before mprotect so a racing fault on
            // another thread is recognized.
            entry.set_meta(orig, true);
            if let Err(e) = crate::mem::protect(page, PAGE_SIZE, orig & !PROT_WRITE) {
                entry.mark_tomb();
                return Err(e);
            }
            self.stats.pages_write_protected.fetch_add(1, Ordering::Relaxed);
        } else {
            entry.set_meta(orig, false);
        }
        Ok(())
    }

    /// Emit a block for `guest_pc` into the code cache and register it in all
    /// lookup structures; write-protect the guest page if it was writable.
    pub fn add_block(&self, guest_pc: u64, code: &[u8]) -> Result<BlockHandle, RtError> {
        self.ensure_page_tracked(guest_pc)?;

        let page_num = (guest_pc & PAGE_MASK) >> 12;
        let alloc = match self.cache.alloc(code.len(), 16) {
            Some(a) => a,
            None => {
                self.untrack_if_empty(page_num);
                return Err(RtError::OutOfCache);
            }
        };
        if !code.is_empty() && self.cache.write(alloc.offset, code).is_none() {
            self.untrack_if_empty(page_num);
            return Err(RtError::OutOfCache);
        }
        self.cache.flush();

        let rx = alloc.rx_addr();
        let rw = alloc.rw_addr();
        let end = rx + alloc.len as u64;
        let bidx = match self.registry.push(guest_pc, rx, end) {
            Some(i) => i,
            None => {
                self.untrack_if_empty(page_num);
                return Err(RtError::OutOfRegistry);
            }
        };
        if let Err(e) = self.blocks.insert(guest_pc, rx) {
            self.registry.rollback_push(bidx);
            self.untrack_if_empty(page_num);
            return Err(e);
        }

        // Link the block into the guest page's intrusive list. Single-writer.
        if let Some(entry) = self.pages.find(page_num) {
            let meta = self.registry.get(bidx);
            let old = entry.head.load(Ordering::Acquire);
            meta.next_on_page.store(old, Ordering::Relaxed);
            entry.head.store(bidx as u64 + 1, Ordering::Release);
        }

        self.inline.insert(guest_pc, rx);
        self.stats.blocks_added.fetch_add(1, Ordering::Relaxed);
        Ok(BlockHandle {
            guest_pc,
            host_rx: rx,
            host_rw: rw,
            code_offset: alloc.offset,
            code_len: alloc.len,
            block_index: bidx,
            guest_page: guest_pc & PAGE_MASK,
        })
    }

    /// Invalidate all blocks on the page described by `entry`, restore the
    /// page's original protection, and remove the page-table entry.
    ///
    /// Signal-handler safe: uses atomics and a raw mprotect syscall only.
    pub fn invalidate_page_entry(&self, page_num: u64, entry: &PageEntry) {
        let page = page_num << 12;
        let head = entry.head.swap(0, Ordering::AcqRel);
        let mut cur = head;
        let mut n = 0u64;
        let max = self.registry.capacity() as u64;
        while cur != 0 && n < max {
            let idx = (cur - 1) as usize;
            if idx >= self.registry.capacity() {
                break;
            }
            let meta = self.registry.get(idx);
            let next = meta.next_on_page.load(Ordering::Acquire);
            meta.next_on_page.store(0, Ordering::Relaxed);
            meta.alive.store(false, Ordering::Release);
            let gpc = meta.guest_pc.load(Ordering::Relaxed);
            self.blocks.remove(gpc);
            n += 1;
            cur = next;
        }
        self.inline.invalidate_page(page);
        let flags = entry.flags.load(Ordering::Acquire);
        if flags & PAGE_FLAG_PROTECTED != 0 {
            let orig = ((flags >> PAGE_PROT_SHIFT) & PAGE_PROT_MASK) as i32;
            unsafe {
                raw_mprotect(page, PAGE_SIZE, orig);
            }
            self.stats.pages_unprotected.fetch_add(1, Ordering::Relaxed);
        }
        entry.mark_tomb();
        self.stats.page_invalidations.fetch_add(1, Ordering::Relaxed);
        self.stats
            .blocks_invalidated
            .fetch_add(n, Ordering::Relaxed);
    }

    /// Error-path rollback: if the page has no blocks and we newly protected
    /// it, restore its protection and drop the page-table entry.
    fn untrack_if_empty(&self, page_num: u64) {
        if let Some(entry) = self.pages.find(page_num) {
            if entry.head.load(Ordering::Acquire) != 0 {
                return;
            }
            let flags = entry.flags.load(Ordering::Acquire);
            if flags & PAGE_FLAG_PROTECTED != 0 {
                let orig = ((flags >> PAGE_PROT_SHIFT) & PAGE_PROT_MASK) as i32;
                unsafe {
                    raw_mprotect(page_num << 12, PAGE_SIZE, orig);
                }
                self.stats.pages_write_protected.fetch_sub(1, Ordering::Relaxed);
            }
            entry.mark_tomb();
        }
    }

    /// Invalidate a single guest page (takes a page-aligned address).
    pub fn invalidate_page(&self, page_addr: u64) {
        let page = page_addr & PAGE_MASK;
        let page_num = page >> 12;
        if let Some(entry) = self.pages.find(page_num) {
            if entry.key.load(Ordering::Acquire) == page_num {
                self.invalidate_page_entry(page_num, entry);
            }
        }
    }

    /// Invalidate all blocks whose guest PC starts inside `[addr, addr+len)`.
    /// This is the hook for guest `IC IVAU` / `__clear_cache`.
    pub fn invalidate_range(&self, addr: u64, len: usize) {
        if len == 0 {
            return;
        }
        let start = addr & PAGE_MASK;
        let end = match addr.checked_add(len as u64) {
            Some(e) => (e + PAGE_SIZE as u64 - 1) & PAGE_MASK,
            None => u64::MAX & PAGE_MASK,
        };
        let mut page = start;
        while page < end {
            self.invalidate_page(page);
            if page == u64::MAX & PAGE_MASK {
                break;
            }
            page = page.wrapping_add(PAGE_SIZE as u64);
        }
    }

    /// Invalidate everything, restore guest page protections, clear lookup
    /// tables and rewind the code cache. Stats are reset too.
    pub fn reset(&self) {
        self.pages
            .for_each_live(|page_num, entry| self.invalidate_page_entry(page_num, entry));
        self.pages.clear();
        self.blocks.clear();
        self.registry.reset();
        self.inline.clear();
        self.cache.reset_to(self.trampoline_end);
        self.stats.reset();
    }

    #[inline]
    pub fn lookup(&self, guest_pc: u64) -> Option<u64> {
        self.blocks.get(guest_pc)
    }

    #[inline]
    pub fn lookup_inline(&self, guest_pc: u64) -> Option<u64> {
        self.inline.lookup(guest_pc)
    }

    #[inline]
    pub fn host_to_guest(&self, host_rip: u64) -> Option<GuestLocation> {
        self.registry.find_host(host_rip)
    }
}

// ---------------------------------------------------------------------------
// BlockHandle
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockHandle {
    pub guest_pc: u64,
    /// Host address to execute (RX alias).
    pub host_rx: u64,
    /// Host address to write/rewrite (RW alias).
    pub host_rw: u64,
    pub code_offset: usize,
    pub code_len: usize,
    pub block_index: usize,
    pub guest_page: u64,
}

// ---------------------------------------------------------------------------
// Runtime
// ---------------------------------------------------------------------------

/// Owns a heap-allocated [`RuntimeCore`] so its address stays stable when the
/// `Runtime` value is moved (required for the signal handler's global pointer).
pub struct Runtime {
    core: Box<RuntimeCore>,
}

impl Runtime {
    pub fn new(cfg: RuntimeConfig) -> Result<Self, RtError> {
        Ok(Runtime {
            core: Box::new(RuntimeCore::new(cfg)?),
        })
    }

    pub fn new_default() -> Result<Self, RtError> {
        Self::new(RuntimeConfig::default())
    }

    #[inline]
    pub fn core(&self) -> &RuntimeCore {
        &self.core
    }

    /// Emit a block. `code` is copied into the executable cache; `guest_pc`
    /// must lie in a mapped guest page (it will be write-protected if writable).
    pub fn add_block(&self, guest_pc: u64, code: &[u8]) -> Result<BlockHandle, RtError> {
        self.core.add_block(guest_pc, code)
    }

    /// Fast guest pc -> host RX address lookup (lock-free).
    #[inline]
    pub fn lookup(&self, guest_pc: u64) -> Option<u64> {
        self.core.lookup(guest_pc)
    }

    /// Direct-mapped inline cache lookup (what generated code probes).
    #[inline]
    pub fn lookup_inline(&self, guest_pc: u64) -> Option<u64> {
        self.core.lookup_inline(guest_pc)
    }

    /// Map a host RIP back to the guest block containing it.
    #[inline]
    pub fn host_to_guest(&self, host_rip: u64) -> Option<GuestLocation> {
        self.core.host_to_guest(host_rip)
    }

    #[inline]
    pub fn cache(&self) -> &CodeCache {
        &self.core.cache
    }
    #[inline]
    pub fn blockmap(&self) -> &BlockMap {
        &self.core.blocks
    }
    #[inline]
    pub fn registry(&self) -> &BlockRegistry {
        &self.core.registry
    }
    #[inline]
    pub fn page_table(&self) -> &PageTable {
        &self.core.pages
    }
    #[inline]
    pub fn inline_cache(&self) -> &InlineCache {
        &self.core.inline
    }
    #[inline]
    pub fn trampoline(&self) -> &Trampoline {
        &self.core.trampoline
    }

    /// Invalidate all blocks on the guest page containing `page_addr`.
    pub fn invalidate_page(&self, page_addr: u64) {
        self.core.invalidate_page(page_addr);
    }

    /// Invalidate all blocks in `[addr, addr+len)` (IC IVAU / __clear_cache).
    pub fn invalidate_range(&self, addr: u64, len: usize) {
        self.core.invalidate_range(addr, len);
    }

    /// Reset the whole runtime (code cache, maps, protections, stats).
    pub fn reset(&self) {
        self.core.reset();
    }

    pub fn install_signal_handlers(&self) -> Result<(), RtError> {
        self.core.signal.install(&self.core)
    }

    pub fn uninstall_signal_handlers(&self) {
        self.core.signal.uninstall(&self.core)
    }

    pub fn set_fault_hook(&self, hook: Option<FaultHook>) {
        self.core.signal.set_hook(hook);
    }

    pub fn signals_installed(&self) -> bool {
        self.core.signal.is_installed()
    }

    pub fn stats(&self) -> StatsSnapshot {
        self.core.stats.snapshot()
    }

    /// Most recent handled fault (see [`signal::last_fault`]).
    pub fn last_fault(&self) -> Option<signal::FaultSummary> {
        signal::last_fault()
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        if self.core.signal.is_installed() {
            self.core.signal.uninstall(&self.core);
        }
        // Restore write permissions on guest pages we protected.
        self.core.reset();
    }
}
