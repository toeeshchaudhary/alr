//! Diagnostics for guest code: guest backtraces and checked `free` (enabled only when the bridge
//! log file exists, i.e. when tracing is on).

use std::ffi::c_void;

extern "C" {
    fn free(p: *mut c_void);
}

/// "module+offset" for a guest address.
pub fn describe(addr: u64) -> String {
    // The module with the highest base at or below the address (modules are mapped back to back).
    let best = tachyon_bridge::elf::guest_modules()
        .into_iter()
        .filter(|m| addr >= m.base && addr - m.base < (1 << 30))
        .max_by_key(|m| m.base);
    match best {
        Some(m) => {
            let name = m.path.rsplit('/').next().unwrap_or(&m.path).to_string();
            format!("{name}+{:#x}", addr - m.base)
        }
        None => format!("{addr:#x}"),
    }
}

/// Walk the AArch64 frame-pointer chain of the CPU last run on this thread.
pub fn guest_backtrace() -> String {
    let cpu = tachyon_core::jit::last_cpu();
    if cpu.is_null() {
        return "<no guest cpu>".into();
    }
    let c = unsafe { &*cpu };
    let mut out = format!("pc={} lr={}", describe(c.pc), describe(c.x[30]));
    let mut fp = c.x[29];
    for _ in 0..24 {
        if fp == 0 || fp & 7 != 0 || fp < 0x10000 {
            break;
        }
        let (next, ret) = unsafe { (*(fp as *const u64), *((fp + 8) as *const u64)) };
        out.push_str(&format!(" <- {}", describe(ret)));
        if next <= fp {
            break;
        }
        fp = next;
    }
    out
}

/// `free` that reports obviously bogus pointers (with a guest backtrace) before forwarding.
pub extern "C" fn checked_free(p: *mut c_void) {
    if !p.is_null() && (p as usize) < 0x10000 {
        crate::trace(&format!("[diag] free({p:p}) from guest: {}", guest_backtrace()));
        let cpu = tachyon_core::jit::last_cpu();
        if !cpu.is_null() {
            let c = unsafe { &*cpu };
            crate::trace(&format!("[diag] x0..x8 = {:x?} x29={:#x} sp={:#x}", &c.x[..9], c.x[29], c.sp));
            // The caller's frame (android_main) sits at x29 of the frame that called us.
            let fp = c.x[29];
            let mut words = String::new();
            let top = unsafe { *(fp as *const u64) }; // caller's fp
            for i in 0..16u64 {
                let a = fp + i * 8;
                words.push_str(&format!("{:#x}:{:#x} ", a, unsafe { *(a as *const u64) }));
            }
            crate::trace(&format!("[diag] frame@{fp:#x} prev_fp={top:#x}: {words}"));
        }
    }
    unsafe { free(p) }
}

// --- dynamic loading tracing -------------------------------------------------------------

extern "C" {
    fn dlopen(name: *const std::ffi::c_char, flags: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const std::ffi::c_char) -> *mut c_void;
    fn dlerror() -> *const std::ffi::c_char;
}

fn cstr(p: *const std::ffi::c_char) -> String {
    if p.is_null() {
        "<null>".into()
    } else {
        unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }
}

pub(crate) fn prepare_thread() {
    GUEST_DLERROR.with(|_| ());
}

thread_local! {
    static GUEST_DLERROR: std::cell::RefCell<Option<std::ffi::CString>> = const { std::cell::RefCell::new(None) };
}

fn set_guest_dlerror(msg: String) {
    GUEST_DLERROR.with(|e| *e.borrow_mut() = std::ffi::CString::new(msg.replace('\0', "")).ok());
}

pub extern "C" fn traced_dlopen(name: *const std::ffi::c_char, flags: i32) -> *mut c_void {
    // An ARM64 library opening another ARM64 library: the host linker cannot load it, so the
    // Tachyon loader does (libtorch_client.so -> libtorch_world.so).
    if !name.is_null() {
        if let Some(r) = tachyon_bridge::guest_dlopen(&cstr(name), flags) {
            return match r {
                Ok(h) => {
                    crate::trace(&format!("[diag] guest dlopen({}) = {h:p}", cstr(name)));
                    h
                }
                Err(e) => {
                    crate::trace(&format!("[diag] guest dlopen({}) failed: {e}", cstr(name)));
                    set_guest_dlerror(e);
                    std::ptr::null_mut()
                }
            };
        }
    }
    let h = unsafe { dlopen(name, flags) };
    crate::trace(&format!("[diag] dlopen({}, {flags:#x}) = {h:p}", cstr(name)));
    h
}

pub extern "C" fn guest_dlclose(handle: *mut c_void) -> i32 {
    if tachyon_bridge::is_guest_handle(handle) {
        return 0; // guest libraries stay mapped for the life of the process
    }
    extern "C" {
        fn dlclose(h: *mut c_void) -> i32;
    }
    unsafe { dlclose(handle) }
}

