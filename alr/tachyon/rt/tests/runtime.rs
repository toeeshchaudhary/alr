//! Integration tests for tachyon-rt: block lookup, page tracking/invalidation,
//! signal handling, fault mapping, inline cache probing from generated code,
//! trampoline execution and memory protection.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use tachyon_rt::ctx::*;
use tachyon_rt::libc::*;
use tachyon_rt::mem::*;
use tachyon_rt::signal::*;
use tachyon_rt::*;

/// The signal handler / ACTIVE_RT pointer are process-global, so all runtime
/// tests are serialized.
static TEST_LOCK: Mutex<()> = Mutex::new(());

fn lock() -> std::sync::MutexGuard<'static, ()> {
    TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn small_config() -> RuntimeConfig {
    RuntimeConfig {
        cache_size: PAGE_SIZE * 16,
        blockmap_capacity: 64,
        registry_capacity: 64,
        page_table_capacity: 64,
        inline_capacity: 64,
    }
}

struct GuestMem {
    base: u64,
    len: usize,
}

impl GuestMem {
    fn new(pages: usize) -> Self {
        let len = pages * PAGE_SIZE;
        let p = mmap_anon(len, PROT_READ | PROT_WRITE).unwrap() as u64;
        // Touch pages so they exist.
        for i in 0..pages {
            unsafe {
                *((p + (i * PAGE_SIZE) as u64) as *mut u8) = 0;
            }
        }
        GuestMem { base: p, len }
    }
}

impl Drop for GuestMem {
    fn drop(&mut self) {
        let _ = unmap(self.base, self.len);
    }
}

// Simple x86 function bytes: mov eax, 42; ret
const MOV42_RET: [u8; 6] = [0xB8, 42, 0, 0, 0, 0xC3];

// Target block: ctx.x3 = 0x600D; rax = 0x600D; jmp [ctx.exit_stub]
const TARGET_BLOCK: [u8; 25] = [
    0x48, 0xC7, 0x47, 0x18, 0x0D, 0x60, 0x00, 0x00, 0x48, 0xC7, 0xC0, 0x0D, 0x60, 0x00, 0x00, 0x4C,
    0x8B, 0x9F, 0x28, 0x03, 0x00, 0x00, 0x41, 0xFF, 0xE3,
];

// Inline-cache probe (rdi=ctx, r15=ctx):
//   idx = (((guest_pc >> 12) ^ (guest_pc >> 2)) & 0xFFF)
//   slot = ctx.host_scratch + idx*16
//   double-check tag then jmp target; on miss rax=x3=0xBAD and exit
const PROBE_INLINE: [u8; 88] = [
    0x4C, 0x8B, 0x87, 0x30, 0x03, 0x00, 0x00, 0x4C, 0x89, 0xC0, 0x48, 0x89, 0xC2, 0x48, 0xC1, 0xEA,
    0x0C, 0x48, 0xC1, 0xE8, 0x02, 0x48, 0x31, 0xD0, 0x25, 0xFF, 0x0F, 0x00, 0x00, 0x48, 0xC1, 0xE0,
    0x04, 0x48, 0x03, 0x87, 0x38, 0x03, 0x00, 0x00, 0x48, 0x8B, 0x08, 0x4C, 0x39, 0xC1, 0x75, 0x0F,
    0x4C, 0x8B, 0x58, 0x08, 0x48, 0x8B, 0x08, 0x4C, 0x39, 0xC1, 0x75, 0x03, 0x41, 0xFF, 0xE3, 0x48,
    0xC7, 0x47, 0x18, 0xAD, 0x0B, 0x00, 0x00, 0x48, 0xC7, 0xC0, 0xAD, 0x0B, 0x00, 0x00, 0x4C, 0x8B,
    0x9F, 0x28, 0x03, 0x00, 0x00, 0x41, 0xFF, 0xE3,
];

// Faulting block: rbx = ctx.x0; mov rax, [rbx] (faults at offset 3, len 3);
// add rax, 1; jmp [ctx.exit_stub]
const FAULT_BLOCK: [u8; 20] = [
    0x48, 0x8B, 0x1F, 0x48, 0x8B, 0x03, 0x48, 0x83, 0xC0, 0x01, 0x4C, 0x8B, 0x9F, 0x28, 0x03, 0x00,
    0x00, 0x41, 0xFF, 0xE3,
];

// r11 = ctx.x0; mov byte [r11], 1; mov eax, 0x77; ret
const WRITE_STUB: [u8; 13] = [
    0x4C, 0x8B, 0x1F, 0x41, 0xC6, 0x03, 0x01, 0xB8, 0x77, 0x00, 0x00, 0x00, 0xC3,
];

