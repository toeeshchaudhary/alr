//! Code the guest makes at run time (a JIT, a packer, a syscall stub written into fresh memory).
//!
//! The loader knows the libraries it mapped. Anything else a guest calls would be taken for host
//! code and run as x86-64, so pages the guest itself makes executable are recorded here. Every
//! guest mmap/mprotect/munmap/mremap, by libc or by `svc`, goes through [`syscall`].
//! [`is_code`] runs on guest -> host transitions and in signal handlers: no locks.

use std::sync::atomic::{AtomicPtr, AtomicU8, Ordering};

const PAGE: u64 = 4096;
const PROT_EXEC: u64 = 4;
const MAP_ANONYMOUS: u64 = 0x20;
/// 32 KiB, one bit per page: 1 GiB of address space.
const LEAF_BYTES: usize = 1 << 15;
const LEAF_SHIFT: u32 = 30;
static LEAVES: [AtomicPtr<AtomicU8>; 1 << 17] = [const { AtomicPtr::new(std::ptr::null_mut()) }; 1 << 17];

fn leaf(addr: u64) -> Option<&'static AtomicPtr<AtomicU8>> {
    LEAVES.get((addr >> LEAF_SHIFT) as usize)
}

fn bit(leaf: *mut AtomicU8, addr: u64) -> (&'static AtomicU8, u8) {
    let page = (addr / PAGE) as usize & (LEAF_BYTES * 8 - 1);
    // SAFETY: a published leaf has LEAF_BYTES bytes and is never freed.
    (unsafe { &*leaf.add(page / 8) }, 1 << (page % 8))
}

/// Whether the guest made the page of `addr` executable itself.
#[inline]
pub fn is_code(addr: u64) -> bool {
    let Some(l) = leaf(addr) else { return false };
    let l = l.load(Ordering::Acquire);
    if l.is_null() {
        return false;
    }
    let (byte, mask) = bit(l, addr);
    byte.load(Ordering::Acquire) & mask != 0
}

fn mark(start: u64, end: u64) {
    for addr in (start & !(PAGE - 1)..end).step_by(PAGE as usize) {
        let Some(slot) = leaf(addr) else { return };
        if slot.load(Ordering::Acquire).is_null() {
            let new = Box::into_raw(vec![0u8; LEAF_BYTES].into_boxed_slice()) as *mut AtomicU8;
            if slot.compare_exchange(std::ptr::null_mut(), new, Ordering::AcqRel, Ordering::Acquire).is_err() {
                // SAFETY: just allocated above and not published.
                drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(new as *mut u8, LEAF_BYTES)) });
            }
        }
        let (byte, mask) = bit(slot.load(Ordering::Acquire), addr);
        byte.fetch_or(mask, Ordering::AcqRel);
    }
    // A host library may have been here: translated code calls those directly.
    crate::jit::invalidate_code_range(start, end - start);
}

fn clear(start: u64, end: u64) {
    let mut addr = start & !(PAGE - 1);
    while addr < end {
        let Some(slot) = leaf(addr) else { return };
        let l = slot.load(Ordering::Acquire);
        if l.is_null() {
            addr = ((addr >> LEAF_SHIFT) + 1) << LEAF_SHIFT;
            continue;
        }
        let (byte, mask) = bit(l, addr);
        if byte.load(Ordering::Relaxed) & mask != 0 {
            byte.fetch_and(!mask, Ordering::AcqRel);
        }
        addr += PAGE;
    }
}

/// The parts of `[start, end)` that hold no code yet: private data, not a file. The guest may also
/// change the protection of host code (to patch or check libc), which must stay host code.
fn plain_memory(start: u64, end: u64) -> Vec<(u64, u64)> {
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap_or_default();
    maps.lines()
        .filter_map(|line| {
            let mut f = line.split_ascii_whitespace();
            let (range, perms, inode) = (f.next()?, f.next()?, f.nth(2)?);
            let (lo, hi) = range.split_once('-')?;
            let lo = u64::from_str_radix(lo, 16).ok()?.max(start);
            let hi = u64::from_str_radix(hi, 16).ok()?.min(end);
            (lo < hi && inode == "0" && !perms.contains('x')).then_some((lo, hi))
        })
        .collect()
}

