/*
 * Standalone differential test for upload_changes() in ../dirty.h.
 *
 * Build from the directory containing vk/:
 *   cc -std=c11 -O2 -Wall -Wextra -Wpedantic \
 *      -o /tmp/alr-dirty-diff vk/tests/dirty_diff_test.c
 * Run:
 *   /tmp/alr-dirty-diff
 *
 * The oracle applies the documented bytewise rule: a byte is copied from
 * shared to shadow and gpu only where shared differed from the old shadow.
 * Equal bytes are left untouched in both shadow and gpu (the latter matters
 * because the GPU can write to imported host memory).
 *
 * Assumptions:
 *  - upload_changes() is the single-range helper used by mapped.h; callers
 *    serialize access and never pass ranges past the mapped allocation.
 *  - "Overlapping mapped ranges" are modelled as successive calls over
 *    overlapping/adjacent subranges of one shared/gpu/shadow allocation.
 *    Separate allocations, concurrent callers, faults and GPU coherence are
 *    outside this harness. The implementation itself uses no cross-chunk
 *    state beyond shadow.
 *  - Guard bytes surround each allocation; their pattern is index-dependent
 *    so a stray write is detected even when it writes a repeated byte.
 *  - The test includes dirty.h directly so it exercises the real helper. It
 *    does not compile the Vulkan bridge or require Vulkan headers.
 */
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "../dirty.h"

#define ALIGN_TEST 64u
#define GUARD_LEN 64u
#define MAX_REPORT 32

static unsigned long checks_run;
static unsigned long failures;

static unsigned char guard_byte(size_t i) {
    return (unsigned char)((i * 73u + 0x5Au) ^ (i >> 3));
}

static uint64_t rng_state;
static uint64_t rng_next(void) {
    uint64_t x = rng_state;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    rng_state = x;
    return x * 2685821657736338717ULL;
}
static unsigned rng_byte(void) {
    return (unsigned)(rng_next() >> 32) & 0xffu;
}
static void rng_seed(uint64_t seed) {
    rng_state = seed ? seed : 0x9e3779b97f4a7c15ULL;
}

static void mismatch(const char *name, const char *what, size_t at,
                     unsigned got, unsigned want) {
    ++failures;
    if (failures <= MAX_REPORT)
        fprintf(stderr, "FAIL [%s] %s at byte %zu: got 0x%02x want 0x%02x\n",
                name, what, at, got, want);
}

typedef struct {
    unsigned char *base, *ptr;
    size_t total, pre, size;
} Region;

static int region_init(Region *r, size_t size, unsigned align_mod) {
    memset(r, 0, sizeof(*r));
    if (size > SIZE_MAX - (2 * GUARD_LEN + ALIGN_TEST))
        return 0;
    r->total = size + 2 * GUARD_LEN + ALIGN_TEST;
    r->base = malloc(r->total);
    if (!r->base)
        return 0;
    unsigned char *start = r->base + GUARD_LEN;
    size_t rem = (size_t)((uintptr_t)start & (ALIGN_TEST - 1));
    size_t adjust = ((size_t)align_mod + ALIGN_TEST - rem) & (ALIGN_TEST - 1);
    r->pre = GUARD_LEN + adjust;
    r->ptr = r->base + r->pre;
    r->size = size;
    for (size_t i = 0; i < r->total; ++i)
        r->base[i] = guard_byte(i);
    return 1;
}

static void region_free(Region *r) {
    free(r->base);
    memset(r, 0, sizeof(*r));
}

static void check_guards(const Region *r, const char *name, const char *which,
                         const char *side) {
    char what[96];
    snprintf(what, sizeof(what), "%s %s guard", which, side);
    for (size_t i = 0; i < r->pre; ++i)
        if (r->base[i] != guard_byte(i)) {
            mismatch(name, what, i, r->base[i], guard_byte(i));
            return;
        }
    for (size_t i = r->pre + r->size; i < r->total; ++i)
        if (r->base[i] != guard_byte(i)) {
            mismatch(name, what, i, r->base[i], guard_byte(i));
            return;
        }
}

static void check_equal(const unsigned char *got, const unsigned char *want,
                        size_t size, const char *name, const char *what) {
    for (size_t i = 0; i < size; ++i)
        if (got[i] != want[i]) {
            mismatch(name, what, i, got[i], want[i]);
            return;
        }
}

/* Independent bytewise oracle. */
static void reference_upload(const unsigned char *shared,
                             unsigned char *shadow,
                             unsigned char *gpu, size_t size) {
    for (size_t i = 0; i < size; ++i)
        if (shared[i] != shadow[i]) {
            shadow[i] = shared[i];
            gpu[i] = shared[i];
        }
}

