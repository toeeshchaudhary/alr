//! Auto-generated arm64 (asm-generic) to x86-64 syscall number table.
//! Source: Linux uapi asm-generic/unistd.h (arm64 64-bit view, through nr 472)
//! and x86-64 asm/unistd_64.h. Regenerate with tools/gen_sysnr.py.

/// Syscall number of the last arm64 syscall slot (__NR_syscalls - 1).
pub const ARM64_SYSCALL_MAX: usize = 472;
pub const ARM64_SYSCALL_COUNT: usize = 473;

/// Identifiers for arm64 syscalls that need argument or result fixups.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum Handler {
    Fstatat = 0,
    Fstat = 1,
    Openat = 2,
    Openat2 = 3,
    Fcntl = 4,
    Pipe2 = 5,
    EpollCtl = 6,
    EpollPwait = 7,
    EpollPwait2 = 8,
    Mmap = 9,
    Mprotect = 10,
    PkeyMprotect = 11,
    Prctl = 12,
    RtSigaction = 13,
}

impl Handler {
    #[inline]
    pub const fn from_u32(v: u32) -> Option<Handler> {
        match v {
            0 => Some(Handler::Fstatat),
            1 => Some(Handler::Fstat),
            2 => Some(Handler::Openat),
            3 => Some(Handler::Openat2),
            4 => Some(Handler::Fcntl),
            5 => Some(Handler::Pipe2),
            6 => Some(Handler::EpollCtl),
            7 => Some(Handler::EpollPwait),
            8 => Some(Handler::EpollPwait2),
            9 => Some(Handler::Mmap),
            10 => Some(Handler::Mprotect),
            11 => Some(Handler::PkeyMprotect),
            12 => Some(Handler::Prctl),
            13 => Some(Handler::RtSigaction),
            _ => None,
        }
    }
}

/// Translation action for an arm64 syscall number.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum Action {
    /// Invoke this x86-64 syscall number directly with the same six register arguments.
    Direct(u32),
    /// Run a Rust-side fixup handler.
    Handler(Handler),
    /// Not assigned on arm64 (or not reachable in the 64-bit ABI); return -ENOSYS.
    Unassigned,
}