fn round_up(addr: u64) -> u64 {
    addr.saturating_add(PAGE - 1) & !(PAGE - 1)
}

/// A guest system call (arm64 number), keeping track of the executable memory it makes. Dropping
/// stale translations is the caller's part.
///
/// # Safety
/// As the system call itself.
pub unsafe fn syscall(nr: u64, args: [u64; 6]) -> isize {
    let end = round_up(args[0].saturating_add(args[1]));
    // mprotect, pkey_mprotect: look before the protection changes.
    let fresh = if matches!(nr, 226 | 288) && args[2] & PROT_EXEC != 0 && args[1] != 0 {
        plain_memory(args[0], end)
    } else {
        Vec::new()
    };
    let moved_code = nr == 216 && is_code(args[0]);
    if nr == 215 {
        // Before: once unmapped, another thread's mapping may take the place.
        clear(args[0], end);
    }
    let r = tachyon_sys::translate_and_call(nr, args);
    if (-4095..0).contains(&r) {
        return r;
    }
    match nr {
        222 => {
            let to = round_up((r as u64).saturating_add(args[1]));
            // A file mapped without PROT_EXEC may become code later (a guest's own loader), which
            // its inode would hide from `plain_memory`.
            if args[2] & PROT_EXEC != 0 || args[3] & MAP_ANONYMOUS == 0 {
                mark(r as u64, to);
            } else {
                clear(r as u64, to);
            }
        }
        226 | 288 => fresh.into_iter().for_each(|(lo, hi)| mark(lo, hi)),
        216 => {
            clear(args[0], end);
            if moved_code {
                mark(r as u64, round_up((r as u64).saturating_add(args[2])));
            }
        }
        _ => {}
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe fn map(len: u64, prot: u64) -> u64 {
        let p = syscall(222, [0, len, prot, 0x22, u64::MAX, 0]);
        assert!(p > 0, "mmap: {p}");
        p as u64
    }

    #[test]
    fn memory_the_guest_makes_executable_is_guest_code() {
        unsafe {
            let p = map(4 * PAGE, 3);
            assert!(!is_code(p));
            assert_eq!(syscall(226, [p + PAGE, PAGE, 5, 0, 0, 0]), 0);
            assert!(!is_code(p) && is_code(p + PAGE) && is_code(p + 2 * PAGE - 1) && !is_code(p + 2 * PAGE));
            // Back to writable and executable again.
            assert_eq!(syscall(226, [p + PAGE, PAGE, 3, 0, 0, 0]), 0);
            assert_eq!(syscall(226, [p + PAGE, PAGE, 5, 0, 0, 0]), 0);
            assert!(is_code(p + PAGE));
            assert_eq!(syscall(215, [p, 4 * PAGE, 0, 0, 0, 0]), 0);
            assert!(!is_code(p + PAGE));
            let p = map(PAGE, 7);
            assert!(is_code(p));
            syscall(215, [p, PAGE, 0, 0, 0, 0]);
        }
        assert!(!is_code(0) && !is_code(u64::MAX));
    }

    #[test]
    fn host_code_stays_host_code() {
        let here = host_code_stays_host_code as *const () as usize as u64;
        let page = here & !(PAGE - 1);
        assert_eq!(unsafe { syscall(226, [page, PAGE, 5, 0, 0, 0]) }, 0);
        assert!(!is_code(here));
    }

    /// The shape seen in the wild: `mov x8, x0; mov x0, x1; svc; ret` in a fresh page, called
    /// through a pointer. Run as x86-64, its first bytes are a call to nowhere.
    #[test]
    fn a_stub_written_at_run_time_is_translated() {
        let words: [u32; 4] = [0xaa0003e8, 0xaa0103e0, 0xd4000001, 0xd65f03c0];
        unsafe {
            let p = map(PAGE, 3);
            std::ptr::copy_nonoverlapping(words.as_ptr(), p as *mut u32, words.len());
            assert_eq!(syscall(226, [p, PAGE, 5, 0, 0, 0]), 0);
            let mut m = crate::Machine::new(|_| false);
            let r = m.call(p, [172 /* getpid */, 0, 0, 0, 0, 0, 0, 0], [0; 8], &[]).expect("stub");
            assert_eq!(r.x0, std::process::id() as u64);
        }
    }
}
