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

enum { CPU_READ_OFTEN = 3, YV12 = 0x32315659, YUV_420 = 0x23, P010 = 0x36 };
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
