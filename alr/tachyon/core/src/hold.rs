//! Postponing guest signals while a thread is inside the translator.
//!
//! A garbage collector stops the other threads with a signal whose handler waits until collection
//! ends. A thread stopped while it holds one of the translator's locks (or the allocator's, while
//! translating) would stop the collecting thread too, as soon as that one needs the same lock.
//! A guest signal that arrives during a [`Hold`] is sent again when the hold ends.
//!
//! A hold also keeps `errno`. The guest shares it with the host's libc, and the translator can run
//! between a failing call and the guest looking at `errno`: a contended lock or a mapping changes
//! it there. The Boehm collector aborts when `sem_wait` fails with anything but EINTR.

use std::cell::Cell;
use std::mem::MaybeUninit;
use std::sync::atomic::{compiler_fence, Ordering};

const SIGINFO_WORDS: usize = 16;
const MAX: usize = 8;

thread_local! {
    static DEPTH: Cell<u32> = const { Cell::new(0) };
    static ERRNO: Cell<i32> = const { Cell::new(0) };
    static COUNT: Cell<usize> = const { Cell::new(0) };
    static QUEUE: Cell<[(i32, [u64; SIGINFO_WORDS]); MAX]> = const { Cell::new([(0, [0; SIGINFO_WORDS]); MAX]) };
}

/// Create this thread's copies of the thread-locals here. On Android a thread-local's first use calls
/// the system allocator, where a thread that must answer the collector could wait for one that has
/// already been stopped. To be called before the thread runs any guest code.
pub fn prepare_thread() {
    DEPTH.with(|_| ());
    ERRNO.with(|_| ());
    COUNT.with(|_| ());
    QUEUE.with(|_| ());
}

extern "C" {
    #[cfg_attr(target_os = "android", link_name = "__errno")]
    #[cfg_attr(not(target_os = "android"), link_name = "__errno_location")]
    fn errno_location() -> *mut i32;
}

/// Guest signals wait while one of these exists on the thread.
pub struct Hold(std::marker::PhantomData<*const ()>);

impl Hold {
    #[inline]
    #[allow(clippy::new_without_default)]
    pub fn new() -> Hold {
        let depth = DEPTH.with(|d| d.replace(d.get() + 1));
        compiler_fence(Ordering::SeqCst);
        if depth == 0 {
            // After the count: a handler running before it would have used ERRNO for itself.
            // SAFETY: this thread's errno.
            ERRNO.with(|e| e.set(unsafe { *errno_location() }));
        }
        Hold(std::marker::PhantomData)
    }
}

impl Drop for Hold {
    #[inline]
    fn drop(&mut self) {
        let errno = ERRNO.with(|e| e.get());
        compiler_fence(Ordering::SeqCst);
        let depth = DEPTH.with(|d| {
            d.set(d.get() - 1);
            d.get()
        });
        compiler_fence(Ordering::SeqCst);
        if depth == 0 {
            if COUNT.with(|c| c.get()) != 0 {
                resend();
            }
            // SAFETY: this thread's errno.
            unsafe { *errno_location() = errno };
        }
    }
}

#[cold]
fn resend() {
    extern "C" {
        fn syscall(n: i64, ...) -> i64;
        fn getpid() -> i32;
    }
    const RT_SIGPROCMASK: i64 = 14;
    const RT_TGSIGQUEUEINFO: i64 = 297;
    let (all, mut old) = (u64::MAX, 0u64);
    // A handler running half-way through could postpone signals of its own into the same queue.
    // SAFETY: plain syscalls on this thread; `info` is the siginfo_t the kernel gave us.
    unsafe { syscall(RT_SIGPROCMASK, 2, &all, &mut old, 8) }; // SIG_SETMASK
    let n = COUNT.with(|c| c.replace(0));
    QUEUE.with(|q| {
        for (sig, info) in unsafe { &(&*q.as_ptr())[..n] } {
            unsafe { syscall(RT_TGSIGQUEUEINFO, getpid(), crate::threads::host_gettid() as i32, *sig, info.as_ptr()) };
        }
    });
    // They arrive here.
    unsafe { syscall(RT_SIGPROCMASK, 2, &old, 0usize, 8) };
}

/// From a host signal handler: whether the signal was put off until the thread's holds end.
///
/// # Safety
/// `info` must be the siginfo_t the handler was given.
pub unsafe fn postpone(sig: i32, info: *const u64) -> bool {
    if DEPTH.with(|d| d.get()) == 0 {
        return false;
    }
    let n = COUNT.with(|c| c.get());
    if n == MAX || info.is_null() {
        return false;
    }
    let mut copy = MaybeUninit::<[u64; SIGINFO_WORDS]>::uninit();
    std::ptr::copy_nonoverlapping(info, copy.as_mut_ptr() as *mut u64, SIGINFO_WORDS);
    // SAFETY: only this thread reaches the queue, and `resend` has either not started or copied it.
    QUEUE.with(|q| (*q.as_ptr())[n] = (sig, copy.assume_init()));
    COUNT.with(|c| c.set(n + 1));
    true
}
