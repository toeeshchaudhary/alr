//! `va_list` functions of the printf and scanf families called from guest code.
//!
//! A guest passes its AAPCS64 `va_list` (a pointer to a 32-byte struct of register save areas and
//! offsets); the host's x86-64 functions expect a SysV `va_list`, a different struct. Read the
//! format string to learn each argument's class, pull the arguments out of the guest list in
//! order, and hand the host a SysV list whose register areas are already used up, so it reads
//! every argument from one packed overflow array: 8 bytes per integer, pointer or double, 16
//! (aligned) per long double.

use crate::jni_va::VaList;
use std::ffi::{c_char, c_int, c_void};

/// The SysV x86-64 `va_list` element.
#[repr(C)]
pub struct SysvVaList {
    gp_offset: u32,
    fp_offset: u32,
    overflow_arg_area: *mut u64,
    reg_save_area: *mut c_void,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Arg {
    /// Integer, pointer or char: the general registers.
    Gp,
    /// double (float is promoted): the vector registers.
    Fp,
    /// long double: AArch64 binary128 in a vector register, x87 80-bit on the host.
    LongDouble,
}

/// Argument classes consumed by a printf format, in argument order. Positional arguments
/// (`%2$d`, `%*3$d`) are placed at their index; positions no conversion names default to Gp.
pub fn printf_args(fmt: &[u8]) -> Vec<Arg> {
    let mut seq: Vec<Arg> = Vec::new();
    let mut pos: Vec<(usize, Arg)> = Vec::new();
    let mut i = 0;
    // Parses "N$" at i; returns the index (1-based) and advances past it.
    fn positional(fmt: &[u8], i: &mut usize) -> Option<usize> {
        let mut j = *i;
        let mut n = 0usize;
        while j < fmt.len() && fmt[j].is_ascii_digit() {
            n = n * 10 + (fmt[j] - b'0') as usize;
            j += 1;
        }
        if j > *i && j < fmt.len() && fmt[j] == b'$' && n > 0 {
            *i = j + 1;
            Some(n)
        } else {
            None
        }
    }
    while i < fmt.len() {
        if fmt[i] != b'%' {
            i += 1;
            continue;
        }
        i += 1;
        if i < fmt.len() && fmt[i] == b'%' {
            i += 1;
            continue;
        }
        let at = positional(fmt, &mut i);
        // flags
        while i < fmt.len() && b"-+ #0'I".contains(&fmt[i]) {
            i += 1;
        }
        // width
        if i < fmt.len() && fmt[i] == b'*' {
            i += 1;
            match positional(fmt, &mut i) {
                Some(n) => pos.push((n, Arg::Gp)),
                None => seq.push(Arg::Gp),
            }
        } else {
            while i < fmt.len() && fmt[i].is_ascii_digit() {
                i += 1;
            }
        }
        // precision
        if i < fmt.len() && fmt[i] == b'.' {
            i += 1;
            if i < fmt.len() && fmt[i] == b'*' {
                i += 1;
                match positional(fmt, &mut i) {
                    Some(n) => pos.push((n, Arg::Gp)),
                    None => seq.push(Arg::Gp),
                }
            } else {
                while i < fmt.len() && fmt[i].is_ascii_digit() {
                    i += 1;
                }
            }
        }
        // length
        let mut long_double = false;
        while i < fmt.len() && b"hlLqjzt".contains(&fmt[i]) {
            long_double |= fmt[i] == b'L';
            i += 1;
        }
        // C23 fixed-width lengths: w8 w16 w32 w64 wf32 ...
        if i < fmt.len() && fmt[i] == b'w' {
            i += 1;
            if i < fmt.len() && fmt[i] == b'f' {
                i += 1;
            }
            while i < fmt.len() && fmt[i].is_ascii_digit() {
                i += 1;
            }
        }
        if i >= fmt.len() {
            break;
        }
        let conv = fmt[i];
        i += 1;
        let class = match conv {
            b'f' | b'F' | b'e' | b'E' | b'g' | b'G' | b'a' | b'A' => {
                if long_double {
                    Arg::LongDouble
                } else {
                    Arg::Fp
                }
            }
            b'm' => continue, // strerror(errno): no argument
            _ => Arg::Gp,
        };
        match at {
            Some(n) => pos.push((n, class)),
            None => seq.push(class),
        }
    }
    if pos.is_empty() {
        return seq;
    }
    let max = pos.iter().map(|p| p.0).max().unwrap_or(0);
    let mut out = vec![Arg::Gp; max];
    for (n, c) in pos {
        out[n - 1] = c;
    }
    out
}

/// Number of pointer arguments a scanf format consumes (`%*d` assigns nothing, `%%` is literal).
pub fn scanf_args(fmt: &[u8]) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < fmt.len() {
        if fmt[i] != b'%' {
            i += 1;
            continue;
        }
        i += 1;
        if i < fmt.len() && fmt[i] == b'%' {
            i += 1;
            continue;
        }
        let mut suppress = false;
        if i < fmt.len() && fmt[i] == b'*' {
            suppress = true;
            i += 1;
        }
        while i < fmt.len() && (fmt[i].is_ascii_digit() || fmt[i] == b'$' || fmt[i] == b'm') {
            i += 1;
        }
        while i < fmt.len() && b"hlLqjzt".contains(&fmt[i]) {
            i += 1;
        }
        if i >= fmt.len() {
            break;
        }
        if fmt[i] == b'[' {
            i += 1;
            if i < fmt.len() && fmt[i] == b'^' {
                i += 1;
            }
            if i < fmt.len() && fmt[i] == b']' {
                i += 1;
            }
            while i < fmt.len() && fmt[i] != b']' {
                i += 1;
            }
        }
        i += 1;
        if !suppress {
            n += 1;
        }
    }
    n
}

