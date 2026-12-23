//! Tachyon core: guest CPU state and the reference interpreter.
/// Set up what the translator keeps per thread, before the thread's first guest code
/// (see [`hold::prepare_thread`]).
pub fn prepare_thread() {
    hold::prepare_thread();
    jit::prepare_thread();
    machine::prepare_thread();
}

pub mod cpu;
pub mod guestmem;
pub mod hold;
pub mod hostcall;
pub mod interp;
pub mod jit;
pub mod machine;
pub mod fpu;
pub mod simd_a;
pub mod simd_b;
pub mod syscalls;
pub mod threads;
pub use cpu::Cpu;
pub use interp::{add_with_carry, cond_holds, Fault};
pub use machine::{CallResult, Machine, SENTINEL};
pub use threads::{GuestTls, Process};
