/* Native buffers as OpenGL textures. Android draws a TextureView, and an app a SurfaceTexture, by making an EGLImage
 * of the producer's buffer: a video decoder's, mostly. ANGLE needs a Vulkan extension for that which no desktop
 * driver has. The call fails, and HWUI aborts the app over it.
 *
 * So these three functions stand in front of libEGL's and libGLESv2's. When the driver refuses a buffer, the image is
 * one of an ordinary texture of ours, and the buffer's pixels are copied into it each time the image is bound, which
 * is what both users do for each new frame. The producer's fence is not known here: HWUI waits for it before binding,
 * and software decoders have none. */
#include "pixels.h"

typedef struct image { struct image *next; void *egl, *buffer; } image;
static struct {
    void *(*create)(void *, void *, u32, void *, const int *);
    u32 (*destroy)(void *, void *);
    int (*egl_error)(void);
    void *(*context)(void);
    void (*target)(u32, void *);
    void (*get)(u32, int *);
    const char *(*string)(u32);
    void (*gen)(int, u32 *), (*delete)(int, const u32 *), (*bind)(u32, u32), (*bind_buffer)(u32, u32), (*store)(u32, int);
    void (*parameter)(u32, u32, int);
    void (*tex)(u32, int, int, int, int, int, u32, u32, const void *);
    void (*sub)(u32, int, int, int, int, int, u32, u32, const void *);
    void *(*hardware)(void *);
    void (*acquire)(void *), (*release)(void *), (*describe)(const void *, Desc *);
    int (*lock)(void *, u64, int, const ARect *, void **), (*lock_planes)(void *, u64, int, const ARect *, Planes *);
    int (*unlock)(void *, int *);
} gl;
static image *images;
static u32 *image_pixels; /* shared by all uploads, like the list under image_mutex */
static u64 image_room;
static long image_mutex[5]; /* pthread_mutex_t */
extern int pthread_mutex_lock(void *), pthread_mutex_unlock(void *);
extern void *dlopen(const char *, int), *malloc(u64);
extern void free(void *);

enum { GL_TEXTURE_2D = 0x0DE1, GL_BINDING_2D = 0x8069, GL_RGBA = 0x1908, GL_BYTE = 0x1401, GL_ALIGNMENT = 0x0CF5,
       GL_UNPACK_BUFFER = 0x88EC, GL_UNPACK_BUFFER_BINDING = 0x88EF, GL_VERSION = 0x1F02,
       EGL_NATIVE_BUFFER = 0x3140, EGL_TEXTURE_2D = 0x30B1, EGL_NONE = 0x3038 };

static int images_ready(void) {
    static int state; /* 1 ready, -1 something is missing */
    if (state) return state > 0;
    void *e = dlopen("libEGL.so", 2), *g = dlopen("libGLESv2.so", 2), *n = dlopen("libnativewindow.so", 2);
    int ok = e && g && n;
#define FROM(lib, field, name) ok = ok && (*(void **)&gl.field = dlsym(lib, name))
    FROM(e, create, "eglCreateImageKHR"); FROM(e, destroy, "eglDestroyImageKHR"); FROM(e, egl_error, "eglGetError");
    FROM(e, context, "eglGetCurrentContext"); FROM(g, target, "glEGLImageTargetTexture2DOES");
    FROM(g, get, "glGetIntegerv"); FROM(g, string, "glGetString"); FROM(g, gen, "glGenTextures");
    FROM(g, delete, "glDeleteTextures"); FROM(g, bind, "glBindTexture"); FROM(g, bind_buffer, "glBindBuffer");
    FROM(g, store, "glPixelStorei"); FROM(g, parameter, "glTexParameteri"); FROM(g, tex, "glTexImage2D");
    FROM(g, sub, "glTexSubImage2D"); FROM(n, hardware, "ANativeWindowBuffer_getHardwareBuffer");
    FROM(n, acquire, "AHardwareBuffer_acquire"); FROM(n, release, "AHardwareBuffer_release");
    FROM(n, describe, "AHardwareBuffer_describe"); FROM(n, lock, "AHardwareBuffer_lock");
    FROM(n, lock_planes, "AHardwareBuffer_lockPlanes"); FROM(n, unlock, "AHardwareBuffer_unlock");
#undef FROM
    state = ok ? 1 : -1;
    return ok;
}

