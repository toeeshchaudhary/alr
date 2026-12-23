/* Native half of alr.SoftBitmaps: apps ask for "hardware" bitmaps (Glide and ImageDecoder by default),
 * whose pixels live in GPU memory. Views are drawn in software here: such a bitmap cannot be drawn, and
 * without a GPU context HWUI aborts the process making one. So decoding and copying hand out ordinary
 * bitmaps instead, by standing in front of the few native methods that take the wish.
 *
 * A method's implementation is read from its ArtMethod (Android 16 layout, the only image ALR runs) and
 * used only when it really is a function in libhwui.so. Freestanding like the other helpers. */
typedef unsigned char jboolean;
typedef int jint;
typedef long jlong;
typedef void *jobject;
typedef void **JNIEnv; /* pointer to the function table */
typedef struct { const char *file; void *base; const char *name; void *addr; } DlInfo;
typedef struct { const char *name, *sig; void *fn; } NativeMethod;
extern int dladdr(const void *, DlInfo *);

#define CALL(env, index, type) ((type)(*(env))[index])
enum { FIND_CLASS = 6, EXCEPTION_CLEAR = 17, NEW_GLOBAL_REF = 21, GET_FIELD_ID = 94, GET_OBJECT_FIELD = 95,
       SET_OBJECT_FIELD = 104, GET_STATIC_METHOD_ID = 113, GET_STATIC_FIELD_ID = 144, GET_STATIC_OBJECT_FIELD = 145,
       REGISTER_NATIVES = 215 };
enum { ALLOCATOR_DEFAULT = 0, ALLOCATOR_SOFTWARE = 1, ALLOCATOR_HARDWARE = 3 }; /* ImageDecoder */
enum { CONFIG_ARGB_8888 = 5, CONFIG_HARDWARE = 7 };                              /* Bitmap.Config.nativeInt */

static void *config_field;
static jobject hardware, argb;

#define BITMAP "Landroid/graphics/Bitmap;"
#define OPTIONS "Landroid/graphics/BitmapFactory$Options;"
#define RECT "Landroid/graphics/Rect;"

static jobject (*real_image)(JNIEnv *, jobject, jlong, jobject, jboolean, jint, jint, jobject, jboolean, jint,
        jboolean, jboolean, jboolean, jlong, jboolean);
static jobject image(JNIEnv *env, jobject cls, jlong ptr, jobject decoder, jboolean post, jint w, jint h, jobject crop,
        jboolean mutable, jint allocator, jboolean unpremul, jboolean ram, jboolean mask, jlong space, jboolean extended) {
    if (allocator == ALLOCATOR_DEFAULT || allocator == ALLOCATOR_HARDWARE) allocator = ALLOCATOR_SOFTWARE;
    return real_image(env, cls, ptr, decoder, post, w, h, crop, mutable, allocator, unpremul, ram, mask, space, extended);
}

static jobject (*real_copy)(JNIEnv *, jobject, jlong, jint, jboolean);
static jobject copy(JNIEnv *env, jobject cls, jlong ptr, jint config, jboolean mutable) {
    return real_copy(env, cls, ptr, config == CONFIG_HARDWARE ? CONFIG_ARGB_8888 : config, mutable);
}

/* BitmapFactory.Options.inPreferredConfig for the length of one call. */
static int soften(JNIEnv *env, jobject options) {
    if (!options) return 0;
    jobject config = CALL(env, GET_OBJECT_FIELD, jobject (*)(JNIEnv *, jobject, void *))(env, options, config_field);
    int hard = config && CALL(env, 24 /* IsSameObject */, jboolean (*)(JNIEnv *, jobject, jobject))(env, config, hardware);
    if (config) CALL(env, 23 /* DeleteLocalRef */, void (*)(JNIEnv *, jobject))(env, config);
    if (hard) CALL(env, SET_OBJECT_FIELD, void (*)(JNIEnv *, jobject, void *, jobject))(env, options, config_field, argb);
    return hard;
}
static void restore(JNIEnv *env, jobject options, int hard) {
    if (hard) CALL(env, SET_OBJECT_FIELD, void (*)(JNIEnv *, jobject, void *, jobject))(env, options, config_field, hardware);
}