/// AArch64 binary128 bits -> x87 80-bit extended (both have a 15-bit exponent, bias 16383).
fn quad_to_x87(q: u128) -> [u64; 2] {
    let sign = (q >> 127) as u64;
    let exp = ((q >> 112) & 0x7fff) as u64;
    let frac = (q & ((1u128 << 112) - 1)) >> 49; // top 63 fraction bits
    let int_bit = if exp == 0 { 0 } else { 1u64 << 63 };
    [int_bit | frac as u64, (sign << 15) | exp]
}

/// The arguments, packed for a SysV overflow area. Keep it alive while the list is in use.
pub struct Packed {
    words: Vec<u64>,
    list: SysvVaList,
}

impl Packed {
    pub fn list(&mut self) -> *mut SysvVaList {
        self.list.overflow_arg_area = self.words.as_mut_ptr();
        &mut self.list
    }
}

unsafe fn pack(va: *const VaList, args: &[Arg]) -> Packed {
    let mut ap = if va.is_null() { None } else { Some(*va) };
    let mut words: Vec<u64> = Vec::with_capacity(args.len() + 2);
    for a in args {
        let Some(ap) = ap.as_mut() else { break };
        match a {
            Arg::Gp => words.push(ap.next_gp()),
            Arg::Fp => words.push(ap.next_fp()),
            Arg::LongDouble => {
                if words.len() % 2 == 1 {
                    words.push(0);
                }
                let q = ap.next_q();
                words.extend_from_slice(&quad_to_x87(q));
            }
        }
    }
    // Slack so a format the parser misread cannot run the host off the end of the array.
    words.extend_from_slice(&[0; 8]);
    Packed {
        words,
        list: SysvVaList { gp_offset: 48, fp_offset: 304, overflow_arg_area: std::ptr::null_mut(), reg_save_area: std::ptr::null_mut() },
    }
}

unsafe fn cbytes<'a>(p: *const c_char) -> &'a [u8] {
    if p.is_null() {
        &[]
    } else {
        std::ffi::CStr::from_ptr(p).to_bytes()
    }
}

