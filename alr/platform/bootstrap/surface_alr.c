/* Native half of alr.SurfaceFeed: frames in formats Java cannot read (a video decoder's YUV).
 *
 * Bound to static native methods of alr.SurfaceFeed. Freestanding like the other helpers: the only
 * JNI function needed is NewDirectByteBuffer, taken from the environment's table. */
#include "pixels.h"
typedef void *jobject;
typedef void **JNIEnv; /* pointer to the function table */

extern void *AHardwareBuffer_fromHardwareBuffer(JNIEnv *, jobject);
extern void AHardwareBuffer_describe(const void *, Desc *);
extern int AHardwareBuffer_lock(void *, u64 usage, int fence, const ARect *, void **);
extern int AHardwareBuffer_lockPlanes(void *, u64 usage, int fence, const ARect *, Planes *);
extern int AHardwareBuffer_unlock(void *, int *fence);
extern void *ANativeWindow_fromSurface(JNIEnv *, jobject);
extern void ANativeWindow_release(void *);
extern int ANativeWindow_setBuffersGeometry(void *, int w, int h, int format);
typedef struct { int version, numFds, numInts, data[]; } native_handle;
extern const native_handle *AHardwareBuffer_getNativeHandle(const void *);
extern int linkat(int, const char *, int, const char *, int), rename(const char *, const char *), unlink(const char *);
extern int flock(int, int), snprintf(char *, unsigned long, const char *, ...);
extern int *__errno(void);
extern long syscall(long, ...);

#define EXPORT __attribute__((visibility("default")))

/* The buffers a producer gets when it does not choose; a size of 0x0 leaves that to the consumer. */
EXPORT int Java_alr_SurfaceFeed_setDefaults(JNIEnv *env, jobject cls, jobject surface, int w, int h, int format) {
    (void)cls;
    void *win = ANativeWindow_fromSurface(env, surface);
    if (!win) return -1;
    int r = ANativeWindow_setBuffersGeometry(win, w, h, format);
    ANativeWindow_release(win);
    return r;
}

/* What the window says its size is, and that of the buffers of a producer that does not choose. Only a queue's consumer
 * can set it, and ImageReader has no call for that. Its native context (mNativeContext) keeps the consumer right before
 * the producer, which the Surface can tell. */
typedef struct { void *p; long more[3]; } Returned; /* big enough to come back through memory, as sp<> does */
extern Returned _ZNK7android7Surface25getIGraphicBufferProducerEv(const void *);
extern int _ZN7android12ConsumerBase20setDefaultBufferSizeEjj(void *, u32, u32);
extern void _ZNK7android7RefBase9decStrongEPKv(const void *, const void *);
EXPORT int Java_alr_SurfaceFeed_setSize(JNIEnv *env, jobject cls, long context, long surface, int w, int h) {
    (void)env; (void)cls;
    if (!context || !surface || w <= 0 || h <= 0) return -1;
    void *producer = _ZNK7android7Surface25getIGraphicBufferProducerEv((void *)surface).p, **at = (void **)context;
    if (!producer) return -2;
    _ZNK7android7RefBase9decStrongEPKv((char *)producer + (*(long **)producer)[-3], 0); /* a virtual base */
    for (int i = 1; i < 12; i++)
        if (at[i] == producer && at[i - 1]) return _ZN7android12ConsumerBase20setDefaultBufferSizeEjj(at[i - 1], (u32)w, (u32)h);
    return -3;
}

/* Where the memory of a direct buffer is. */
EXPORT long Java_alr_SurfaceFeed_address(JNIEnv *env, jobject cls, jobject buffer) {
    (void)cls;
    return (long)((void *(*)(JNIEnv *, jobject))(*env)[230])(env, buffer);
}

EXPORT unsigned char Java_alr_SurfaceFeed_same(JNIEnv *env, jobject cls, long a, long b, long bytes) {
    extern int memcmp(const void *, const void *, unsigned long);
    (void)env; (void)cls;
    return !memcmp((void *)a, (void *)b, (unsigned long)bytes);
}