/* The buffer's pixels in image_pixels; 0 when they cannot be read. */
static int image_read(void *buffer, Desc *d) {
    gl.describe(buffer, d);
    u64 need = (u64)d->width * d->height * 4;
    if (!need) return 0;
    if (need > image_room) {
        free(image_pixels);
        image_pixels = malloc(need);
        image_room = image_pixels ? need : 0;
        if (!image_pixels) return 0;
    }
    int ok = 0;
    if (is_yuv(d->format)) {
        Planes p;
        if (gl.lock_planes(buffer, CPU_READ_OFTEN, -1, 0, &p)) return 0;
        ok = p.planeCount >= 3;
        if (ok) yuv_rows(&p, d->format, image_pixels, (int)d->width, (int)d->height);
    } else {
        void *p = 0;
        if (gl.lock(buffer, CPU_READ_OFTEN, -1, 0, &p)) return 0;
        ok = p && rgb_rows(p, d->stride, d->format, image_pixels, (int)d->width, (int)d->height);
    }
    gl.unlock(buffer, 0);
    return ok;
}

/* Copy the pixels into the texture behind `egl`, or make that image when it is null. The caller's GL state stays as
 * it was. The texture itself is only needed for the moment: the image keeps what it holds. */
static void *image_fill(void *dpy, void *egl, void *buffer) {
    static const u32 skip[] = { 0x0CF2, 0x0CF3, 0x0CF4 }; /* row length, rows, pixels: OpenGL ES 3 */
    Desc d;
    if (!image_read(buffer, &d)) return 0;
    const char *v = gl.string(GL_VERSION); /* "OpenGL ES 3.2 ..." */
    int es3 = v && v[0] == 'O' && v[10] >= '3' && v[10] <= '9', texture = 0, alignment = 4, unpack = 0, skipped[3];
    u32 mine = 0;
    gl.get(GL_BINDING_2D, &texture);
    gl.get(GL_ALIGNMENT, &alignment);
    if (es3) {
        gl.get(GL_UNPACK_BUFFER_BINDING, &unpack);
        if (unpack) gl.bind_buffer(GL_UNPACK_BUFFER, 0);
        for (int i = 0; i < 3; i++) { gl.get(skip[i], &skipped[i]); if (skipped[i]) gl.store(skip[i], 0); }
    }
    gl.store(GL_ALIGNMENT, 4);
    gl.gen(1, &mine);
    gl.bind(GL_TEXTURE_2D, mine);
    if (egl) {
        gl.target(GL_TEXTURE_2D, egl);
        gl.sub(GL_TEXTURE_2D, 0, 0, 0, (int)d.width, (int)d.height, GL_RGBA, GL_BYTE, image_pixels);
    } else {
        gl.parameter(GL_TEXTURE_2D, 0x2801 /* MIN_FILTER */, 0x2601 /* LINEAR: there is one level */);
        gl.tex(GL_TEXTURE_2D, 0, GL_RGBA, (int)d.width, (int)d.height, 0, GL_RGBA, GL_BYTE, image_pixels);
        static const int whole[] = { EGL_NONE };
        egl = gl.create(dpy, gl.context(), EGL_TEXTURE_2D, (void *)(u64)mine, whole);
    }
    gl.bind(GL_TEXTURE_2D, (u32)texture);
    gl.delete(1, &mine);
    gl.store(GL_ALIGNMENT, alignment);
    if (es3) {
        for (int i = 0; i < 3; i++) if (skipped[i]) gl.store(skip[i], skipped[i]);
        if (unpack) gl.bind_buffer(GL_UNPACK_BUFFER, (u32)unpack);
    }
    return egl;
}

void *eglCreateImageKHR(void *dpy, void *context, u32 target, void *source, const int *attributes) {
    if (!images_ready()) return 0;
    void *egl = gl.create(dpy, context, target, source, attributes);
    if (egl || target != EGL_NATIVE_BUFFER || !source || !gl.context()) return egl;
    void *buffer = gl.hardware(source);
    image *i = buffer ? malloc(sizeof *i) : 0;
    if (!i) return 0;
    pthread_mutex_lock(image_mutex);
    egl = image_fill(dpy, 0, buffer);
    if (egl) {
        gl.egl_error(); /* the driver's refusal is dealt with */
        gl.acquire(buffer);
        *i = (image){ images, egl, buffer };
        images = i;
    } else free(i);
    pthread_mutex_unlock(image_mutex);
    return egl;
}

u32 eglDestroyImageKHR(void *dpy, void *egl) {
    if (!images_ready()) return 0;
    void *buffer = 0;
    pthread_mutex_lock(image_mutex);
    for (image **at = &images; *at; at = &(*at)->next) {
        if ((*at)->egl != egl) continue;
        image *i = *at;
        *at = i->next;
        buffer = i->buffer;
        free(i);
        break;
    }
    pthread_mutex_unlock(image_mutex);
    u32 done = gl.destroy(dpy, egl);
    if (buffer) gl.release(buffer);
    return done;
}

void glEGLImageTargetTexture2DOES(u32 target, void *egl) {
    if (!images_ready()) return;
    pthread_mutex_lock(image_mutex);
    for (image *i = images; i; i = i->next) if (i->egl == egl) { image_fill(0, egl, i->buffer); break; }
    pthread_mutex_unlock(image_mutex);
    gl.target(target, egl);
}