static void mutate_shared(unsigned char *shared, size_t size, unsigned mode) {
    switch (mode % 11u) {
    case 0: /* unchanged */
        break;
    case 1:
        if (size)
            shared[0] ^= 0x80;
        break;
    case 2:
        if (size)
            shared[size - 1] ^= 0x01;
        break;
    case 3: {
        size_t pts[] = {0, 4095, 4096, 4097};
        for (size_t k = 0; k < sizeof(pts) / sizeof(pts[0]); ++k)
            if (pts[k] < size)
                shared[pts[k]] ^= (unsigned char)(0x11u + k);
        if (size)
            shared[size - 1] ^= 0x44;
        break;
    }
    case 4: /* isolated single-byte changes, equal bytes between them */
        for (size_t i = 0; i < size; i += 2)
            shared[i] ^= 0x5a;
        break;
    case 5: /* every byte changed */
        for (size_t i = 0; i < size; ++i)
            shared[i] ^= (unsigned char)(i * 131u + 7u);
        break;
    case 6: { /* one run straddling the 4096-byte chunk boundary */
        size_t begin = size > 4100 ? 4090 : 0;
        size_t end = size < 4106 ? size : 4106;
        for (size_t i = begin; i < end; ++i)
            shared[i] ^= 0x3c;
        break;
    }
    case 7: /* sparse random changes */
        for (size_t i = 0; i < size; ++i)
            if ((rng_next() & 7u) == 0)
                shared[i] ^= (unsigned char)(rng_byte() | 1u);
        break;
    case 8: /* independent random contents */
        for (size_t i = 0; i < size; ++i)
            shared[i] = (unsigned char)rng_byte();
        break;
    case 9: /* multiple scattered runs */
        for (size_t i = 0; i < size; i += 97) {
            shared[i] ^= 0x11;
            if (i + 1 < size)
                shared[i + 1] ^= 0x22;
            if (i + 5 < size)
                shared[i + 5] ^= 0x33;
        }
        break;
    case 10: { /* middle block */
        size_t begin = size / 3;
        size_t end = size - begin;
        for (size_t i = begin; i < end; ++i)
            shared[i] ^= 0x77;
        break;
    }
    }
}

static void run_single(const char *name, size_t size, unsigned align_mod,
                       unsigned mode, uint64_t seed) {
    ++checks_run;
    Region gpu, shared, shadow;
    if (!region_init(&gpu, size, align_mod) ||
        !region_init(&shared, size, align_mod) ||
        !region_init(&shadow, size, align_mod)) {
        failures++;
        if (failures <= MAX_REPORT)
            fprintf(stderr, "FAIL [%s] allocation failed (size=%zu)\n", name, size);
        region_free(&gpu);
        region_free(&shared);
        region_free(&shadow);
        return;
    }

    size_t alloc = size ? size : 1;
    unsigned char *before = malloc(alloc);
    unsigned char *exp_g = malloc(alloc);
    unsigned char *exp_h = malloc(alloc);
    if (!before || !exp_g || !exp_h) {
        failures++;
        if (failures <= MAX_REPORT)
            fprintf(stderr, "FAIL [%s] scratch allocation failed\n", name);
        free(before);
        free(exp_g);
        free(exp_h);
        region_free(&gpu);
        region_free(&shared);
        region_free(&shadow);
        return;
    }

    rng_seed(seed);
    unsigned char *s = shared.ptr, *h = shadow.ptr, *g = gpu.ptr;
    for (size_t i = 0; i < size; ++i) {
        unsigned char v = (unsigned char)rng_byte();
        s[i] = v;
        h[i] = v; /* shadow starts as the previous snapshot */
        g[i] = (unsigned char)rng_byte(); /* may differ where s==h */
    }
    mutate_shared(s, size, mode);
    if (size) {
        memcpy(before, s, size);
        memcpy(exp_h, h, size);
        memcpy(exp_g, g, size);
    }
    reference_upload(s, exp_h, exp_g, size);

    upload_changes(g, s, h, size);

    check_guards(&gpu, name, "gpu", "before");
    check_guards(&gpu, name, "gpu", "after");
    check_guards(&shared, name, "shared", "before");
    check_guards(&shared, name, "shared", "after");
    check_guards(&shadow, name, "shadow", "before");
    check_guards(&shadow, name, "shadow", "after");
    if (size) {
        check_equal(s, before, size, name, "shared was modified");
        check_equal(g, exp_g, size, name, "gpu contents");
        check_equal(h, exp_h, size, name, "shadow contents");
    }

    free(before);
    free(exp_g);
    free(exp_h);
    region_free(&gpu);
    region_free(&shared);
    region_free(&shadow);
}