// ud2; mov eax, 0x55; ret
const ILL_STUB: [u8; 8] = [0x0F, 0x0B, 0xB8, 0x55, 0x00, 0x00, 0x00, 0xC3];

// xor ecx,ecx; xor edx,edx; mov eax,10; div ecx; mov eax,0x66; ret
const FPE_STUB: [u8; 17] = [
    0x31, 0xC9, 0x31, 0xD2, 0xB8, 0x0A, 0x00, 0x00, 0x00, 0xF7, 0xF1, 0xB8, 0x66, 0x00, 0x00, 0x00,
    0xC3,
];

// xor eax,eax; mov rax,[rax]; ret  (fault at offset 2, len 3)
const NULL_STUB: [u8; 6] = [0x31, 0xC0, 0x48, 0x8B, 0x00, 0xC3];

fn alloc_raw(rt: &Runtime, bytes: &[u8]) -> u64 {
    let a = rt.cache().alloc(bytes.len(), 16).unwrap();
    rt.cache().write_and_flush(a.offset, bytes).unwrap();
    a.rx_addr()
}

// ---------------------------------------------------------------------------
// 1. Lookup, host->guest mapping, page tracking, invalidation, reset
// ---------------------------------------------------------------------------

#[test]
fn block_lookup_host_mapping_and_page_protection() {
    let _g = lock();
    let rt = Runtime::new(small_config()).unwrap();
    let guest = GuestMem::new(2);
    let pc0 = guest.base + 0x100;
    let pc1 = guest.base + 0x100 + 0x80;
    let pc2 = guest.base + PAGE_SIZE as u64 + 0x40;

    assert_eq!(rt.lookup(pc0), None);
    assert_eq!(rt.lookup_inline(pc0), None);
    assert_eq!(rt.host_to_guest(0x1234), None);

    let h0 = rt.add_block(pc0, &MOV42_RET).unwrap();
    assert_eq!(h0.guest_pc, pc0);
    assert_eq!(h0.guest_page, guest.base);
    assert_eq!(h0.code_len, MOV42_RET.len());
    assert!(rt.cache().contains_rx(h0.host_rx));
    assert_eq!(rt.lookup(pc0), Some(h0.host_rx));
    assert_eq!(rt.lookup_inline(pc0), Some(h0.host_rx));
    assert_eq!(rt.lookup(pc1), None);

    let loc = rt.host_to_guest(h0.host_rx).unwrap();
    assert_eq!(loc.guest_pc, pc0);
    assert_eq!(loc.host_start, h0.host_rx);
    assert_eq!(loc.host_end, h0.host_rx + MOV42_RET.len() as u64);
    assert_eq!(loc.offset, 0);
    assert!(loc.alive);
    let loc2 = rt.host_to_guest(h0.host_rx + 3).unwrap();
    assert_eq!(loc2.guest_pc, pc0);
    assert_eq!(loc2.offset, 3);
    assert!(rt.host_to_guest(h0.host_rx + MOV42_RET.len() as u64).is_none());
    assert!(rt.host_to_guest(h0.host_rx - 1).is_none());

    // Page 0 is now read-only (write bit stripped).
    assert_eq!(page_protection(guest.base), Some(PROT_READ));
    assert_eq!(
        page_protection(guest.base + PAGE_SIZE as u64),
        Some(PROT_READ | PROT_WRITE)
    );

    // Second block on the same page
    let h1 = rt.add_block(pc1, &MOV42_RET).unwrap();
    assert_eq!(rt.lookup(pc1), Some(h1.host_rx));
    // Second page gets its own protection
    let h2 = rt.add_block(pc2, &MOV42_RET).unwrap();
    assert_eq!(rt.lookup(pc2), Some(h2.host_rx));
    assert_eq!(
        page_protection(guest.base + PAGE_SIZE as u64),
        Some(PROT_READ)
    );

    // Invalidate page 0 only
    rt.invalidate_page(guest.base);
    assert_eq!(rt.lookup(pc0), None);
    assert_eq!(rt.lookup(pc1), None);
    assert_eq!(rt.lookup_inline(pc0), None);
    assert_eq!(rt.lookup_inline(pc1), None);
    assert_eq!(rt.lookup(pc2), Some(h2.host_rx));
    assert_eq!(
        page_protection(guest.base),
        Some(PROT_READ | PROT_WRITE)
    );
    assert_eq!(
        page_protection(guest.base + PAGE_SIZE as u64),
        Some(PROT_READ)
    );
    // Host RIP still maps back to the now-dead block metadata.
    let dead = rt.host_to_guest(h0.host_rx).unwrap();
    assert!(!dead.alive);
    assert_eq!(dead.guest_pc, pc0);

    // Re-translate after invalidation: page is protected again.
    let h0b = rt.add_block(pc0, &MOV42_RET).unwrap();
    assert_eq!(rt.lookup(pc0), Some(h0b.host_rx));
    assert_eq!(page_protection(guest.base), Some(PROT_READ));

    // invalidate_range with len 0 is a no-op
    rt.invalidate_range(pc0, 0);
    assert_eq!(rt.lookup(pc0), Some(h0b.host_rx));

    // reset restores protections, clears everything, keeps trampoline working
    rt.reset();
    assert_eq!(
        page_protection(guest.base),
        Some(PROT_READ | PROT_WRITE)
    );
    assert_eq!(
        page_protection(guest.base + PAGE_SIZE as u64),
        Some(PROT_READ | PROT_WRITE)
    );
    assert_eq!(rt.lookup(pc0), None);
    assert_eq!(rt.lookup(pc2), None);
    assert_eq!(rt.registry().len(), 0);
    assert_eq!(rt.blockmap().len(), 0);
    assert_eq!(rt.stats().blocks_added, 0);

    // After reset the trampoline must still be intact: add a block and call it.
    let h = rt.add_block(pc0, &TARGET_BLOCK).unwrap();
    let mut ctx = Box::new(ThreadContext::new());
    let ret = rt.trampoline().call(&mut ctx, h.host_rx);
    assert_eq!(ret, 0x600D);
    assert_eq!(ctx.x(3), 0x600D);
    rt.reset();
}