unsafe fn printf_list(fmt: *const c_char, va: *const VaList) -> Packed {
    pack(va, &printf_args(cbytes(fmt)))
}

unsafe fn scanf_list(fmt: *const c_char, va: *const VaList) -> Packed {
    let n = scanf_args(cbytes(fmt));
    pack(va, &vec![Arg::Gp; n])
}

#[cfg(target_os = "android")]
mod host {
    use super::*;

    type L = *mut SysvVaList;

    extern "C" {
        fn vsnprintf(buf: *mut c_char, n: usize, fmt: *const c_char, ap: L) -> c_int;
        fn vsprintf(buf: *mut c_char, fmt: *const c_char, ap: L) -> c_int;
        fn vasprintf(out: *mut *mut c_char, fmt: *const c_char, ap: L) -> c_int;
        fn vfprintf(f: *mut c_void, fmt: *const c_char, ap: L) -> c_int;
        fn vprintf(fmt: *const c_char, ap: L) -> c_int;
        fn vdprintf(fd: c_int, fmt: *const c_char, ap: L) -> c_int;
        fn __vsnprintf_chk(buf: *mut c_char, n: usize, flags: c_int, slen: usize, fmt: *const c_char, ap: L) -> c_int;
        fn __vsprintf_chk(buf: *mut c_char, flags: c_int, slen: usize, fmt: *const c_char, ap: L) -> c_int;
        fn __android_log_vprint(prio: c_int, tag: *const c_char, fmt: *const c_char, ap: L) -> c_int;
        fn vsyslog(prio: c_int, fmt: *const c_char, ap: L);
        fn vsscanf(s: *const c_char, fmt: *const c_char, ap: L) -> c_int;
        fn vfscanf(f: *mut c_void, fmt: *const c_char, ap: L) -> c_int;
        fn vscanf(fmt: *const c_char, ap: L) -> c_int;
    }

    pub unsafe extern "C" fn g_vsnprintf(buf: *mut c_char, n: usize, fmt: *const c_char, va: *const VaList) -> c_int {
        vsnprintf(buf, n, fmt, printf_list(fmt, va).list())
    }
    pub unsafe extern "C" fn g_vsprintf(buf: *mut c_char, fmt: *const c_char, va: *const VaList) -> c_int {
        vsprintf(buf, fmt, printf_list(fmt, va).list())
    }
    pub unsafe extern "C" fn g_vasprintf(out: *mut *mut c_char, fmt: *const c_char, va: *const VaList) -> c_int {
        vasprintf(out, fmt, printf_list(fmt, va).list())
    }
    pub unsafe extern "C" fn g_vfprintf(f: *mut c_void, fmt: *const c_char, va: *const VaList) -> c_int {
        vfprintf(f, fmt, printf_list(fmt, va).list())
    }
    pub unsafe extern "C" fn g_vprintf(fmt: *const c_char, va: *const VaList) -> c_int {
        vprintf(fmt, printf_list(fmt, va).list())
    }
    pub unsafe extern "C" fn g_vdprintf(fd: c_int, fmt: *const c_char, va: *const VaList) -> c_int {
        vdprintf(fd, fmt, printf_list(fmt, va).list())
    }
    pub unsafe extern "C" fn g_vsnprintf_chk(buf: *mut c_char, n: usize, flags: c_int, slen: usize, fmt: *const c_char, va: *const VaList) -> c_int {
        __vsnprintf_chk(buf, n, flags, slen, fmt, printf_list(fmt, va).list())
    }
    pub unsafe extern "C" fn g_vsprintf_chk(buf: *mut c_char, flags: c_int, slen: usize, fmt: *const c_char, va: *const VaList) -> c_int {
        __vsprintf_chk(buf, flags, slen, fmt, printf_list(fmt, va).list())
    }
    pub unsafe extern "C" fn g_android_log_vprint(prio: c_int, tag: *const c_char, fmt: *const c_char, va: *const VaList) -> c_int {
        __android_log_vprint(prio, tag, fmt, printf_list(fmt, va).list())
    }
    pub unsafe extern "C" fn g_vsyslog(prio: c_int, fmt: *const c_char, va: *const VaList) {
        vsyslog(prio, fmt, printf_list(fmt, va).list())
    }
    pub unsafe extern "C" fn g_vsscanf(s: *const c_char, fmt: *const c_char, va: *const VaList) -> c_int {
        vsscanf(s, fmt, scanf_list(fmt, va).list())
    }
    pub unsafe extern "C" fn g_vfscanf(f: *mut c_void, fmt: *const c_char, va: *const VaList) -> c_int {
        vfscanf(f, fmt, scanf_list(fmt, va).list())
    }
    pub unsafe extern "C" fn g_vscanf(fmt: *const c_char, va: *const VaList) -> c_int {
        vscanf(fmt, scanf_list(fmt, va).list())
    }

