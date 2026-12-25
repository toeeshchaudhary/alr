/* Native half of alr.SurfaceFeed: frames in formats Java cannot read (a video decoder's YUV).
 *
 * Bound to static native methods of alr.SurfaceFeed. Freestanding like the other helpers: the only
 * JNI function needed is NewDirectByteBuffer, taken from the environment's table. */
typedef unsigned char u8;
typedef unsigned short u16;
typedef unsigned int u32;
typedef unsigned long u64;
typedef void *jobject;
typedef void **JNIEnv; /* pointer to the function table */

typedef struct { int left, top, right, bottom; } ARect;
typedef struct { u32 width, height, layers, format; u64 usage; u32 stride, rfu0; u64 rfu1; } Desc;
typedef struct { void *data; u32 pixelStride, rowStride; } Plane;
typedef struct { u32 planeCount; Plane planes[4]; } Planes;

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

enum { CPU_READ_OFTEN = 3, YV12 = 0x32315659, YUV_420 = 0x23, P010 = 0x36, RGB_888 = 3, RGB_565 = 4, RGBA_1010102 = 0x2b };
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

static inline u32 clamp8(int v) { return v < 0 ? 0 : v > 255 ? 255 : (u32)v; }

/* Convert the top left w x h of a YUV buffer to RGBA in `out` (a direct buffer of w * h * 4 bytes).
 * Limited range; BT.709 from 720 lines up, BT.601 below, as decoders leave it when unspecified. */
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
    if (d.format != YV12 && d.format != YUV_420 && d.format != P010) return -2;
    Planes p;
    int r = AHardwareBuffer_lockPlanes(b, CPU_READ_OFTEN, -1, 0, &p);
    if (r) return r;
    if (p.planeCount < 3) { AHardwareBuffer_unlock(b, 0); return -3; }
    int hd = h >= 720, shift = d.format == P010; /* P010: 16-bit little endian, the high byte is enough */
    int rv = hd ? 459 : 409, gu = hd ? 55 : 100, gv = hd ? 136 : 208, bu = hd ? 541 : 516;
    for (int y = 0; y < h; y++, to += w) {
        const u8 *yp = (const u8 *)p.planes[0].data + (u64)y * p.planes[0].rowStride + shift;
        const u8 *up = (const u8 *)p.planes[1].data + (u64)(y / 2) * p.planes[1].rowStride + shift;
        const u8 *vp = (const u8 *)p.planes[2].data + (u64)(y / 2) * p.planes[2].rowStride + shift;
        u32 ys = p.planes[0].pixelStride, us = p.planes[1].pixelStride, vs = p.planes[2].pixelStride;
        for (int x = 0; x < w; x++) {
            int c = 298 * (yp[x * ys] - 16) + 128, u = up[x / 2 * us] - 128, v = vp[x / 2 * vs] - 128;
            to[x] = 0xff000000u | clamp8((c + bu * u) >> 8) << 16
                    | clamp8((c - gu * u - gv * v) >> 8) << 8 | clamp8((c + rv * v) >> 8);
        }
    }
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
    for (int y = 0; y < h; y++, to += w) {
        if (d.format == RGB_565) {
            const u16 *from = (const u16 *)p + (u64)y * d.stride;
            for (int x = 0; x < w; x++) {
                u32 v = from[x], red = v >> 11, green = v >> 5 & 63, blue = v & 31;
                to[x] = 0xff000000u | (blue << 3 | blue >> 2) << 16 | (green << 2 | green >> 4) << 8 | (red << 3 | red >> 2);
            }
        } else if (d.format == RGB_888) {
            const u8 *from = (const u8 *)p + (u64)y * d.stride * 3;
            for (int x = 0; x < w; x++, from += 3) to[x] = 0xff000000u | (u32)from[2] << 16 | (u32)from[1] << 8 | from[0];
        } else {
            const u32 *from = (const u32 *)p + (u64)y * d.stride;
            for (int x = 0; x < w; x++) {
                u32 v = from[x];
                to[x] = (v >> 30) * 0x55000000u | (v >> 22 & 255) << 16 | (v >> 12 & 255) << 8 | (v >> 2 & 255);
            }
        }
    }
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