#[test]
fn invalidate_range_clear_cache_behavior() {
    let _g = lock();
    let rt = Runtime::new(small_config()).unwrap();
    let guest = GuestMem::new(2);
    let pc0 = guest.base + 0x100;
    let pc1 = guest.base + PAGE_SIZE as u64 + 0x100;

    rt.add_block(pc0, &MOV42_RET).unwrap();
    rt.add_block(pc1, &MOV42_RET).unwrap();
    assert_eq!(page_protection(guest.base), Some(PROT_READ));
    assert_eq!(
        page_protection(guest.base + PAGE_SIZE as u64),
        Some(PROT_READ)
    );

    // Clear-cache on page 0 only
    rt.invalidate_range(pc0, 4);
    assert_eq!(rt.lookup(pc0), None);
    assert_eq!(rt.lookup(pc1).is_some(), true);
    assert_eq!(
        page_protection(guest.base),
        Some(PROT_READ | PROT_WRITE)
    );
    assert_eq!(
        page_protection(guest.base + PAGE_SIZE as u64),
        Some(PROT_READ)
    );

    // Re-add and clear across both pages (address in middle of page 0)
    rt.add_block(pc0, &MOV42_RET).unwrap();
    rt.invalidate_range(guest.base + 0x108, PAGE_SIZE);
    assert_eq!(rt.lookup(pc0), None);
    assert_eq!(rt.lookup(pc1), None);
    assert_eq!(
        page_protection(guest.base),
        Some(PROT_READ | PROT_WRITE)
    );
    assert_eq!(
        page_protection(guest.base + PAGE_SIZE as u64),
        Some(PROT_READ | PROT_WRITE)
    );
}

// ---------------------------------------------------------------------------
// 2. Invalidation on guest write (SIGSEGV handler)
// ---------------------------------------------------------------------------

