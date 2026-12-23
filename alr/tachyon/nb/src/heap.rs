//! The translator's own heap.
//!
//! A game's garbage collector freezes the other threads wherever they are, possibly inside the
//! system allocator, and takes care not to allocate until it has let them go. But the collecting
//! thread is itself translated, and translating allocates: from the system's heap that could wait
//! for a frozen thread forever. Nobody is frozen while holding this heap's locks (see
//! [`tachyon_core::hold`]).

use std::alloc::{GlobalAlloc, Layout};
use std::sync::Mutex;
use tachyon_core::hold::Hold;

/// Blocks of 16 bytes up to 64 KiB in powers of two; anything larger is a mapping of its own.
const CLASSES: usize = 13;
const LARGEST: usize = 16 << (CLASSES - 1);
const CHUNK: usize = 1 << 20;
const PAGE: usize = 4096;

struct Class {
    /// Free blocks, each holding the address of the next.
    free: usize,
    /// Never used part of the newest chunk.
    fresh: usize,
    end: usize,
}

struct Heap([Mutex<Class>; CLASSES]);

#[cfg_attr(target_os = "android", global_allocator)]
static HEAP: Heap = Heap([const { Mutex::new(Class { free: 0, fresh: 0, end: 0 }) }; CLASSES]);

extern "C" {
    fn mmap(addr: usize, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> usize;
    fn munmap(addr: usize, len: usize) -> i32;
    fn mremap(addr: usize, old: usize, new: usize, flags: i32, ...) -> usize;
}

fn map(len: usize) -> usize {
    // SAFETY: a new private anonymous mapping.
    let p = unsafe { mmap(0, len, 3, 0x22, -1, 0) };
    if p == usize::MAX { 0 } else { p }
}

fn pages(size: usize) -> usize {
    size.next_multiple_of(PAGE)
}

/// The class that fits `layout`, or None for a mapping of its own. Blocks are aligned to their size.
fn class_of(layout: &Layout) -> Option<usize> {
    let size = layout.size().max(layout.align()).max(16);
    (size <= LARGEST).then(|| size.next_power_of_two().trailing_zeros() as usize - 4)
}

// SAFETY: every block belongs to one class list or is a mapping, decided by its layout alone.
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let Some(c) = class_of(&layout) else {
            return if layout.align() <= PAGE { map(pages(layout.size())) as *mut u8 } else { std::ptr::null_mut() };
        };
        let _hold = Hold::new();
        let mut class = self.0[c].lock().unwrap_or_else(|e| e.into_inner());
        if class.free != 0 {
            let p = class.free;
            class.free = *(p as *const usize);
            return p as *mut u8;
        }
        let size = 16 << c;
        if class.fresh == class.end {
            // Page alignment covers blocks up to a page; larger ones need the chunk aligned.
            let p = map(CHUNK + LARGEST);
            if p == 0 {
                return std::ptr::null_mut();
            }
            class.fresh = p.next_multiple_of(LARGEST);
            class.end = class.fresh + CHUNK;
        }
        let p = class.fresh;
        class.fresh += size;
        p as *mut u8
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let p = self.alloc(layout);
        // A mapping is zero already, and touching it would use up its pages.
        if !p.is_null() && class_of(&layout).is_some() {
            std::ptr::write_bytes(p, 0, layout.size());
        }
        p
    }

    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        let Some(c) = class_of(&layout) else {
            munmap(p as usize, pages(layout.size()));
            return;
        };
        let _hold = Hold::new();
        let mut class = self.0[c].lock().unwrap_or_else(|e| e.into_inner());
        *(p as *mut usize) = class.free;
        class.free = p as usize;
    }

    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let new = Layout::from_size_align_unchecked(size, layout.align());
        match (class_of(&layout), class_of(&new)) {
            (Some(a), Some(b)) if a == b => return p,
            (None, None) => {
                let q = mremap(p as usize, pages(layout.size()), pages(size), 1); // MREMAP_MAYMOVE
                return if q == usize::MAX { std::ptr::null_mut() } else { q as *mut u8 };
            }
            _ => {}
        }
        let q = self.alloc(new);
        if !q.is_null() {
            std::ptr::copy_nonoverlapping(p, q, layout.size().min(size));
            self.dealloc(p, layout);
        }
        q
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_keep_their_contents_and_do_not_overlap() {
        let threads: Vec<_> = (0..4u64)
            .map(|t| std::thread::spawn(move || {
                let mut live: Vec<(*mut u8, Layout, u8)> = Vec::new();
                let mut r = t + 1;
                for i in 0..20_000u64 {
                    r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    let size = 1 + (r >> 33) as usize % if i % 50 == 0 { 300_000 } else { 3000 };
                    let align = 1 << ((r >> 20) % 8);
                    let layout = Layout::from_size_align(size, align).unwrap();
                    unsafe {
                        if live.len() > 200 {
                            let (p, l, tag) = live.swap_remove((r >> 40) as usize % 200);
                            assert!((0..l.size()).step_by(97).all(|i| *p.add(i) == tag));
                            let q = HEAP.realloc(p, l, size);
                            assert!((0..l.size().min(size)).step_by(97).all(|i| *q.add(i) == tag));
                            HEAP.dealloc(q, Layout::from_size_align(size, l.align()).unwrap());
                        }
                        let p = HEAP.alloc_zeroed(layout);
                        assert!(p as usize % align == 0 && (0..size).step_by(97).all(|i| *p.add(i) == 0));
                        std::ptr::write_bytes(p, i as u8, size);
                        live.push((p, layout, i as u8));
                    }
                }
            }))
            .collect();
        threads.into_iter().for_each(|t| t.join().unwrap());
    }
}
