//! # tachyon-rt
//!
//! Runtime plumbing for TACHYON, ALR's AArch64 -> x86-64 binary translator.
//! Linux x86-64, `std` only, libc via hand-written `extern "C"` declarations.
//!
//! Modules:
//! * [`codecache`] — W^X executable code cache (memfd dual RW/RX mapping),
//!   bump allocator with alignment, flush/reset.
//! * [`blockmap`] — lock-free guest-PC -> host-code hash map (open addressing,
//!   single-writer insert/remove) and the direct-mapped [`InlineCache`] layout
//!   probed by generated code.
//! * [`registry`] — host RIP -> guest PC block registry (sorted, lock-free
//!   binary search) and per-page block lists / protection bookkeeping.
//! * [`signal`] — SIGSEGV/SIGBUS/SIGILL/SIGFPE install, ucontext access,
//!   fault hook, last-fault record, chaining.
//! * [`ctx`] — [`ThreadContext`] guest state + r15 context-pointer convention.
//! * [`trampoline`] — hand-encoded enter/exit stubs in the code cache.
//! * [`mem`] — mmap/mprotect/fixed guest region helpers.
//! * [`runtime`] — [`Runtime`] facade wiring everything together.
//!
//! Quick example:
//! ```no_run
//! use tachyon_rt::{Runtime, RuntimeConfig, ThreadContext};
//! let rt = Runtime::new(RuntimeConfig::default()).unwrap();
//! rt.install_signal_handlers().unwrap();
//! // add blocks with rt.add_block(guest_pc, &x86_code)...
//! // let mut ctx = ThreadContext::new();
//! // let ret = rt.trampoline().call(&mut ctx, host_rx);
//! ```

pub mod blockmap;
pub mod codecache;
pub mod ctx;
pub mod libc;
pub mod mem;
pub mod registry;
pub mod runtime;
pub mod signal;
pub mod trampoline;

pub use blockmap::{inline_slot_index, BlockMap, InlineCache, InlineSlot};
pub use codecache::{CacheMap, CodeAlloc, CodeCache};
pub use ctx::{
    current_context, ThreadContext, CONTEXT_POINTER_REG, CTX_EXIT_STUB_OFF, CTX_FPCR_OFF,
    CTX_FPSR_OFF, CTX_GUEST_PC_OFF, CTX_HOST_SCRATCH_OFF, CTX_NZCV_OFF, CTX_PC_OFF, CTX_RESERVED_OFF,
    CTX_SP_OFF, CTX_TPIDR_EL0_OFF, CTX_V_OFF, CTX_X_OFF,
};
pub use registry::{BlockMeta, BlockRegistry, GuestLocation, PageEntry, PageTable};
pub use runtime::{
    BlockHandle, Runtime, RuntimeConfig, RuntimeCore, Stats, StatsSnapshot, FAULT_FALLBACK,
    FAULT_HANDLED,
};
pub use signal::{
    clear_last_fault, last_fault, FaultContext, FaultHook, FaultSummary, HANDLED_BY_FALLBACK,
    HANDLED_BY_HOOK, HANDLED_BY_PAGE_INVALIDATION,
};
pub use trampoline::{Trampoline, ENTER_STUB, EXIT_STUB};

/// Crate-wide error type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RtError {
    /// libc/syscall error; value is `errno`.
    Os(i32),
    OutOfMemory,
    OutOfCache,
    OutOfRegistry,
    PageTableFull,
    Full,
    InvalidAlign,
    InvalidCapacity,
    InvalidAddress,
    Unmapped,
    AlreadyInstalled,
}

impl core::fmt::Display for RtError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            RtError::Os(e) => write!(f, "os error {}", e),
            other => write!(f, "{:?}", other),
        }
    }
}

impl std::error::Error for RtError {}