/* Whether a w x h picture is transparent all over. */
EXPORT unsigned char Java_alr_SurfaceFeed_empty(JNIEnv *env, jobject cls, long pixels, int stride, int w, int h) {
    (void)env; (void)cls;
    for (int y = 0; y < h; y++) {
        const u32 *p = (const u32 *)(pixels + (long)y * stride);
        u32 any = 0;
        for (int x = 0; x < w; x++) any |= p[x];
        if (any >> 24) return 0;
    }
    return 1;
}

/* `over` (premultiplied) on top of `to`. */
static void blend_row(u32 *to, const u32 *over, int w) {
    int x = 0;
#ifdef __SSE2__
    const __m128i zero = _mm_setzero_si128(), alpha = _mm_set1_epi32((int)0xff000000), full = _mm_set1_epi16(255), half = _mm_set1_epi16(128);
    for (; x + 4 <= w; x += 4) {
        __m128i s = _mm_loadu_si128((const __m128i *)(over + x)), a = _mm_and_si128(s, alpha);
        if (_mm_movemask_epi8(_mm_cmpeq_epi32(a, zero)) == 0xffff) continue;
        if (_mm_movemask_epi8(_mm_cmpeq_epi32(a, alpha)) != 0xffff) {
            __m128i d = _mm_loadu_si128((const __m128i *)(to + x)), lo = _mm_unpacklo_epi8(s, zero), hi = _mm_unpackhi_epi8(s, zero);
#define LEFT(v, u) ({ __m128i t = _mm_add_epi16(_mm_mullo_epi16(u, _mm_sub_epi16(full, \
            _mm_shufflehi_epi16(_mm_shufflelo_epi16(v, 0xff), 0xff))), half); _mm_srli_epi16(_mm_add_epi16(t, _mm_srli_epi16(t, 8)), 8); })
            s = _mm_adds_epu8(s, _mm_packus_epi16(LEFT(lo, _mm_unpacklo_epi8(d, zero)), LEFT(hi, _mm_unpackhi_epi8(d, zero))));
#undef LEFT
        }
        _mm_storeu_si128((__m128i *)(to + x), _mm_or_si128(s, alpha));
    }
#endif
    for (; x < w; x++) {
        u32 s = over[x], left = 255 - (s >> 24), d = to[x], out = 0xff000000u;
        if (left == 255) continue;
        for (int i = 0; i < 24; i += 8) {
            u32 v = (s >> i & 255) + ((d >> i & 255) * left + 127) / 255;
            out |= (v > 255 ? 255 : v) << i;
        }
        to[x] = out;
    }
}

/* The next frame: pictures in their places, black around them, the window's own drawing on top.
 * v: out, fw, fh, drawing (0: none), its bytes per row, number of pictures, number of rectangles the drawing stays out of;
 * for each picture its pixels, bytes per row, width, height, place (left, top, right, bottom), what shows of it (the same);
 * the rectangles. */