static void run_overlapping_ranges(void) {
    ++checks_run;
    const size_t n = 20000;
    const char *name = "overlapping-ranges";
    Region gpu, shared, shadow;
    if (!region_init(&gpu, n, 5) || !region_init(&shared, n, 5) ||
        !region_init(&shadow, n, 5)) {
        failures++;
        fprintf(stderr, "FAIL [%s] allocation failed\n", name);
        return;
    }
    unsigned char *exp_g = malloc(n), *exp_h = malloc(n), *snap = malloc(n);
    if (!exp_g || !exp_h || !snap) {
        failures++;
        fprintf(stderr, "FAIL [%s] scratch allocation failed\n", name);
        free(exp_g); free(exp_h); free(snap);
        region_free(&gpu); region_free(&shared); region_free(&shadow);
        return;
    }

    rng_seed(0x0d1a7edu);
    unsigned char *s = shared.ptr, *h = shadow.ptr, *g = gpu.ptr;
    for (size_t i = 0; i < n; ++i) {
        unsigned char v = (unsigned char)rng_byte();
        s[i] = v;
        h[i] = v;
        g[i] = (unsigned char)rng_byte();
    }
    memcpy(exp_h, h, n);
    memcpy(exp_g, g, n);

    static const struct { size_t off, len; } ranges[] = {
        {0, 8192}, {4096, 8192}, {20, 3}, {8190, 12}, {0, 1},
        {n - 1, 1}, {5000, 0}, {n, 0}, {100, 4096}, {103, 4097},
        {100, 10}, {0, n}, {0, n}, {4090, 20}, {1, 1}, {n - 5, 5},
    };

    for (size_t step = 0; step < sizeof(ranges) / sizeof(ranges[0]); ++step) {
        size_t off = ranges[step].off, len = ranges[step].len;
        for (size_t i = off; i < off + len; ++i)
            if ((rng_next() & 3u) == 0)
                s[i] ^= (unsigned char)(rng_byte() | 1u);
        /* Leave a change outside the requested range; it must not be applied. */
        if (len && n) {
            size_t outside = (off + len) % n;
            s[outside] ^= 0x77;
        }
        /* Simulate a GPU write to an equal byte; it must not be clobbered. */
        for (size_t k = 0; k < n; ++k) {
            if (s[k] == h[k]) {
                g[k] = (unsigned char)(g[k] ^ 0x5a);
                exp_g[k] = g[k];
                break;
            }
        }
        memcpy(snap, s, n);

        upload_changes(g + off, s + off, h + off, len);
        reference_upload(s + off, exp_h + off, exp_g + off, len);

        char tag[64];
        snprintf(tag, sizeof(tag), "%s step %zu [%zu,%zu)", name, step, off,
                 off + len);
        check_guards(&gpu, tag, "gpu", "before");
        check_guards(&gpu, tag, "gpu", "after");
        check_guards(&shared, tag, "shared", "before");
        check_guards(&shared, tag, "shared", "after");
        check_guards(&shadow, tag, "shadow", "before");
        check_guards(&shadow, tag, "shadow", "after");
        check_equal(s, snap, n, tag, "shared was modified");
        check_equal(g, exp_g, n, tag, "gpu contents");
        check_equal(h, exp_h, n, tag, "shadow contents");
    }

    free(exp_g); free(exp_h); free(snap);
    region_free(&gpu); region_free(&shared); region_free(&shadow);
}

static void run_targeted(void) {
    static const size_t sizes[] = {
        0, 1, 2, 7, 8, 63, 64, 65, 4095, 4096, 4097, 8191, 8192, 8193, 20000
    };
    static const unsigned aligns[] = {0, 1, 3, 7, 15, 63};
    char name[96];
    unsigned seq = 0;
    for (size_t i = 0; i < sizeof(sizes) / sizeof(sizes[0]); ++i)
        for (size_t a = 0; a < sizeof(aligns) / sizeof(aligns[0]); ++a)
            for (unsigned m = 0; m < 11; ++m) {
                snprintf(name, sizeof(name), "targeted-%u-size%zu-align%u-mode%u",
                         seq++, sizes[i], aligns[a], m);
                run_single(name, sizes[i], aligns[a], m,
                           0x100000001b3ULL * (seq + 1));
            }
}

static void run_fuzz(void) {
    static const size_t sizes[] = {
        0, 1, 2, 3, 7, 8, 15, 16, 31, 32, 33, 63, 64, 65, 127, 128, 129,
        255, 256, 257, 511, 512, 513, 1023, 1024, 1025, 4095, 4096, 4097,
        8191, 8192, 8193, 12288, 16384, 20000
    };
    rng_seed(0xd1a7f00dULL);
    char name[96];
    for (unsigned iter = 0; iter < 600; ++iter) {
        size_t size;
        if ((iter & 1u) == 0)
            size = sizes[rng_next() % (sizeof(sizes) / sizeof(sizes[0]))];
        else
            size = (size_t)(rng_next() % 20001u);
        unsigned align_mod = (unsigned)(rng_next() & (ALIGN_TEST - 1));
        unsigned mode = (unsigned)(rng_next() % 11u);
        uint64_t seed = rng_next();
        snprintf(name, sizeof(name), "fuzz-%u-size%zu-align%u-mode%u", iter,
                 size, align_mod, mode);
        run_single(name, size, align_mod, mode, seed);
    }
}

int main(void) {
    run_targeted();
    run_overlapping_ranges();
    run_fuzz();
    printf("dirty differential test: %lu cases, %lu failures\n", checks_run,
           failures);
    return failures ? 1 : 0;
}
