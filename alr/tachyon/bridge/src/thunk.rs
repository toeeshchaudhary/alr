//! Host-callable x86-64 trampolines.
//!
//! ART calls native methods with the x86-64 SysV ABI. `getTrampoline` returns
//! a small block of emitted x86-64 machine code that:
//!
//!   1. spills all argument registers (6 GPRs + 8 XMMs) plus a pointer to the
//!      caller's stack frame (for stack args) into a [`HostArgs`],
//!   2. calls [`thunk_dispatch`] with `(ctx, &args, &ret_buf)`,
//!   3. loads RAX and XMM0 from the result buffer and returns to the caller.
//!
//! There is no allocation, no lock and no dynamic dispatch beyond the single
//! virtual call on the `Executor` stored in the thunk context.

use crate::abi::JNICallType;
use crate::executor::{CallInfo, CallKind, Executor, HostArgs, HostRet};
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// A hypercall-safe leaked context referenced (as an absolute imm64) by the
/// emitted thunk.
pub struct TrampolineCtx {
    pub executor: Arc<dyn Executor>,
    pub handle: *mut c_void,
    pub entry: u64,
    pub name: String,
    pub shorty: String,
    pub len: u32,
    pub jni_call_type: JNICallType,
    pub kind: CallKind,
}

// TrampolineCtx is immutable after creation and only read from dispatch.
unsafe impl Send for TrampolineCtx {}
unsafe impl Sync for TrampolineCtx {}

extern "C" fn thunk_dispatch(
    ctx: *const TrampolineCtx,
    args: *const HostArgs,
    ret: *mut HostRet,
) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if ctx.is_null() || args.is_null() {
            return HostRet::default();
        }
        let ctx = unsafe { &*ctx };
        let args = unsafe { &*args };
        let info = CallInfo {
            kind: ctx.kind,
            handle: ctx.handle,
            entry: ctx.entry,
            name: &ctx.name,
            shorty: &ctx.shorty,
            len: ctx.len,
            jni_call_type: ctx.jni_call_type,
        };
        ctx.executor.invoke(&info, args)
    }))
    .unwrap_or_default();
    if !ret.is_null() {
        unsafe { *ret = result };
    }
}

// ---------------------------------------------------------------------------
// Executable page allocator (bump allocator over RWX pages, never freed in
// this first version; documented in REPORT.md).
// ---------------------------------------------------------------------------

struct ThunkArenaState {
    next: *mut u8,
    remaining: usize,
}

unsafe impl Send for ThunkArenaState {}

static ARENA: Mutex<Option<ThunkArenaState>> = Mutex::new(None);
const ARENA_CHUNK: usize = 64 * 1024;
const THUNK_ALIGN: usize = 16;
/// Worst case thunk size; computed exact below but reserve with 16-byte slack.
const THUNK_MAX_LEN: usize = 224;

static THUNK_COUNT: AtomicUsize = AtomicUsize::new(0);

fn alloc_code(size: usize) -> Result<*mut u8, String> {
    if size > ARENA_CHUNK {
        return Err("thunk too large".to_string());
    }
    let mut guard = ARENA.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(state) = guard.as_mut() {
        let aligned = (state.next as usize + (THUNK_ALIGN - 1)) & !(THUNK_ALIGN - 1);
        let consumed = aligned - state.next as usize + size;
        if consumed <= state.remaining {
            let p = aligned as *mut u8;
            state.next = (aligned + size) as *mut u8;
            state.remaining -= consumed;
            return Ok(p);
        }
    }
    let chunk = crate::sys::map_anon(
        ARENA_CHUNK,
        crate::sys::PROT_READ | crate::sys::PROT_WRITE | crate::sys::PROT_EXEC,
    )?;
    let p = chunk as usize; // mmap is page aligned, so 16-byte aligned
    *guard = Some(ThunkArenaState {
        next: (p + size) as *mut u8,
        remaining: ARENA_CHUNK - size,
    });
    Ok(p as *mut u8)
}

/// Create a host-callable thunk and return its address.
pub fn make_trampoline(ctx: TrampolineCtx) -> Result<*mut c_void, String> {
    let ctx_ptr = Box::into_raw(Box::new(ctx)) as usize as u64;
    let dispatch = thunk_dispatch as *const () as usize as u64;

    let code = alloc_code(THUNK_MAX_LEN)?;
    let mut b = CodeBuf::new(code);
    b.emit_thunk(ctx_ptr, dispatch);
    let len = b.len();
    debug_assert!(len <= THUNK_MAX_LEN);
    THUNK_COUNT.fetch_add(1, Ordering::Relaxed);
    Ok(code as *mut c_void)
}

