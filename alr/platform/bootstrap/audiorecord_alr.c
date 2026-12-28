/* android.media.AudioRecord natives for a sysroot without audioserver, linked into libaaudio.so like those of
 * audiotrack_alr.c. A record is an input stream of aaudio_alr.c.
 * Not implemented: marker/period callbacks, compressed formats, shared audio history. */
#include <jni.h>
#include <pthread.h>
#include <stdint.h>
#include <stdlib.h>

typedef struct Stream Stream;
typedef struct Builder Builder;
extern int32_t AAudio_createStreamBuilder(Builder **);
extern int32_t AAudioStreamBuilder_openStream(Builder *, Stream **);
extern int32_t AAudioStreamBuilder_delete(Builder *);
extern void AAudioStreamBuilder_setSampleRate(Builder *, int32_t);
extern void AAudioStreamBuilder_setChannelCount(Builder *, int32_t);
extern void AAudioStreamBuilder_setFormat(Builder *, int32_t);
extern void AAudioStreamBuilder_setDirection(Builder *, int32_t);
extern int32_t AAudioStream_requestStart(Stream *);
extern int32_t AAudioStream_requestStop(Stream *);
extern int32_t AAudioStream_close(Stream *);
extern int32_t AAudioStream_read(Stream *, void *, int32_t, int64_t);
extern int32_t AAudioStream_getTimestamp(Stream *, int, int64_t *, int64_t *);

enum { ERROR = -1, BAD_VALUE = -2, INVALID_OPERATION = -3, SETUP_FAILED = -20 };
enum { PCM16 = 2, PCM8 = 3, PCM_FLOAT = 4, PCM24 = 21, PCM32 = 22 };

typedef struct {
    Stream *stream;
    int refs, recording, encoding, rate, frame_bytes /* as the app reads */;
    int32_t frames; /* of its buffer */
    int marker, period;
} Record;

static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER; /* handles and refs */
static jfieldID handle;
static int next_session = 100000;

static int sample_bytes(int encoding) {
    switch (encoding) {
    case PCM16: return 2;
    case PCM8: return 1;
    case PCM_FLOAT: case PCM32: return 4;
    case PCM24: return 3;
    default: return 0;
    }
}

static Record *get(JNIEnv *e, jobject o) {
    pthread_mutex_lock(&lock);
    Record *r = (Record *)(intptr_t)(*e)->GetLongField(e, o, handle);
    if (r) r->refs++;
    pthread_mutex_unlock(&lock);
    return r;
}
static void put(Record *r) {
    pthread_mutex_lock(&lock);
    int last = --r->refs == 0;
    pthread_mutex_unlock(&lock);
    if (!last) return;
    AAudioStream_close(r->stream);
    free(r);
}
#define WITH(ret) Record *r = get(e, o); if (!r) return ret

static jint setup(JNIEnv *e, jobject o, jobject weak, jobject attributes, jintArray rates, jint mask, jint index_mask,
                  jint encoding, jint bytes, jintArray sessions, jobject source, jlong native, jint history, jint flags) {
    (void)weak; (void)attributes; (void)source; (void)history; (void)flags;
    int channels = 0, width = sample_bytes(encoding);
    for (uint32_t m = (uint32_t)(index_mask ? index_mask : mask) & 0x3fffffff; m; m &= m - 1) channels++;
    if (native || !channels || !width || bytes <= 0 || !rates || !sessions) return SETUP_FAILED;
    jint rate = 0, session = 0;
    (*e)->GetIntArrayRegion(e, rates, 0, 1, &rate);
    (*e)->GetIntArrayRegion(e, sessions, 0, 1, &session);
    if ((*e)->ExceptionCheck(e)) return SETUP_FAILED;
    if (rate == 0) rate = 48000;
    Record *r = calloc(1, sizeof *r);
    if (!r) return SETUP_FAILED;
    r->refs = 1;
    r->encoding = encoding;
    r->rate = rate;
    r->frame_bytes = width * channels;
    r->frames = bytes / r->frame_bytes;
    Builder *b = 0;
    if (AAudio_createStreamBuilder(&b) == 0) {
        AAudioStreamBuilder_setDirection(b, 1);
        AAudioStreamBuilder_setSampleRate(b, rate);
        AAudioStreamBuilder_setChannelCount(b, channels);
        AAudioStreamBuilder_setFormat(b, encoding == PCM_FLOAT ? 2 : encoding == PCM24 ? 3 : encoding == PCM32 ? 4 : 1);
        AAudioStreamBuilder_openStream(b, &r->stream);
        AAudioStreamBuilder_delete(b);
    }
    if (!r->stream) { /* most likely without the permission: the app sees an uninitialized AudioRecord, as on a phone */
        free(r);
        return SETUP_FAILED;
    }
    pthread_mutex_lock(&lock);
    if (!session) session = next_session++;
    pthread_mutex_unlock(&lock);
    (*e)->SetIntArrayRegion(e, rates, 0, 1, &rate);
    (*e)->SetIntArrayRegion(e, sessions, 0, 1, &session);
    (*e)->SetLongField(e, o, handle, (jlong)(intptr_t)r);
    return 0;
}

