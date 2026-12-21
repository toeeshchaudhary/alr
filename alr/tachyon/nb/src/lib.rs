//! libtachyon.so: the Android native bridge. Loads ARM64 libraries (via tachyon-bridge) and
//! runs their code on the Tachyon interpreter (tachyon-core).
//!
//! ART opens this library by name (`-XX:NativeBridge=libtachyon.so` or `ro.dalvik.vm.native.bridge`),
//! reads the exported `NativeBridgeItf`, and every guest call lands in [`Interp`].

use std::ffi::c_void;
use std::io::Write;
use tachyon_bridge as bridge;
use tachyon_bridge::executor::{CallInfo, CallKind, Executor, HostArgs, HostRet};
use tachyon_core::Machine;

/// Opt-in trace: only writes if /data/tachyon-bridge.log already exists.
fn trace(msg: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open("/data/tachyon-bridge.log") {
        let _ = writeln!(f, "[tachyon] {msg}");
    }
}

mod overrides;
mod overrides_abi;
pub mod overrides_cb;

pub(crate) struct Interp;

impl Interp {
    /// Turn a guest function address into a host-callable SysV thunk.  Used by
    /// callback wrappers (qsort comparators, pthread start routines, ...).
    pub(crate) fn make_thunk(entry: u64, name: &str) -> Result<u64, String> {
        use std::sync::Arc;
        let ctx = tachyon_bridge::thunk::TrampolineCtx {
            executor: Arc::new(Interp),
            handle: std::ptr::null_mut(),
            entry,
            name: name.to_string(),
            shorty: String::new(),
            len: 0,
            jni_call_type: tachyon_bridge::abi::JNI_CALL_TYPE_REGULAR,
            kind: CallKind::NativeMethod,
        };
        let p = tachyon_bridge::thunk::make_trampoline(ctx)?;
        Ok(p as usize as u64)
    }

    fn run(&self, entry: u64, x: [u64; 8], v: [u128; 8], stack: &[u64], what: &str) -> (u64, u128) {
        // One Machine (stack, JIT, code cache) per host thread, reused across calls so hot guest
        // code stays translated and the guest's TLS block is stable. Re-entrant calls (a guest
        // callback invoked while another guest call is on this thread's stack) take another one
        // from the pool and share the thread's TLS.
        let mut m = POOL.with(|p| p.borrow_mut().pop()).unwrap_or_else(|| {
            let mut m = Machine::new(bridge::is_bridge_function_pointer);
            m.tpidr_el0 = THREAD_TLS.with(|t| t.get());
            m
        });
        let result = m.call(entry, x, v, stack);
        let steps = m.steps;
        THREAD_TLS.with(|t| {
            if t.get() == 0 {
                t.set(m.tpidr_el0);
            }
        });
        POOL.with(|p| p.borrow_mut().push(m));
        match result {
            Ok(r) => {
                trace(&format!("{what}: entry={entry:#x} -> x0={:#x} ({steps} insns)", r.x0));
                (r.x0, r.v0)
            }
            Err(fault) => {
                trace(&format!("{what}: entry={entry:#x} FAULT {fault:?}"));
                (0, 0)
            }
        }
    }
}

thread_local! {
    static POOL: std::cell::RefCell<Vec<Machine>> = const { std::cell::RefCell::new(Vec::new()) };
    static THREAD_TLS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

impl Executor for Interp {
    fn invoke(&self, call: &CallInfo<'_>, args: &HostArgs) -> HostRet {
        // SysV -> AAPCS64: six integer registers map to x0..x5; SysV stack words continue with
        // the integer arguments (x6, x7) and then genuine stack arguments.
        let host_stack = (args.stack_ptr + 8) as *const u64;
        let word = |i: usize| unsafe { std::ptr::read(host_stack.add(i)) };
        let mut x = [0u64; 8];
        x[..6].copy_from_slice(&args.gpr);
        x[6] = word(0);
        x[7] = word(1);
        let extra = [word(2), word(3), word(4), word(5), word(6), word(7)];
        let mut v = [0u128; 8];
        for i in 0..8 {
            v[i] = args.xmm[i][0] as u128 | ((args.xmm[i][1] as u128) << 64);
        }
        let (x0, v0) = self.run(call.entry, x, v, &extra, call.name);
        HostRet { rax: x0, xmm0: [v0 as u64, (v0 >> 64) as u64] }
    }

    fn run_init(&self, _handle: *mut c_void, func: u64) -> Result<(), String> {
        self.run(func, [0; 8], [0; 8], &[], "init");
        Ok(())
    }
}

extern "C" fn install() {
    bridge::set_executor(Interp);
    bridge::set_symbol_override(overrides::lookup);
    trace("installed interpreter executor");
}

// Run before ART touches the bridge, so every trampoline gets the interpreter executor.
#[used]
#[link_section = ".init_array"]
static INIT: extern "C" fn() = install;

// Keep the bridge's exported interface alive in this cdylib.
#[used]
static KEEP: &bridge::abi::NativeBridgeCallbacks = &bridge::NativeBridgeItf;
