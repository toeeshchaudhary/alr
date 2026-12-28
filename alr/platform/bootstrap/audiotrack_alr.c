/* android.media.AudioTrack natives for a sysroot without audioserver, linked into libaaudio.so and
 * registered over the framework's own (JNI_OnLoad) when MiniRuntime loads that library. A track is
 * an output stream of aaudio_alr.c, so it runs in real time and plays with `--audio`.
 * Not implemented: marker/period callbacks, compressed formats, tempo without pitch change. */
#include <jni.h>
#include <pthread.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

typedef struct Stream Stream;
typedef struct Builder Builder;
extern int32_t AAudio_createStreamBuilder(Builder **);
extern int32_t AAudioStreamBuilder_openStream(Builder *, Stream **);
extern int32_t AAudioStreamBuilder_delete(Builder *);
extern void AAudioStreamBuilder_setSampleRate(Builder *, int32_t);
extern void AAudioStreamBuilder_setChannelCount(Builder *, int32_t);
extern void AAudioStreamBuilder_setFormat(Builder *, int32_t);
extern void AAudioStreamBuilder_setBufferCapacityInFrames(Builder *, int32_t);
extern void AAudioStreamBuilder_setDataCallback(Builder *, int (*)(Stream *, void *, void *, int32_t), void *);
extern int32_t AAudioStream_setBufferSizeInFrames(Stream *, int32_t);
extern int32_t AAudioStream_getBufferSizeInFrames(Stream *);
extern int32_t AAudioStream_getBufferCapacityInFrames(Stream *);
extern int32_t AAudioStream_requestStart(Stream *);
extern int32_t AAudioStream_requestPause(Stream *);
extern int32_t AAudioStream_requestStop(Stream *);
extern int32_t AAudioStream_requestFlush(Stream *);
extern int32_t AAudioStream_close(Stream *);
extern int32_t AAudioStream_write(Stream *, const void *, int32_t, int64_t);
extern int64_t AAudioStream_getFramesRead(Stream *);
extern int32_t AAudioStream_getTimestamp(Stream *, int, int64_t *, int64_t *);
extern void alr_stream_set_gain(Stream *, float, float);
extern void alr_stream_set_rate(Stream *, int32_t);

enum { ERROR = -1, BAD_VALUE = -2, INVALID_OPERATION = -3, SETUP_FAILED = -20 };
enum { STOPPED, PAUSED, PLAYING };
enum { PCM16 = 2, PCM8 = 3, PCM_FLOAT = 4, PCM24 = 21, PCM32 = 22 };

typedef struct {
    Stream *stream;
    int refs, playing, is_static, encoding, rate, playback_rate, frame_bytes /* as the app writes */;
    int64_t zero;        /* stream position at which the head position was last reset */
    float speed;
    jobject params;      /* PlaybackParams last set, global ref */
    int marker, period, session;
    uint8_t *data;       /* MODE_STATIC */
    int32_t frames, cursor, loop_start, loop_end, loops;
} Track;

static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER; /* handles, refs and static cursors */
static jfieldID handle;
static int next_session = 100;

static int sample_bytes(int encoding) {
    switch (encoding) {
    case PCM16: return 2;
    case PCM8: return 1;
    case PCM_FLOAT: case PCM32: return 4;
    case PCM24: return 3;
    default: return 0;
    }
}
static int popcount(uint32_t v) { int n = 0; for (; v; v &= v - 1) n++; return n; }

static Track *get(JNIEnv *e, jobject o) {
    pthread_mutex_lock(&lock);
    Track *t = (Track *)(intptr_t)(*e)->GetLongField(e, o, handle);
    if (t) t->refs++;
    pthread_mutex_unlock(&lock);
    return t;
}
static void put(JNIEnv *e, Track *t) {
    if (!t) return;
    pthread_mutex_lock(&lock);
    int last = --t->refs == 0;
    pthread_mutex_unlock(&lock);
    if (!last) return;
    AAudioStream_close(t->stream);
    if (t->params) (*e)->DeleteGlobalRef(e, t->params);
    free(t->data);
    free(t);
}
#define WITH(ret) Track *t = get(e, o); if (!t) return ret

