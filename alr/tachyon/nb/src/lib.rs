//! libtachyon.so: the Android native bridge. Loads ARM64 libraries (via tachyon-bridge) and
//! runs their code on the Tachyon interpreter (tachyon-core).
//!
//! ART opens this library by name (`-XX:NativeBridge=libtachyon.so` or `ro.dalvik.vm.native.bridge`),
//! reads the exported `NativeBridgeItf`, and every guest call lands in [`Interp`].

use std::ffi::c_void;
use std::io::Write;
use tachyon_bridge as bridge;
use tachyon_bridge::executor::{CallInfo, Executor, HostArgs, HostRet};
use tachyon_core::Machine;

/// Opt-in trace: only writes if /data/tachyon-bridge.log already exists.
fn trace(msg: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open("/data/tachyon-bridge.log") {
        let _ = writeln!(f, "[tachyon] {msg}");
    }
}

mod overrides;
mod overrides_abi;
mod overrides_cb;

struct Interp;

impl Interp {
    fn run(&self, entry: u64, x: [u64; 8], v: [u128; 8], stack: &[u64], what: &str) -> (u64, u128) {
        let mut m = Machine::new(bridge::is_bridge_function_pointer);
        match m.call(entry, x, v, stack) {
            Ok(r) => {
                trace(&format!("{what}: entry={entry:#x} -> x0={:#x} ({} insns)", r.x0, m.steps));
                (r.x0, r.v0)
            }
            Err(fault) => {
                trace(&format!("{what}: entry={entry:#x} FAULT {fault:?}"));
                (0, 0)
            }
        }
    }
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