EXPORT void Java_alr_SurfaceFeed_mix(JNIEnv *env, jobject cls, jobject args, int count) {
    enum { HEAD = 7, EACH = 12, MOST = 256, WIDEST = 8192 };
    extern void *memcpy(void *, const void *, unsigned long);
    (void)cls;
    long v[MOST];
    if (count > MOST) return;
    ((void (*)(JNIEnv *, jobject, int, int, long *))(*env)[204])(env, args, 0, count, v);
    int fw = (int)v[1], fh = (int)v[2], n = (int)v[5], m = (int)v[6];
    u32 kept[WIDEST];
    if (fw > WIDEST || HEAD + n * EACH + m * 4 > count) return;
    for (int y = 0; y < fh; y++) {
        u32 *row = (u32 *)v[0] + (long)y * fw;
        int black = 1;
        for (int i = 0; i < n; i++) { const long *p = v + HEAD + i * EACH; black &= !(y >= p[9] && y < p[11] && p[8] <= 0 && p[10] >= fw); }
        if (black) for (int x = 0; x < fw; x++) row[x] = 0xff000000u;
        for (int i = 0; i < n; i++) {
            const long *p = v + HEAD + i * EACH;
            if (y < p[9] || y >= p[11]) continue;
            long sy = (y - p[5]) * p[3] / (p[7] - p[5]), w = p[6] - p[4];
            const u32 *from = (const u32 *)(p[0] + (sy < p[3] ? sy : p[3] - 1) * p[1]);
            int x0 = (int)p[8], x1 = (int)p[10];
            if (p[2] == w) { memcpy(row + x0, from + (x0 - p[4]), (unsigned long)(x1 - x0) * 4); continue; }
            u64 step = ((u64)p[2] << 32) / (u64)w, at = step * (u64)(x0 - p[4]) + step / 2;
            for (int x = x0; x < x1; x++, at += step) row[x] = from[at >> 32];
        }
        if (!v[3]) continue;
        const long *r = v + HEAD + n * EACH;
        int stays = 0;
        for (int i = 0; i < m; i++) stays |= y >= r[i * 4 + 1] && y < r[i * 4 + 3];
        if (stays) memcpy(kept, row, (unsigned long)fw * 4);
        blend_row(row, (const u32 *)(v[3] + y * v[4]), fw);
        for (int i = 0; stays && i < m; i++, r += 4)
            if (y >= r[1] && y < r[3] && r[2] > r[0]) memcpy(row + r[0], kept + r[0], (unsigned long)(r[2] - r[0]) * 4);
    }
}

/* Bytes from one row of a 32-bit RGB buffer to the next. */
EXPORT int Java_alr_SurfaceFeed_rowBytes(JNIEnv *env, jobject cls, jobject hb) {
    (void)cls;
    Desc d;
    AHardwareBuffer_describe(AHardwareBuffer_fromHardwareBuffer(env, hb), &d);
    return (int)(d.stride * 4);
}

/* Lock a 32-bit RGB buffer for reading: its memory, or null. Paired with unlock(). */
EXPORT jobject Java_alr_SurfaceFeed_lock(JNIEnv *env, jobject cls, jobject hb) {
    (void)cls;
    void *b = AHardwareBuffer_fromHardwareBuffer(env, hb), *p = 0;
    Desc d;
    AHardwareBuffer_describe(b, &d);
    if (AHardwareBuffer_lock(b, CPU_READ_OFTEN, -1, 0, &p) || !p) return 0;
    jobject (*wrap)(JNIEnv *, void *, long) = (jobject (*)(JNIEnv *, void *, long))(*env)[229];
    return wrap(env, p, (long)d.stride * 4 * d.height);
}

EXPORT void Java_alr_SurfaceFeed_unlock(JNIEnv *env, jobject cls, jobject hb) {
    (void)cls;
    AHardwareBuffer_unlock(AHardwareBuffer_fromHardwareBuffer(env, hb), 0);
}

/* Convert the top left w x h of a YUV buffer to RGBA in `out` (a direct buffer of w * h * 4 bytes). */
EXPORT int Java_alr_SurfaceFeed_yuvToRgba(JNIEnv *env, jobject cls, jobject hb, jobject out, int w, int h) {
    (void)cls;
    void *b = AHardwareBuffer_fromHardwareBuffer(env, hb);
    void *(*address)(JNIEnv *, jobject) = (void *(*)(JNIEnv *, jobject))(*env)[230];
    long (*capacity)(JNIEnv *, jobject) = (long (*)(JNIEnv *, jobject))(*env)[231];
    u32 *to = address(env, out);
    Desc d;
    AHardwareBuffer_describe(b, &d);
    if (!to || w <= 0 || h <= 0 || (u32)w > d.width || (u32)h > d.height
            || capacity(env, out) < (long)w * h * 4) return -1;
    if (!is_yuv(d.format)) return -2;
    Planes p;
    int r = AHardwareBuffer_lockPlanes(b, CPU_READ_OFTEN, -1, 0, &p);
    if (r) return r;
    if (p.planeCount < 3) { AHardwareBuffer_unlock(b, 0); return -3; }
    yuv_rows(&p, d.format, to, w, h);
    AHardwareBuffer_unlock(b, 0);
    return 0;
}

