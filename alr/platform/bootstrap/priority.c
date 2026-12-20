/* Optional guest-only best-effort scheduling. Try the real operation first.
 * Never mask failures for another process, a group, or an invalid thread. */
extern long syscall(long, ...);
extern int *__errno(void);
#ifdef __aarch64__
enum { SETPRIORITY = 140, TGKILL = 131, GETPID = 172 };
#elif defined(__x86_64__)
enum { SETPRIORITY = 141, TGKILL = 234, GETPID = 39 };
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
