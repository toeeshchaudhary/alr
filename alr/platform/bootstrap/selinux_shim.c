/* Minimal bc Selinux fs shim (LD_PRELOAD) for hosts whose kernel has no selinuxfs.
 * libselinux's constructor checks statfs("/sys/fs/selinux").f_type == SELINUX_MAGIC
 * and statvfs() writability before it will open the status page. We report a fake
 * selinuxfs there; the sysroot carries the matching /sys/fs/selinux files.
 * Compiled freestanding against Bionic libc (like libpropinit.so). */
extern long syscall(long, ...);
extern int* __errno(void);
#if defined(__aarch64__)
extern int open(const char*, int, ...);
extern long write(int, const void*, unsigned long);
extern int close(int);
#endif
static int eq(const char* a, const char* b) {
    while (*a && *b) { if (*a != *b) return 0; a++; b++; }
    return *a == *b;
}
static void zero(void* p, unsigned long n) {
    unsigned char* q = (unsigned char*)p;
    for (unsigned long i = 0; i < n; i++) q[i] = 0;
}
static int is_selinux(const char* p) {
    if (eq(p, "/sys/fs/selinux")) return 1;
    if (eq(p, "/selinux")) return 1;
    return 0;
}
#if defined(__aarch64__)
#define NR_statfs 43
#define NR_epoll_ctl 21
#define NR_epoll_pwait 22
#define NR_ioctl 29
#else
#define NR_statfs 137
#define NR_epoll_ctl 233
#define NR_epoll_pwait 232
#define NR_ioctl 16
#endif
int statfs_shim(const char* path, void* buf) {
    if (is_selinux(path)) {
        zero(buf, 120);
        *(long*)buf = 0xf97cff8cL; /* SELINUX_MAGIC */
        return 0;
    }
    return (int)syscall(NR_statfs, path, buf);
}
int statvfs_shim(const char* path, void* buf) {
    if (is_selinux(path)) {
        zero(buf, 112); /* struct statvfs (LP64) f_flag = 0 => rw */
        return 0;
    }
#if defined(__aarch64__)
    /* arm64 has no statvfs syscall; translate kernel statfs into bionic statvfs. */
    unsigned char ks[120];
    int r = (int)syscall(NR_statfs, path, ks);
    if (r != 0) return r;
    zero(buf, 112);
    unsigned long* v = (unsigned long*)buf;
    unsigned long* f = (unsigned long*)ks;
    v[0] = f[1]; /* f_bsize */
    v[1] = f[9]; /* f_frsize */
    v[2] = f[2]; /* f_blocks */
    v[3] = f[3]; /* f_bfree */
    v[4] = f[4]; /* f_bavail */
    v[5] = f[5]; /* f_files */
    v[6] = f[6]; /* f_ffree */
    v[7] = f[6]; /* f_favail */
    v[9] = f[10]; /* f_flag */
    v[10] = f[8]; /* f_namemax */
    return 0;
#else
    return (int)syscall(99, path, buf); /* x86_64 __NR_statvfs */
#endif
}
int statfs64_shim(const char* path, void* buf) { return statfs_shim(path, buf); }
int statvfs64_shim(const char* path, void* buf) { return statvfs_shim(path, buf); }
/* No SELinux LSM on the host: /proc/self/attr/current returns EINVAL, so provide a
 * permissive fake context for the process label lookups servicemanager performs. */
static char fake_con[] = "u:r:servicemanager:s0";
int getcon_shim(char** con) { *con = fake_con; return 0; }
int getcon_raw_shim(char** con) { *con = fake_con; return 0; }
int getpidcon_shim(int pid, char** con) { (void)pid; *con = fake_con; return 0; }
int getpidcon_raw_shim(int pid, char** con) { (void)pid; *con = fake_con; return 0; }
void freecon_shim(char* con) { (void)con; }
int selinux_check_access_shim(const char* scon, const char* tcon, const char* tclass,
                              const char* perm, void* auditdata) {
    (void)scon; (void)tcon; (void)tclass; (void)perm; (void)auditdata;
    return 0; /* permissive */
}
/* Kernel binder driver may not wake epoll waiters reliably; track epoll_ctl ADD and
 * fabricate an EPOLLIN event for the tracked fd (libutils Looper binder fd, data=2)
 * whenever epoll_wait times out, forcing servicemanager to poll the binder fd. */