/* The same for an RGB buffer that is not 32-bit with 8 per colour: 16-bit is what OpenGL gives an app that asks for
 * no more. */
EXPORT int Java_alr_SurfaceFeed_rgbToRgba(JNIEnv *env, jobject cls, jobject hb, jobject out, int w, int h) {
    (void)cls;
    void *b = AHardwareBuffer_fromHardwareBuffer(env, hb), *p = 0;
    void *(*address)(JNIEnv *, jobject) = (void *(*)(JNIEnv *, jobject))(*env)[230];
    long (*capacity)(JNIEnv *, jobject) = (long (*)(JNIEnv *, jobject))(*env)[231];
    u32 *to = address(env, out);
    Desc d;
    AHardwareBuffer_describe(b, &d);
    if (!to || w <= 0 || h <= 0 || (u32)w > d.width || (u32)h > d.height
            || capacity(env, out) < (long)w * h * 4) return -1;
    if (d.format != RGB_565 && d.format != RGB_888 && d.format != RGBA_1010102) return -2;
    int r = AHardwareBuffer_lock(b, CPU_READ_OFTEN, -1, 0, &p);
    if (r) return r;
    rgb_rows(p, d.stride, d.format, to, w, h);
    AHardwareBuffer_unlock(b, 0);
    return 0;
}

/* The file behind a buffer the allocator made in the frame directory (alr.FrameFile), -1 without. */
static int frame_file(JNIEnv *env, jobject hb) {
    const native_handle *h = AHardwareBuffer_getNativeHandle(AHardwareBuffer_fromHardwareBuffer(env, hb));
    return h && h->numFds == 1 ? h->data[0] : -1;
}

/* struct statx: only the inode number, which has the same place on every architecture. */
static u64 file_number(int fd) {
#ifdef __x86_64__
    enum { STATX = 332 };
#else
    enum { STATX = 291 };
#endif
    u64 st[32] = {0};
    return syscall(STATX, fd, "", 0x1000 /* AT_EMPTY_PATH */, 0x100 /* STATX_INO */, st) ? 0 : st[4];
}

/* Publish a buffer as the frame: frame.rgba becomes another name of its file. The first name stays until
 * FrameFile removes it, as a file that has lost its last name cannot get a new one. */
EXPORT long Java_alr_FrameFile_link(JNIEnv *env, jobject cls, jobject hb, int w, int h) {
    (void)cls;
    static const char next[] = "/dev/alr-frames/frame.rgba.link";
    Desc d;
    AHardwareBuffer_describe(AHardwareBuffer_fromHardwareBuffer(env, hb), &d);
    int fd = frame_file(env, hb);
    if (fd < 0 || (int)d.width != w || (int)d.height != h || (int)d.stride != w || (d.format != 1 && d.format != 2)) return -1;
    u64 number = file_number(fd);
    if (!number) return -2;
    char self[40], name[64];
    snprintf(self, sizeof(self), "/proc/self/fd/%d", fd);
    snprintf(name, sizeof(name), "/dev/alr-frames/buffer-%lu", number);
    if (linkat(-100, name, -100, next, 0)) {
        if (*__errno() == 17 /* EEXIST */) { unlink(next); if (linkat(-100, name, -100, next, 0)) return -3; }
        else { /* its first time on screen; fails for memory from elsewhere */
            if (linkat(-100, self, -100, name, 0x400 /* AT_SYMLINK_FOLLOW */)) return -4;
            unlink(next);
            if (linkat(-100, name, -100, next, 0)) return -5;
        }
    }
    return rename(next, "/dev/alr-frames/frame.rgba") ? -6 : (long)number;
}

