//! Memory helpers: page arithmetic, mmap/mprotect wrappers, fixed-address
//! guest region reservation, and `/proc/self/maps` protection lookup.

use crate::libc::*;
use crate::RtError;
use core::ffi::{c_int, c_void};

pub const PAGE_SIZE: usize = 4096;
pub const PAGE_SHIFT: u32 = 12;
pub const PAGE_MASK: u64 = !(PAGE_SIZE as u64 - 1);

#[inline]
pub const fn page_down(addr: u64) -> u64 {
    addr & PAGE_MASK
}

#[inline]
pub const fn page_up(addr: u64) -> u64 {
    (addr + PAGE_SIZE as u64 - 1) & PAGE_MASK
}

#[inline]
pub const fn align_down(v: usize, align: usize) -> usize {
    v & !(align - 1)
}

/// Align `v` up to `align` (align must be a power of two). Returns None on overflow.
#[inline]
pub const fn align_up_checked(v: usize, align: usize) -> Option<usize> {
    if align == 0 || !align.is_power_of_two() {
        return None;
    }
    let mask = align - 1;
    match v.checked_add(mask) {
        Some(x) => Some(x & !mask),
        None => None,
    }
}

#[inline]
pub const fn align_up(v: usize, align: usize) -> usize {
    match align_up_checked(v, align) {
        Some(x) => x,
        None => usize::MAX,
    }
}

#[inline]
fn cvt(ret: c_int) -> Result<(), RtError> {
    if ret == 0 {
        Ok(())
    } else {
        Err(RtError::Os(errno()))
    }
}