pub fn thunk_count() -> usize {
    THUNK_COUNT.load(Ordering::Relaxed)
}

struct CodeBuf {
    ptr: *mut u8,
    pos: usize,
}

impl CodeBuf {
    fn new(ptr: *mut u8) -> Self {
        CodeBuf { ptr, pos: 0 }
    }

    fn len(&self) -> usize {
        self.pos
    }

    fn push(&mut self, bytes: &[u8]) {
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.ptr.add(self.pos), bytes.len());
        }
        self.pos += bytes.len();
    }

    fn push_u32(&mut self, v: u32) {
        self.push(&v.to_le_bytes());
    }

    fn push_u64(&mut self, v: u64) {
        self.push(&v.to_le_bytes());
    }

    /// Emit the full trampoline. Frame layout (rsp after `sub rsp, 0x108`):
    ///
    /// ```text
    ///   0x00..0x30  HostArgs.gpr    (rdi,rsi,rdx,rcx,r8,r9)
    ///   0x30..0xb0  HostArgs.xmm    (xmm0..7, 16 bytes each)
    ///   0xb0        HostArgs.stack_ptr = rsp+0x108
    ///   0xb8        HostArgs.ret_addr  = [rsp+0x108]
    ///   0xc0        HostRet.rax
    ///   0xc8        HostRet.xmm0
    /// ```
    fn emit_thunk(&mut self, ctx_ptr: u64, dispatch: u64) {
        // sub rsp, 0x108  -> rsp is 16-byte aligned before the call.
        self.push(&[0x48, 0x81, 0xEC, 0x08, 0x01, 0x00, 0x00]);

        // Save the 6 integer argument registers.
        // mov [rsp+off], reg   (48/4c 89 modrm sib disp8)
        let gpr_stores: [[u8; 5]; 6] = [
            [0x48, 0x89, 0x7C, 0x24, 0x00], // rdi
            [0x48, 0x89, 0x74, 0x24, 0x08], // rsi
            [0x48, 0x89, 0x54, 0x24, 0x10], // rdx
            [0x48, 0x89, 0x4C, 0x24, 0x18], // rcx
            [0x4C, 0x89, 0x44, 0x24, 0x20], // r8
            [0x4C, 0x89, 0x4C, 0x24, 0x28], // r9
        ];
        for s in &gpr_stores {
            self.push(s);
        }

        // movdqu [rsp + 0x30 + 16*n], xmmN  : F3 0F 7F /r
        for n in 0u8..8 {
            let disp = 0x30u32 + 16 * n as u32;
            self.push(&[0xF3, 0x0F, 0x7F, 0x84 | (n << 3), 0x24]);
            self.push_u32(disp);
        }

        // lea rax, [rsp+0x108]
        self.push(&[0x48, 0x8D, 0x84, 0x24]);
        self.push_u32(0x108);
        // mov [rsp+0xB0], rax  (stack_ptr)
        self.push(&[0x48, 0x89, 0x84, 0x24]);
        self.push_u32(0xB0);
        // mov rax, [rsp+0x108]
        self.push(&[0x48, 0x8B, 0x84, 0x24]);
        self.push_u32(0x108);
        // mov [rsp+0xB8], rax  (ret_addr)
        self.push(&[0x48, 0x89, 0x84, 0x24]);
        self.push_u32(0xB8);

        // mov rdi, imm64 (ctx)
        self.push(&[0x48, 0xBF]);
        self.push_u64(ctx_ptr);
        // mov rsi, rsp
        self.push(&[0x48, 0x89, 0xE6]);
        // lea rdx, [rsp+0xC0]
        self.push(&[0x48, 0x8D, 0x94, 0x24]);
        self.push_u32(0xC0);
        // mov rax, imm64 (dispatch)
        self.push(&[0x48, 0xB8]);
        self.push_u64(dispatch);
        // call rax
        self.push(&[0xFF, 0xD0]);

        // mov rax, [rsp+0xC0]
        self.push(&[0x48, 0x8B, 0x84, 0x24]);
        self.push_u32(0xC0);
        // movdqu xmm0, [rsp+0xC8]
        self.push(&[0xF3, 0x0F, 0x6F, 0x84, 0x24]);
        self.push_u32(0xC8);
        // add rsp, 0x108
        self.push(&[0x48, 0x81, 0xC4, 0x08, 0x01, 0x00, 0x00]);
        // ret
        self.push(&[0xC3]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executor::{HostArgs, MockExecutor};
    use std::sync::Arc;

    #[test]
    fn thunk_forwards_gpr_and_stack_args() {
        let mock = Arc::new(MockExecutor::new());
        mock.set_return(HostRet {
            rax: 0xdead_beef_cafe_1234,
            xmm0: [1, 2],
        });
        let ctx = TrampolineCtx {
            executor: mock.clone(),
            handle: 0x1234 as *mut c_void,
            entry: 0xfeed_face,
            name: "nativeFoo".into(),
            shorty: "IJ".into(),
            len: 2,
            jni_call_type: 1,
            kind: CallKind::NativeMethod,
        };
        let thunk = make_trampoline(ctx).expect("thunk alloc");

        // Call with 8 arguments; args 7 and 8 live on the stack.
        let f: extern "C" fn(u64, u64, u64, u64, u64, u64, u64, u64) -> u64 =
            unsafe { std::mem::transmute(thunk) };
        let ret = f(
            0x1111_1111_1111_1111,
            0x2222_2222_2222_2222,
            0x3333_3333_3333_3333,
            0x4444_4444_4444_4444,
            0x5555_5555_5555_5555,
            0x6666_6666_6666_6666,
            0x7777_7777_7777_7777,
            0x8888_8888_8888_8888,
        );
        assert_eq!(ret, 0xdead_beef_cafe_1234);

        let calls = mock.calls();
        assert_eq!(calls.len(), 1);
        let c = &calls[0];
        assert_eq!(c.kind, CallKind::NativeMethod);
        assert_eq!(c.handle, 0x1234);
        assert_eq!(c.entry, 0xfeed_face);
        assert_eq!(c.name, "nativeFoo");
        assert_eq!(c.shorty, "IJ");
        assert_eq!(c.len, 2);
        assert_eq!(c.jni_call_type, 1);
        assert_eq!(
            c.args.gpr,
            [
                0x1111_1111_1111_1111,
                0x2222_2222_2222_2222,
                0x3333_3333_3333_3333,
                0x4444_4444_4444_4444,
                0x5555_5555_5555_5555,
                0x6666_6666_6666_6666,
            ]
        );
        // stack_ptr points at the return address; the 7th arg is at +8.
        let stack_arg7 = unsafe { *((c.args.stack_ptr + 8) as *const u64) };
        let stack_arg8 = unsafe { *((c.args.stack_ptr + 16) as *const u64) };
        assert_eq!(stack_arg7, 0x7777_7777_7777_7777);
        assert_eq!(stack_arg8, 0x8888_8888_8888_8888);
        // ret_addr must point into this test function's code.
        assert_ne!(c.args.ret_addr, 0);
    }

    #[test]
    fn thunk_forwards_and_returns_xmm() {
        let mock = Arc::new(MockExecutor::new());
        let xmm_ret = (std::f64::consts::PI).to_bits();
        mock.set_return(HostRet {
            rax: 0,
            xmm0: [xmm_ret, 0],
        });
        let ctx = TrampolineCtx {
            executor: mock.clone(),
            handle: std::ptr::null_mut(),
            entry: 0x42,
            name: "f".into(),
            shorty: "DD".into(),
            len: 2,
            jni_call_type: crate::abi::JNI_CALL_TYPE_REGULAR,
            kind: CallKind::JniOnLoad,
        };
        let thunk = make_trampoline(ctx).expect("thunk alloc");
        let f: extern "C" fn(f64, f64) -> f64 = unsafe { std::mem::transmute(thunk) };
        let out = f(1.5, 2.25);
        assert_eq!(out.to_bits(), xmm_ret);
        let calls = mock.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].args.xmm[0][0], 1.5f64.to_bits());
        assert_eq!(calls[0].args.xmm[1][0], 2.25f64.to_bits());
        assert_eq!(calls[0].kind, CallKind::JniOnLoad);
    }

    #[test]
    fn thunk_catches_panics() {
        struct PanicExec;
        impl Executor for PanicExec {
            fn invoke(&self, _c: &CallInfo<'_>, _a: &HostArgs) -> HostRet {
                panic!("boom");
            }
        }
        let ctx = TrampolineCtx {
            executor: Arc::new(PanicExec),
            handle: std::ptr::null_mut(),
            entry: 1,
            name: "p".into(),
            shorty: "".into(),
            len: 0,
            jni_call_type: 1,
            kind: CallKind::NativeMethod,
        };
        let thunk = make_trampoline(ctx).expect("thunk alloc");
        let f: extern "C" fn(u64) -> u64 = unsafe { std::mem::transmute(thunk) };
        assert_eq!(f(0), 0);
    }
}

// JNICallType type alias re-exported for thunk callers.