#[test]
fn guest_write_triggers_invalidation_and_unprotect() {
    let _g = lock();
    clear_last_fault();
    let rt = Runtime::new(small_config()).unwrap();
    rt.install_signal_handlers().unwrap();
    assert!(rt.signals_installed());

    // Hook should NOT be called for guest code page write faults.
    HOOK_CALLS.store(0, Ordering::SeqCst);
    rt.set_fault_hook(Some(hook_count_fallback));

    let guest = GuestMem::new(2);
    let page0 = guest.base;
    let page1 = guest.base + PAGE_SIZE as u64;
    let pc0a = page0 + 0x10;
    let pc0b = page0 + 0x200;
    let pc1 = page1 + 0x10;
    rt.add_block(pc0a, &MOV42_RET).unwrap();
    rt.add_block(pc0b, &MOV42_RET).unwrap();
    rt.add_block(pc1, &MOV42_RET).unwrap();
    assert_eq!(page_protection(page0), Some(PROT_READ));
    assert_eq!(page_protection(page1), Some(PROT_READ));

    // Write to page 0: hardware write fault -> handler invalidates page 0,
    // restores protection, retries the write.
    let target = (page0 + 0x400) as *mut u32;
    unsafe {
        core::ptr::write_volatile(target, 0x1234_5678);
        assert_eq!(core::ptr::read_volatile(target), 0x1234_5678);
    }
    assert_eq!(HOOK_CALLS.load(Ordering::SeqCst), 0);
    assert_eq!(rt.lookup(pc0a), None);
    assert_eq!(rt.lookup(pc0b), None);
    assert_eq!(rt.lookup_inline(pc0a), None);
    assert_eq!(rt.lookup_inline(pc0b), None);
    // Page 1 untouched
    assert_eq!(rt.lookup(pc1).is_some(), true);
    assert_eq!(page_protection(page0), Some(PROT_READ | PROT_WRITE));
    assert_eq!(page_protection(page1), Some(PROT_READ));

    let st = rt.stats();
    assert_eq!(st.guest_write_faults, 1);
    assert_eq!(st.page_invalidations, 1);
    assert_eq!(st.blocks_invalidated, 2);
    assert_eq!(st.pages_unprotected, 1);

    let lf = rt.last_fault().expect("fault recorded");
    assert_eq!(lf.signal, SIGSEGV);
    assert_eq!(lf.fault_addr, (page0 + 0x400) as u64);
    assert_eq!(lf.handled_by, HANDLED_BY_PAGE_INVALIDATION);
    assert!(!lf.has_guest);
    assert_eq!(lf.host_offset, 0);

    // Writing page 1 invalidates its block too
    unsafe {
        core::ptr::write_volatile(page1 as *mut u8, 0xAA);
    }
    assert_eq!(rt.lookup(pc1), None);
    assert_eq!(page_protection(page1), Some(PROT_READ | PROT_WRITE));
    assert_eq!(rt.stats().guest_write_faults, 2);
    assert_eq!(rt.stats().page_invalidations, 2);

    // Re-translate (guest modified) and write again -> protect/fault cycle.
    rt.add_block(pc0a, &MOV42_RET).unwrap();
    assert_eq!(page_protection(page0), Some(PROT_READ));
    assert_eq!(rt.lookup(pc0a).is_some(), true);
    unsafe {
        core::ptr::write_volatile((page0 + 0x10) as *mut u8, 0x55);
    }
    assert_eq!(rt.lookup(pc0a), None);
    assert_eq!(rt.stats().guest_write_faults, 3);
    assert_eq!(page_protection(page0), Some(PROT_READ | PROT_WRITE));

    rt.set_fault_hook(None);
    rt.uninstall_signal_handlers();
    assert!(!rt.signals_installed());
}

// ---------------------------------------------------------------------------
// 3. Fault caught and mapped back to guest pc (translated block)
// ---------------------------------------------------------------------------

static HOOK_CALLS: AtomicUsize = AtomicUsize::new(0);

extern "C" fn hook_count_fallback(_fc: *mut FaultContext) -> i32 {
    HOOK_CALLS.fetch_add(1, Ordering::SeqCst);
    FAULT_FALLBACK
}

static MAP_HAS_GUEST: AtomicBool = AtomicBool::new(false);
static MAP_GUEST_PC: AtomicU64 = AtomicU64::new(0);
static MAP_BLOCK_START: AtomicU64 = AtomicU64::new(0);
static MAP_BLOCK_END: AtomicU64 = AtomicU64::new(0);
static MAP_OFFSET: AtomicU64 = AtomicU64::new(0);
static MAP_FAULT_ADDR: AtomicU64 = AtomicU64::new(u64::MAX);
static MAP_HOST_RIP: AtomicU64 = AtomicU64::new(0);
static MAP_CTX_R15: AtomicU64 = AtomicU64::new(0);
static MAP_EXPECT_CTX: AtomicU64 = AtomicU64::new(0);
static MAP_UC_RIP: AtomicU64 = AtomicU64::new(0);

extern "C" fn hook_map_and_recover(fc: *mut FaultContext) -> i32 {
    let fc = unsafe { &mut *fc };
    MAP_HAS_GUEST.store(fc.has_guest(), Ordering::SeqCst);
    MAP_GUEST_PC.store(fc.guest_pc, Ordering::SeqCst);
    MAP_BLOCK_START.store(fc.block_start, Ordering::SeqCst);
    MAP_BLOCK_END.store(fc.block_end, Ordering::SeqCst);
    MAP_OFFSET.store(fc.host_offset, Ordering::SeqCst);
    MAP_FAULT_ADDR.store(fc.fault_addr, Ordering::SeqCst);
    MAP_HOST_RIP.store(fc.host_rip, Ordering::SeqCst);
    // Verify ucontext accessors and current r15 context pointer.
    unsafe {
        let uc = fc.uc();
        MAP_UC_RIP.store(uc.rip(), Ordering::SeqCst);
        // r15 at the moment of the fault is the saved context pointer. (Live
        // r15 inside the C/Rust signal handler itself is not guaranteed,
        // because the compiler may use r15 as a callee-saved local.)
        MAP_CTX_R15.store(uc.r15(), Ordering::SeqCst);
    }
    // Recover: skip `mov rax, [rbx]` (3 bytes) and feed a value into rax.
    fc.skip(3);
    fc.set_reg(REG_RAX, 0x1000);
    FAULT_HANDLED
}

