#!/usr/bin/env python3
"""Regenerate src/sysnr.rs from Linux uapi unistd headers.

arm64 uses the generic asm-generic numbering. Historically the AOSP
kernel-uapi converted arm64 header (asm-arm64/asm/unistd_64.h) has the exact
64-bit arm64 assignments; the newest syscalls (463..472) are read from the
host asm-generic/unistd.h. x86-64 numbers come from asm/unistd_64.h.
"""
import os
import re

AOSP = os.path.expanduser("~/.cache/alr/aosp/x/bionic/libc/kernel/uapi")
ARM_HEADER = os.path.join(AOSP, "asm-arm64/asm/unistd_64.h")
GENERIC_HEADER = "/usr/include/asm-generic/unistd.h"
X86_HEADER = "/usr/include/asm/unistd_64.h"

# arm64 syscalls that need argument/result fixups in dispatch.rs.
HANDLERS = {
    "newfstatat": "Fstatat",
    "fstat": "Fstat",
    "openat": "Openat",
    "openat2": "Openat2",
    "fcntl": "Fcntl",
    "pipe2": "Pipe2",
    "epoll_ctl": "EpollCtl",
    "epoll_pwait": "EpollPwait",
    "epoll_pwait2": "EpollPwait2",
    "mmap": "Mmap",
    "mprotect": "Mprotect",
    "pkey_mprotect": "PkeyMprotect",
    "prctl": "Prctl",
    "rt_sigaction": "RtSigaction",
}

HANDLER_X86_NR = {
    "Fstat": 5,
    "Fstatat": 262,
    "Openat": 257,
    "Openat2": 437,
    "Fcntl": 72,
    "Pipe2": 293,
    "EpollCtl": 233,
    "EpollPwait": 281,
    "EpollPwait2": 441,
    "Mmap": 9,
    "Mprotect": 10,
    "PkeyMprotect": 329,
    "Prctl": 157,
    "RtSigaction": 13,
}


def parse_nr(path):
    out = {}
    with open(path) as f:
        for line in f:
            m = re.match(r"#define\s+__NR_(\w+)\s+(\d+)", line)
            if m:
                out[m.group(1)] = int(m.group(2))
    return out