/* Audio for a static track; asks the stream to stop at the end of the data. */
static int static_data(Stream *s, void *user, void *out, int32_t frames) {
    (void)s;
    Track *t = user;
    int width = t->encoding == PCM8 ? t->frame_bytes * 2 : t->frame_bytes, stop = 0;
    uint8_t *to = out;
    pthread_mutex_lock(&lock);
    while (frames > 0) {
        int looping = t->loops != 0 && t->cursor < t->loop_end;
        int32_t n = (looping ? t->loop_end : t->frames) - t->cursor;
        if (n <= 0) { stop = 1; break; }
        if (n > frames) n = frames;
        const uint8_t *from = t->data + (long)t->cursor * t->frame_bytes;
        if (t->encoding == PCM8) {
            for (long i = 0; i < (long)n * t->frame_bytes; i++) ((int16_t *)to)[i] = (int16_t)((from[i] - 128) * 256);
        } else {
            memcpy(to, from, (long)n * width);
        }
        to += (long)n * width;
        frames -= n;
        t->cursor += n;
        if (looping && t->cursor == t->loop_end) {
            t->cursor = t->loop_start;
            if (t->loops > 0) t->loops--;
        }
    }
    pthread_mutex_unlock(&lock);
    return stop;
}

static jint setup(JNIEnv *e, jobject o, jobject weak, jobject attributes, jintArray rates, jint mask, jint index_mask,
                  jint encoding, jint bytes, jint mode, jintArray sessions, jobject source, jlong native,
                  jboolean offload, jint encapsulation, jobject tuner, jstring package) {
    (void)weak; (void)attributes; (void)source; (void)encapsulation; (void)tuner; (void)package;
    int channels = popcount((uint32_t)(index_mask ? index_mask : mask)), width = sample_bytes(encoding);
    if (native || offload || !channels || !width || bytes <= 0 || !rates || !sessions) return SETUP_FAILED;
    jint rate = 0, session = 0;
    (*e)->GetIntArrayRegion(e, rates, 0, 1, &rate);
    (*e)->GetIntArrayRegion(e, sessions, 0, 1, &session);
    if ((*e)->ExceptionCheck(e)) return SETUP_FAILED;
    if (rate == 0) rate = 48000;
    Track *t = calloc(1, sizeof *t);
    if (!t) return SETUP_FAILED;
    t->refs = 1;
    t->encoding = encoding;
    t->rate = t->playback_rate = rate;
    t->speed = 1;
    t->frame_bytes = width * channels;
    t->is_static = mode == 0;
    int32_t frames = bytes / t->frame_bytes;
    Builder *b = 0;
    if (t->is_static) {
        t->frames = frames;
        t->data = malloc((size_t)frames * t->frame_bytes + 1);
        if (t->data) memset(t->data, encoding == PCM8 ? 128 : 0, (size_t)frames * t->frame_bytes);
    }
    if ((!t->is_static || t->data) && AAudio_createStreamBuilder(&b) == 0) {
        AAudioStreamBuilder_setSampleRate(b, rate);
        AAudioStreamBuilder_setChannelCount(b, channels);
        AAudioStreamBuilder_setFormat(b, encoding == PCM_FLOAT ? 2 : encoding == PCM24 ? 3 : encoding == PCM32 ? 4 : 1);
        if (t->is_static) AAudioStreamBuilder_setDataCallback(b, static_data, t);
        else AAudioStreamBuilder_setBufferCapacityInFrames(b, frames);
        AAudioStreamBuilder_openStream(b, &t->stream);
        AAudioStreamBuilder_delete(b);
    }
    if (!t->stream) {
        free(t->data);
        free(t);
        return SETUP_FAILED;
    }
    if (!t->is_static) AAudioStream_setBufferSizeInFrames(t->stream, frames);
    pthread_mutex_lock(&lock);
    t->session = session ? session : next_session++;
    session = t->session;
    pthread_mutex_unlock(&lock);
    (*e)->SetIntArrayRegion(e, rates, 0, 1, &rate);
    (*e)->SetIntArrayRegion(e, sessions, 0, 1, &session);
    (*e)->SetLongField(e, o, handle, (jlong)(intptr_t)t);
    return 0;
}