/* Whether the window still has a buffer on screen: it holds a shared lock then. */
EXPORT unsigned char Java_alr_FrameFile_locked(JNIEnv *env, jobject cls, jobject hb) {
    (void)cls;
    int fd = frame_file(env, hb);
    if (fd < 0) return 0;
    if (flock(fd, 2 | 4 /* LOCK_EX | LOCK_NB */)) return 1;
    flock(fd, 8 /* LOCK_UN */);
    return 0;
}

/* alr.Layers: natives of android.view.Surface and SurfaceControl that go there instead of to a compositor. */
typedef union { int i; float f; long j; jobject l; } jvalue;
typedef struct { const char *name, *signature; void *function; } Method;
extern int _ZNK7android7RefBase14getStrongCountEv(const void *);
static jobject layers_class;
static void *m_surface, *m_reparent, *m_set, *m_geometry, *f_native;

static void call_layers(JNIEnv *env, void *method, const jvalue *args) {
    ((void (*)(JNIEnv *, jobject, void *, const jvalue *))(*env)[143])(env, layers_class, method, args);
}
static long native_surface(JNIEnv *env, jobject surface) {
    return ((long (*)(JNIEnv *, jobject, void *))(*env)[101])(env, surface, f_native);
}

static long surface_of(JNIEnv *env, jobject cls, long control) {
    (void)cls;
    jvalue a[1] = {{.j = control}};
    jobject s = ((jobject (*)(JNIEnv *, jobject, void *, const jvalue *))(*env)[116])(env, layers_class, m_surface, a);
    if (!s || !ANativeWindow_fromSurface(env, s)) return 0; /* the reference is the caller's */
    return native_surface(env, s);
}
static long surface_from(JNIEnv *env, jobject cls, long old, long control) {
    long s = surface_of(env, cls, control);
    if (s && s == old) { /* the caller keeps the one it has */
        _ZNK7android7RefBase9decStrongEPKv((void *)s, 0);
    }
    return s;
}
static void set(JNIEnv *env, int what, long control, float a, float b, float c, float d) {
    jvalue v[6] = {{.i = what}, {.j = control}, {.f = a}, {.f = b}, {.f = c}, {.f = d}};
    call_layers(env, m_set, v);
}
static void set_position(JNIEnv *e, jobject c, long t, long s, float x, float y) { (void)c; (void)t; set(e, 0, s, x, y, 0, 0); }
static void set_scale(JNIEnv *e, jobject c, long t, long s, float x, float y) { (void)c; (void)t; set(e, 1, s, x, y, 0, 0); }
static void set_matrix(JNIEnv *e, jobject c, long t, long s, float xx, float xy, float yx, float yy) {
    (void)c; (void)t; (void)xy; (void)yx;
    set(e, 1, s, xx, yy, 0, 0);
}
static void set_flags(JNIEnv *e, jobject c, long t, long s, int flags, int mask) {
    (void)c; (void)t;
    set(e, 2, s, (float)(flags & 1), (float)(mask & 1), 0, 0);
}
static void set_layer(JNIEnv *e, jobject c, long t, long s, int z) { (void)c; (void)t; set(e, 3, s, (float)z, 0, 0, 0); }
static void set_alpha(JNIEnv *e, jobject c, long t, long s, float a) { (void)c; (void)t; set(e, 4, s, a, 0, 0, 0); }
static void set_crop(JNIEnv *e, jobject c, long t, long s, float l, float u, float r, float b) { (void)c; (void)t; set(e, 5, s, l, u, r, b); }
static void set_window_crop(JNIEnv *e, jobject c, long t, long s, int l, int u, int r, int b) {
    (void)c; (void)t;
    set(e, 5, s, (float)l, (float)u, (float)r, (float)b);
}
static void set_size(JNIEnv *e, jobject c, long s, int w, int h) { (void)c; set(e, 6, s, (float)w, (float)h, 0, 0); }
static void set_geometry(JNIEnv *e, jobject c, long t, long s, jobject from, jobject to, long turn) {
    (void)c; (void)t; (void)turn;
    jvalue v[3] = {{.j = s}, {.l = from}, {.l = to}};
    call_layers(e, m_geometry, v);
}
static void set_parent(JNIEnv *e, jobject c, long t, long s, long parent) {
    (void)c; (void)t;
    jvalue v[2] = {{.j = s}, {.j = parent}};
    call_layers(e, m_reparent, v);
}