def main():
    arm = parse_nr(ARM_HEADER)
    # Newer syscalls not in the Android-16 snapshot.
    for name, n in parse_nr(GENERIC_HEADER).items():
        if 463 <= n <= 472 and name not in arm:
            arm[name] = n
    x86 = parse_nr(X86_HEADER)

    maxn = max(arm.values())
    names = [""] * (maxn + 1)
    actions = ["Action::Unassigned"] * (maxn + 1)
    for name, n in sorted(arm.items(), key=lambda kv: (kv[1], kv[0])):
        if n > 472:
            continue
        names[n] = name
        if name in HANDLERS:
            actions[n] = f"Action::Handler(Handler::{HANDLERS[name]})"
        else:
            assert name in x86, f"no x86-64 equivalent for {name}"
            actions[n] = f"Action::Direct({x86[name]})"

    out = []
    w = out.append
    w("//! Auto-generated arm64 (asm-generic) to x86-64 syscall number table.\n")
    w("//! Source: Linux uapi asm-generic/unistd.h (arm64 64-bit view, through nr 472)\n")
    w("//! and x86-64 asm/unistd_64.h. Regenerate with tools/gen_sysnr.py.\n\n")
    w("/// Syscall number of the last arm64 syscall slot (__NR_syscalls - 1).\n")
    w("pub const ARM64_SYSCALL_MAX: usize = 472;\n")
    w("pub const ARM64_SYSCALL_COUNT: usize = 473;\n\n")
    w("/// Identifiers for arm64 syscalls that need argument or result fixups.\n")
    w("#[derive(Clone, Copy, PartialEq, Eq, Debug)]\n#[repr(u32)]\npub enum Handler {\n")
    for i, h in enumerate(HANDLERS.values()):
        w(f"    {h} = {i},\n")
    w("}\n\nimpl Handler {\n    #[inline]\n    pub const fn from_u32(v: u32) -> Option<Handler> {\n        match v {\n")
    for i, h in enumerate(HANDLERS.values()):
        w(f"            {i} => Some(Handler::{h}),\n")
    w("            _ => None,\n        }\n    }\n}\n\n")
    w("/// Translation action for an arm64 syscall number.\n")
    w("#[derive(Clone, Copy, PartialEq, Eq, Debug)]\n#[repr(u32)]\npub enum Action {\n")
    w("    /// Invoke this x86-64 syscall number directly with the same six register arguments.\n")
    w("    Direct(u32),\n    /// Run a Rust-side fixup handler.\n    Handler(Handler),\n")
    w("    /// Not assigned on arm64 (or not reachable in the 64-bit ABI); return -ENOSYS.\n    Unassigned,\n}\n\n")
    w("/// Dense lookup table indexed by arm64 syscall number.\n")
    w("pub const SYSCALL_TABLE: [Action; 473] = [\n")
    for n in range(473):
        w(f"    {actions[n]}, // {n} {names[n]}\n")
    w("];\n\n")
    w("/// Human-readable arm64 syscall name per slot (\"\" for unassigned/gaps).\n")
    w("pub const SYSCALL_NAMES: [&str; 473] = [\n")
    for n in range(473):
        w(f'    "{names[n]}", // {n}\n')
    w("];\n\n")
    w('''/// Look up the translation action for an arm64 syscall number.
/// Out-of-range numbers return `Action::Unassigned` (caller returns -ENOSYS).
#[inline]
pub const fn lookup(arm64_nr: u64) -> Action {
    if (arm64_nr as usize) < ARM64_SYSCALL_COUNT {
        SYSCALL_TABLE[arm64_nr as usize]
    } else {
        Action::Unassigned
    }
}

/// Look up an arm64 syscall number by name (linear scan; for tools/tests, not hot paths).
pub fn nr_by_name(name: &str) -> Option<u32> {
    let mut i = 0;
    while i < SYSCALL_NAMES.len() {
        if !SYSCALL_NAMES[i].is_empty() && SYSCALL_NAMES[i] == name {
            return Some(i as u32);
        }
        i += 1;
    }
    None
}

/// Name of an arm64 syscall number, if assigned.
pub fn name_of(arm64_nr: u32) -> Option<&'static str> {
    SYSCALL_NAMES
        .get(arm64_nr as usize)
        .copied()
        .filter(|s| !s.is_empty())
}

impl Handler {
    /// The x86-64 syscall number this handler issues (useful for siginfo
    /// si_syscall translation in seccomp SIGSYS frames).
    #[inline]
    pub const fn x86_nr(self) -> u32 {
        match self {
''')
    for h in HANDLERS.values():
        w(f"            Handler::{h} => {HANDLER_X86_NR[h]},\n")
    w('''        }
    }
}

/// The x86-64 syscall number an arm64 syscall executes as, whether direct or
/// through a handler. Returns `None` for unassigned slots/out-of-range values.
#[inline]
pub const fn arm64_nr_to_x86_exec(arm64_nr: u32) -> Option<u32> {
    match lookup(arm64_nr as u64) {
        Action::Direct(n) => Some(n),
        Action::Handler(h) => Some(h.x86_nr()),
        Action::Unassigned => None,
    }
}

/// Reverse lookup: find the arm64 syscall number that executes as `x86_nr`.
/// Linear scan over the 473-entry table (used for siginfo/decoder paths, not
/// the hot syscall path).
pub fn x86_nr_to_arm64(x86_nr: u32) -> Option<u32> {
    let mut i = 0u32;
    while (i as usize) < ARM64_SYSCALL_COUNT {
        match SYSCALL_TABLE[i as usize] {
            Action::Direct(n) if n == x86_nr => return Some(i),
            Action::Handler(h) if h.x86_nr() == x86_nr => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}
''')
    with open("src/sysnr.rs", "w") as f:
        f.write("".join(out))


if __name__ == "__main__":
    main()