#[test]
fn fault_in_translated_block_caught_and_mapped_to_guest_pc() {
    let _g = lock();
    clear_last_fault();
    let rt = Runtime::new(small_config()).unwrap();
    rt.install_signal_handlers().unwrap();
    let guest = GuestMem::new(1);
    let guest_pc = guest.base + 0x40;
    let h = rt.add_block(guest_pc, &FAULT_BLOCK).unwrap();

    rt.set_fault_hook(Some(hook_map_and_recover));
    let mut ctx = Box::new(ThreadContext::new());
    ctx.set_x(0, 0); // rbx = NULL -> mov rax, [rbx] faults at address 0
    MAP_EXPECT_CTX.store(&mut *ctx as *mut ThreadContext as u64, Ordering::SeqCst);

    let ret = rt.trampoline().call(&mut ctx, h.host_rx);
    assert_eq!(ret, 0x1001, "recovery set rax=0x1000 then block adds 1");
    assert_eq!(ctx.x(0), 0);

    let fault_rip = h.host_rx + 3;
    assert_eq!(MAP_HAS_GUEST.load(Ordering::SeqCst), true);
    assert_eq!(MAP_GUEST_PC.load(Ordering::SeqCst), guest_pc);
    assert_eq!(MAP_BLOCK_START.load(Ordering::SeqCst), h.host_rx);
    assert_eq!(
        MAP_BLOCK_END.load(Ordering::SeqCst),
        h.host_rx + FAULT_BLOCK.len() as u64
    );
    assert_eq!(MAP_OFFSET.load(Ordering::SeqCst), 3);
    assert_eq!(MAP_FAULT_ADDR.load(Ordering::SeqCst), 0);
    assert_eq!(MAP_HOST_RIP.load(Ordering::SeqCst), fault_rip);
    assert_eq!(MAP_UC_RIP.load(Ordering::SeqCst), fault_rip);
    assert_eq!(
        MAP_CTX_R15.load(Ordering::SeqCst),
        MAP_EXPECT_CTX.load(Ordering::SeqCst),
        "r15 context-pointer convention"
    );

    let lf = rt.last_fault().expect("fault recorded");
    assert_eq!(lf.signal, SIGSEGV);
    assert!(lf.has_guest);
    assert_eq!(lf.guest_pc, guest_pc);
    assert_eq!(lf.block_start, h.host_rx);
    assert_eq!(lf.host_rip, fault_rip);
    assert_eq!(lf.host_offset, 3);
    assert_eq!(lf.fault_addr, 0);
    assert_eq!(lf.handled_by, HANDLED_BY_HOOK);
    assert!(lf.block_alive);

    let st = rt.stats();
    assert_eq!(st.faults_total, 1);
    assert_eq!(st.hook_faults, 1);
    assert_eq!(st.guest_write_faults, 0);
    assert_eq!(st.fallback_faults, 0);

    rt.set_fault_hook(None);
    rt.uninstall_signal_handlers();
}

// ---------------------------------------------------------------------------
// 4. Fault outside registered blocks + hook changing protection
// ---------------------------------------------------------------------------

static OUT_HAS_GUEST: AtomicBool = AtomicBool::new(true);
static OUT_ADDR: AtomicU64 = AtomicU64::new(0);
static OUT_HOST_RIP: AtomicU64 = AtomicU64::new(0);
static OUT_UC_RIP: AtomicU64 = AtomicU64::new(0);
static OUT_FIXED: AtomicBool = AtomicBool::new(false);

extern "C" fn hook_fix_protection(fc: *mut FaultContext) -> i32 {
    let fc = unsafe { &mut *fc };
    OUT_HAS_GUEST.store(fc.has_guest(), Ordering::SeqCst);
    OUT_ADDR.store(fc.fault_addr, Ordering::SeqCst);
    OUT_HOST_RIP.store(fc.host_rip, Ordering::SeqCst);
    unsafe {
        OUT_UC_RIP.store(fc.uc().rip(), Ordering::SeqCst);
    }
    // Make the page writable again and resume the faulting store.
    let page = fc.fault_addr & !(PAGE_SIZE as u64 - 1);
    let ok = protect(page, PAGE_SIZE, PROT_READ | PROT_WRITE).is_ok();
    OUT_FIXED.store(ok, Ordering::SeqCst);
    FAULT_HANDLED
}

