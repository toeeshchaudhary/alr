/* GLES probe: EGL display + pbuffer + ES3 context, clear, read back a pixel. Logs via logcat tag
 * "GLPROBE". Built for the x86-64 Android sysroot and loaded by GlProbe.java (JNI_OnLoad runs it). */
#include <EGL/egl.h>
#include <GLES2/gl2.h>
#ifdef GLPROBE_NO_JNI_H
/* Cross-compiling with a freestanding toolchain: only the few JNI declarations we need. */
typedef int jint;
typedef struct JavaVM_ JavaVM;
#define JNIEXPORT __attribute__((visibility("default")))
#define JNICALL
#define JNI_VERSION_1_6 0x00010006
#else
#include <jni.h>
#endif

extern int __android_log_print(int prio, const char *tag, const char *fmt, ...);
#define LOG(...) __android_log_print(4, "GLPROBE", __VA_ARGS__)

extern unsigned long getauxval(unsigned long);

static void run(void) {
    LOG("AT_HWCAP=0x%lx AT_HWCAP2=0x%lx", getauxval(16), getauxval(26));
    EGLDisplay dpy = eglGetDisplay(EGL_DEFAULT_DISPLAY);
    LOG("eglGetDisplay = %p", dpy);
    EGLint maj = 0, min = 0;
    if (!eglInitialize(dpy, &maj, &min)) {
        LOG("eglInitialize failed: 0x%x", eglGetError());
        return;
    }
    LOG("EGL %d.%d vendor=%s version=%s", maj, min, eglQueryString(dpy, EGL_VENDOR), eglQueryString(dpy, EGL_VERSION));
    LOG("client apis: %s", eglQueryString(dpy, EGL_CLIENT_APIS));
    const EGLint cfg_attrs[] = {EGL_SURFACE_TYPE, EGL_PBUFFER_BIT, EGL_RENDERABLE_TYPE, EGL_OPENGL_ES2_BIT,
                                EGL_RED_SIZE, 8, EGL_GREEN_SIZE, 8, EGL_BLUE_SIZE, 8, EGL_ALPHA_SIZE, 8, EGL_NONE};
    EGLConfig cfg;
    EGLint n = 0;
    if (!eglChooseConfig(dpy, cfg_attrs, &cfg, 1, &n) || n < 1) {
        LOG("eglChooseConfig failed: n=%d err=0x%x", n, eglGetError());
        return;
    }
    const EGLint pb_attrs[] = {EGL_WIDTH, 64, EGL_HEIGHT, 64, EGL_NONE};
    EGLSurface surf = eglCreatePbufferSurface(dpy, cfg, pb_attrs);
    if (surf == EGL_NO_SURFACE) {
        LOG("eglCreatePbufferSurface failed: 0x%x", eglGetError());
        return;
    }
    const EGLint ctx_attrs[] = {EGL_CONTEXT_CLIENT_VERSION, 2, EGL_NONE};
    EGLContext ctx = eglCreateContext(dpy, cfg, EGL_NO_CONTEXT, ctx_attrs);
    if (ctx == EGL_NO_CONTEXT) {
        LOG("eglCreateContext failed: 0x%x", eglGetError());
        return;
    }
    if (!eglMakeCurrent(dpy, surf, surf, ctx)) {
        LOG("eglMakeCurrent failed: 0x%x", eglGetError());
        return;
    }
    LOG("GL_VENDOR=%s", glGetString(GL_VENDOR));
    LOG("GL_RENDERER=%s", glGetString(GL_RENDERER));
    LOG("GL_VERSION=%s", glGetString(GL_VERSION));
    glClearColor(1.0f, 0.5f, 0.0f, 1.0f);
    glClear(GL_COLOR_BUFFER_BIT);
    unsigned char px[4] = {0, 0, 0, 0};
    glReadPixels(10, 10, 1, 1, GL_RGBA, GL_UNSIGNED_BYTE, px);
    LOG("pixel after clear(1,0.5,0): %u %u %u %u  glError=0x%x", px[0], px[1], px[2], px[3], glGetError());
    LOG("RESULT %s", (px[0] == 255 && px[1] >= 127 && px[1] <= 128 && px[2] == 0 && px[3] == 255) ? "PASS" : "FAIL");
}

JNIEXPORT jint JNICALL JNI_OnLoad(JavaVM *vm, void *reserved) {
    (void)vm; (void)reserved;
    run();
    return JNI_VERSION_1_6;
}