    /// Host replacement for a guest import of a `va_list` printf/scanf function.
    pub fn lookup(name: &str) -> Option<u64> {
        macro_rules! f {
            ($f:ident) => {
                Some($f as *const () as u64)
            };
        }
        match name {
            "vsnprintf" => f!(g_vsnprintf),
            "vsprintf" => f!(g_vsprintf),
            "vasprintf" => f!(g_vasprintf),
            "vfprintf" => f!(g_vfprintf),
            "vprintf" => f!(g_vprintf),
            "vdprintf" => f!(g_vdprintf),
            "__vsnprintf_chk" => f!(g_vsnprintf_chk),
            "__vsprintf_chk" => f!(g_vsprintf_chk),
            "__android_log_vprint" => f!(g_android_log_vprint),
            "vsyslog" => f!(g_vsyslog),
            "vsscanf" => f!(g_vsscanf),
            "vfscanf" => f!(g_vfscanf),
            "vscanf" => f!(g_vscanf),
            _ => None,
        }
    }
}

#[cfg(target_os = "android")]
pub use host::lookup;

/// Only the Android build calls into Bionic.
#[cfg(not(target_os = "android"))]
pub fn lookup(_name: &str) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn printf_classes() {
        use Arg::*;
        assert_eq!(printf_args(b"plain %% text"), vec![]);
        assert_eq!(printf_args(b"%d %s %f %p %c"), vec![Gp, Gp, Fp, Gp, Gp]);
        assert_eq!(printf_args(b"%*.*f|%-08.3lf|%lld|%zu|%Lg"), vec![Gp, Gp, Fp, Fp, Gp, Gp, LongDouble]);
        assert_eq!(printf_args(b"%m %hhx %ls %#o %a"), vec![Gp, Gp, Gp, Fp]);
        assert_eq!(printf_args(b"%2$f %1$s"), vec![Gp, Fp]);
        assert_eq!(printf_args(b"%1$*2$d"), vec![Gp, Gp]);
        assert_eq!(printf_args(b"trailing %"), vec![]);
    }

    #[test]
    fn scanf_counts() {
        assert_eq!(scanf_args(b"%d %*d %s %[^,], %% %lf %n"), 5);
        assert_eq!(scanf_args(b"%[]abc] %5c"), 2);
    }

    #[test]
    fn quad_conversion() {
        // 1.0: quad exp 0x3fff, fraction 0 -> x87 mantissa 1<<63, exp 0x3fff.
        assert_eq!(quad_to_x87(0x3fffu128 << 112), [1u64 << 63, 0x3fff]);
        // -1.5: fraction top bit set.
        let q = (1u128 << 127) | (0x3fffu128 << 112) | (1u128 << 111);
        assert_eq!(quad_to_x87(q), [(1u64 << 63) | (1u64 << 62), 0x8000 | 0x3fff]);
        assert_eq!(quad_to_x87(0), [0, 0]);
    }
}