static void release(JNIEnv *e, jobject o) {
    pthread_mutex_lock(&lock);
    Record *r = (Record *)(intptr_t)(*e)->GetLongField(e, o, handle);
    if (r) (*e)->SetLongField(e, o, handle, 0);
    pthread_mutex_unlock(&lock);
    if (!r) return;
    r->recording = 0; /* lets a blocked read return */
    AAudioStream_requestStop(r->stream);
    put(r);
}
static jint start(JNIEnv *e, jobject o, jint event, jint session) {
    (void)event; (void)session;
    WITH(ERROR);
    jint result = 0;
    if (!r->recording) {
        result = AAudioStream_requestStart(r->stream) == 0 ? 0 : INVALID_OPERATION;
        r->recording = result == 0;
    }
    put(r);
    return result;
}
static void stop(JNIEnv *e, jobject o) {
    WITH();
    r->recording = 0;
    AAudioStream_requestStop(r->stream);
    put(r);
}

/* Fill an array region or direct memory; returns bytes read. */
static jint read_bytes(JNIEnv *e, Record *r, jarray array, char kind, uint8_t *mem, long offset, long bytes, int block) {
    if (bytes < 0 || offset < 0) return BAD_VALUE;
    long done = 0;
    _Alignas(8) uint8_t buf[8192];
    int narrow = r->encoding == PCM8, width = narrow ? 2 * r->frame_bytes : r->frame_bytes;
    long chunk = (long)sizeof buf / width;
    long frames = bytes / r->frame_bytes;
    while (done < frames) {
        int wait = block && r->recording;
        /* Short waits notice stop and release. */
        int32_t n = AAudioStream_read(r->stream, buf, frames - done < chunk ? frames - done : chunk, wait ? 20000000 : 0);
        if (n <= 0) {
            if (wait && n == 0) continue;
            break;
        }
        long size = (long)n * r->frame_bytes, at = offset + done * r->frame_bytes;
        if (narrow) for (long i = 0; i < size; i++) buf[i] = (uint8_t)((((int16_t *)buf)[i] >> 8) + 128);
        if (mem) __builtin_memcpy(mem + at, buf, size);
        else if (kind == 'B') (*e)->SetByteArrayRegion(e, array, at, size, (jbyte *)buf);
        else if (kind == 'S') (*e)->SetShortArrayRegion(e, array, at / 2, size / 2, (jshort *)buf);
        else (*e)->SetFloatArrayRegion(e, array, at / 4, size / 4, (jfloat *)buf);
        if ((*e)->ExceptionCheck(e)) return BAD_VALUE;
        done += n;
    }
    return done * r->frame_bytes;
}
static jint read_array(JNIEnv *e, jobject o, jarray a, jint offset, jint size, jboolean block, char kind, int width) {
    WITH(INVALID_OPERATION);
    jint n = BAD_VALUE;
    if (a && (kind == 'B' || (kind == 'S' ? r->encoding == PCM16 : r->encoding == PCM_FLOAT)))
        n = read_bytes(e, r, a, kind, 0, (long)offset * width, (long)size * width, block);
    put(r);
    return n > 0 ? n / width : n;
}
static jint read_byte(JNIEnv *e, jobject o, jbyteArray a, jint off, jint size, jboolean block) { return read_array(e, o, a, off, size, block, 'B', 1); }
static jint read_short(JNIEnv *e, jobject o, jshortArray a, jint off, jint size, jboolean block) { return read_array(e, o, a, off, size, block, 'S', 2); }
static jint read_float(JNIEnv *e, jobject o, jfloatArray a, jint off, jint size, jboolean block) { return read_array(e, o, a, off, size, block, 'F', 4); }
static jint read_buffer(JNIEnv *e, jobject o, jobject buffer, jint size, jboolean block) {
    uint8_t *mem = buffer ? (*e)->GetDirectBufferAddress(e, buffer) : 0;
    if (!mem) return BAD_VALUE;
    jlong most = (*e)->GetDirectBufferCapacity(e, buffer);
    WITH(INVALID_OPERATION);
    jint n = read_bytes(e, r, 0, 0, mem, 0, size < most ? size : most, block);
    put(r);
    return n;
}