#[test]
fn fault_outside_registry_with_hook_and_ucontext() {
    let _g = lock();
    clear_last_fault();
    let rt = Runtime::new(small_config()).unwrap();
    rt.install_signal_handlers().unwrap();
    rt.set_fault_hook(Some(hook_fix_protection));

    let buf = mmap_anon(PAGE_SIZE, PROT_READ | PROT_WRITE).unwrap() as u64;
    protect(buf, PAGE_SIZE, PROT_READ).unwrap();

    let stub = alloc_raw(&rt, &WRITE_STUB);
    let f: extern "C" fn(*mut ThreadContext) -> u64 =
        unsafe { core::mem::transmute(stub as usize) };
    let mut ctx = Box::new(ThreadContext::new());
    ctx.set_x(0, buf);
    let ret = f(&mut *ctx as *mut ThreadContext);
    assert_eq!(ret, 0x77);
    assert_eq!(unsafe { *(buf as *const u8) }, 1);
    assert_eq!(page_protection(buf), Some(PROT_READ | PROT_WRITE));

    assert!(!OUT_HAS_GUEST.load(Ordering::SeqCst));
    assert_eq!(OUT_ADDR.load(Ordering::SeqCst), buf);
    assert_eq!(
        OUT_HOST_RIP.load(Ordering::SeqCst),
        OUT_UC_RIP.load(Ordering::SeqCst)
    );
    assert!(OUT_FIXED.load(Ordering::SeqCst));

    let lf = rt.last_fault().unwrap();
    assert_eq!(lf.signal, SIGSEGV);
    assert!(!lf.has_guest);
    assert_eq!(lf.fault_addr, buf);
    assert_eq!(lf.handled_by, HANDLED_BY_HOOK);

    rt.set_fault_hook(None);
    rt.uninstall_signal_handlers();
    let _ = unmap(buf, PAGE_SIZE);
}

// ---------------------------------------------------------------------------
// 5. SIGILL / SIGFPE hooks
// ---------------------------------------------------------------------------

static SKIP_COUNT: AtomicUsize = AtomicUsize::new(0);
static SKIP_LAST_SIG: AtomicI32 = AtomicI32::new(0);
static SKIP_UC_MATCH: AtomicBool = AtomicBool::new(true);

extern "C" fn hook_skip_illegal(fc: *mut FaultContext) -> i32 {
    let fc = unsafe { &mut *fc };
    SKIP_COUNT.fetch_add(1, Ordering::SeqCst);
    SKIP_LAST_SIG.store(fc.signal, Ordering::SeqCst);
    let same = unsafe { fc.uc().rip() == fc.host_rip };
    if !same {
        SKIP_UC_MATCH.store(false, Ordering::SeqCst);
    }
    match fc.signal {
        SIGILL => fc.skip(2), // ud2 = 0f 0b
        SIGFPE => fc.skip(2), // div ecx = f7 f1
        _ => return FAULT_FALLBACK,
    }
    FAULT_HANDLED
}

#[test]
fn sigill_and_sigfpe_hooks() {
    let _g = lock();
    let rt = Runtime::new(small_config()).unwrap();
    rt.install_signal_handlers().unwrap();
    rt.set_fault_hook(Some(hook_skip_illegal));
    SKIP_COUNT.store(0, Ordering::SeqCst);
    SKIP_UC_MATCH.store(true, Ordering::SeqCst);

    let ill = alloc_raw(&rt, &ILL_STUB);
    let f: extern "C" fn() -> u64 = unsafe { core::mem::transmute(ill as usize) };
    assert_eq!(f(), 0x55);
    assert_eq!(SKIP_LAST_SIG.load(Ordering::SeqCst), SIGILL);
    let lf = rt.last_fault().unwrap();
    assert_eq!(lf.signal, SIGILL);
    assert_eq!(lf.handled_by, HANDLED_BY_HOOK);
    assert!(!lf.has_guest);

    let fpe = alloc_raw(&rt, &FPE_STUB);
    let f: extern "C" fn() -> u64 = unsafe { core::mem::transmute(fpe as usize) };
    assert_eq!(f(), 0x66);
    assert_eq!(SKIP_LAST_SIG.load(Ordering::SeqCst), SIGFPE);
    let lf = rt.last_fault().unwrap();
    assert_eq!(lf.signal, SIGFPE);
    assert_eq!(lf.handled_by, HANDLED_BY_HOOK);

    assert_eq!(SKIP_COUNT.load(Ordering::SeqCst), 2);
    assert!(SKIP_UC_MATCH.load(Ordering::SeqCst));
    assert!(rt.stats().hook_faults >= 2);

    rt.set_fault_hook(None);
    rt.uninstall_signal_handlers();
}

