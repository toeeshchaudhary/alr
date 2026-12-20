//! Linux errno numbers. arm64 and x86-64 share the asm-generic numbering, so the
//! translation is the identity; the tables and helpers exist so callers can be
//! explicit and so consistency can be tested.
/// Highest errno defined by the generic uapi headers.
pub const ERRNO_MAX: i32 = 134;
pub const EPERM: i32 = 1;
pub const ENOENT: i32 = 2;
pub const ESRCH: i32 = 3;
pub const EINTR: i32 = 4;
pub const EIO: i32 = 5;
pub const ENXIO: i32 = 6;
pub const E2BIG: i32 = 7;
pub const ENOEXEC: i32 = 8;
pub const EBADF: i32 = 9;
pub const ECHILD: i32 = 10;
pub const EAGAIN: i32 = 11;
pub const EWOULDBLOCK: i32 = 11;
pub const ENOMEM: i32 = 12;
pub const EACCES: i32 = 13;
pub const EFAULT: i32 = 14;
pub const ENOTBLK: i32 = 15;
pub const EBUSY: i32 = 16;
pub const EEXIST: i32 = 17;
pub const EXDEV: i32 = 18;
pub const ENODEV: i32 = 19;
pub const ENOTDIR: i32 = 20;
pub const EISDIR: i32 = 21;
pub const EINVAL: i32 = 22;
pub const ENFILE: i32 = 23;
pub const EMFILE: i32 = 24;
pub const ENOTTY: i32 = 25;
pub const ETXTBSY: i32 = 26;
pub const EFBIG: i32 = 27;
pub const ENOSPC: i32 = 28;
pub const ESPIPE: i32 = 29;
pub const EROFS: i32 = 30;
pub const EMLINK: i32 = 31;
pub const EPIPE: i32 = 32;
pub const EDOM: i32 = 33;
pub const ERANGE: i32 = 34;
pub const EDEADLK: i32 = 35;
pub const EDEADLOCK: i32 = 35;
pub const ENAMETOOLONG: i32 = 36;
pub const ENOLCK: i32 = 37;
pub const ENOSYS: i32 = 38;
pub const ENOTEMPTY: i32 = 39;
pub const ELOOP: i32 = 40;
pub const ENOMSG: i32 = 42;
pub const EIDRM: i32 = 43;
pub const ECHRNG: i32 = 44;
pub const EL2NSYNC: i32 = 45;
pub const EL3HLT: i32 = 46;
pub const EL3RST: i32 = 47;
pub const ELNRNG: i32 = 48;
pub const EUNATCH: i32 = 49;
pub const ENOCSI: i32 = 50;
pub const EL2HLT: i32 = 51;
pub const EBADE: i32 = 52;
pub const EBADR: i32 = 53;
pub const EXFULL: i32 = 54;
pub const ENOANO: i32 = 55;
pub const EBADRQC: i32 = 56;
pub const EBADSLT: i32 = 57;
pub const EBFONT: i32 = 59;
pub const ENOSTR: i32 = 60;
pub const ENODATA: i32 = 61;
pub const ETIME: i32 = 62;
pub const ENOSR: i32 = 63;
pub const ENONET: i32 = 64;
pub const ENOPKG: i32 = 65;
pub const EREMOTE: i32 = 66;
pub const ENOLINK: i32 = 67;
pub const EADV: i32 = 68;
pub const ESRMNT: i32 = 69;
pub const ECOMM: i32 = 70;
pub const EPROTO: i32 = 71;
pub const EMULTIHOP: i32 = 72;
pub const EDOTDOT: i32 = 73;
pub const EBADMSG: i32 = 74;
pub const EOVERFLOW: i32 = 75;
pub const ENOTUNIQ: i32 = 76;
pub const EBADFD: i32 = 77;
pub const EREMCHG: i32 = 78;
pub const ELIBACC: i32 = 79;
pub const ELIBBAD: i32 = 80;
pub const ELIBSCN: i32 = 81;
pub const ELIBMAX: i32 = 82;
pub const ELIBEXEC: i32 = 83;
pub const EILSEQ: i32 = 84;
pub const ERESTART: i32 = 85;
pub const ESTRPIPE: i32 = 86;
pub const EUSERS: i32 = 87;
pub const ENOTSOCK: i32 = 88;
pub const EDESTADDRREQ: i32 = 89;
pub const EMSGSIZE: i32 = 90;
pub const EPROTOTYPE: i32 = 91;
pub const ENOPROTOOPT: i32 = 92;
pub const EPROTONOSUPPORT: i32 = 93;
pub const ESOCKTNOSUPPORT: i32 = 94;
pub const ENOTSUP: i32 = 95;
pub const EOPNOTSUPP: i32 = 95;
pub const EPFNOSUPPORT: i32 = 96;
pub const EAFNOSUPPORT: i32 = 97;
pub const EADDRINUSE: i32 = 98;
pub const EADDRNOTAVAIL: i32 = 99;
pub const ENETDOWN: i32 = 100;
pub const ENETUNREACH: i32 = 101;
pub const ENETRESET: i32 = 102;
pub const ECONNABORTED: i32 = 103;
pub const ECONNRESET: i32 = 104;
pub const ENOBUFS: i32 = 105;
pub const EISCONN: i32 = 106;
pub const ENOTCONN: i32 = 107;
pub const ESHUTDOWN: i32 = 108;
pub const ETOOMANYREFS: i32 = 109;
pub const ETIMEDOUT: i32 = 110;
pub const ECONNREFUSED: i32 = 111;
pub const EHOSTDOWN: i32 = 112;
pub const EHOSTUNREACH: i32 = 113;
pub const EALREADY: i32 = 114;
pub const EINPROGRESS: i32 = 115;
pub const ESTALE: i32 = 116;
pub const EUCLEAN: i32 = 117;
pub const ENOTNAM: i32 = 118;
pub const ENAVAIL: i32 = 119;
pub const EISNAM: i32 = 120;
pub const EREMOTEIO: i32 = 121;
pub const EDQUOT: i32 = 122;
pub const ENOMEDIUM: i32 = 123;
pub const EMEDIUMTYPE: i32 = 124;
pub const ECANCELED: i32 = 125;
pub const ENOKEY: i32 = 126;
pub const EKEYEXPIRED: i32 = 127;
pub const EKEYREVOKED: i32 = 128;
pub const EKEYREJECTED: i32 = 129;
pub const EOWNERDEAD: i32 = 130;
pub const ENOTRECOVERABLE: i32 = 131;
pub const ERFKILL: i32 = 132;
pub const EHWPOISON: i32 = 133;
pub const EFTYPE: i32 = 134;

