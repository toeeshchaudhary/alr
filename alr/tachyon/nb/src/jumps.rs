//! setjmp and longjmp for guest code. The host's would keep the registers of the translator, so these are
//! ARM64 routines, translated like the rest of the guest. The signal mask is not kept, and a jump must
//! not leave a callback that host code is calling.

use std::sync::OnceLock;

/// stp x19..x30, sp, d8..d15 into [x0]; return 0.
const SETJMP: [u32; 14] = [
    0xa9005013, 0xa9015815, 0xa9026017, 0xa9036819, 0xa904701b, 0xa905781d, 0x910003e9, 0xf9003009, 0x6d072408,
    0x6d082c0a, 0x6d09340c, 0x6d0a3c0e, 0x52800000, 0xd65f03c0,
];
/// Load them again; return w1, or 1 for 0, to where setjmp was called.
const LONGJMP: [u32; 15] = [
    0xa9405013, 0xa9415815, 0xa9426017, 0xa9436819, 0xa944701b, 0xa945781d, 0xf9403009, 0x9100013f, 0x6d472408,
    0x6d482c0a, 0x6d49340c, 0x6d4a3c0e, 0x7100003f, 0x1a9f1420, 0xd61f03c0,
];

/// Put guest code into memory that the translator knows as such.
fn place(code: &[u32]) -> Option<u64> {
    use tachyon_core::guestmem::syscall;
    let len = (code.len() * 4) as u64;
    // SAFETY: a mapping of our own, written before anybody knows it.
    unsafe {
        let at = syscall(222 /* mmap */, [0, len, 3 /* read, write */, 0x22 /* private, anonymous */, u64::MAX, 0]);
        if at <= 0 {
            return None;
        }
        std::ptr::copy_nonoverlapping(code.as_ptr(), at as *mut u32, code.len());
        (syscall(226 /* mprotect */, [at as u64, len, 5 /* read, execute */, 0, 0, 0]) == 0).then_some(at as u64)
    }
}

pub fn lookup(name: &str) -> Option<u64> {
    static AT: OnceLock<Option<u64>> = OnceLock::new();
    let offset = match name {
        "setjmp" | "_setjmp" | "sigsetjmp" => 0,
        "longjmp" | "_longjmp" | "siglongjmp" => SETJMP.len() as u64 * 4,
        _ => return None,
    };
    let start = (*AT.get_or_init(|| place(&[&SETJMP[..], &LONGJMP[..]].concat())))?;
    Some(start + offset)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_jump_returns_a_second_time_with_everything_kept() {
        // f(buffer, setjmp, longjmp): if (r = setjmp(buffer)) return r; longjmp(buffer, 7);
        let f = super::place(&[
            0xa9be7bfd,0xa90153f3,0xaa0003f3,0xaa0203f4,0xd63f0020,0x350000a0,0xaa1303e0,0x528000e1,0xd63f0280,0xd4200020,0xa94153f3,0xa8c27bfd,0xd65f03c0,
        ]).unwrap();
        let mut buffer = [0u64; 32];
        let x = [buffer.as_mut_ptr() as u64, super::lookup("setjmp").unwrap(), super::lookup("longjmp").unwrap(), 0, 0, 0, 0, 0];
        for interpreted in [false, true] {
            let mut m = tachyon_core::machine::Machine::new(|_| false);
            m.use_interpreter(interpreted);
            assert_eq!(m.call(f, x, [0; 8], &[]).unwrap().x0, 7);
        }
    }

    /// Both go on translating after a fork, each into code of its own.
    #[test]
    fn a_fork_child_has_its_own_memory_and_code() {
        extern "C" {
            fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
            fn _exit(code: i32) -> !;
        }
        const N: u32 = 4000;
        // f(fork): return fork();
        let fork_it = super::place(&[0xa9bf7bfd, 0xd63f0000, 0xa8c17bfd, 0xd65f03c0]).unwrap(); // stp, blr x0, ldp, ret
        // Function k returns k: movz w0, #k; ret.
        let code: Vec<u32> = (0..N).flat_map(|k| [0x52800000 | k << 5, 0xd65f03c0]).collect();
        let functions = super::place(&code).unwrap();
        let mut m = tachyon_core::machine::Machine::new(|_| false);
        let mut wrong = |order: &mut dyn Iterator<Item = u32>| {
            order.filter(|&k| m.call(functions + k as u64 * 8, [0; 8], [0; 8], &[]).unwrap().x0 != k as u64).count()
        };
        assert_eq!(wrong(&mut (0..100)), 0);
        let mut value = 1;
        // SAFETY: the child writes to its copy, translates, and leaves.
        unsafe {
            for name in ["fork", "vfork"] {
                let fork = crate::overrides_abi::lookup(name).unwrap();
                let mut forker = tachyon_core::machine::Machine::new(|_| false);
                let pid = forker.call(fork_it, [fork, 0, 0, 0, 0, 0, 0, 0], [0; 8], &[]).unwrap().x0 as i32;
                if pid == 0 {
                    std::ptr::write_volatile(&mut value, 2);
                    _exit(if wrong(&mut (0..N).rev()) == 0 { 9 } else { 1 });
                }
                assert!(pid > 0);
                assert_eq!(wrong(&mut (0..N)), 0);
                let mut status = 0;
                assert_eq!(waitpid(pid, &mut status, 0), pid);
                assert_eq!((status, std::ptr::read_volatile(&value)), (9 << 8, 1));
            }
        }
    }
}