// ---------------------------------------------------------------------------
// 6. Inline cache probed by hand-written generated code
// ---------------------------------------------------------------------------

#[test]
fn inline_cache_probe_from_generated_code() {
    let _g = lock();
    let mut cfg = small_config();
    cfg.inline_capacity = 4096;
    let rt = Runtime::new(cfg).unwrap();
    assert_eq!(rt.inline_cache().mask(), 0xFFF);
    let guest = GuestMem::new(1);
    let target_pc = guest.base + 0x80;
    rt.add_block(target_pc, &TARGET_BLOCK).unwrap();
    assert_eq!(rt.lookup_inline(target_pc).is_some(), true);

    let probe = alloc_raw(&rt, &PROBE_INLINE);
    let mut ctx = Box::new(ThreadContext::new());
    ctx.guest_pc = target_pc;
    ctx.host_scratch = rt.inline_cache().base_addr();
    let ret = rt.trampoline().call(&mut ctx, probe);
    assert_eq!(ret, 0x600D, "inline cache hit tail-jumps to target block");
    assert_eq!(ctx.x(3), 0x600D);

    // Invalidation clears the inline slot; the probe misses cleanly.
    rt.invalidate_page(guest.base);
    ctx.set_x(3, 0);
    let ret = rt.trampoline().call(&mut ctx, probe);
    assert_eq!(ret, 0xBAD);
    assert_eq!(ctx.x(3), 0xBAD);

    // Re-translate: probe hits again.
    let h2 = rt.add_block(target_pc, &TARGET_BLOCK).unwrap();
    assert_eq!(rt.lookup_inline(target_pc), Some(h2.host_rx));
    ctx.set_x(3, 0);
    let ret = rt.trampoline().call(&mut ctx, probe);
    assert_eq!(ret, 0x600D);
    assert_eq!(ctx.x(3), 0x600D);
}

// ---------------------------------------------------------------------------
// 7. Chaining to previous handler, and default fallback (fork)
// ---------------------------------------------------------------------------

static OLD_HANDLER_CALLED: AtomicUsize = AtomicUsize::new(0);
static OLD_HANDLER_RIP: AtomicU64 = AtomicU64::new(0);

extern "C" fn old_handler(sig: i32, _info: *mut SigInfo, uctx: *mut UContext) {
    OLD_HANDLER_CALLED.fetch_add(1, Ordering::SeqCst);
    assert_eq!(sig, SIGSEGV);
    unsafe {
        let uc = &mut *uctx;
        OLD_HANDLER_RIP.store(uc.rip(), Ordering::SeqCst);
        uc.set_rip(uc.rip() + 3); // skip mov rax,[rax]
        uc.set_rax(0x4242);
    }
}

#[test]
fn chains_to_previous_signal_handler() {
    let _g = lock();
    clear_last_fault();
    OLD_HANDLER_CALLED.store(0, Ordering::SeqCst);
    let rt = Runtime::new(small_config()).unwrap();
    rt.install_signal_handlers().unwrap();

    // Install a user handler before the runtime to be the "old" action.
    let mut act = SigAction::empty();
    act.sa_handler = old_handler as *const () as usize;
    act.sa_flags = SA_SIGINFO;
    let mut prev = SigAction::empty();
    // Uninstall runtime, install old handler, reinstall runtime above it.
    // Simpler: install runtime first, then we test by dropping? Instead do:
    rt.uninstall_signal_handlers();
    unsafe {
        assert_eq!(
            sigaction(SIGSEGV, &act, &mut prev),
            0
        );
    }
    rt.install_signal_handlers().unwrap();

    let stub = alloc_raw(&rt, &NULL_STUB);
    let f: extern "C" fn() -> u64 = unsafe { core::mem::transmute(stub as usize) };
    // No hook: runtime cannot handle a null fault, should chain to old_handler.
    rt.set_fault_hook(None);
    let ret = f();
    assert_eq!(OLD_HANDLER_CALLED.load(Ordering::SeqCst), 1);
    assert_eq!(ret, 0x4242);
    assert_eq!(OLD_HANDLER_RIP.load(Ordering::SeqCst), stub + 2);
    let lf = rt.last_fault().unwrap();
    assert_eq!(lf.handled_by, HANDLED_BY_FALLBACK);
    assert!(!lf.has_guest);
    assert_eq!(lf.host_rip, stub + 2);
    assert_eq!(rt.stats().hook_faults, 0);
    assert_eq!(rt.stats().fallback_faults, 1);

    // Drop runtime (restores old_handler), then restore SIG_DFL.
    drop(rt);
    let dfl = SigAction::empty();
    unsafe {
        sigaction(SIGSEGV, &dfl, core::ptr::null_mut());
    }
}

