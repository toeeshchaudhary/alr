/* Optional guest-only best-effort scheduling. Try the real operation first.
 * Never mask failures for another process, a group, or an invalid thread. */
extern long syscall(long, ...);
extern int *__errno(void);
#ifdef __aarch64__
enum { GETTID = 178, SETPRIORITY = 140, TGKILL = 131, GETPID = 172, MEMFD_CREATE = 279, READLINKAT = 78, OPENAT = 56, READ = 63, WRITE = 64, CLOSE_SYS = 57, FTRUNCATE = 46, FCNTL = 25, LSEEK = 62 };
#elif defined(__x86_64__)
enum { GETTID = 186, SETPRIORITY = 141, TGKILL = 234, GETPID = 39, MEMFD_CREATE = 319, READLINKAT = 267, OPENAT = 257, READ = 0, WRITE = 1, CLOSE_SYS = 3, FTRUNCATE = 77, FCNTL = 72, LSEEK = 8 };
#else
#error Unsupported guest ABI
#endif

/* The app's own uid. The sandbox maps the host user to uid 0 (bionic only trusts a property area owned by
 * uid 0), but an app never runs as root: WebView refuses privileged uids, and libraries treat uid 0 as a
 * rooted device. ALR_PROCESS_UID is what this process reports; unset means the real one. */
extern char *getenv(const char *);
static int process_uid(void) {
    static int cached = -2; /* -2: not read yet, -1: not overridden */
    if (cached == -2) {
        const char *v = getenv("ALR_PROCESS_UID");
        int uid = v && *v ? 0 : -1;
        for (; v && *v >= '0' && *v <= '9'; v++) uid = uid * 10 + (*v - '0');
        cached = uid;
    }
    return cached;
}
#ifdef __aarch64__
enum { GETUID = 174, GETEUID = 175, GETGID = 176, GETEGID = 177 };
#else
enum { GETUID = 102, GETEUID = 107, GETGID = 104, GETEGID = 108 };
#endif
unsigned getuid(void) { int u = process_uid(); return u >= 0 ? (unsigned)u : (unsigned)syscall(GETUID); }
unsigned geteuid(void) { int u = process_uid(); return u >= 0 ? (unsigned)u : (unsigned)syscall(GETEUID); }
unsigned getgid(void) { int u = process_uid(); return u >= 0 ? (unsigned)u : (unsigned)syscall(GETGID); }
unsigned getegid(void) { int u = process_uid(); return u >= 0 ? (unsigned)u : (unsigned)syscall(GETEGID); }

/* IPCThreadState::getCallingUid(). All processes of the sandbox have one kernel uid, 0, and that is what binder
 * reports. Between two processes of the app the caller is the app: its uid, or its own providers and services
 * would turn it away. The app's processes are those started with our ALR_PROCESS_UID; microG has none and
 * isolated services have one each. */
extern void *dlsym(void *, const char *);
static int same_app(int pid) {
    static int known[16]; /* pid of an app process, or minus that of another one */
    static unsigned next;
    if (pid <= 0) return 0;
    for (int i = 0; i < 16; i++) {
        int k = __atomic_load_n(&known[i], __ATOMIC_RELAXED);
        if (k == pid || k == -pid) return k > 0;
    }
    char path[32] = "/proc/", digits[12], want[32] = "ALR_PROCESS_UID=", buf[4096];
    int n = 6, d = 0, w = 16;
    for (int v = pid; v; v /= 10) digits[d++] = '0' + v % 10;
    while (d) path[n++] = digits[--d];
    for (const char *t = "/environ"; *t; t++) path[n++] = *t;
    for (int v = process_uid(); v; v /= 10) digits[d++] = '0' + v % 10;
    while (d) want[w++] = digits[--d];
    int fd = (int)syscall(OPENAT, -100, path, 02000000 /* O_RDONLY | O_CLOEXEC */, 0);
    if (fd < 0) return 0;
    int found = 0, at = 0; /* `at` characters of the wanted variable matched; -1: inside another one */
    for (long got; !found && (got = syscall(READ, fd, buf, sizeof buf)) > 0;)
        for (long i = 0; i < got && !found; i++) {
            if (!buf[i]) { found = at == w; at = 0; }
            else at = at >= 0 && at < w && buf[i] == want[at] ? at + 1 : -1;
        }
    syscall(CLOSE_SYS, fd);
    __atomic_store_n(&known[__atomic_fetch_add(&next, 1, __ATOMIC_RELAXED) % 16], found ? pid : -pid, __ATOMIC_RELAXED);
    return found;
}
unsigned _ZNK7android14IPCThreadState13getCallingUidEv(const void *self) {
    static unsigned (*real_uid)(const void *);
    static int (*real_pid)(const void *);
    if (!real_uid) {
        real_pid = (int (*)(const void *))dlsym((void *)-1L, "_ZNK7android14IPCThreadState13getCallingPidEv");
        real_uid = (unsigned (*)(const void *))dlsym((void *)-1L, "_ZNK7android14IPCThreadState13getCallingUidEv");
        if (!real_uid) return 0;
    }
    unsigned uid = real_uid(self);
    int own = process_uid(), pid;
    if (uid || own <= 0 || !real_pid) return uid;
    pid = real_pid(self);
    /* One-way calls do not say which process they are from. In an app's process they count as its own, which most
     * are; an isolated service (uids from 90000) does not get to take them for that. */
    return (pid == 0 && own < 90000) || same_app(pid) ? (unsigned)own : 0;
}