pub extern "C" fn traced_dlsym(handle: *mut c_void, name: *const std::ffi::c_char) -> *mut c_void {
    // Guest dlsym of a symbol the bridge overrides (callback wrappers, ABI adapters) must yield
    // the override, exactly as a relocation against that name would.
    if !name.is_null() {
        if let Some(a) = crate::overrides::lookup(&cstr(name)) {
            crate::trace(&format!("[diag] dlsym({}) -> override", cstr(name)));
            return a as usize as *mut c_void;
        }
    }
    if !name.is_null() && tachyon_bridge::is_guest_handle(handle) {
        let r = tachyon_bridge::guest_dlsym(handle, &cstr(name));
        crate::trace(&format!("[diag] guest dlsym({handle:p}, {}) = {r:x?}", cstr(name)));
        return match r {
            Some(a) => a as usize as *mut c_void,
            None => {
                set_guest_dlerror(format!("undefined symbol: {}", cstr(name)));
                std::ptr::null_mut()
            }
        };
    }
    let p = unsafe { dlsym(handle, name) };
    crate::trace(&format!("[diag] dlsym({handle:p}, {}) = {p:p}", cstr(name)));
    p
}

pub extern "C" fn traced_dlerror() -> *const std::ffi::c_char {
    let ours = GUEST_DLERROR.with(|e| e.borrow_mut().take());
    if let Some(msg) = ours {
        // One small string per failing guest dlopen/dlsym; leaking keeps the pointer valid.
        return Box::leak(msg.into_boxed_c_str()).as_ptr();
    }
    let e = unsafe { dlerror() };
    crate::trace(&format!("[diag] dlerror() = {}", cstr(e)));
    e
}

// --- stall dumps -------------------------------------------------------------------------

#[repr(C)]
struct DlInfo {
    fname: *const std::ffi::c_char,
    fbase: *mut c_void,
    sname: *const std::ffi::c_char,
    saddr: *mut c_void,
}

extern "C" {
    fn dladdr(addr: *const c_void, info: *mut DlInfo) -> i32;
}

/// Guest module+offset, or host library!symbol for addresses outside guest code.
fn where_is(addr: u64) -> String {
    let guest = describe(addr);
    if !guest.starts_with("0x") {
        return guest;
    }
    let mut info = DlInfo { fname: std::ptr::null(), fbase: std::ptr::null_mut(), sname: std::ptr::null(), saddr: std::ptr::null_mut() };
    if unsafe { dladdr(addr as *const c_void, &mut info) } != 0 {
        let lib = if info.fname.is_null() { String::new() } else { cstr(info.fname) };
        let lib = lib.rsplit('/').next().unwrap_or("").to_string();
        let sym = if info.sname.is_null() { String::new() } else { cstr(info.sname) };
        return format!("host {lib}!{sym}");
    }
    guest
}

/// TACHYON_STALL_DUMP=<seconds>: every interval, log where every thread running guest code is
/// (pc, lr and the frame-pointer chain). Finds hangs where Java-level stack dumps cannot help.
pub fn start_stall_dumper() {
    // Threads do not survive fork: start one dumper per process (pid).
    static PID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let pid = std::process::id();
    if PID.load(std::sync::atomic::Ordering::Relaxed) == pid {
        return;
    }
    let Some(secs) = std::env::var("TACHYON_STALL_DUMP").ok().and_then(|v| v.parse::<u64>().ok()) else { return };
    if PID.swap(pid, std::sync::atomic::Ordering::Relaxed) == pid {
        return;
    }
    {
        crate::trace(&format!("[stall] dumper for pid {pid}"));
        let r = std::thread::Builder::new()
            .name("tachyon-stall".into())
            .spawn(move || loop {
                // Every `secs` seconds, or at once when /data/tachyon-dump-now appears.
                for _ in 0..secs.max(1) {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    if std::fs::remove_file("/data/tachyon-dump-now").is_ok() {
                        break;
                    }
                }
                let (flushes, blocks) = tachyon_core::jit::jit_counters();
                crate::trace(&format!("[stall] tick: {blocks} blocks translated in {} ms, {flushes} cache flushes",
                    tachyon_core::jit::translate_ns() / 1_000_000));
                let Some(live) = tachyon_core::machine::try_live_cpus() else {
                    crate::trace("[stall] guest call registry is locked");
                    continue;
                };
                crate::trace(&format!("[stall] {} thread(s) in guest code", live.len()));
                for (n, w) in tachyon_core::jit::fallback_report(80) {
                    crate::trace(&format!("[stall-stats] {n:>10}  {w:08x}")); // with TACHYON_STATS=1
                }
                let Some(mem) = SafeRead::new() else { continue };
                for (tid, pc, lr, fp, sp) in live {
                    let mut chain = String::new();
                    let mut f = fp;
                    for _ in 0..16 {
                        if f == 0 || f & 7 != 0 || f < 0x10000 {
                            break;
                        }
                        let mut record = [0u64; 2];
                        if mem.read(f, &mut record) != 2 {
                            break;
                        }
                        let [next, ret] = record;
                        chain.push_str(&format!(" <- {}", describe(ret)));
                        if next <= f {
                            break;
                        }
                        f = next;
                    }
                    crate::trace(&format!("[stall] tid {tid} pc={} lr={} sp={sp:#x}{chain}", where_is(pc), where_is(lr)));
                    crate::trace(&format!("[stall-stack] tid {tid}{}", return_addresses(sp)));
                }
            });
        if let Err(e) = r {
            crate::trace(&format!("[stall] dumper thread failed: {e}"));
        }
    }
}

