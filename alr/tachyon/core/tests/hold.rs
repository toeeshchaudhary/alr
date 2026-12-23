//! A guest signal that arrives while the thread is inside the translator runs when it leaves.
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use tachyon_core::hold::{postpone, Hold};

static RUNS: AtomicI32 = AtomicI32::new(0);
static VALUE: AtomicU64 = AtomicU64::new(0);

#[repr(C)]
struct SigAction { handler: usize, mask: [u64; 16], flags: i32, restorer: usize }
extern "C" {
    fn sigaction(sig: i32, act: *const SigAction, old: *mut SigAction) -> i32;
    fn pthread_self() -> usize;
    fn pthread_sigqueue(t: usize, sig: i32, value: u64) -> i32;
}

extern "C" fn handler(sig: i32, info: *const u64, _uc: usize) {
    if unsafe { postpone(sig, info) } {
        return;
    }
    VALUE.store(unsafe { *info.add(3) }, Ordering::SeqCst); // si_value
    RUNS.fetch_add(1, Ordering::SeqCst);
}

#[test]
fn signals_wait_for_the_last_hold() {
    let act = SigAction { handler: handler as *const () as usize, mask: [0; 16], flags: 4, restorer: 0 };
    let raise = |v| assert_eq!(unsafe { pthread_sigqueue(pthread_self(), 40, v) }, 0);
    assert_eq!(unsafe { sigaction(40, &act, std::ptr::null_mut()) }, 0);
    raise(1);
    assert_eq!(RUNS.load(Ordering::SeqCst), 1);
    let outer = Hold::new();
    let inner = Hold::new();
    raise(2);
    raise(3);
    drop(inner);
    assert_eq!(RUNS.load(Ordering::SeqCst), 1);
    drop(outer);
    assert_eq!((RUNS.load(Ordering::SeqCst), VALUE.load(Ordering::SeqCst)), (3, 3));
    raise(4);
    assert_eq!((RUNS.load(Ordering::SeqCst), VALUE.load(Ordering::SeqCst)), (4, 4));
}

/// The guest may be about to look at the errno of its last call.
#[test]
fn a_hold_keeps_errno() {
    extern "C" {
        fn __errno_location() -> *mut i32;
        fn close(fd: i32) -> i32;
    }
    let errno = unsafe { __errno_location() };
    unsafe { *errno = 4 };
    {
        let _outer = Hold::new();
        assert_eq!(unsafe { close(-1) }, -1);
        assert_eq!(unsafe { *errno }, 9);
        drop(Hold::new());
    }
    assert_eq!(unsafe { *errno }, 4);
}