/// Dense lookup table indexed by arm64 syscall number.
pub const SYSCALL_TABLE: [Action; 473] = [
    Action::Direct(206), // 0 io_setup
    Action::Direct(207), // 1 io_destroy
    Action::Direct(209), // 2 io_submit
    Action::Direct(210), // 3 io_cancel
    Action::Direct(208), // 4 io_getevents
    Action::Direct(188), // 5 setxattr
    Action::Direct(189), // 6 lsetxattr
    Action::Direct(190), // 7 fsetxattr
    Action::Direct(191), // 8 getxattr
    Action::Direct(192), // 9 lgetxattr
    Action::Direct(193), // 10 fgetxattr
    Action::Direct(194), // 11 listxattr
    Action::Direct(195), // 12 llistxattr
    Action::Direct(196), // 13 flistxattr
    Action::Direct(197), // 14 removexattr
    Action::Direct(198), // 15 lremovexattr
    Action::Direct(199), // 16 fremovexattr
    Action::Direct(79), // 17 getcwd
    Action::Direct(212), // 18 lookup_dcookie
    Action::Direct(290), // 19 eventfd2
    Action::Direct(291), // 20 epoll_create1
    Action::Handler(Handler::EpollCtl), // 21 epoll_ctl
    Action::Handler(Handler::EpollPwait), // 22 epoll_pwait
    Action::Direct(32), // 23 dup
    Action::Direct(292), // 24 dup3
    Action::Handler(Handler::Fcntl), // 25 fcntl
    Action::Direct(294), // 26 inotify_init1
    Action::Direct(254), // 27 inotify_add_watch
    Action::Direct(255), // 28 inotify_rm_watch
    Action::Direct(16), // 29 ioctl
    Action::Direct(251), // 30 ioprio_set
    Action::Direct(252), // 31 ioprio_get
    Action::Direct(73), // 32 flock
    Action::Direct(259), // 33 mknodat
    Action::Direct(258), // 34 mkdirat
    Action::Direct(263), // 35 unlinkat
    Action::Direct(266), // 36 symlinkat
    Action::Direct(265), // 37 linkat
    Action::Direct(264), // 38 renameat
    Action::Direct(166), // 39 umount2
    Action::Direct(165), // 40 mount
    Action::Direct(155), // 41 pivot_root
    Action::Direct(180), // 42 nfsservctl
    Action::Direct(137), // 43 statfs
    Action::Direct(138), // 44 fstatfs
    Action::Direct(76), // 45 truncate
    Action::Direct(77), // 46 ftruncate
    Action::Direct(285), // 47 fallocate
    Action::Direct(269), // 48 faccessat
    Action::Direct(80), // 49 chdir
    Action::Direct(81), // 50 fchdir
    Action::Direct(161), // 51 chroot
    Action::Direct(91), // 52 fchmod
    Action::Direct(268), // 53 fchmodat
    Action::Direct(260), // 54 fchownat
    Action::Direct(93), // 55 fchown
    Action::Handler(Handler::Openat), // 56 openat
    Action::Direct(3), // 57 close
    Action::Direct(153), // 58 vhangup
    Action::Handler(Handler::Pipe2), // 59 pipe2
    Action::Direct(179), // 60 quotactl
    Action::Direct(217), // 61 getdents64
    Action::Direct(8), // 62 lseek
    Action::Direct(0), // 63 read
    Action::Direct(1), // 64 write
    Action::Direct(19), // 65 readv
    Action::Direct(20), // 66 writev
    Action::Direct(17), // 67 pread64
    Action::Direct(18), // 68 pwrite64
    Action::Direct(295), // 69 preadv
    Action::Direct(296), // 70 pwritev
    Action::Direct(40), // 71 sendfile
    Action::Direct(270), // 72 pselect6
    Action::Direct(271), // 73 ppoll
    Action::Direct(289), // 74 signalfd4
    Action::Direct(278), // 75 vmsplice
    Action::Direct(275), // 76 splice
    Action::Direct(276), // 77 tee
    Action::Direct(267), // 78 readlinkat
    Action::Handler(Handler::Fstatat), // 79 newfstatat
    Action::Handler(Handler::Fstat), // 80 fstat
    Action::Direct(162), // 81 sync
    Action::Direct(74), // 82 fsync
    Action::Direct(75), // 83 fdatasync
    Action::Direct(277), // 84 sync_file_range
    Action::Direct(283), // 85 timerfd_create
    Action::Direct(286), // 86 timerfd_settime
    Action::Direct(287), // 87 timerfd_gettime
    Action::Direct(280), // 88 utimensat
    Action::Direct(163), // 89 acct
    Action::Direct(125), // 90 capget
    Action::Direct(126), // 91 capset
    Action::Direct(135), // 92 personality
    Action::Direct(60), // 93 exit
    Action::Direct(231), // 94 exit_group
    Action::Direct(247), // 95 waitid
    Action::Direct(218), // 96 set_tid_address
    Action::Direct(272), // 97 unshare
    Action::Direct(202), // 98 futex
    Action::Direct(273), // 99 set_robust_list
    Action::Direct(274), // 100 get_robust_list
    Action::Direct(35), // 101 nanosleep
    Action::Direct(36), // 102 getitimer
    Action::Direct(38), // 103 setitimer
    Action::Direct(246), // 104 kexec_load
    Action::Direct(175), // 105 init_module
    Action::Direct(176), // 106 delete_module
    Action::Direct(222), // 107 timer_create
    Action::Direct(224), // 108 timer_gettime
    Action::Direct(225), // 109 timer_getoverrun
    Action::Direct(223), // 110 timer_settime
    Action::Direct(226), // 111 timer_delete
    Action::Direct(227), // 112 clock_settime
    Action::Direct(228), // 113 clock_gettime
    Action::Direct(229), // 114 clock_getres
    Action::Direct(230), // 115 clock_nanosleep
    Action::Direct(103), // 116 syslog
    Action::Direct(101), // 117 ptrace
    Action::Direct(142), // 118 sched_setparam
    Action::Direct(144), // 119 sched_setscheduler
    Action::Direct(145), // 120 sched_getscheduler
    Action::Direct(143), // 121 sched_getparam
    Action::Direct(203), // 122 sched_setaffinity
    Action::Direct(204), // 123 sched_getaffinity
    Action::Direct(24), // 124 sched_yield
    Action::Direct(146), // 125 sched_get_priority_max
    Action::Direct(147), // 126 sched_get_priority_min
    Action::Direct(148), // 127 sched_rr_get_interval
    Action::Direct(219), // 128 restart_syscall
    Action::Direct(62), // 129 kill
    Action::Direct(200), // 130 tkill
    Action::Direct(234), // 131 tgkill
    Action::Direct(131), // 132 sigaltstack
    Action::Direct(130), // 133 rt_sigsuspend
    Action::Handler(Handler::RtSigaction), // 134 rt_sigaction
    Action::Direct(14), // 135 rt_sigprocmask
    Action::Direct(127), // 136 rt_sigpending
    Action::Direct(128), // 137 rt_sigtimedwait
    Action::Direct(129), // 138 rt_sigqueueinfo
    Action::Direct(15), // 139 rt_sigreturn
    Action::Direct(141), // 140 setpriority
    Action::Direct(140), // 141 getpriority
    Action::Direct(169), // 142 reboot
    Action::Direct(114), // 143 setregid
    Action::Direct(106), // 144 setgid
    Action::Direct(113), // 145 setreuid
    Action::Direct(105), // 146 setuid
    Action::Direct(117), // 147 setresuid
    Action::Direct(118), // 148 getresuid
    Action::Direct(119), // 149 setresgid
    Action::Direct(120), // 150 getresgid
    Action::Direct(122), // 151 setfsuid
    Action::Direct(123), // 152 setfsgid
    Action::Direct(100), // 153 times
    Action::Direct(109), // 154 setpgid
    Action::Direct(121), // 155 getpgid
    Action::Direct(124), // 156 getsid
    Action::Direct(112), // 157 setsid
    Action::Direct(115), // 158 getgroups
    Action::Direct(116), // 159 setgroups
    Action::Direct(63), // 160 uname
    Action::Direct(170), // 161 sethostname
    Action::Direct(171), // 162 setdomainname
    Action::Direct(97), // 163 getrlimit
    Action::Direct(160), // 164 setrlimit
    Action::Direct(98), // 165 getrusage
    Action::Direct(95), // 166 umask
    Action::Handler(Handler::Prctl), // 167 prctl
    Action::Direct(309), // 168 getcpu
    Action::Direct(96), // 169 gettimeofday
    Action::Direct(164), // 170 settimeofday
    Action::Direct(159), // 171 adjtimex
    Action::Direct(39), // 172 getpid
    Action::Direct(110), // 173 getppid
    Action::Direct(102), // 174 getuid
    Action::Direct(107), // 175 geteuid
    Action::Direct(104), // 176 getgid
    Action::Direct(108), // 177 getegid
    Action::Direct(186), // 178 gettid
    Action::Direct(99), // 179 sysinfo
    Action::Direct(240), // 180 mq_open
    Action::Direct(241), // 181 mq_unlink
    Action::Direct(242), // 182 mq_timedsend
    Action::Direct(243), // 183 mq_timedreceive
    Action::Direct(244), // 184 mq_notify
    Action::Direct(245), // 185 mq_getsetattr
    Action::Direct(68), // 186 msgget
    Action::Direct(71), // 187 msgctl
    Action::Direct(70), // 188 msgrcv
    Action::Direct(69), // 189 msgsnd
    Action::Direct(64), // 190 semget
    Action::Direct(66), // 191 semctl
    Action::Direct(220), // 192 semtimedop
    Action::Direct(65), // 193 semop
    Action::Direct(29), // 194 shmget
    Action::Direct(31), // 195 shmctl
    Action::Direct(30), // 196 shmat
    Action::Direct(67), // 197 shmdt
    Action::Direct(41), // 198 socket
    Action::Direct(53), // 199 socketpair
    Action::Direct(49), // 200 bind
    Action::Direct(50), // 201 listen
    Action::Direct(43), // 202 accept
    Action::Direct(42), // 203 connect
    Action::Direct(51), // 204 getsockname
    Action::Direct(52), // 205 getpeername
    Action::Direct(44), // 206 sendto
    Action::Direct(45), // 207 recvfrom
    Action::Direct(54), // 208 setsockopt
    Action::Direct(55), // 209 getsockopt
    Action::Direct(48), // 210 shutdown
    Action::Direct(46), // 211 sendmsg
    Action::Direct(47), // 212 recvmsg
    Action::Direct(187), // 213 readahead
    Action::Direct(12), // 214 brk
    Action::Direct(11), // 215 munmap
    Action::Direct(25), // 216 mremap
    Action::Direct(248), // 217 add_key
    Action::Direct(249), // 218 request_key
    Action::Direct(250), // 219 keyctl
    Action::Direct(56), // 220 clone
    Action::Direct(59), // 221 execve
    Action::Handler(Handler::Mmap), // 222 mmap
    Action::Direct(221), // 223 fadvise64
    Action::Direct(167), // 224 swapon
    Action::Direct(168), // 225 swapoff
    Action::Handler(Handler::Mprotect), // 226 mprotect
    Action::Direct(26), // 227 msync
    Action::Direct(149), // 228 mlock
    Action::Direct(150), // 229 munlock
    Action::Direct(151), // 230 mlockall
    Action::Direct(152), // 231 munlockall
    Action::Direct(27), // 232 mincore
    Action::Direct(28), // 233 madvise
    Action::Direct(216), // 234 remap_file_pages
    Action::Direct(237), // 235 mbind
    Action::Direct(239), // 236 get_mempolicy
    Action::Direct(238), // 237 set_mempolicy
    Action::Direct(256), // 238 migrate_pages
    Action::Direct(279), // 239 move_pages
    Action::Direct(297), // 240 rt_tgsigqueueinfo
    Action::Direct(298), // 241 perf_event_open
    Action::Direct(288), // 242 accept4
    Action::Direct(299), // 243 recvmmsg
    Action::Unassigned, // 244 
    Action::Unassigned, // 245 
    Action::Unassigned, // 246 
    Action::Unassigned, // 247 
    Action::Unassigned, // 248 
    Action::Unassigned, // 249 
    Action::Unassigned, // 250 
    Action::Unassigned, // 251 
    Action::Unassigned, // 252 
    Action::Unassigned, // 253 
    Action::Unassigned, // 254 
    Action::Unassigned, // 255 
    Action::Unassigned, // 256 
    Action::Unassigned, // 257 
    Action::Unassigned, // 258 
    Action::Unassigned, // 259 
    Action::Direct(61), // 260 wait4
    Action::Direct(302), // 261 prlimit64
    Action::Direct(300), // 262 fanotify_init
    Action::Direct(301), // 263 fanotify_mark
    Action::Direct(303), // 264 name_to_handle_at
    Action::Direct(304), // 265 open_by_handle_at
    Action::Direct(305), // 266 clock_adjtime
    Action::Direct(306), // 267 syncfs
    Action::Direct(308), // 268 setns
    Action::Direct(307), // 269 sendmmsg
    Action::Direct(310), // 270 process_vm_readv
    Action::Direct(311), // 271 process_vm_writev
    Action::Direct(312), // 272 kcmp
    Action::Direct(313), // 273 finit_module
    Action::Direct(314), // 274 sched_setattr
    Action::Direct(315), // 275 sched_getattr
    Action::Direct(316), // 276 renameat2
    Action::Direct(317), // 277 seccomp
    Action::Direct(318), // 278 getrandom
    Action::Direct(319), // 279 memfd_create
    Action::Direct(321), // 280 bpf
    Action::Direct(322), // 281 execveat
    Action::Direct(323), // 282 userfaultfd
    Action::Direct(324), // 283 membarrier
    Action::Direct(325), // 284 mlock2
    Action::Direct(326), // 285 copy_file_range
    Action::Direct(327), // 286 preadv2
    Action::Direct(328), // 287 pwritev2
    Action::Handler(Handler::PkeyMprotect), // 288 pkey_mprotect
    Action::Direct(330), // 289 pkey_alloc
    Action::Direct(331), // 290 pkey_free
    Action::Direct(332), // 291 statx
    Action::Direct(333), // 292 io_pgetevents
    Action::Direct(334), // 293 rseq
    Action::Direct(320), // 294 kexec_file_load
    Action::Unassigned, // 295 
    Action::Unassigned, // 296 
    Action::Unassigned, // 297 
    Action::Unassigned, // 298 
    Action::Unassigned, // 299 
    Action::Unassigned, // 300 
    Action::Unassigned, // 301 
    Action::Unassigned, // 302 
    Action::Unassigned, // 303 
    Action::Unassigned, // 304 
    Action::Unassigned, // 305 
    Action::Unassigned, // 306 
    Action::Unassigned, // 307 
    Action::Unassigned, // 308 
    Action::Unassigned, // 309 
    Action::Unassigned, // 310 
    Action::Unassigned, // 311 
    Action::Unassigned, // 312 
    Action::Unassigned, // 313 
    Action::Unassigned, // 314 
    Action::Unassigned, // 315 
    Action::Unassigned, // 316 
    Action::Unassigned, // 317 
    Action::Unassigned, // 318 
    Action::Unassigned, // 319 
    Action::Unassigned, // 320 
    Action::Unassigned, // 321 
    Action::Unassigned, // 322 
    Action::Unassigned, // 323 
    Action::Unassigned, // 324 
    Action::Unassigned, // 325 
    Action::Unassigned, // 326 
    Action::Unassigned, // 327 
    Action::Unassigned, // 328 
    Action::Unassigned, // 329 
    Action::Unassigned, // 330 
    Action::Unassigned, // 331 
    Action::Unassigned, // 332 
    Action::Unassigned, // 333 
    Action::Unassigned, // 334 
    Action::Unassigned, // 335 
    Action::Unassigned, // 336 
    Action::Unassigned, // 337 
    Action::Unassigned, // 338 
    Action::Unassigned, // 339 
    Action::Unassigned, // 340 
    Action::Unassigned, // 341 
    Action::Unassigned, // 342 
    Action::Unassigned, // 343 
    Action::Unassigned, // 344 
    Action::Unassigned, // 345 
    Action::Unassigned, // 346 
    Action::Unassigned, // 347 
    Action::Unassigned, // 348 
    Action::Unassigned, // 349 
    Action::Unassigned, // 350 
    Action::Unassigned, // 351 
    Action::Unassigned, // 352 
    Action::Unassigned, // 353 
    Action::Unassigned, // 354 
    Action::Unassigned, // 355 
    Action::Unassigned, // 356 
    Action::Unassigned, // 357 
    Action::Unassigned, // 358 
    Action::Unassigned, // 359 
    Action::Unassigned, // 360 
    Action::Unassigned, // 361 
    Action::Unassigned, // 362 
    Action::Unassigned, // 363 
    Action::Unassigned, // 364 
    Action::Unassigned, // 365 
    Action::Unassigned, // 366 
    Action::Unassigned, // 367 
    Action::Unassigned, // 368 
    Action::Unassigned, // 369 
    Action::Unassigned, // 370 
    Action::Unassigned, // 371 
    Action::Unassigned, // 372 
    Action::Unassigned, // 373 
    Action::Unassigned, // 374 
    Action::Unassigned, // 375 
    Action::Unassigned, // 376 
    Action::Unassigned, // 377 
    Action::Unassigned, // 378 
    Action::Unassigned, // 379 
    Action::Unassigned, // 380 
    Action::Unassigned, // 381 
    Action::Unassigned, // 382 
    Action::Unassigned, // 383 
    Action::Unassigned, // 384 
    Action::Unassigned, // 385 
    Action::Unassigned, // 386 
    Action::Unassigned, // 387 
    Action::Unassigned, // 388 
    Action::Unassigned, // 389 
    Action::Unassigned, // 390 
    Action::Unassigned, // 391 
    Action::Unassigned, // 392 
    Action::Unassigned, // 393 
    Action::Unassigned, // 394 
    Action::Unassigned, // 395 
    Action::Unassigned, // 396 
    Action::Unassigned, // 397 
    Action::Unassigned, // 398 
    Action::Unassigned, // 399 
    Action::Unassigned, // 400 
    Action::Unassigned, // 401 
    Action::Unassigned, // 402 
    Action::Unassigned, // 403 
    Action::Unassigned, // 404 
    Action::Unassigned, // 405 
    Action::Unassigned, // 406 
    Action::Unassigned, // 407 
    Action::Unassigned, // 408 
    Action::Unassigned, // 409 
    Action::Unassigned, // 410 
    Action::Unassigned, // 411 
    Action::Unassigned, // 412 
    Action::Unassigned, // 413 
    Action::Unassigned, // 414 
    Action::Unassigned, // 415 
    Action::Unassigned, // 416 
    Action::Unassigned, // 417 
    Action::Unassigned, // 418 
    Action::Unassigned, // 419 
    Action::Unassigned, // 420 
    Action::Unassigned, // 421 
    Action::Unassigned, // 422 
    Action::Unassigned, // 423 
    Action::Direct(424), // 424 pidfd_send_signal
    Action::Direct(425), // 425 io_uring_setup
    Action::Direct(426), // 426 io_uring_enter
    Action::Direct(427), // 427 io_uring_register
    Action::Direct(428), // 428 open_tree
    Action::Direct(429), // 429 move_mount
    Action::Direct(430), // 430 fsopen
    Action::Direct(431), // 431 fsconfig
    Action::Direct(432), // 432 fsmount
    Action::Direct(433), // 433 fspick
    Action::Direct(434), // 434 pidfd_open
    Action::Direct(435), // 435 clone3
    Action::Direct(436), // 436 close_range
    Action::Handler(Handler::Openat2), // 437 openat2
    Action::Direct(438), // 438 pidfd_getfd
    Action::Direct(439), // 439 faccessat2
    Action::Direct(440), // 440 process_madvise
    Action::Handler(Handler::EpollPwait2), // 441 epoll_pwait2
    Action::Direct(442), // 442 mount_setattr
    Action::Direct(443), // 443 quotactl_fd
    Action::Direct(444), // 444 landlock_create_ruleset
    Action::Direct(445), // 445 landlock_add_rule
    Action::Direct(446), // 446 landlock_restrict_self
    Action::Direct(447), // 447 memfd_secret
    Action::Direct(448), // 448 process_mrelease
    Action::Direct(449), // 449 futex_waitv
    Action::Direct(450), // 450 set_mempolicy_home_node
    Action::Direct(451), // 451 cachestat
    Action::Direct(452), // 452 fchmodat2
    Action::Direct(453), // 453 map_shadow_stack
    Action::Direct(454), // 454 futex_wake
    Action::Direct(455), // 455 futex_wait
    Action::Direct(456), // 456 futex_requeue
    Action::Direct(457), // 457 statmount
    Action::Direct(458), // 458 listmount
    Action::Direct(459), // 459 lsm_get_self_attr
    Action::Direct(460), // 460 lsm_set_self_attr
    Action::Direct(461), // 461 lsm_list_modules
    Action::Direct(462), // 462 mseal
    Action::Direct(463), // 463 setxattrat
    Action::Direct(464), // 464 getxattrat
    Action::Direct(465), // 465 listxattrat
    Action::Direct(466), // 466 removexattrat
    Action::Direct(467), // 467 open_tree_attr
    Action::Direct(468), // 468 file_getattr
    Action::Direct(469), // 469 file_setattr
    Action::Direct(470), // 470 listns
    Action::Direct(471), // 471 rseq_slice_yield
    Action::Direct(472), // 472 fchroot
];