/// Canonical errno table (one entry per numeric value, in ascending order).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ErrnoEntry {
    pub nr: i32,
    pub name: &'static str,
}

pub const ERRNO_TABLE: &[ErrnoEntry] = &[
    ErrnoEntry { nr: 1, name: "EPERM" },
    ErrnoEntry { nr: 2, name: "ENOENT" },
    ErrnoEntry { nr: 3, name: "ESRCH" },
    ErrnoEntry { nr: 4, name: "EINTR" },
    ErrnoEntry { nr: 5, name: "EIO" },
    ErrnoEntry { nr: 6, name: "ENXIO" },
    ErrnoEntry { nr: 7, name: "E2BIG" },
    ErrnoEntry { nr: 8, name: "ENOEXEC" },
    ErrnoEntry { nr: 9, name: "EBADF" },
    ErrnoEntry { nr: 10, name: "ECHILD" },
    ErrnoEntry { nr: 11, name: "EAGAIN" },
    ErrnoEntry { nr: 12, name: "ENOMEM" },
    ErrnoEntry { nr: 13, name: "EACCES" },
    ErrnoEntry { nr: 14, name: "EFAULT" },
    ErrnoEntry { nr: 15, name: "ENOTBLK" },
    ErrnoEntry { nr: 16, name: "EBUSY" },
    ErrnoEntry { nr: 17, name: "EEXIST" },
    ErrnoEntry { nr: 18, name: "EXDEV" },
    ErrnoEntry { nr: 19, name: "ENODEV" },
    ErrnoEntry { nr: 20, name: "ENOTDIR" },
    ErrnoEntry { nr: 21, name: "EISDIR" },
    ErrnoEntry { nr: 22, name: "EINVAL" },
    ErrnoEntry { nr: 23, name: "ENFILE" },
    ErrnoEntry { nr: 24, name: "EMFILE" },
    ErrnoEntry { nr: 25, name: "ENOTTY" },
    ErrnoEntry { nr: 26, name: "ETXTBSY" },
    ErrnoEntry { nr: 27, name: "EFBIG" },
    ErrnoEntry { nr: 28, name: "ENOSPC" },
    ErrnoEntry { nr: 29, name: "ESPIPE" },
    ErrnoEntry { nr: 30, name: "EROFS" },
    ErrnoEntry { nr: 31, name: "EMLINK" },
    ErrnoEntry { nr: 32, name: "EPIPE" },
    ErrnoEntry { nr: 33, name: "EDOM" },
    ErrnoEntry { nr: 34, name: "ERANGE" },
    ErrnoEntry { nr: 35, name: "EDEADLK" },
    ErrnoEntry { nr: 36, name: "ENAMETOOLONG" },
    ErrnoEntry { nr: 37, name: "ENOLCK" },
    ErrnoEntry { nr: 38, name: "ENOSYS" },
    ErrnoEntry { nr: 39, name: "ENOTEMPTY" },
    ErrnoEntry { nr: 40, name: "ELOOP" },
    ErrnoEntry { nr: 42, name: "ENOMSG" },
    ErrnoEntry { nr: 43, name: "EIDRM" },
    ErrnoEntry { nr: 44, name: "ECHRNG" },
    ErrnoEntry { nr: 45, name: "EL2NSYNC" },
    ErrnoEntry { nr: 46, name: "EL3HLT" },
    ErrnoEntry { nr: 47, name: "EL3RST" },
    ErrnoEntry { nr: 48, name: "ELNRNG" },
    ErrnoEntry { nr: 49, name: "EUNATCH" },
    ErrnoEntry { nr: 50, name: "ENOCSI" },
    ErrnoEntry { nr: 51, name: "EL2HLT" },
    ErrnoEntry { nr: 52, name: "EBADE" },
    ErrnoEntry { nr: 53, name: "EBADR" },
    ErrnoEntry { nr: 54, name: "EXFULL" },
    ErrnoEntry { nr: 55, name: "ENOANO" },
    ErrnoEntry { nr: 56, name: "EBADRQC" },
    ErrnoEntry { nr: 57, name: "EBADSLT" },
    ErrnoEntry { nr: 59, name: "EBFONT" },
    ErrnoEntry { nr: 60, name: "ENOSTR" },
    ErrnoEntry { nr: 61, name: "ENODATA" },
    ErrnoEntry { nr: 62, name: "ETIME" },
    ErrnoEntry { nr: 63, name: "ENOSR" },
    ErrnoEntry { nr: 64, name: "ENONET" },
    ErrnoEntry { nr: 65, name: "ENOPKG" },
    ErrnoEntry { nr: 66, name: "EREMOTE" },
    ErrnoEntry { nr: 67, name: "ENOLINK" },
    ErrnoEntry { nr: 68, name: "EADV" },
    ErrnoEntry { nr: 69, name: "ESRMNT" },
    ErrnoEntry { nr: 70, name: "ECOMM" },
    ErrnoEntry { nr: 71, name: "EPROTO" },
    ErrnoEntry { nr: 72, name: "EMULTIHOP" },
    ErrnoEntry { nr: 73, name: "EDOTDOT" },
    ErrnoEntry { nr: 74, name: "EBADMSG" },
    ErrnoEntry { nr: 75, name: "EOVERFLOW" },
    ErrnoEntry { nr: 76, name: "ENOTUNIQ" },
    ErrnoEntry { nr: 77, name: "EBADFD" },
    ErrnoEntry { nr: 78, name: "EREMCHG" },
    ErrnoEntry { nr: 79, name: "ELIBACC" },
    ErrnoEntry { nr: 80, name: "ELIBBAD" },
    ErrnoEntry { nr: 81, name: "ELIBSCN" },
    ErrnoEntry { nr: 82, name: "ELIBMAX" },
    ErrnoEntry { nr: 83, name: "ELIBEXEC" },
    ErrnoEntry { nr: 84, name: "EILSEQ" },
    ErrnoEntry { nr: 85, name: "ERESTART" },
    ErrnoEntry { nr: 86, name: "ESTRPIPE" },
    ErrnoEntry { nr: 87, name: "EUSERS" },
    ErrnoEntry { nr: 88, name: "ENOTSOCK" },
    ErrnoEntry { nr: 89, name: "EDESTADDRREQ" },
    ErrnoEntry { nr: 90, name: "EMSGSIZE" },
    ErrnoEntry { nr: 91, name: "EPROTOTYPE" },
    ErrnoEntry { nr: 92, name: "ENOPROTOOPT" },
    ErrnoEntry { nr: 93, name: "EPROTONOSUPPORT" },
    ErrnoEntry { nr: 94, name: "ESOCKTNOSUPPORT" },
    ErrnoEntry { nr: 95, name: "EOPNOTSUPP" },
    ErrnoEntry { nr: 96, name: "EPFNOSUPPORT" },
    ErrnoEntry { nr: 97, name: "EAFNOSUPPORT" },
    ErrnoEntry { nr: 98, name: "EADDRINUSE" },
    ErrnoEntry { nr: 99, name: "EADDRNOTAVAIL" },
    ErrnoEntry { nr: 100, name: "ENETDOWN" },
    ErrnoEntry { nr: 101, name: "ENETUNREACH" },
    ErrnoEntry { nr: 102, name: "ENETRESET" },
    ErrnoEntry { nr: 103, name: "ECONNABORTED" },
    ErrnoEntry { nr: 104, name: "ECONNRESET" },
    ErrnoEntry { nr: 105, name: "ENOBUFS" },
    ErrnoEntry { nr: 106, name: "EISCONN" },
    ErrnoEntry { nr: 107, name: "ENOTCONN" },
    ErrnoEntry { nr: 108, name: "ESHUTDOWN" },
    ErrnoEntry { nr: 109, name: "ETOOMANYREFS" },
    ErrnoEntry { nr: 110, name: "ETIMEDOUT" },
    ErrnoEntry { nr: 111, name: "ECONNREFUSED" },
    ErrnoEntry { nr: 112, name: "EHOSTDOWN" },
    ErrnoEntry { nr: 113, name: "EHOSTUNREACH" },
    ErrnoEntry { nr: 114, name: "EALREADY" },
    ErrnoEntry { nr: 115, name: "EINPROGRESS" },
    ErrnoEntry { nr: 116, name: "ESTALE" },
    ErrnoEntry { nr: 117, name: "EUCLEAN" },
    ErrnoEntry { nr: 118, name: "ENOTNAM" },
    ErrnoEntry { nr: 119, name: "ENAVAIL" },
    ErrnoEntry { nr: 120, name: "EISNAM" },
    ErrnoEntry { nr: 121, name: "EREMOTEIO" },
    ErrnoEntry { nr: 122, name: "EDQUOT" },
    ErrnoEntry { nr: 123, name: "ENOMEDIUM" },
    ErrnoEntry { nr: 124, name: "EMEDIUMTYPE" },
    ErrnoEntry { nr: 125, name: "ECANCELED" },
    ErrnoEntry { nr: 126, name: "ENOKEY" },
    ErrnoEntry { nr: 127, name: "EKEYEXPIRED" },
    ErrnoEntry { nr: 128, name: "EKEYREVOKED" },
    ErrnoEntry { nr: 129, name: "EKEYREJECTED" },
    ErrnoEntry { nr: 130, name: "EOWNERDEAD" },
    ErrnoEntry { nr: 131, name: "ENOTRECOVERABLE" },
    ErrnoEntry { nr: 132, name: "ERFKILL" },
    ErrnoEntry { nr: 133, name: "EHWPOISON" },
    ErrnoEntry { nr: 134, name: "EFTYPE" },
];

/// Translate an arm64 kernel/user errno value to x86-64. Identity for Linux.
#[inline]
pub const fn arm64_to_x86(errno: i32) -> i32 {
    errno
}

/// Translate an x86-64 errno value to arm64. Identity for Linux.
#[inline]
pub const fn x86_to_arm64(errno: i32) -> i32 {
    errno
}

/// True if a raw syscall return value encodes `-errno` (range [-4095, -1]).
#[inline]
pub const fn is_error(ret: isize) -> bool {
    ret <= -1 && ret >= -4095
}

/// Extract the positive errno from a raw syscall return value, or 0 on success.
#[inline]
pub const fn errno_of(ret: isize) -> i32 {
    if is_error(ret) { (-ret) as i32 } else { 0 }
}

/// Name of a generic errno value, if known.
pub fn errno_name(errno: i32) -> Option<&'static str> {
    ERRNO_TABLE.iter().find(|e| e.nr == errno).map(|e| e.name)
}