int setpriority(int which, int who, int priority) {
    int result = syscall(SETPRIORITY, which, who, priority);
    if (result == 0 || which != 0) return result;
    int error = *__errno();
    if ((error == 13 || error == 1) &&
        (who == 0 || (who > 0 && syscall(TGKILL, syscall(GETPID), who, 0) == 0)))
        return 0;
    *__errno() = error;
    return result;
}

/* ashmem on memfd. The sandbox has no /dev/ashmem (a userns cannot mknod it) and libcutils only takes
 * its memfd path under conditions this environment does not meet, so CursorWindow / SharedMemory fail
 * ("Unable to open ashmem device"). Content-provider cursors, bitmaps and SharedMemory all need it.
 * Interposing the five libcutils entry points with memfd-backed equivalents fixes every consumer. */
enum { MFD_CLOEXEC = 1, MFD_ALLOW_SEALING = 2, F_ADD_SEALS = 1033, F_SEAL_FUTURE_WRITE = 0x10, PROT_WRITE_BIT = 2 };

int ashmem_create_region(const char *name, unsigned long size) {
    char buf[64] = "ashmem-";
    int n = 7;
    for (; name && *name && n < 63; name++) buf[n++] = *name;
    buf[n] = 0;
    int fd = (int)syscall(MEMFD_CREATE, buf, MFD_CLOEXEC | MFD_ALLOW_SEALING);
    if (fd < 0) return fd;
    if (syscall(FTRUNCATE, fd, size) < 0) {
        int e = *__errno();
        extern int close(int);
        close(fd);
        *__errno() = e;
        return -1;
    }
    return fd;
}

/* libdmabufheap's BufferAllocator::Alloc(heap name, length, flags, alignment): the memory codecs pass
 * their data in. The sandbox has no /dev/dma_heap (the host's is root-only), and everything here that
 * maps these buffers is software, for which a memfd is as good. */
int _ZN15BufferAllocator5AllocERKNSt3__112basic_stringIcNS0_11char_traitsIcEENS0_9allocatorIcEEEEmjm(
        void *self, const void *heap, unsigned long length, unsigned flags, unsigned long alignment) {
    (void)self; (void)heap; (void)flags; (void)alignment;
    return ashmem_create_region("dmabuf", (length + 4095) & ~4095UL);
}

int ashmem_set_prot_region(int fd, int prot) {
    /* Dropping PROT_WRITE means "read-only from now on": seal future writable mappings. */
    if (!(prot & PROT_WRITE_BIT)) syscall(FCNTL, fd, F_ADD_SEALS, F_SEAL_FUTURE_WRITE);
    return 0;
}

int ashmem_pin_region(int fd, unsigned long offset, unsigned long len) { (void)fd; (void)offset; (void)len; return 0; /* ASHMEM_NOT_PURGED */ }
int ashmem_unpin_region(int fd, unsigned long offset, unsigned long len) { (void)fd; (void)offset; (void)len; return 0; }
int ashmem_valid(int fd) { (void)fd; return 1; }

