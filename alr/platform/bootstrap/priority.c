/* Optional guest-only best-effort scheduling. Try the real operation first.
 * Never mask failures for another process, a group, or an invalid thread. */
extern long syscall(long, ...);
extern int *__errno(void);
#ifdef __aarch64__
enum { SETPRIORITY = 140, TGKILL = 131, GETPID = 172, MEMFD_CREATE = 279, FTRUNCATE = 46, FCNTL = 25, LSEEK = 62 };
#elif defined(__x86_64__)
enum { SETPRIORITY = 141, TGKILL = 234, GETPID = 39, MEMFD_CREATE = 319, FTRUNCATE = 77, FCNTL = 72, LSEEK = 8 };
#else
#error Unsupported guest ABI
#endif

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