#[test]
fn default_fallback_terminates_process_with_sigsegv() {
    let _g = lock();
    let rt = Runtime::new(small_config()).unwrap();
    rt.install_signal_handlers().unwrap();
    rt.set_fault_hook(None);
    let stub = alloc_raw(&rt, &NULL_STUB);

    let pid = unsafe { fork() };
    assert!(pid >= 0);
    if pid == 0 {
        // Child: fault; runtime handler chains to SIG_DFL, returns, refaults.
        let f: extern "C" fn() -> u64 = unsafe { core::mem::transmute(stub as usize) };
        let v = f();
        unsafe { _exit((v & 0x7F) as i32) };
    }
    let mut status: i32 = 0;
    let w = unsafe { waitpid(pid, &mut status, 0) };
    assert_eq!(w, pid);
    let signaled = (status & 0x7F) != 0 && (status & 0x7F) != 0x7F;
    assert!(signaled, "child should have been killed by a signal, status={status:#x}");
    assert_eq!(status & 0x7F, SIGSEGV, "status={status:#x}");

    rt.uninstall_signal_handlers();
}

// ---------------------------------------------------------------------------
// 8. Error cases and limits
// ---------------------------------------------------------------------------

#[test]
fn add_block_error_cases() {
    let _g = lock();
    // Unmapped guest page (use a high fixed address no other thread will
    // allocate, then unmap it; low/high mmap reuse by other test threads can
    // otherwise race with the probe).
    {
        let rt = Runtime::new(small_config()).unwrap();
        let mut tmp = 0u64;
        for cand in [
            0x1000_0000_0000u64,
            0x1800_0000_0000,
            0x2000_0000_0000,
            0x2800_0000_0000,
        ] {
            if map_fixed_rw(cand, PAGE_SIZE).is_ok() {
                tmp = cand;
                break;
            }
        }
        assert!(tmp != 0, "could not reserve a high scratch page");
        unmap(tmp, PAGE_SIZE).unwrap();
        let r = rt.add_block(tmp, &MOV42_RET);
        assert!(
            matches!(r, Err(RtError::Unmapped)),
            "got {:?}, prot after unmap {:?}",
            r,
            page_protection(tmp)
        );
    }
    // Registry full
    {
        let mut cfg = small_config();
        cfg.registry_capacity = 2;
        let rt = Runtime::new(cfg).unwrap();
        let guest = GuestMem::new(1);
        rt.add_block(guest.base, &MOV42_RET).unwrap();
        rt.add_block(guest.base + 0x100, &MOV42_RET).unwrap();
        assert!(matches!(
            rt.add_block(guest.base + 0x200, &MOV42_RET),
            Err(RtError::OutOfRegistry)
        ));
    }
    // Block map full (capacity 8 -> max 4 live)
    {
        let mut cfg = small_config();
        cfg.blockmap_capacity = 8;
        let rt = Runtime::new(cfg).unwrap();
        let guest = GuestMem::new(1);
        for i in 0..4u64 {
            rt.add_block(guest.base + i * 0x100, &MOV42_RET).unwrap();
        }
        assert_eq!(rt.blockmap().len(), 4);
        assert!(matches!(
            rt.add_block(guest.base + 0x400, &MOV42_RET),
            Err(RtError::Full)
        ));
        assert_eq!(rt.registry().len(), 4, "failed insert rolls back registry");
        assert_eq!(rt.stats().blocks_added, 4);
        // existing 4 still found
        for i in 0..4u64 {
            assert!(rt.lookup(guest.base + i * 0x100).is_some());
        }
    }
    // Cache exhausted
    {
        let mut cfg = small_config();
        cfg.cache_size = PAGE_SIZE;
        let rt = Runtime::new(cfg).unwrap();
        let guest = GuestMem::new(1);
        let big = vec![0x90u8; PAGE_SIZE];
        assert!(matches!(
            rt.add_block(guest.base, &big),
            Err(RtError::OutOfCache)
        ));
        // Error-path rollback: a freshly tracked page with no blocks must be
        // left writable again (not stuck read-only).
        assert_eq!(
            page_protection(guest.base),
            Some(PROT_READ | PROT_WRITE)
        );
        assert_eq!(rt.stats().pages_write_protected, 0);
    }
}