static void release(JNIEnv *e, jobject o) {
    pthread_mutex_lock(&lock);
    Track *t = (Track *)(intptr_t)(*e)->GetLongField(e, o, handle);
    if (t) (*e)->SetLongField(e, o, handle, 0);
    pthread_mutex_unlock(&lock);
    if (!t) return;
    t->playing = STOPPED; /* lets a blocked write return */
    AAudioStream_requestStop(t->stream);
    put(e, t);
}

static void start(JNIEnv *e, jobject o) {
    WITH();
    if (t->playing == STOPPED) {
        t->zero = AAudioStream_getFramesRead(t->stream);
        if (t->is_static && t->cursor >= t->frames) t->cursor = 0;
    }
    t->playing = PLAYING;
    AAudioStream_requestStart(t->stream);
    put(e, t);
}
static void stop(JNIEnv *e, jobject o) {
    WITH();
    t->playing = STOPPED;
    AAudioStream_requestStop(t->stream);
    if (t->is_static) {
        pthread_mutex_lock(&lock);
        t->cursor = 0;
        pthread_mutex_unlock(&lock);
        t->zero = AAudioStream_getFramesRead(t->stream);
    }
    put(e, t);
}
static void pause_(JNIEnv *e, jobject o) {
    WITH();
    if (t->playing == PLAYING) t->playing = PAUSED;
    AAudioStream_requestPause(t->stream);
    put(e, t);
}
static void flush(JNIEnv *e, jobject o) {
    WITH();
    if (t->playing != PLAYING && !t->is_static && AAudioStream_requestFlush(t->stream) == 0)
        t->zero = AAudioStream_getFramesRead(t->stream);
    put(e, t);
}

/* Write `bytes` from an array region or direct memory; returns bytes accepted. */
static jint write_bytes(JNIEnv *e, Track *t, jarray array, char kind, const uint8_t *mem, long offset, long bytes, int block) {
    if (bytes < 0 || offset < 0) return BAD_VALUE;
    long done = 0;
    _Alignas(8) uint8_t buf[4096];
    int16_t wide[4096];
    long chunk = (long)sizeof buf / t->frame_bytes * t->frame_bytes;
    bytes -= bytes % t->frame_bytes;
    while (done < bytes) {
        long n = bytes - done < chunk ? bytes - done : chunk;
        const uint8_t *from = mem ? mem + offset + done : buf;
        if (!mem) {
            if (kind == 'B') (*e)->GetByteArrayRegion(e, array, offset + done, n, (jbyte *)buf);
            else if (kind == 'S') (*e)->GetShortArrayRegion(e, array, (offset + done) / 2, n / 2, (jshort *)buf);
            else (*e)->GetFloatArrayRegion(e, array, (offset + done) / 4, n / 4, (jfloat *)buf);
            if ((*e)->ExceptionCheck(e)) return BAD_VALUE;
        }
        if (t->is_static) { /* fills the buffer from its start */
            long size = (long)t->frames * t->frame_bytes;
            if (done + n > size) n = size - done;
            if (n <= 0) break;
            pthread_mutex_lock(&lock);
            memcpy(t->data + done, from, n);
            pthread_mutex_unlock(&lock);
            done += n;
            continue;
        }
        if (t->encoding == PCM8) {
            for (long i = 0; i < n; i++) wide[i] = (int16_t)((from[i] - 128) * 256);
            from = (const uint8_t *)wide;
        }
        int width = t->encoding == PCM8 ? 2 * t->frame_bytes : t->frame_bytes;
        int32_t frames = n / t->frame_bytes, sent = 0;
        while (sent < frames) {
            /* Only a playing track makes room; short waits notice pause, stop and release. */
            int wait = block && t->playing == PLAYING;
            int32_t r = AAudioStream_write(t->stream, from + (long)sent * width, frames - sent, wait ? 20000000 : 0);
            if (r > 0) sent += r;
            else if (r < 0 || !wait) break;
        }
        done += (long)sent * t->frame_bytes;
        if (sent < frames) break;
    }
    return done;
}
static jint write_array(JNIEnv *e, jobject o, jarray a, jint offset, jint size, jboolean block, char kind, int width) {
    WITH(INVALID_OPERATION);
    jint r = BAD_VALUE;
    if (a && (kind == 'B' || (kind == 'S') == (t->encoding == PCM16)))
        r = write_bytes(e, t, a, kind, 0, (long)offset * width, (long)size * width, block);
    put(e, t);
    return r > 0 ? r / width : r;
}
static jint write_byte(JNIEnv *e, jobject o, jbyteArray a, jint off, jint size, jint format, jboolean block) {
    (void)format;
    return write_array(e, o, a, off, size, block, 'B', 1);
}
static jint write_short(JNIEnv *e, jobject o, jshortArray a, jint off, jint size, jint format, jboolean block) {
    (void)format;
    return write_array(e, o, a, off, size, block, 'S', 2);
}
static jint write_float(JNIEnv *e, jobject o, jfloatArray a, jint off, jint size, jint format, jboolean block) {
    (void)format;
    return write_array(e, o, a, off, size, block, 'F', 4);
}
static jint write_buffer(JNIEnv *e, jobject o, jobject buffer, jint off, jint size, jint format, jboolean block) {
    (void)format;
    const uint8_t *mem = buffer ? (*e)->GetDirectBufferAddress(e, buffer) : 0;
    if (!mem) return BAD_VALUE;
    WITH(INVALID_OPERATION);
    jint r = write_bytes(e, t, 0, 0, mem, off, size, block);
    put(e, t);
    return r;
}