static jint min_buffer(JNIEnv *e, jclass c, jint rate, jint channels, jint encoding) {
    (void)e; (void)c;
    int width = sample_bytes(encoding);
    if (rate < 8000 || rate > 192000 || channels < 1 || channels > 8 || !width) return BAD_VALUE;
    return rate / 25 * channels * width; /* 40 ms */
}
static jint buffer_frames(JNIEnv *e, jobject o) { WITH(INVALID_OPERATION); jint n = r->frames; put(r); return n; }
static jint timestamp(JNIEnv *e, jobject o, jobject out, jint clock) {
    WITH(INVALID_OPERATION);
    int64_t frame = 0, ns = 0;
    int ok = r->recording && AAudioStream_getTimestamp(r->stream, clock == 1 ? 7 /* BOOTTIME */ : 1 /* MONOTONIC */, &frame, &ns) == 0;
    put(r);
    jclass c = ok && out ? (*e)->GetObjectClass(e, out) : 0;
    jfieldID position = c ? (*e)->GetFieldID(e, c, "framePosition", "J") : 0, time = position ? (*e)->GetFieldID(e, c, "nanoTime", "J") : 0;
    if (!time) {
        (*e)->ExceptionClear(e);
        return INVALID_OPERATION;
    }
    (*e)->SetLongField(e, out, position, frame);
    (*e)->SetLongField(e, out, time, ns);
    return 0;
}
static jint set_marker(JNIEnv *e, jobject o, jint v) { WITH(INVALID_OPERATION); r->marker = v; put(r); return 0; }
static jint marker(JNIEnv *e, jobject o) { WITH(0); jint v = r->marker; put(r); return v; }
static jint set_period(JNIEnv *e, jobject o, jint v) { WITH(INVALID_OPERATION); r->period = v; put(r); return 0; }
static jint period(JNIEnv *e, jobject o) { WITH(0); jint v = r->period; put(r); return v; }

static jint zero(JNIEnv *e, jobject o) { (void)e; (void)o; return 0; }
static jobject null(JNIEnv *e, jobject o) { (void)e; (void)o; return 0; }
static void nothing(JNIEnv *e, jobject o) { (void)e; (void)o; }
static void nothing_object(JNIEnv *e, jobject o, jobject v) { (void)e; (void)o; (void)v; }
static jboolean yes_int(JNIEnv *e, jobject o, jint v) { (void)e; (void)o; (void)v; return 1; }
static jint zero_int(JNIEnv *e, jobject o, jint v) { (void)e; (void)o; (void)v; return 0; }
static jint zero_float(JNIEnv *e, jobject o, jfloat v) { (void)e; (void)o; (void)v; return 0; }
static jint zero_object(JNIEnv *e, jobject o, jobject v) { (void)e; (void)o; (void)v; return 0; }
static jint no_history(JNIEnv *e, jobject o, jstring p, jlong t) { (void)e; (void)o; (void)p; (void)t; return INVALID_OPERATION; }
static jintArray no_devices(JNIEnv *e, jobject o) { (void)o; return (*e)->NewIntArray(e, 0); }

static const JNINativeMethod methods[] = {
#define M(name, sig, fn) {name, sig, (void *)fn}
    M("native_setup", "(Ljava/lang/Object;Ljava/lang/Object;[IIIII[ILandroid/os/Parcel;JII)I", setup),
    M("native_finalize", "()V", release), M("native_release", "()V", release),
    M("native_start", "(II)I", start), M("native_stop", "()V", stop),
    M("native_read_in_byte_array", "([BIIZ)I", read_byte), M("native_read_in_short_array", "([SIIZ)I", read_short),
    M("native_read_in_float_array", "([FIIZ)I", read_float),
    M("native_read_in_direct_buffer", "(Ljava/lang/Object;IZ)I", read_buffer),
    M("native_get_min_buff_size", "(III)I", min_buffer), M("native_get_buffer_size_in_frames", "()I", buffer_frames),
    M("native_get_timestamp", "(Landroid/media/AudioTimestamp;I)I", timestamp),
    M("native_set_marker_pos", "(I)I", set_marker), M("native_get_marker_pos", "()I", marker),
    M("native_set_pos_update_period", "(I)I", set_period), M("native_get_pos_update_period", "()I", period),
    M("native_getMetrics", "()Landroid/os/PersistableBundle;", null), M("native_getPortId", "()I", zero),
    M("native_getRoutedDeviceIds", "()[I", no_devices), M("native_setInputDevice", "(I)Z", yes_int),
    M("native_enableDeviceCallback", "()V", nothing), M("native_disableDeviceCallback", "()V", nothing),
    M("native_get_active_microphones", "(Ljava/util/ArrayList;)I", zero_object),
    M("native_set_preferred_microphone_direction", "(I)I", zero_int),
    M("native_set_preferred_microphone_field_dimension", "(F)I", zero_float),
    M("native_setLogSessionId", "(Ljava/lang/String;)V", nothing_object),
    M("native_shareAudioHistory", "(Ljava/lang/String;J)I", no_history),
};

__attribute__((visibility("hidden"))) void alr_register_record(JNIEnv *e) {
    jclass c = (*e)->FindClass(e, "android/media/AudioRecord");
    handle = c ? (*e)->GetFieldID(e, c, "mNativeAudioRecordHandle", "J") : 0;
    if (!handle) { /* leave the framework's natives alone */
        (*e)->ExceptionClear(e);
        return;
    }
    for (unsigned i = 0; i < sizeof methods / sizeof *methods; i++)
        if ((*e)->RegisterNatives(e, c, &methods[i], 1) != 0) (*e)->ExceptionClear(e);
}