int ashmem_get_size_region(int fd) {
    long end = syscall(LSEEK, fd, 0L, 2 /* SEEK_END */);
    if (end >= 0) syscall(LSEEK, fd, 0L, 0 /* SEEK_SET */);
    return (int)end;
}

/* ALR_DEBUG_CLOSE=1: log (to /data/close-debug.log) the caller of any close() of the binder fd.
 * Used to find who tears down a process's /dev/binder descriptor. */
extern char *getenv(const char *);
static int close_debug = -1;
static void dbg_hex(unsigned long v, char *out) {
    for (int i = 15; i >= 0; i--) { out[i] = "0123456789abcdef"[v & 15]; v >>= 4; }
    out[16] = 0;
}
static unsigned long dbg_parse(const char *p, const char **end) {
    unsigned long v = 0;
    for (;; p++) {
        char c = *p; int d;
        if (c >= '0' && c <= '9') d = c - '0'; else if (c >= 'a' && c <= 'f') d = c - 'a' + 10; else break;
        v = (v << 4) | d;
    }
    *end = p; return v;
}
static void dbg_report(int fd, void *ra) {
    long out = syscall(OPENAT, -100, "/data/close-debug.log", 0x441 /*WRONLY|CREAT|APPEND*/, 0644);
    if (out < 0) return;
    { char pl[24] = "pid="; int n = 4; long pid = syscall(GETPID), tid = syscall(GETTID);
      char t[12]; int k = 0; do { t[k++] = '0' + pid % 10; pid /= 10; } while (pid); while (k) pl[n++] = t[--k];
      pl[n++] = ' '; pl[n++] = 't'; pl[n++] = '='; do { t[k++] = '0' + tid % 10; tid /= 10; } while (tid); while (k) pl[n++] = t[--k];
      pl[n++] = ' '; syscall(WRITE, out, pl, n); }
    char head[96] = "close(binder fd) caller="; char hx[17];
    dbg_hex((unsigned long)ra, hx);
    int n = 24; for (int i = 0; hx[i]; i++) head[n++] = hx[i];
    head[n++] = ' '; head[n++] = 'f'; head[n++] = 'd'; head[n++] = '=';
    head[n++] = '0' + (fd / 100) % 10; head[n++] = '0' + (fd / 10) % 10; head[n++] = '0' + fd % 10; head[n++] = ' ';
    syscall(WRITE, out, head, n);
    long m = syscall(OPENAT, -100, "/proc/self/maps", 0, 0);
    if (m >= 0) {
        static char buf[1 << 22];
        long got, off = 0;
        while ((got = syscall(READ, m, buf + off, sizeof buf - 1 - off)) > 0 && off + got < (long)sizeof buf - 1) off += got;
        buf[off] = 0;
        char *line = buf;
        while (*line) {
            char *nl = line; while (*nl && *nl != '\n') nl++;
            const char *e; unsigned long lo = dbg_parse(line, &e);
            if (*e == '-') {
                unsigned long hi = dbg_parse(e + 1, &e);
                if ((unsigned long)ra >= lo && (unsigned long)ra < hi) {
                    syscall(WRITE, out, line, nl - line);
                    break;
                }
            }
            line = *nl ? nl + 1 : nl;
        }
        syscall(CLOSE_SYS, m);
    }
    syscall(WRITE, out, "\n", 1);
    syscall(CLOSE_SYS, out);
}
int close(int fd) {
    static int (*real)(int);
    if (!real) real = (int (*)(int))dlsym((void *)-1L, "close");
    if (close_debug < 0) close_debug = getenv("ALR_DEBUG_CLOSE") != 0;
    if (close_debug && fd >= 0) {
        char path[24] = "/proc/self/fd/", link[32];
        int n = 14; char t[8]; int k = 0, v = fd;
        do { t[k++] = '0' + v % 10; v /= 10; } while (v);
        while (k) path[n++] = t[--k];
        path[n] = 0;
        long r = syscall(READLINKAT, -100, path, link, 31);
        if (r == 11 && link[5] == 'b' && link[6] == 'i' && link[7] == 'n') dbg_report(fd, __builtin_return_address(0));
    }
    return real(fd);
}

#include "images.h"