extern "C" {
    fn pipe(fds: *mut i32) -> i32;
    fn write(fd: i32, buf: *const u8, n: usize) -> isize;
    fn read(fd: i32, buf: *mut u8, n: usize) -> isize;
    fn close(fd: i32) -> i32;
}

/// Reads of possibly unmapped memory, copied through a pipe: a bad address is EFAULT there, not a
/// crash (`process_vm_readv` is not available in the sandbox).
struct SafeRead([i32; 2]);

impl SafeRead {
    fn new() -> Option<SafeRead> {
        let mut fds = [-1; 2];
        (unsafe { pipe(fds.as_mut_ptr()) } == 0).then_some(SafeRead(fds))
    }

    /// Words read (at most a pipe buffer's worth).
    fn read(&self, at: u64, buf: &mut [u64]) -> usize {
        let n = unsafe { write(self.0[1], at as *const u8, buf.len() * 8) };
        if n <= 0 {
            return 0;
        }
        unsafe { read(self.0[0], buf.as_mut_ptr() as *mut u8, n as usize) }.max(0) as usize / 8
    }
}

impl Drop for SafeRead {
    fn drop(&mut self) {
        for fd in self.0 {
            unsafe { close(fd) };
        }
    }
}

/// The same for the host stack: words that point just after an x86-64 call instruction in a loaded
/// library. For crashes in host code, where the guest registers say nothing.
pub fn host_return_addresses(sp: u64) -> String {
    let Some(mem) = SafeRead::new() else { return String::new() };
    let mut out = String::new();
    let mut found = 0;
    for page in 0..8u64 {
        let mut words = [0u64; 64];
        let n = mem.read((sp & !7) + page * 512, &mut words);
        for &w in &words[..n] {
            let mut code = [0u64; 1];
            if w < 0x10000 || w >> 47 != 0 || mem.read(w - 8, &mut code) != 1 {
                continue;
            }
            let b = code[0].to_le_bytes(); // the eight bytes before the return address
            let indirect = |at: usize, modes: &[u8]| b[at] == 0xFF && b[at + 1] >> 3 & 7 == 2 && modes.contains(&(b[at + 1] >> 6));
            let call = b[3] == 0xE8 || indirect(6, &[0, 3]) || indirect(5, &[0, 1]) || indirect(4, &[1]) || indirect(2, &[0, 2]) || indirect(1, &[2]);
            let Some(name) = call.then(|| module_offset(w)).flatten() else { continue };
            out.push_str(&format!(" {name}"));
            found += 1;
            if found == 40 {
                return out;
            }
        }
        if n < 64 {
            break;
        }
    }
    out
}

/// "library+offset" for an address in a loaded host library.
fn module_offset(addr: u64) -> Option<String> {
    let mut info: DlInfo = unsafe { std::mem::zeroed() };
    if unsafe { dladdr(addr as *const c_void, &mut info) } == 0 || info.fname.is_null() {
        return None;
    }
    let path = unsafe { std::ffi::CStr::from_ptr(info.fname) }.to_string_lossy();
    Some(format!("{}+{:#x}", path.rsplit('/').next().unwrap_or(&path), addr - info.fbase as u64))
}

/// Return addresses found on the guest stack above `sp` (words that point just after a call
/// instruction in a guest module). Works without frame pointers, but can list stale frames.
pub fn return_addresses(sp: u64) -> String {
    let Some(mem) = SafeRead::new() else { return String::new() };
    let mut out = String::new();
    let mut found = 0;
    for page in 0..16u64 {
        let mut words = [0u64; 64];
        let n = mem.read(sp + page * 512, &mut words);
        for &w in &words[..n] {
            if w & 3 != 0 || !tachyon_bridge::is_bridge_function_pointer(w) {
                continue;
            }
            let mut code = [0u64; 1];
            if mem.read(w - 8, &mut code) != 1 {
                continue;
            }
            let insn = (code[0] >> 32) as u32;
            if insn & 0xFC00_0000 == 0x9400_0000 || insn & 0xFFFF_FC1F == 0xD63F_0000 {
                out.push_str(&format!(" {}", describe(w)));
                found += 1;
                if found == 40 {
                    return out;
                }
            }
        }
        if n < 64 {
            break;
        }
    }
    out
}