/// Anonymous mmap with the given protection.
pub fn mmap_anon(len: usize, prot: c_int) -> Result<*mut u8, RtError> {
    let len = align_up(len.max(1), PAGE_SIZE);
    let p = unsafe {
        mmap(
            core::ptr::null_mut(),
            len,
            prot,
            MAP_PRIVATE | MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if p == usize::MAX as *mut c_void || p.is_null() {
        Err(RtError::Os(errno()))
    } else {
        Ok(p as *mut u8)
    }
}

/// Reserve `len` bytes at a fixed address with PROT_NONE (no commit).
/// Fails if anything is already mapped in the range (`MAP_FIXED_NOREPLACE`).
pub fn reserve_fixed(addr: u64, len: usize) -> Result<(), RtError> {
    if addr & (PAGE_SIZE as u64 - 1) != 0 {
        return Err(RtError::InvalidAddress);
    }
    let len = align_up(len.max(1), PAGE_SIZE);
    let p = unsafe {
        mmap(
            addr as *mut c_void,
            len,
            PROT_NONE,
            MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE | MAP_FIXED_NOREPLACE,
            -1,
            0,
        )
    };
    if p == usize::MAX as *mut c_void {
        return Err(RtError::Os(errno()));
    }
    if p as u64 != addr {
        // Kernel without MAP_FIXED_NOREPLACE may return a different address.
        unsafe {
            munmap(p, len);
        }
        return Err(RtError::Os(errno().max(1)));
    }
    Ok(())
}

/// Commit `len` bytes at a fixed address with the given protection
/// (`MAP_FIXED`, replaces any existing mapping in the range).
pub fn commit_fixed(addr: u64, len: usize, prot: c_int) -> Result<(), RtError> {
    if addr & (PAGE_SIZE as u64 - 1) != 0 {
        return Err(RtError::InvalidAddress);
    }
    let len = align_up(len.max(1), PAGE_SIZE);
    let p = unsafe {
        mmap(
            addr as *mut c_void,
            len,
            prot,
            MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED,
            -1,
            0,
        )
    };
    if p == usize::MAX as *mut c_void || p as u64 != addr {
        return Err(RtError::Os(errno()));
    }
    Ok(())
}

/// Reserve `len` bytes at a fixed address and immediately commit it RW.
pub fn map_fixed_rw(addr: u64, len: usize) -> Result<(), RtError> {
    if addr & (PAGE_SIZE as u64 - 1) != 0 {
        return Err(RtError::InvalidAddress);
    }
    let len = align_up(len.max(1), PAGE_SIZE);
    let p = unsafe {
        mmap(
            addr as *mut c_void,
            len,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE,
            -1,
            0,
        )
    };
    if p == usize::MAX as *mut c_void {
        return Err(RtError::Os(errno()));
    }
    if p as u64 != addr {
        unsafe {
            munmap(p, len);
        }
        return Err(RtError::Os(errno().max(1)));
    }
    Ok(())
}

/// mprotect wrapper; `addr` must be page-aligned, `len` is rounded up.
pub fn protect(addr: u64, len: usize, prot: c_int) -> Result<(), RtError> {
    if addr & (PAGE_SIZE as u64 - 1) != 0 {
        return Err(RtError::InvalidAddress);
    }
    let len = align_up(len.max(1), PAGE_SIZE);
    cvt(unsafe { mprotect(addr as *mut c_void, len, prot) })
}

/// munmap wrapper; `addr` must be page-aligned, `len` is rounded up.
pub fn unmap(addr: u64, len: usize) -> Result<(), RtError> {
    if addr & (PAGE_SIZE as u64 - 1) != 0 {
        return Err(RtError::InvalidAddress);
    }
    let len = align_up(len.max(1), PAGE_SIZE);
    cvt(unsafe { munmap(addr as *mut c_void, len) })
}

/// Query the current protection bits of the page containing `addr` via
/// `/proc/self/maps`. Cold path: only used when a guest page is first tracked.
pub fn page_protection(addr: u64) -> Option<c_int> {
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    let target = addr;
    for line in maps.lines() {
        let mut it = line.split_whitespace();
        let range = it.next()?;
        let perms = it.next()?;
        let (s, e) = range.split_once('-')?;
        let start = u64::from_str_radix(s, 16).ok()?;
        let end = u64::from_str_radix(e, 16).ok()?;
        if target >= start && target < end {
            let b = perms.as_bytes();
            let mut prot = 0;
            if b.first() == Some(&b'r') {
                prot |= PROT_READ;
            }
            if b.get(1) == Some(&b'w') {
                prot |= PROT_WRITE;
            }
            if b.get(2) == Some(&b'x') {
                prot |= PROT_EXEC;
            }
            return Some(prot);
        }
    }
    None
}

/// True if the page containing `addr` is mapped (any protection).
pub fn is_mapped(addr: u64) -> bool {
    page_protection(addr).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_math() {
        assert_eq!(page_down(0x1234), 0x1000);
        assert_eq!(page_up(0x1000), 0x1000);
        assert_eq!(page_up(0x1001), 0x2000);
        assert_eq!(align_up(17, 16), 32);
        assert_eq!(align_up(16, 16), 16);
        assert_eq!(align_up(0, 8), 0);
        assert_eq!(align_up_checked(usize::MAX, 16), None);
    }

    #[test]
    fn anon_map_and_protect() {
        let p = mmap_anon(PAGE_SIZE * 2, PROT_READ | PROT_WRITE).unwrap();
        let addr = p as u64;
        assert_eq!(page_protection(addr), Some(PROT_READ | PROT_WRITE));
        unsafe {
            *(p as *mut u64) = 0x1122334455667788;
            assert_eq!(*(p as *const u64), 0x1122334455667788);
        }
        protect(addr, PAGE_SIZE, PROT_READ).unwrap();
        assert_eq!(page_protection(addr), Some(PROT_READ));
        protect(addr, PAGE_SIZE, PROT_READ | PROT_EXEC).unwrap();
        assert_eq!(page_protection(addr), Some(PROT_READ | PROT_EXEC));
        protect(addr, PAGE_SIZE * 2, PROT_READ | PROT_WRITE).unwrap();
        assert_eq!(page_protection(addr + PAGE_SIZE as u64), Some(PROT_READ | PROT_WRITE));
        unmap(addr, PAGE_SIZE * 2).unwrap();
    }

    fn claim_high_region(len: usize, start: u64) -> u64 {
        let mut cand = start;
        for _ in 0..16 {
            if reserve_fixed(cand, len).is_ok() {
                return cand;
            }
            cand += 0x10_0000_0000; // 64 GiB steps
        }
        panic!("could not claim a high fixed region");
    }

    #[test]
    fn fixed_reserve_commit_unmap() {
        // Pick a high fixed address (other tests' mmaps live near 0x7f...).
        let tmp = claim_high_region(PAGE_SIZE * 4, 0x1000_0000_0000);
        assert_eq!(page_protection(tmp), Some(PROT_NONE));
        // Second reserve of the same range must fail.
        assert!(reserve_fixed(tmp, PAGE_SIZE).is_err());
        commit_fixed(tmp, PAGE_SIZE * 4, PROT_READ | PROT_WRITE).unwrap();
        assert_eq!(page_protection(tmp), Some(PROT_READ | PROT_WRITE));
        unsafe {
            *(tmp as *mut u64) = 42;
            assert_eq!(*(tmp as *const u64), 42);
        }
        protect(tmp + PAGE_SIZE as u64, PAGE_SIZE, PROT_READ).unwrap();
        assert_eq!(page_protection(tmp + PAGE_SIZE as u64), Some(PROT_READ));
        unmap(tmp, PAGE_SIZE * 4).unwrap();
        assert_eq!(page_protection(tmp), None);

        // map_fixed_rw at a free high address
        let tmp2 = claim_high_region(PAGE_SIZE, 0x3000_0000_0000);
        unmap(tmp2, PAGE_SIZE).unwrap();
        map_fixed_rw(tmp2, PAGE_SIZE).unwrap();
        assert_eq!(page_protection(tmp2), Some(PROT_READ | PROT_WRITE));
        unmap(tmp2, PAGE_SIZE).unwrap();
        assert_eq!(page_protection(tmp2), None);
    }

    #[test]
    fn alignment_errors() {
        assert_eq!(protect(0x1001, PAGE_SIZE, PROT_READ), Err(RtError::InvalidAddress));
        assert_eq!(reserve_fixed(0x1001, PAGE_SIZE), Err(RtError::InvalidAddress));
        assert_eq!(unmap(0x1001, PAGE_SIZE), Err(RtError::InvalidAddress));
    }
}