/// Human-readable arm64 syscall name per slot ("" for unassigned/gaps).
pub const SYSCALL_NAMES: [&str; 473] = [
    "io_setup", // 0
    "io_destroy", // 1
    "io_submit", // 2
    "io_cancel", // 3
    "io_getevents", // 4
    "setxattr", // 5
    "lsetxattr", // 6
    "fsetxattr", // 7
    "getxattr", // 8
    "lgetxattr", // 9
    "fgetxattr", // 10
    "listxattr", // 11
    "llistxattr", // 12
    "flistxattr", // 13
    "removexattr", // 14
    "lremovexattr", // 15
    "fremovexattr", // 16
    "getcwd", // 17
    "lookup_dcookie", // 18
    "eventfd2", // 19
    "epoll_create1", // 20
    "epoll_ctl", // 21
    "epoll_pwait", // 22
    "dup", // 23
    "dup3", // 24
    "fcntl", // 25
    "inotify_init1", // 26
    "inotify_add_watch", // 27
    "inotify_rm_watch", // 28
    "ioctl", // 29
    "ioprio_set", // 30
    "ioprio_get", // 31
    "flock", // 32
    "mknodat", // 33
    "mkdirat", // 34
    "unlinkat", // 35
    "symlinkat", // 36
    "linkat", // 37
    "renameat", // 38
    "umount2", // 39
    "mount", // 40
    "pivot_root", // 41
    "nfsservctl", // 42
    "statfs", // 43
    "fstatfs", // 44
    "truncate", // 45
    "ftruncate", // 46
    "fallocate", // 47
    "faccessat", // 48
    "chdir", // 49
    "fchdir", // 50
    "chroot", // 51
    "fchmod", // 52
    "fchmodat", // 53
    "fchownat", // 54
    "fchown", // 55
    "openat", // 56
    "close", // 57
    "vhangup", // 58
    "pipe2", // 59
    "quotactl", // 60
    "getdents64", // 61
    "lseek", // 62
    "read", // 63
    "write", // 64
    "readv", // 65
    "writev", // 66
    "pread64", // 67
    "pwrite64", // 68
    "preadv", // 69
    "pwritev", // 70
    "sendfile", // 71
    "pselect6", // 72
    "ppoll", // 73
    "signalfd4", // 74
    "vmsplice", // 75
    "splice", // 76
    "tee", // 77
    "readlinkat", // 78
    "newfstatat", // 79
    "fstat", // 80
    "sync", // 81
    "fsync", // 82
    "fdatasync", // 83
    "sync_file_range", // 84
    "timerfd_create", // 85
    "timerfd_settime", // 86
    "timerfd_gettime", // 87
    "utimensat", // 88
    "acct", // 89
    "capget", // 90
    "capset", // 91
    "personality", // 92
    "exit", // 93
    "exit_group", // 94
    "waitid", // 95
    "set_tid_address", // 96
    "unshare", // 97
    "futex", // 98
    "set_robust_list", // 99
    "get_robust_list", // 100
    "nanosleep", // 101
    "getitimer", // 102
    "setitimer", // 103
    "kexec_load", // 104
    "init_module", // 105
    "delete_module", // 106
    "timer_create", // 107
    "timer_gettime", // 108
    "timer_getoverrun", // 109
    "timer_settime", // 110
    "timer_delete", // 111
    "clock_settime", // 112
    "clock_gettime", // 113
    "clock_getres", // 114
    "clock_nanosleep", // 115
    "syslog", // 116
    "ptrace", // 117
    "sched_setparam", // 118
    "sched_setscheduler", // 119
    "sched_getscheduler", // 120
    "sched_getparam", // 121
    "sched_setaffinity", // 122
    "sched_getaffinity", // 123
    "sched_yield", // 124
    "sched_get_priority_max", // 125
    "sched_get_priority_min", // 126
    "sched_rr_get_interval", // 127
    "restart_syscall", // 128
    "kill", // 129
    "tkill", // 130
    "tgkill", // 131
    "sigaltstack", // 132
    "rt_sigsuspend", // 133
    "rt_sigaction", // 134
    "rt_sigprocmask", // 135
    "rt_sigpending", // 136
    "rt_sigtimedwait", // 137
    "rt_sigqueueinfo", // 138
    "rt_sigreturn", // 139
    "setpriority", // 140
    "getpriority", // 141
    "reboot", // 142
    "setregid", // 143
    "setgid", // 144
    "setreuid", // 145
    "setuid", // 146
    "setresuid", // 147
    "getresuid", // 148
    "setresgid", // 149
    "getresgid", // 150
    "setfsuid", // 151
    "setfsgid", // 152
    "times", // 153
    "setpgid", // 154
    "getpgid", // 155
    "getsid", // 156
    "setsid", // 157
    "getgroups", // 158
    "setgroups", // 159
    "uname", // 160
    "sethostname", // 161
    "setdomainname", // 162
    "getrlimit", // 163
    "setrlimit", // 164
    "getrusage", // 165
    "umask", // 166
    "prctl", // 167
    "getcpu", // 168
    "gettimeofday", // 169
    "settimeofday", // 170
    "adjtimex", // 171
    "getpid", // 172
    "getppid", // 173
    "getuid", // 174
    "geteuid", // 175
    "getgid", // 176
    "getegid", // 177
    "gettid", // 178
    "sysinfo", // 179
    "mq_open", // 180
    "mq_unlink", // 181
    "mq_timedsend", // 182
    "mq_timedreceive", // 183
    "mq_notify", // 184
    "mq_getsetattr", // 185
    "msgget", // 186
    "msgctl", // 187
    "msgrcv", // 188
    "msgsnd", // 189
    "semget", // 190
    "semctl", // 191
    "semtimedop", // 192
    "semop", // 193
    "shmget", // 194
    "shmctl", // 195
    "shmat", // 196
    "shmdt", // 197
    "socket", // 198
    "socketpair", // 199
    "bind", // 200
    "listen", // 201
    "accept", // 202
    "connect", // 203
    "getsockname", // 204
    "getpeername", // 205
    "sendto", // 206
    "recvfrom", // 207
    "setsockopt", // 208
    "getsockopt", // 209
    "shutdown", // 210
    "sendmsg", // 211
    "recvmsg", // 212
    "readahead", // 213
    "brk", // 214
    "munmap", // 215
    "mremap", // 216
    "add_key", // 217
    "request_key", // 218
    "keyctl", // 219
    "clone", // 220
    "execve", // 221
    "mmap", // 222
    "fadvise64", // 223
    "swapon", // 224
    "swapoff", // 225
    "mprotect", // 226
    "msync", // 227
    "mlock", // 228
    "munlock", // 229
    "mlockall", // 230
    "munlockall", // 231
    "mincore", // 232
    "madvise", // 233
    "remap_file_pages", // 234
    "mbind", // 235
    "get_mempolicy", // 236
    "set_mempolicy", // 237
    "migrate_pages", // 238
    "move_pages", // 239
    "rt_tgsigqueueinfo", // 240
    "perf_event_open", // 241
    "accept4", // 242
    "recvmmsg", // 243
    "", // 244
    "", // 245
    "", // 246
    "", // 247
    "", // 248
    "", // 249
    "", // 250
    "", // 251
    "", // 252
    "", // 253
    "", // 254
    "", // 255
    "", // 256
    "", // 257
    "", // 258
    "", // 259
    "wait4", // 260
    "prlimit64", // 261
    "fanotify_init", // 262
    "fanotify_mark", // 263
    "name_to_handle_at", // 264
    "open_by_handle_at", // 265
    "clock_adjtime", // 266
    "syncfs", // 267
    "setns", // 268
    "sendmmsg", // 269
    "process_vm_readv", // 270
    "process_vm_writev", // 271
    "kcmp", // 272
    "finit_module", // 273
    "sched_setattr", // 274
    "sched_getattr", // 275
    "renameat2", // 276
    "seccomp", // 277
    "getrandom", // 278
    "memfd_create", // 279
    "bpf", // 280
    "execveat", // 281
    "userfaultfd", // 282
    "membarrier", // 283
    "mlock2", // 284
    "copy_file_range", // 285
    "preadv2", // 286
    "pwritev2", // 287
    "pkey_mprotect", // 288
    "pkey_alloc", // 289
    "pkey_free", // 290
    "statx", // 291
    "io_pgetevents", // 292
    "rseq", // 293
    "kexec_file_load", // 294
    "", // 295
    "", // 296
    "", // 297
    "", // 298
    "", // 299
    "", // 300
    "", // 301
    "", // 302
    "", // 303
    "", // 304
    "", // 305
    "", // 306
    "", // 307
    "", // 308
    "", // 309
    "", // 310
    "", // 311
    "", // 312
    "", // 313
    "", // 314
    "", // 315
    "", // 316
    "", // 317
    "", // 318
    "", // 319
    "", // 320
    "", // 321
    "", // 322
    "", // 323
    "", // 324
    "", // 325
    "", // 326
    "", // 327
    "", // 328
    "", // 329
    "", // 330
    "", // 331
    "", // 332
    "", // 333
    "", // 334
    "", // 335
    "", // 336
    "", // 337
    "", // 338
    "", // 339
    "", // 340
    "", // 341
    "", // 342
    "", // 343
    "", // 344
    "", // 345
    "", // 346
    "", // 347
    "", // 348
    "", // 349
    "", // 350
    "", // 351
    "", // 352
    "", // 353
    "", // 354
    "", // 355
    "", // 356
    "", // 357
    "", // 358
    "", // 359
    "", // 360
    "", // 361
    "", // 362
    "", // 363
    "", // 364
    "", // 365
    "", // 366
    "", // 367
    "", // 368
    "", // 369
    "", // 370
    "", // 371
    "", // 372
    "", // 373
    "", // 374
    "", // 375
    "", // 376
    "", // 377
    "", // 378
    "", // 379
    "", // 380
    "", // 381
    "", // 382
    "", // 383
    "", // 384
    "", // 385
    "", // 386
    "", // 387
    "", // 388
    "", // 389
    "", // 390
    "", // 391
    "", // 392
    "", // 393
    "", // 394
    "", // 395
    "", // 396
    "", // 397
    "", // 398
    "", // 399
    "", // 400
    "", // 401
    "", // 402
    "", // 403
    "", // 404
    "", // 405
    "", // 406
    "", // 407
    "", // 408
    "", // 409
    "", // 410
    "", // 411
    "", // 412
    "", // 413
    "", // 414
    "", // 415
    "", // 416
    "", // 417
    "", // 418
    "", // 419
    "", // 420
    "", // 421
    "", // 422
    "", // 423
    "pidfd_send_signal", // 424
    "io_uring_setup", // 425
    "io_uring_enter", // 426
    "io_uring_register", // 427
    "open_tree", // 428
    "move_mount", // 429
    "fsopen", // 430
    "fsconfig", // 431
    "fsmount", // 432
    "fspick", // 433
    "pidfd_open", // 434
    "clone3", // 435
    "close_range", // 436
    "openat2", // 437
    "pidfd_getfd", // 438
    "faccessat2", // 439
    "process_madvise", // 440
    "epoll_pwait2", // 441
    "mount_setattr", // 442
    "quotactl_fd", // 443
    "landlock_create_ruleset", // 444
    "landlock_add_rule", // 445
    "landlock_restrict_self", // 446
    "memfd_secret", // 447
    "process_mrelease", // 448
    "futex_waitv", // 449
    "set_mempolicy_home_node", // 450
    "cachestat", // 451
    "fchmodat2", // 452
    "map_shadow_stack", // 453
    "futex_wake", // 454
    "futex_wait", // 455
    "futex_requeue", // 456
    "statmount", // 457
    "listmount", // 458
    "lsm_get_self_attr", // 459
    "lsm_set_self_attr", // 460
    "lsm_list_modules", // 461
    "mseal", // 462
    "setxattrat", // 463
    "getxattrat", // 464
    "listxattrat", // 465
    "removexattrat", // 466
    "open_tree_attr", // 467
    "file_getattr", // 468
    "file_setattr", // 469
    "listns", // 470
    "rseq_slice_yield", // 471
    "fchroot", // 472
];

/// Look up the translation action for an arm64 syscall number.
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
            Handler::Fstatat => 262,
            Handler::Fstat => 5,
            Handler::Openat => 257,
            Handler::Openat2 => 437,
            Handler::Fcntl => 72,
            Handler::Pipe2 => 293,
            Handler::EpollCtl => 233,
            Handler::EpollPwait => 281,
            Handler::EpollPwait2 => 441,
            Handler::Mmap => 9,
            Handler::Mprotect => 10,
            Handler::PkeyMprotect => 329,
            Handler::Prctl => 157,
            Handler::RtSigaction => 13,
        }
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