#define DECODER(name, params, args)                                        \
    static jobject (*real_##name) params;                                  \
    static jobject name params {                                           \
        int hard = soften(env, options);                                   \
        jobject bitmap = real_##name args;                                 \
        restore(env, options, hard);                                       \
        return bitmap;                                                     \
    }
DECODER(stream, (JNIEnv *env, jobject cls, jobject in, jobject tmp, jobject pad, jobject options, jlong reuse, jlong space),
        (env, cls, in, tmp, pad, options, reuse, space))
DECODER(descriptor, (JNIEnv *env, jobject cls, jobject fd, jobject pad, jobject options, jlong reuse, jlong space),
        (env, cls, fd, pad, options, reuse, space))
DECODER(asset, (JNIEnv *env, jobject cls, jlong a, jobject pad, jobject options, jlong reuse, jlong space),
        (env, cls, a, pad, options, reuse, space))
DECODER(bytes, (JNIEnv *env, jobject cls, jobject array, jint off, jint len, jobject options, jlong reuse, jlong space),
        (env, cls, array, off, len, options, reuse, space))
DECODER(region, (JNIEnv *env, jobject cls, jlong d, jint x, jint y, jint w, jint h, jobject options, jlong reuse, jlong space),
        (env, cls, d, x, y, w, h, options, reuse, space))

static int from_hwui(const void *fn) {
    DlInfo info;
    if (!fn || !dladdr(fn, &info) || !info.file) return 0;
    const char *want = "libhwui.so", *p = info.file, *base = p;
    for (; *p; p++) if (*p == '/') base = p + 1;
    while (*want && *want == *base) want++, base++;
    return !*want && !*base;
}

/* 0, or what is in the way: 1 no such method, 2 not libhwui's, 3 not registered. */
static int wrap(JNIEnv *env, const char *cls, const char *name, const char *sig, void **real, void *fn) {
    jobject c = CALL(env, FIND_CLASS, jobject (*)(JNIEnv *, const char *))(env, cls);
    void *m = c ? CALL(env, GET_STATIC_METHOD_ID, void *(*)(JNIEnv *, jobject, const char *, const char *))(env, c, name, sig) : 0;
    if (!m || ((unsigned long)m & 7)) { /* absent, or an opaque id */
        CALL(env, EXCEPTION_CLEAR, void (*)(JNIEnv *))(env);
        return 1;
    }
    void *entry = ((void **)m)[2]; /* ArtMethod::ptr_sized_fields_.data_ */
    if (!from_hwui(entry)) return 2;
    *real = entry;
    NativeMethod method = { name, sig, fn };
    if (CALL(env, REGISTER_NATIVES, jint (*)(JNIEnv *, jobject, const NativeMethod *, jint))(env, c, &method, 1)) {
        CALL(env, EXCEPTION_CLEAR, void (*)(JNIEnv *))(env);
        return 3;
    }
    return 0;
}

static jobject config(JNIEnv *env, const char *name) {
    jobject c = CALL(env, FIND_CLASS, jobject (*)(JNIEnv *, const char *))(env, "android/graphics/Bitmap$Config");
    void *f = CALL(env, GET_STATIC_FIELD_ID, void *(*)(JNIEnv *, jobject, const char *, const char *))(env, c, name,
            "Landroid/graphics/Bitmap$Config;");
    jobject v = CALL(env, GET_STATIC_OBJECT_FIELD, jobject (*)(JNIEnv *, jobject, void *))(env, c, f);
    return CALL(env, NEW_GLOBAL_REF, jobject (*)(JNIEnv *, jobject))(env, v);
}

/* 0 when every method is wrapped, else one decimal digit for each of the 7. */
__attribute__((visibility("default"))) jint Java_alr_SoftBitmaps_wrap(JNIEnv *env, jobject cls) {
    (void)cls;
    jobject o = CALL(env, FIND_CLASS, jobject (*)(JNIEnv *, const char *))(env, "android/graphics/BitmapFactory$Options");
    config_field = CALL(env, GET_FIELD_ID, void *(*)(JNIEnv *, jobject, const char *, const char *))(env, o,
            "inPreferredConfig", "Landroid/graphics/Bitmap$Config;");
    hardware = config(env, "HARDWARE");
    argb = config(env, "ARGB_8888");
    const char *factory = "android/graphics/BitmapFactory";
    int r = wrap(env, "android/graphics/ImageDecoder", "nDecodeBitmap",
                "(JLandroid/graphics/ImageDecoder;ZII" RECT "ZIZZZJZ)" BITMAP, (void **)&real_image, image);
    r = r * 10 + wrap(env, "android/graphics/Bitmap", "nativeCopy", "(JIZ)" BITMAP, (void **)&real_copy, copy);
    r = r * 10 + wrap(env, factory, "nativeDecodeStream", "(Ljava/io/InputStream;[B" RECT OPTIONS "JJ)" BITMAP,
                (void **)&real_stream, stream);
    r = r * 10 + wrap(env, factory, "nativeDecodeFileDescriptor", "(Ljava/io/FileDescriptor;" RECT OPTIONS "JJ)" BITMAP,
                (void **)&real_descriptor, descriptor);
    r = r * 10 + wrap(env, factory, "nativeDecodeAsset", "(J" RECT OPTIONS "JJ)" BITMAP, (void **)&real_asset, asset);
    r = r * 10 + wrap(env, factory, "nativeDecodeByteArray", "([BII" OPTIONS "JJ)" BITMAP, (void **)&real_bytes, bytes);
    r = r * 10 + wrap(env, "android/graphics/BitmapRegionDecoder", "nativeDecodeRegion", "(JIIII" OPTIONS "JJ)" BITMAP,
                (void **)&real_region, region);
    return r;
}

/* View.removeFrameMetricsListener throws for a listener that was not added, and in a window drawn in software adding
 * one only logs a warning: apps that measure their frames die taking the listener off again. It gets the body of
 * `blank`, an empty method with the same parameters. 0 when done. */
__attribute__((visibility("default"))) jint Java_alr_SoftBitmaps_ignoreFrameMetrics(JNIEnv *env, jobject cls, jobject blank) {
    const char *sig = "(Landroid/view/Window$OnFrameMetricsAvailableListener;)V";
    void *(*method)(JNIEnv *, jobject, const char *, const char *) = CALL(env, 33 /* GetMethodID */, void *(*)(JNIEnv *, jobject, const char *, const char *));
    jobject view = CALL(env, FIND_CLASS, jobject (*)(JNIEnv *, const char *))(env, "android/view/View");
    void **to = view ? method(env, view, "removeFrameMetricsListener", sig) : 0;
    if (!to) CALL(env, EXCEPTION_CLEAR, void (*)(JNIEnv *))(env);
    void **from = method(env, blank, "removeFrameMetricsListener", sig);
    (void)cls;
    if (!to || !from || ((unsigned long)to & 7) || ((unsigned long)from & 7) || !from[2] || !from[3]) return 1;
    to[2] = from[2]; /* ArtMethod: the code, */
    to[3] = from[3]; /* and what runs it */
    return 0;
}
