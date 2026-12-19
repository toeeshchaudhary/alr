#ifndef DIRTY_H
#define DIRTY_H

/* Freestanding: no system includes. */
extern int memcmp(const void *a, const void *b, unsigned long n);
extern void *memcpy(void *dst, const void *src, unsigned long n);

#define DIRTY_CHUNK   4096UL
#define DIRTY_MAX_RUN (1024UL * 1024UL)

static int send_dirty(unsigned char *data, unsigned char *shadow, unsigned long size,
                      int (*emit)(unsigned long offset, const void *ptr, unsigned long n))
{
    unsigned long off = 0, run_start = 0, run_len = 0;

    while (off < size) {
        unsigned long n = size - off;
        if (n > DIRTY_CHUNK) n = DIRTY_CHUNK;

        if (memcmp(data + off, shadow + off, n) != 0) {
            if (run_len &&
                (run_len + n > DIRTY_MAX_RUN || run_start + run_len != off)) {
                if (emit(run_start, data + run_start, run_len) != 0) return -1;
                memcpy(shadow + run_start, data + run_start, run_len);
                run_len = 0;
            }
            if (run_len == 0) run_start = off;
            run_len += n;
        } else if (run_len) {
            if (emit(run_start, data + run_start, run_len) != 0) return -1;
            memcpy(shadow + run_start, data + run_start, run_len);
            run_len = 0;
        }
        off += n;
    }

    if (run_len) {
        if (emit(run_start, data + run_start, run_len) != 0) return -1;
        memcpy(shadow + run_start, data + run_start, run_len);
    }
    return 0;
}

#endif /* DIRTY_H */
