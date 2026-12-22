//! Host <-> guest execution boundary and the mock executor used by tests.

use crate::abi::JNI_CALL_TYPE_REGULAR;
use std::ffi::{c_int, c_void};
use std::sync::Mutex;

/// Register snapshot captured by the x86-64 trampoline at entry.
///
/// Layout is *hard coded* in `thunk.rs` (the emitted machine code writes to
/// these exact offsets). The unit tests assert the offsets.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostArgs {
    /// rdi, rsi, rdx, rcx, r8, r9
    pub gpr: [u64; 6],
    /// xmm0..xmm7, as raw 128-bit little-endian pairs.
    pub xmm: [[u64; 2]; 8],
    /// Address of the return address word on the host stack at thunk entry.
    /// Stack arguments to the JNI method start at `stack_ptr + 8`.
    pub stack_ptr: u64,
    /// The return address itself.
    pub ret_addr: u64,
}

/// Return value handed back to the host caller by the trampoline.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostRet {
    /// RAX: integers, JNI pointers, jvalue, jint, ...
    pub rax: u64,
    /// XMM0: floats/doubles.
    pub xmm0: [u64; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallKind {
    /// A JNI native method entry point.
    NativeMethod,
    /// `JNI_OnLoad`.
    JniOnLoad,
    /// A guest function passed to host code (thread start routine, comparator, ...): its first
    /// argument is not a JNI pointer.
    Callback,
}

/// Description of a guest call, handed to the translator via [`Executor`].
pub struct CallInfo<'a> {
    pub kind: CallKind,
    /// Library handle returned by `loadLibrary` (or null for a raw function pointer).
    pub handle: *mut c_void,
    /// Guest address of the entry point (already resolved, load bias applied).
    pub entry: u64,
    /// Symbol name ("" for raw function pointers).
    pub name: &'a str,
    /// JNI shorty descriptor ("" if unavailable).
    pub shorty: &'a str,
    /// Shorty length supplied by ART.
    pub len: u32,
    /// `JNICallType` (1 = regular JNI, 2 = @CriticalNative).
    pub jni_call_type: c_int,
}

/// The translator plugs in here. Every host-callable thunk returned by the
/// bridge routes through this trait.
pub trait Executor: Send + Sync {
    /// Invoke the guest entry point with the captured host arguments.
    fn invoke(&self, call: &CallInfo<'_>, args: &HostArgs) -> HostRet;

    /// Run a guest initializer (`DT_INIT` / `DT_INIT_ARRAY`). Called after a
    /// library is mapped and relocated. Returning `Err` aborts the load.
    fn run_init(&self, handle: *mut c_void, func: u64) -> Result<(), String> {
        let _ = (handle, func);
        Ok(())
    }
}

/// Default executor: returns zero and does nothing. Useful before a real
/// translator has been installed.
pub struct NoopExecutor;

impl Executor for NoopExecutor {
    fn invoke(&self, _call: &CallInfo<'_>, _args: &HostArgs) -> HostRet {
        HostRet::default()
    }
}

#[derive(Clone, Debug)]
pub struct RecordedCall {
    pub kind: CallKind,
    pub handle: usize,
    pub entry: u64,
    pub name: String,
    pub shorty: String,
    pub len: u32,
    pub jni_call_type: c_int,
    pub args: HostArgs,
    /// The first eight stack-argument words (`stack_ptr + 8 ..`), copied while the call was live:
    /// the caller's outgoing argument area is dead stack once the call returns.
    pub stack_words: [u64; 8],
}

struct MockState {
    calls: Vec<RecordedCall>,
    init_calls: Vec<(usize, u64)>,
    ret: HostRet,
    init_error: Option<String>,
}

/// Test / bring-up executor. Records every invocation and returns a canned
/// value.
pub struct MockExecutor {
    state: Mutex<MockState>,
}

impl MockExecutor {
    pub fn new() -> Self {
        MockExecutor {
            state: Mutex::new(MockState {
                calls: Vec::new(),
                init_calls: Vec::new(),
                ret: HostRet::default(),
                init_error: None,
            }),
        }
    }

    pub fn set_return(&self, ret: HostRet) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.ret = ret;
    }

    pub fn set_init_error(&self, msg: Option<String>) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.init_error = msg;
    }

    pub fn calls(&self) -> Vec<RecordedCall> {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.calls.clone()
    }

    pub fn init_calls(&self) -> Vec<(usize, u64)> {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.init_calls.clone()
    }

    pub fn clear(&self) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.calls.clear();
        s.init_calls.clear();
    }
}

impl Default for MockExecutor {
    fn default() -> Self {
        Self::new()
    }
}

impl Executor for MockExecutor {
    fn invoke(&self, call: &CallInfo<'_>, args: &HostArgs) -> HostRet {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.calls.push(RecordedCall {
            kind: call.kind,
            handle: call.handle as usize,
            entry: call.entry,
            name: call.name.to_string(),
            shorty: call.shorty.to_string(),
            len: call.len,
            jni_call_type: call.jni_call_type,
            args: *args,
            stack_words: if args.stack_ptr == 0 {
                [0; 8]
            } else {
                let base = (args.stack_ptr + 8) as *const u64;
                // SAFETY: the thunk's caller frame is live for the duration of this call.
                std::array::from_fn(|i| unsafe { std::ptr::read_volatile(base.add(i)) })
            },
        });
        s.ret
    }

    fn run_init(&self, handle: *mut c_void, func: u64) -> Result<(), String> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.init_calls.push((handle as usize, func));
        if let Some(msg) = &s.init_error {
            return Err(msg.clone());
        }
        Ok(())
    }
}

/// Convenience for tests: build a regular-JNI call description.
pub fn regular_call<'a>(entry: u64, name: &'a str) -> CallInfo<'a> {
    CallInfo {
        kind: CallKind::NativeMethod,
        handle: std::ptr::null_mut(),
        entry,
        name,
        shorty: "",
        len: 0,
        jni_call_type: JNI_CALL_TYPE_REGULAR,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    #[test]
    fn host_args_layout_matches_asm() {
        assert_eq!(size_of::<HostArgs>(), 192);
        assert_eq!(offset_of!(HostArgs, gpr), 0);
        assert_eq!(offset_of!(HostArgs, xmm), 48);
        assert_eq!(offset_of!(HostArgs, stack_ptr), 176);
        assert_eq!(offset_of!(HostArgs, ret_addr), 184);
        assert_eq!(size_of::<HostRet>(), 24);
        assert_eq!(offset_of!(HostRet, rax), 0);
        assert_eq!(offset_of!(HostRet, xmm0), 8);
    }
}