static jint min_buffer(JNIEnv *e, jclass c, jint rate, jint channels, jint encoding) {
    (void)e; (void)c;
    return rate / 25 * channels * sample_bytes(encoding); /* 40 ms */
}
static jint output_rate(JNIEnv *e, jclass c, jint type) { (void)e; (void)c; (void)type; return 48000; }
static jboolean direct_supported(JNIEnv *e, jclass c, jint a, jint b, jint d, jint f, jint g, jint h, jint i) {
    (void)e; (void)c; (void)a; (void)b; (void)d; (void)f; (void)g; (void)h; (void)i;
    return 0;
}

static jint position(JNIEnv *e, jobject o) {
    WITH(0);
    jint r = (jint)(AAudioStream_getFramesRead(t->stream) - t->zero);
    put(e, t);
    return r;
}
static jint set_position(JNIEnv *e, jobject o, jint frame) {
    WITH(INVALID_OPERATION);
    jint r = !t->is_static || t->playing == PLAYING ? INVALID_OPERATION : frame < 0 || frame > t->frames ? BAD_VALUE : 0;
    if (r == 0) {
        t->cursor = frame;
        t->zero = AAudioStream_getFramesRead(t->stream) - frame;
    }
    put(e, t);
    return r;
}
static jint set_loop(JNIEnv *e, jobject o, jint from, jint to, jint count) {
    WITH(INVALID_OPERATION);
    jint r = !t->is_static || t->playing == PLAYING ? INVALID_OPERATION
           : count && (from < 0 || to > t->frames || from >= to || count < -1) ? BAD_VALUE : 0;
    if (r == 0) {
        t->loop_start = from;
        t->loop_end = to;
        t->loops = count;
    }
    put(e, t);
    return r;
}
static jint reload_static(JNIEnv *e, jobject o) {
    WITH(INVALID_OPERATION);
    jint r = t->is_static && t->playing != PLAYING ? 0 : INVALID_OPERATION;
    if (r == 0) {
        t->cursor = 0;
        t->zero = AAudioStream_getFramesRead(t->stream);
    }
    put(e, t);
    return r;
}
static jint timestamp(JNIEnv *e, jobject o, jlongArray out) {
    WITH(INVALID_OPERATION);
    int64_t v[2] = {0, 0};
    int ok = t->playing == PLAYING && AAudioStream_getTimestamp(t->stream, 1 /* MONOTONIC */, &v[0], &v[1]) == 0;
    v[0] -= t->zero;
    if (ok) (*e)->SetLongArrayRegion(e, out, 0, 2, (const jlong *)v);
    put(e, t);
    return ok ? 0 : INVALID_OPERATION;
}
static jint latency(JNIEnv *e, jobject o) {
    WITH(0);
    jint r = (jint)((int64_t)AAudioStream_getBufferSizeInFrames(t->stream) * 1000 / t->rate) + 20;
    put(e, t);
    return r;
}
static jint buffer_size(JNIEnv *e, jobject o) {
    WITH(INVALID_OPERATION);
    jint r = t->is_static ? t->frames : AAudioStream_getBufferSizeInFrames(t->stream);
    put(e, t);
    return r;
}
static jint buffer_capacity(JNIEnv *e, jobject o) {
    WITH(INVALID_OPERATION);
    jint r = t->is_static ? t->frames : AAudioStream_getBufferCapacityInFrames(t->stream);
    put(e, t);
    return r;
}
static jint set_buffer_size(JNIEnv *e, jobject o, jint frames) {
    WITH(INVALID_OPERATION);
    jint r = t->is_static ? INVALID_OPERATION : AAudioStream_setBufferSizeInFrames(t->stream, frames);
    put(e, t);
    return r;
}
static jint start_threshold(JNIEnv *e, jobject o) { return buffer_size(e, o); }
static jint set_start_threshold(JNIEnv *e, jobject o, jint frames) { (void)frames; return buffer_size(e, o); }