EXPORT unsigned char Java_alr_Layers_install(JNIEnv *env, jobject cls, jobject layers, jobject surface, jobject control) {
    (void)cls;
    void *(*method)(JNIEnv *, jobject, const char *, const char *) = (void *(*)(JNIEnv *, jobject, const char *, const char *))(*env)[113];
    void *(*field)(JNIEnv *, jobject, const char *, const char *) = (void *(*)(JNIEnv *, jobject, const char *, const char *))(*env)[94];
    int (*reg)(JNIEnv *, jobject, const Method *, int) = (int (*)(JNIEnv *, jobject, const Method *, int))(*env)[215];
    static const Method of_surface[] = {
        {"nativeCreateFromSurfaceControl", "(J)J", surface_of}, {"nativeGetFromSurfaceControl", "(JJ)J", surface_from},
    }, of_control[] = {
        {"nativeReparent", "(JJJ)V", set_parent}, {"nativeSetPosition", "(JJFF)V", set_position},
        {"nativeSetScale", "(JJFF)V", set_scale}, {"nativeSetMatrix", "(JJFFFF)V", set_matrix},
        {"nativeSetFlags", "(JJII)V", set_flags}, {"nativeSetLayer", "(JJI)V", set_layer},
        {"nativeSetAlpha", "(JJF)V", set_alpha}, {"nativeSetCrop", "(JJFFFF)V", set_crop},
        {"nativeSetWindowCrop", "(JJIIII)V", set_window_crop}, {"nativeUpdateDefaultBufferSize", "(JII)V", set_size},
        {"nativeSetGeometry", "(JJLandroid/graphics/Rect;Landroid/graphics/Rect;J)V", set_geometry},
    };
    /* A missing one leaves an exception for the caller to log. */
    if (!(m_surface = method(env, layers, "surface", "(J)Landroid/view/Surface;"))
            || !(m_reparent = method(env, layers, "reparent", "(JJ)V")) || !(m_set = method(env, layers, "set", "(IJFFFF)V"))
            || !(m_geometry = method(env, layers, "geometry", "(JLandroid/graphics/Rect;Landroid/graphics/Rect;)V"))
            || !(f_native = field(env, surface, "mNativeObject", "J"))) return 0;
    layers_class = ((jobject (*)(JNIEnv *, jobject))(*env)[21])(env, layers);
    return !reg(env, control, of_control, sizeof of_control / sizeof *of_control)
            && !reg(env, surface, of_surface, sizeof of_surface / sizeof *of_surface);
}

/* How many hold the native object behind a Surface. */
EXPORT int Java_alr_Layers_references(JNIEnv *env, jobject cls, jobject surface) {
    (void)cls;
    return _ZNK7android7RefBase14getStrongCountEv((void *)native_surface(env, surface));
}

/* Whether something draws into the queue behind a Surface, through this one or a copy: a queue takes one producer. */
EXPORT unsigned char Java_alr_Layers_connected(JNIEnv *env, jobject cls, jobject surface) {
    (void)cls;
    enum { PERFORM = 152 / 8, CONNECT = 13, DISCONNECT = 14, CPU = 2 }; /* ANativeWindow, system/window.h */
    void *win = ANativeWindow_fromSurface(env, surface);
    if (!win) return 0;
    int (*perform)(void *, int, ...) = (int (*)(void *, int, ...))((void **)win)[PERFORM];
    int taken = perform(win, CONNECT, CPU);
    if (!taken) perform(win, DISCONNECT, CPU);
    ANativeWindow_release(win);
    return taken != 0;
}