static int tracked_fd = -1;
static unsigned long tracked_data = 0;
int epoll_ctl_shim(int epfd, int op, int fd, void* event) {
    int r = (int)syscall(NR_epoll_ctl, epfd, op, fd, event);
    if (r == 0 && op == 1 && event) { /* EPOLL_CTL_ADD */
        unsigned char* e = (unsigned char*)event;
        unsigned long data = 0;
        for (int i = 0; i < 8; i++) data |= ((unsigned long)e[4 + i]) << (8 * i);
        if (tracked_fd < 0 || data == 2) { tracked_fd = fd; tracked_data = data; }
    }
    return r;
}
int epoll_wait_shim(int epfd, void* events, int maxevents, int timeout) {
    if (timeout < 0 || timeout > 20) timeout = 20;
#if defined(__aarch64__)
    int n = (int)syscall(NR_epoll_pwait, epfd, events, maxevents, timeout, 0, 8);
#else
    int n = (int)syscall(NR_epoll_pwait, epfd, events, maxevents, timeout);
#endif
    if (n == 0 && tracked_fd >= 0 && maxevents > 0) {
        unsigned char* e = (unsigned char*)events;
        for (int i = 0; i < 12; i++) e[i] = 0;
        e[0] = 1; e[1] = 0; e[2] = 0; e[3] = 0; /* EPOLLIN */
        for (int i = 0; i < 8; i++) e[4 + i] = (unsigned char)((tracked_data >> (8 * i)) & 0xff);
        return 1;
    }
    return n;
}
/* The kernel's binder driver may not support modern flags-only
 * BINDER_SET_CONTEXT_MGR_EXT (flat_binder_object with binder=0); force libbinder to take
 * its documented fallback to the legacy BINDER_SET_CONTEXT_MGR ioctl, which creates the
 * context node with ptr=0 so libbinder dispatches through the_context_object. */
int ioctl_shim(int fd, int req, ...) {
    unsigned int ureq = (unsigned int)req;
    unsigned long arg = 0;
    if (ureq != 0x40046207u) { /* BINDER_SET_CONTEXT_MGR takes int* */
        __builtin_va_list ap;
        __builtin_va_start(ap, req);
        arg = __builtin_va_arg(ap, unsigned long);
        __builtin_va_end(ap);
    }
    if (ureq == 0x4018620du) { /* BINDER_SET_CONTEXT_MGR_EXT */
        *__errno() = 22; /* EINVAL */
        return -1;
    }
    long r = syscall(NR_ioctl, fd, (unsigned long)ureq, arg);
    return (int)r;
}
/* Legacy BINDER_SET_CONTEXT_MGR has no security context extension, so servicemanager's
 * Access::getPidcon() path runs; its CHECK_EQ(nullptr, getServingStackPointer()) assumes
 * a kernel-supplied secctx. Report no serving stack pointer so the lookup proceeds via
 * our getpidcon shim. */
void* serving_stack_shim(void* self) { (void)self; return 0; }
__asm__(".symver serving_stack_shim,_ZNK7android14IPCThreadState22getServingStackPointerEv@@LIBBINDER");
__asm__(".symver ioctl_shim,ioctl@@LIBC");
__asm__(".symver statfs_shim,statfs@@LIBC");
__asm__(".symver statvfs_shim,statvfs@@LIBC");
__asm__(".symver statfs64_shim,statfs64@@LIBC");
__asm__(".symver statvfs64_shim,statvfs64@@LIBC");
__asm__(".symver epoll_wait_shim,epoll_wait@@LIBC");
__asm__(".symver epoll_ctl_shim,epoll_ctl@@LIBC");
__asm__(".symver getcon_shim,getcon@@LIBSELINUX_R");
__asm__(".symver getcon_raw_shim,getcon_raw@@LIBSELINUX_R");
__asm__(".symver getpidcon_shim,getpidcon@@LIBSELINUX_R");
__asm__(".symver getpidcon_raw_shim,getpidcon_raw@@LIBSELINUX_R");
__asm__(".symver freecon_shim,freecon@@LIBSELINUX_R");
__asm__(".symver selinux_check_access_shim,selinux_check_access@@LIBSELINUX_R");