static void set_volume(JNIEnv *e, jobject o, jfloat left, jfloat right) {
    WITH();
    alr_stream_set_gain(t->stream, left, right);
    put(e, t);
}
static void apply_rate(Track *t) { alr_stream_set_rate(t->stream, (int32_t)((float)t->playback_rate * t->speed)); }
static jint set_playback_rate(JNIEnv *e, jobject o, jint rate) {
    if (rate <= 0) return BAD_VALUE;
    WITH(INVALID_OPERATION);
    t->playback_rate = rate;
    apply_rate(t);
    put(e, t);
    return 0;
}
static jint playback_rate(JNIEnv *e, jobject o) {
    WITH(0);
    jint r = t->playback_rate;
    put(e, t);
    return r;
}
static void set_params(JNIEnv *e, jobject o, jobject params) {
    WITH();
    jclass c = (*e)->GetObjectClass(e, params);
    jfieldID set = (*e)->GetFieldID(e, c, "mSet", "I"), speed = (*e)->GetFieldID(e, c, "mSpeed", "F");
    if (set && speed) {
        if ((*e)->GetIntField(e, params, set) & 1 /* SET_SPEED */) {
            float v = (*e)->GetFloatField(e, params, speed);
            if (v > 0.01f && v < 20) t->speed = v;
            apply_rate(t);
        }
        if (t->params) (*e)->DeleteGlobalRef(e, t->params);
        t->params = (*e)->NewGlobalRef(e, params);
    } else {
        (*e)->ExceptionClear(e);
    }
    put(e, t);
}
static jobject get_params(JNIEnv *e, jobject o) {
    WITH(0);
    jobject r = t->params ? (*e)->NewLocalRef(e, t->params) : 0;
    if (!r) {
        jclass c = (*e)->FindClass(e, "android/media/PlaybackParams");
        r = (*e)->NewObject(e, c, (*e)->GetMethodID(e, c, "<init>", "()V"));
        jmethodID defaults = (*e)->GetMethodID(e, c, "allowDefaults", "()Landroid/media/PlaybackParams;");
        jmethodID speed = (*e)->GetMethodID(e, c, "setSpeed", "(F)Landroid/media/PlaybackParams;");
        jmethodID pitch = (*e)->GetMethodID(e, c, "setPitch", "(F)Landroid/media/PlaybackParams;");
        (*e)->CallObjectMethod(e, r, defaults);
        (*e)->CallObjectMethod(e, r, speed, (jdouble)1);
        (*e)->CallObjectMethod(e, r, pitch, (jdouble)1);
    }
    put(e, t);
    return r;
}

