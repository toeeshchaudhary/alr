/* Minimal bc Selinux fs shim (LD_PRELOAD) for hosts whose kernel has no selinuxfs.
 * libselinux's constructor checks statfs("/sys/fs/selinux").f_type == SELINUX_MAGIC
 * and statvfs() writability before it will open the status page. We report a fake
 * selinuxfs there; the sysroot carries the matching /sys/fs/selinux files.
 * Compiled freestanding against Bionic libc (like libpropinit.so). */
extern long syscall(long, ...);
extern int* __errno(void);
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
int statfs_shim(const char* path, void* buf) {
    if (is_selinux(path)) {
        zero(buf, 120);
        *(long*)buf = 0xf97cff8cL; /* SELINUX_MAGIC */
        return 0;
    }
    return (int)syscall(137, path, buf); /* x86_64 __NR_statfs */
}
int statvfs_shim(const char* path, void* buf) {
    if (is_selinux(path)) {
        zero(buf, 112); /* struct statvfs (LP64) f_flag = 0 => rw */
        return 0;
    }
    return (int)syscall(99, path, buf); /* x86_64 __NR_statvfs */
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
    int r = (int)syscall(233, epfd, op, fd, event); /* x86_64 __NR_epoll_ctl */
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
    int n = (int)syscall(232, epfd, events, maxevents, timeout); /* x86_64 __NR_epoll_wait */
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
int ioctl_shim(int fd, unsigned long req, ...) {
    unsigned long arg = 0;
    if (req != 0x40046207UL) { /* BINDER_SET_CONTEXT_MGR takes int* */
        __builtin_va_list ap;
        __builtin_va_start(ap, req);
        arg = __builtin_va_arg(ap, unsigned long);
        __builtin_va_end(ap);
    }
    if (req == 0x4018620dUL) { /* BINDER_SET_CONTEXT_MGR_EXT */
        *__errno() = 22; /* EINVAL */
        return -1;
    }
    return (int)syscall(16, fd, req, arg); /* x86_64 __NR_ioctl */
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