static jint set_marker(JNIEnv *e, jobject o, jint v) { WITH(INVALID_OPERATION); t->marker = v; put(e, t); return 0; }
static jint marker(JNIEnv *e, jobject o) { WITH(0); jint r = t->marker; put(e, t); return r; }
static jint set_period(JNIEnv *e, jobject o, jint v) { WITH(INVALID_OPERATION); t->period = v; put(e, t); return 0; }
static jint period(JNIEnv *e, jobject o) { WITH(0); jint r = t->period; put(e, t); return r; }

static jint zero(JNIEnv *e, jobject o) { (void)e; (void)o; return 0; }
static jint zero_int(JNIEnv *e, jobject o, jint v) { (void)e; (void)o; (void)v; return 0; }
static jint zero_float(JNIEnv *e, jobject o, jfloat v) { (void)e; (void)o; (void)v; return 0; }
static jobject null(JNIEnv *e, jobject o) { (void)e; (void)o; return 0; }
static void nothing(JNIEnv *e, jobject o) { (void)e; (void)o; }
static void nothing_int(JNIEnv *e, jobject o, jint v) { (void)e; (void)o; (void)v; }
static void nothing_object(JNIEnv *e, jobject o, jobject v) { (void)e; (void)o; (void)v; }
static void nothing_int2(JNIEnv *e, jobject o, jint a, jint b) { (void)e; (void)o; (void)a; (void)b; }
static jboolean yes_int(JNIEnv *e, jobject o, jint v) { (void)e; (void)o; (void)v; return 1; }
static jint unsupported_array(JNIEnv *e, jobject o, jobject a) { (void)e; (void)o; (void)a; return INVALID_OPERATION; }
static jint unsupported_int(JNIEnv *e, jobject o, jint v) { (void)e; (void)o; (void)v; return INVALID_OPERATION; }
static jint unsupported_float(JNIEnv *e, jobject o, jfloat v) { (void)e; (void)o; (void)v; return INVALID_OPERATION; }
static jint unsupported_int2(JNIEnv *e, jobject o, jint a, jint b) { (void)e; (void)o; (void)a; (void)b; return INVALID_OPERATION; }
static jintArray no_devices(JNIEnv *e, jobject o) { (void)o; return (*e)->NewIntArray(e, 0); }
static jint shaper(JNIEnv *e, jobject o, jobject config, jobject op) { (void)e; (void)o; (void)config; (void)op; return 0; }
static jobject shaper_state(JNIEnv *e, jobject o, jint id) {
    (void)o; (void)id;
    jclass c = (*e)->FindClass(e, "android/media/VolumeShaper$State");
    jmethodID make = c ? (*e)->GetMethodID(e, c, "<init>", "(FF)V") : 0;
    return make ? (*e)->NewObject(e, c, make, (jdouble)1, (jdouble)1) : 0;
}

static const JNINativeMethod methods[] = {
#define M(name, sig, fn) {name, sig, (void *)fn}
    M("native_setup", "(Ljava/lang/Object;Ljava/lang/Object;[IIIIII[ILandroid/os/Parcel;JZILjava/lang/Object;Ljava/lang/String;)I", setup),
    M("native_finalize", "()V", release), M("native_release", "()V", release),
    M("native_start", "()V", start), M("native_stop", "()V", stop), M("native_pause", "()V", pause_), M("native_flush", "()V", flush),
    M("native_write_byte", "([BIIIZ)I", write_byte), M("native_write_short", "([SIIIZ)I", write_short),
    M("native_write_float", "([FIIIZ)I", write_float),
    M("native_write_native_bytes", "(Ljava/nio/ByteBuffer;IIIZ)I", write_buffer),
    M("native_get_min_buff_size", "(III)I", min_buffer), M("native_get_output_sample_rate", "(I)I", output_rate),
    M("native_is_direct_output_supported", "(IIIIIII)Z", direct_supported),
    M("native_get_position", "()I", position), M("native_set_position", "(I)I", set_position),
    M("native_set_loop", "(III)I", set_loop), M("native_reload_static", "()I", reload_static),
    M("native_get_timestamp", "([J)I", timestamp), M("native_get_latency", "()I", latency),
    M("native_get_buffer_size_frames", "()I", buffer_size), M("native_get_buffer_capacity_frames", "()I", buffer_capacity),
    M("native_set_buffer_size_frames", "(I)I", set_buffer_size),
    M("native_getStartThresholdInFrames", "()I", start_threshold), M("native_setStartThresholdInFrames", "(I)I", set_start_threshold),
    M("native_setVolume", "(FF)V", set_volume),
    M("native_set_playback_rate", "(I)I", set_playback_rate), M("native_get_playback_rate", "()I", playback_rate),
    M("native_set_playback_params", "(Landroid/media/PlaybackParams;)V", set_params),
    M("native_get_playback_params", "()Landroid/media/PlaybackParams;", get_params),
    M("native_set_marker_pos", "(I)I", set_marker), M("native_get_marker_pos", "()I", marker),
    M("native_set_pos_update_period", "(I)I", set_period), M("native_get_pos_update_period", "()I", period),
    M("native_applyVolumeShaper", "(Landroid/media/VolumeShaper$Configuration;Landroid/media/VolumeShaper$Operation;)I", shaper),
    M("native_getVolumeShaperState", "(I)Landroid/media/VolumeShaper$State;", shaper_state),
    M("native_get_flags", "()I", zero), M("native_get_underrun_count", "()I", zero), M("native_getPortId", "()I", zero),
    M("native_attachAuxEffect", "(I)I", zero_int), M("native_setAuxEffectSendLevel", "(F)I", zero_float),
    M("native_getMetrics", "()Landroid/os/PersistableBundle;", null), M("native_getRoutedDeviceIds", "()[I", no_devices),
    M("native_enableDeviceCallback", "()V", nothing), M("native_disableDeviceCallback", "()V", nothing),
    M("native_setPlayerIId", "(I)V", nothing_int), M("native_setLogSessionId", "(Ljava/lang/String;)V", nothing_object),
    M("native_set_delay_padding", "(II)V", nothing_int2), M("native_setOutputDevice", "(I)Z", yes_int),
    M("native_setPresentation", "(II)I", unsupported_int2),
    M("native_get_dual_mono_mode", "([I)I", unsupported_array), M("native_set_dual_mono_mode", "(I)I", unsupported_int),
    M("native_get_audio_description_mix_level_db", "([F)I", unsupported_array),
    M("native_set_audio_description_mix_level_db", "(F)I", unsupported_float),
};

extern void alr_register_record(JNIEnv *);

__attribute__((visibility("default"))) jint JNI_OnLoad(JavaVM *vm, void *reserved) {
    (void)reserved;
    JNIEnv *e;
    if ((*vm)->GetEnv(vm, (void **)&e, JNI_VERSION_1_6) != JNI_OK) return JNI_ERR;
    alr_register_record(e);
    jclass c = (*e)->FindClass(e, "android/media/AudioTrack");
    handle = c ? (*e)->GetFieldID(e, c, "mNativeTrackInJavaObj", "J") : 0;
    if (!handle) { /* leave the framework's natives alone */
        (*e)->ExceptionClear(e);
        return JNI_VERSION_1_6;
    }
    for (unsigned i = 0; i < sizeof methods / sizeof *methods; i++)
        if ((*e)->RegisterNatives(e, c, &methods[i], 1) != 0) (*e)->ExceptionClear(e);
    return JNI_VERSION_1_6;
}
