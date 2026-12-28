/* libOpenSLES.so for a sysroot without audioserver: PCM buffer queue players on top of aaudio_alr.c, which
 * converts rate and format, runs in real time and plays with `--audio` (silently without it).
 * Recorders do the same the other way round. Not implemented: players that decode a file or URI, effects, playback rate, position events. */
#include <pthread.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include "OpenSLES_Platform.h"
#undef SL_API_DEPRECATED /* an attribute only clang knows */
#define SL_API_DEPRECATED(level)
#include "OpenSLES.h"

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
extern int32_t AAudioStream_write(Stream *, const void *, int32_t, int64_t);

/* Every id the platform's library exports: an application that links one we do not serve must still load. */
#define IDS(X) X(NULL) X(OBJECT) X(ENGINE) X(PLAY) X(BUFFERQUEUE) X(ANDROIDSIMPLEBUFFERQUEUE) X(VOLUME) \
    X(ANDROIDCONFIGURATION) X(EFFECTSEND) X(OUTPUTMIX) X(3DCOMMIT) X(3DDOPPLER) X(3DGROUPING) X(3DLOCATION) \
    X(3DMACROSCOPIC) X(3DSOURCE) X(ANDROIDACOUSTICECHOCANCELLATION) X(ANDROIDAUTOMATICGAINCONTROL) \
    X(ANDROIDBUFFERQUEUESOURCE) X(ANDROIDEFFECT) X(ANDROIDEFFECTCAPABILITIES) X(ANDROIDEFFECTSEND) \
    X(ANDROIDNOISESUPPRESSION) X(AUDIODECODERCAPABILITIES) X(AUDIOENCODER) X(AUDIOENCODERCAPABILITIES) \
    X(AUDIOIODEVICECAPABILITIES) X(BASSBOOST) X(DEVICEVOLUME) X(DYNAMICINTERFACEMANAGEMENT) X(DYNAMICSOURCE) \
    X(ENGINECAPABILITIES) X(ENVIRONMENTALREVERB) X(EQUALIZER) X(LED) X(METADATAEXTRACTION) X(METADATATRAVERSAL) \
    X(MIDIMESSAGE) X(MIDIMUTESOLO) X(MIDITEMPO) X(MIDITIME) X(MUTESOLO) X(PITCH) X(PLAYBACKRATE) \
    X(PREFETCHSTATUS) X(PRESETREVERB) X(RATEPITCH) X(RECORD) X(SEEK) X(THREADSYNC) X(VIBRA) X(VIRTUALIZER) \
    X(VISUALIZATION)
#define NUMBER(name) ID_##name,
enum { IDS(NUMBER) ID_COUNT };
#define DEFINE(name) static const struct SLInterfaceID_ id_##name = {.time_low = 0xa15e0000u + ID_##name}; \
    const SLInterfaceID SL_IID_##name = &id_##name;
IDS(DEFINE)

enum Kind { ENGINE, MIX, PLAYER, RECORDER };
enum { U8, S16, S24, S32, FLOAT };
typedef struct Object Object;
typedef struct { const void *table; Object *owner; } Interface;
typedef struct { const uint8_t *bytes; uint32_t size, offset; } Block;
struct Object {
    Interface object, engine, mix, play, record, queue, volume, config, send;
    enum Kind kind;
    int realized;
    slObjectCallback object_cb;
    void *object_ctx;
    /* players and recorders: */
    pthread_mutex_t lock;
    pthread_cond_t wake;
    pthread_t thread;
    Stream *stream;
    uint32_t rate, channels, format, sample_bytes, state, events;
    Block *blocks;              /* the application's memory, its own again after the buffer callback */
    uint32_t capacity, head, count, index;
    uint64_t frames;            /* played since the last stop */
    int stopping, self_destroy, mute, stereo;
    SLmillibel level;
    SLpermille position;
    slBufferQueueCallback callback;
    void *context;
};
/* Set by the translator of ARM applications: makes a function of theirs one that this library can call. */
__attribute__((visibility("default"))) void *(*alr_sl_callable)(void *);
#define CALLABLE(f) (alr_sl_callable ? (__typeof__(f))alr_sl_callable((void *)(f)) : (f))
#define OWNER(itf) (((const Interface *)(itf))->owner)
#define LOCK(p) pthread_mutex_lock(&(p)->lock)
#define UNLOCK(p) pthread_mutex_unlock(&(p)->lock)

static void dispose(Object *p) {
    if (p->stream) AAudioStream_close(p->stream);
    if (p->kind >= PLAYER) {
        pthread_cond_destroy(&p->wake);
        pthread_mutex_destroy(&p->lock);
    }
    free(p->blocks);
    free(p);
}

static float sample(uint32_t format, const uint8_t *s) {
    switch (format) {
    case U8: return (s[0] - 128) / 128.0f;
    case S16: { int16_t v; memcpy(&v, s, 2); return v / 32768.0f; }
    case S24: return (float)(int32_t)((uint32_t)s[0] << 8 | (uint32_t)s[1] << 16 | (uint32_t)s[2] << 24) / 2147483648.0f;
    case S32: { int32_t v; memcpy(&v, s, 4); return (float)v / 2147483648.0f; }
    default: { float v; memcpy(&v, s, 4); return v; }
    }
}

/* Level in millibel to a factor, 10^(level / 2000), without libm. */
static float gain(int level) {
    double factor = 1, power = 0.99884937407; /* one millibel down */
    for (unsigned n = level < 0 ? -level : 0; n; n >>= 1, power *= power)
        if (n & 1) factor *= power;
    return (float)factor;
}

/* Take up to `room` frames from the front of the queue. Called with the lock held. */
static uint32_t take(Object *p, float *out, uint32_t room, int *finished) {
    Block *b = &p->blocks[p->head];
    uint32_t width = p->sample_bytes * p->channels, n = (b->size - b->offset) / width;
    if (n > room) n = room;
    float g[2] = {p->mute || p->level == SL_MILLIBEL_MIN ? 0 : gain(p->level)};
    g[1] = g[0];
    if (p->stereo && p->channels == 2) {
        if (p->position > 0) g[0] *= (1000 - p->position) / 1000.0f;
        else g[1] *= (1000 + p->position) / 1000.0f;
    }
    const uint8_t *s = b->bytes + b->offset;
    for (uint32_t i = 0; i < n * p->channels; i++, s += p->sample_bytes)
        out[i] = sample(p->format, s) * g[p->channels == 2 ? i & 1 : 0];
    b->offset += n * width;
    p->frames += n;
    *finished = b->size - b->offset < width;
    if (*finished) {
        p->head = (p->head + 1) % p->capacity;
        p->count--;
        p->index++;
    }
    return n;
}

static void *pump(void *arg) {
    Object *p = arg;
    uint32_t room = p->rate / 100; /* 10 ms, so pausing is prompt */
    float *out = malloc(sizeof(float) * room * p->channels);
    LOCK(p);
    while (!p->stopping) {
        if (!out || !p->count || p->state != SL_PLAYSTATE_PLAYING) {
            pthread_cond_wait(&p->wake, &p->lock);
            continue;
        }
        int finished;
        uint32_t n = take(p, out, room, &finished);
        slBufferQueueCallback cb = finished ? p->callback : 0;
        void *ctx = p->context;
        UNLOCK(p);
        /* Returns when there is room, which paces this thread to real time. */
        if (n) AAudioStream_write(p->stream, out, n, 1000000000LL);
        if (cb) cb((SLBufferQueueItf)&p->queue, ctx);
        LOCK(p);
    }
    int self = p->self_destroy;
    UNLOCK(p);
    free(out);
    if (self) dispose(p);
    return 0;
}

/* A recorder's: fills the blocks. The microphone is only on while it records. */
static void *fill(void *arg) {
    Object *p = arg;
    uint32_t room = p->rate / 100, width = p->sample_bytes * p->channels;
    uint8_t *in = malloc((size_t)room * width);
    int on = 0;
    LOCK(p);
    while (!p->stopping) {
        int wanted = p->state == SL_RECORDSTATE_RECORDING;
        if (on != wanted) {
            UNLOCK(p);
            int failed = wanted ? AAudioStream_requestStart(p->stream) : AAudioStream_requestStop(p->stream);
            LOCK(p);
            on = wanted;
            if (failed && wanted) p->state = SL_RECORDSTATE_STOPPED;
            continue;
        }
        if (!in || !on || !p->count) {
            pthread_cond_wait(&p->wake, &p->lock);
            continue;
        }
        Block *b = &p->blocks[p->head];
        uint32_t frames = (b->size - b->offset) / width, index = p->index;
        if (frames > room) frames = room;
        UNLOCK(p);
        int32_t n = frames ? AAudioStream_read(p->stream, in, frames, 50000000LL) : 0;
        LOCK(p);
        /* The queue may have been cleared meanwhile: that memory is the application's again. */
        if (n < 0 || !p->count || p->index != index || b != &p->blocks[p->head]) continue;
        for (uint32_t i = 0; p->format == U8 && i < n * p->channels; i++) in[i] = (uint8_t)((((int16_t *)in)[i] >> 8) + 128);
        memcpy((uint8_t *)b->bytes + b->offset, in, n * width);
        b->offset += n * width;
        p->frames += n;
        if (b->size - b->offset >= width) continue;
        p->head = (p->head + 1) % p->capacity;
        p->count--;
        p->index++;
        slBufferQueueCallback cb = p->callback;
        void *ctx = p->context;
        UNLOCK(p);
        if (cb) cb((SLBufferQueueItf)&p->queue, ctx);
        LOCK(p);
    }
    int self = p->self_destroy;
    UNLOCK(p);
    free(in);
    if (self) dispose(p);
    return 0;
}

/* ---- buffer queue ---- */
static SLresult enqueue(SLBufferQueueItf itf, const void *data, SLuint32 size) {
    if (!data || !size) return SL_RESULT_PARAMETER_INVALID;
    Object *p = OWNER(itf);
    SLresult r = SL_RESULT_BUFFER_INSUFFICIENT;
    LOCK(p);
    if (p->count < p->capacity) {
        p->blocks[(p->head + p->count++) % p->capacity] = (Block){data, size, 0};
        pthread_cond_signal(&p->wake);
        r = SL_RESULT_SUCCESS;
    }
    UNLOCK(p);
    return r;
}
static SLresult clear(SLBufferQueueItf itf) {
    Object *p = OWNER(itf);
    LOCK(p);
    p->count = p->index = 0;
    UNLOCK(p);
    return SL_RESULT_SUCCESS;
}
static SLresult queue_state(SLBufferQueueItf itf, SLBufferQueueState *out) {
    if (!out) return SL_RESULT_PARAMETER_INVALID;
    Object *p = OWNER(itf);
    LOCK(p);
    *out = (SLBufferQueueState){p->count, p->index};
    UNLOCK(p);
    return SL_RESULT_SUCCESS;
}
static SLresult register_cb(SLBufferQueueItf itf, slBufferQueueCallback cb, void *ctx) {
    Object *p = OWNER(itf);
    cb = CALLABLE(cb);
    LOCK(p);
    p->callback = cb;
    p->context = ctx;
    UNLOCK(p);
    return SL_RESULT_SUCCESS;
}

/* ---- play ---- */
static SLresult set_play(SLPlayItf itf, SLuint32 state) {
    if (state < SL_PLAYSTATE_STOPPED || state > SL_PLAYSTATE_PLAYING) return SL_RESULT_PARAMETER_INVALID;
    Object *p = OWNER(itf);
    LOCK(p);
    p->state = state;
    if (state == SL_PLAYSTATE_STOPPED) p->frames = 0;
    pthread_cond_signal(&p->wake);
    UNLOCK(p);
    return SL_RESULT_SUCCESS;
}
#define GET(name, itf_type, type, expr) \
    static SLresult name(itf_type itf, type *out) { \
        if (!out) return SL_RESULT_PARAMETER_INVALID; \
        Object *p = OWNER(itf); \
        LOCK(p); *out = (expr); UNLOCK(p); \
        return SL_RESULT_SUCCESS; \
    }
GET(get_play, SLPlayItf, SLuint32, p->state)
GET(get_duration, SLPlayItf, SLmillisecond, SL_TIME_UNKNOWN)
GET(get_position, SLPlayItf, SLmillisecond, (SLmillisecond)(p->frames * 1000 / p->rate))
GET(get_events, SLPlayItf, SLuint32, p->events)
static SLresult play_cb(SLPlayItf itf, slPlayCallback cb, void *ctx) {
    (void)itf; (void)cb; (void)ctx; /* a buffer queue has no end to report */
    return SL_RESULT_SUCCESS;
}
static SLresult set_events(SLPlayItf itf, SLuint32 mask) {
    OWNER(itf)->events = mask;
    return SL_RESULT_SUCCESS;
}

/* ---- record ---- */
static SLresult set_record(SLRecordItf itf, SLuint32 state) {
    if (state < SL_RECORDSTATE_STOPPED || state > SL_RECORDSTATE_RECORDING) return SL_RESULT_PARAMETER_INVALID;
    Object *p = OWNER(itf);
    LOCK(p);
    p->state = state;
    if (state == SL_RECORDSTATE_STOPPED) p->frames = 0;
    pthread_cond_signal(&p->wake);
    UNLOCK(p);
    return SL_RESULT_SUCCESS;
}
GET(get_record, SLRecordItf, SLuint32, p->state)
GET(record_position, SLRecordItf, SLmillisecond, (SLmillisecond)(p->frames * 1000 / p->rate))
GET(record_events, SLRecordItf, SLuint32, p->events)
static SLresult record_cb(SLRecordItf itf, slRecordCallback cb, void *ctx) {
    (void)itf; (void)cb; (void)ctx;
    return SL_RESULT_SUCCESS;
}
static SLresult set_record_events(SLRecordItf itf, SLuint32 mask) {
    OWNER(itf)->events = mask;
    return SL_RESULT_SUCCESS;
}

/* ---- volume ---- */
static SLresult set_level(SLVolumeItf itf, SLmillibel level) {
    if (level > 0) return SL_RESULT_PARAMETER_INVALID;
    OWNER(itf)->level = level;
    return SL_RESULT_SUCCESS;
}
static SLresult set_mute(SLVolumeItf itf, SLboolean on) {
    OWNER(itf)->mute = on != 0;
    return SL_RESULT_SUCCESS;
}
static SLresult enable_stereo(SLVolumeItf itf, SLboolean on) {
    OWNER(itf)->stereo = on != 0;
    return SL_RESULT_SUCCESS;
}
static SLresult set_stereo(SLVolumeItf itf, SLpermille position) {
    if (position < -1000 || position > 1000) return SL_RESULT_PARAMETER_INVALID;
    OWNER(itf)->position = position;
    return SL_RESULT_SUCCESS;
}
GET(get_level, SLVolumeItf, SLmillibel, p->level)
GET(get_max_level, SLVolumeItf, SLmillibel, 0)
GET(get_mute, SLVolumeItf, SLboolean, p->mute)
GET(stereo_enabled, SLVolumeItf, SLboolean, p->stereo)
GET(get_stereo, SLVolumeItf, SLpermille, p->position)

/* ---- Android configuration: stream type and performance mode mean nothing here ---- */
static SLresult set_config(const void *itf, const SLchar *key, const void *value, SLuint32 size) {
    (void)itf; (void)size;
    return key && value ? SL_RESULT_SUCCESS : SL_RESULT_PARAMETER_INVALID;
}

/* ---- object ---- */
static SLresult open_stream(Object *p) {
    Builder *b;
    if (AAudio_createStreamBuilder(&b)) return SL_RESULT_MEMORY_FAILURE;
    AAudioStreamBuilder_setSampleRate(b, p->rate);
    AAudioStreamBuilder_setChannelCount(b, p->channels);
    static const int same[] = {1, 1, 3, 4, 2};
    int recorder = p->kind == RECORDER;
    AAudioStreamBuilder_setDirection(b, recorder);
    AAudioStreamBuilder_setFormat(b, recorder ? same[p->format] : 2 /* float */);
    int32_t r = AAudioStreamBuilder_openStream(b, &p->stream);
    AAudioStreamBuilder_delete(b);
    if (r) return recorder ? SL_RESULT_PERMISSION_DENIED : SL_RESULT_CONTENT_UNSUPPORTED;
    if (!recorder) AAudioStream_requestStart(p->stream);
    return pthread_create(&p->thread, 0, recorder ? fill : pump, p) ? SL_RESULT_RESOURCE_ERROR : SL_RESULT_SUCCESS;
}
static SLresult realize(SLObjectItf itf, SLboolean async) {
    Object *p = OWNER(itf);
    if (p->realized) return SL_RESULT_PRECONDITIONS_VIOLATED;
    SLresult r = p->kind >= PLAYER ? open_stream(p) : SL_RESULT_SUCCESS;
    p->realized = r == SL_RESULT_SUCCESS;
    if (!async) return r;
    if (p->object_cb)
        p->object_cb(itf, p->object_ctx, SL_OBJECT_EVENT_ASYNC_TERMINATION, r,
                     p->realized ? SL_OBJECT_STATE_REALIZED : SL_OBJECT_STATE_UNREALIZED, 0);
    return SL_RESULT_SUCCESS;
}
static SLresult resume(SLObjectItf itf, SLboolean async) {
    (void)itf; (void)async;
    return SL_RESULT_PRECONDITIONS_VIOLATED; /* nothing is ever suspended */
}
static SLresult object_state(SLObjectItf itf, SLuint32 *out) {
    if (!out) return SL_RESULT_PARAMETER_INVALID;
    *out = OWNER(itf)->realized ? SL_OBJECT_STATE_REALIZED : SL_OBJECT_STATE_UNREALIZED;
    return SL_RESULT_SUCCESS;
}
static SLresult object_cb(SLObjectItf itf, slObjectCallback cb, void *ctx) {
    OWNER(itf)->object_cb = CALLABLE(cb);
    OWNER(itf)->object_ctx = ctx;
    return SL_RESULT_SUCCESS;
}
static const Interface *interface(const Object *p, SLInterfaceID id) {
    if (id == SL_IID_OBJECT) return &p->object;
    if (p->kind == ENGINE) return id == SL_IID_ENGINE ? &p->engine : 0;
    if (p->kind == MIX) return id == SL_IID_OUTPUTMIX ? &p->mix : 0;
    if (id == SL_IID_RECORD) return p->kind == RECORDER ? &p->record : 0;
    if (p->kind == RECORDER && id != SL_IID_BUFFERQUEUE && id != SL_IID_ANDROIDSIMPLEBUFFERQUEUE && id != SL_IID_ANDROIDCONFIGURATION) return 0;
    if (id == SL_IID_PLAY) return &p->play;
    if (id == SL_IID_BUFFERQUEUE || id == SL_IID_ANDROIDSIMPLEBUFFERQUEUE) return &p->queue;
    if (id == SL_IID_VOLUME) return &p->volume;
    if (id == SL_IID_ANDROIDCONFIGURATION) return &p->config;
    if (id == SL_IID_EFFECTSEND) return &p->send;
    return 0;
}
static SLresult get_interface(SLObjectItf itf, SLInterfaceID id, void *out) {
    if (!out || !id) return SL_RESULT_PARAMETER_INVALID;
    Object *p = OWNER(itf);
    const Interface **ret = out;
    *ret = 0;
    if (!p->realized && id != SL_IID_ANDROIDCONFIGURATION && id != SL_IID_OBJECT) return SL_RESULT_PRECONDITIONS_VIOLATED;
    *ret = interface(p, id);
    return *ret ? SL_RESULT_SUCCESS : SL_RESULT_FEATURE_UNSUPPORTED;
}
static void destroy(SLObjectItf itf) {
    Object *p = OWNER(itf);
    if (p->kind >= PLAYER && p->realized) {
        /* From inside the buffer callback, the pump frees the player when it gets back. */
        int self = pthread_equal(pthread_self(), p->thread);
        if (self) pthread_detach(p->thread);
        LOCK(p);
        p->self_destroy = self;
        p->stopping = 1;
        pthread_cond_signal(&p->wake);
        UNLOCK(p);
        if (self) return;
        pthread_join(p->thread, 0);
    }
    dispose(p);
}

/* ---- creation ---- */
static SLresult unsupported(void) { return SL_RESULT_FEATURE_UNSUPPORTED; }
static void noop(void) {}
#define NO (void *)unsupported
static Object *create(enum Kind);

static SLresult hand_out(Object *p, SLObjectItf *out, SLuint32 n, const SLInterfaceID *ids, const SLboolean *required) {
    if (!p) return SL_RESULT_MEMORY_FAILURE;
    for (SLuint32 i = 0; ids && required && i < n; i++) {
        if (required[i] && !interface(p, ids[i])) {
            dispose(p);
            return SL_RESULT_FEATURE_UNSUPPORTED;
        }
    }
    *out = (SLObjectItf)&p->object;
    return SL_RESULT_SUCCESS;
}
static SLresult create_queue(enum Kind kind, SLObjectItf *out, const SLDataSource *src,
                             SLuint32 n, const SLInterfaceID *ids, const SLboolean *required) {
    if (!out) return SL_RESULT_PARAMETER_INVALID;
    *out = 0;
    if (!src || !src->pLocator || !src->pFormat) return SL_RESULT_PARAMETER_INVALID;
    const SLDataLocator_BufferQueue *q = src->pLocator;
    const SLDataFormat_PCM *f = src->pFormat; /* the _EX format (4) appends the representation */
    if ((q->locatorType != SL_DATALOCATOR_BUFFERQUEUE && q->locatorType != 0x800007bd /* Android's simple one */)
        || (f->formatType != SL_DATAFORMAT_PCM && f->formatType != 4)) return SL_RESULT_CONTENT_UNSUPPORTED;
    uint32_t representation = f->formatType == 4 ? *(const SLuint32 *)(f + 1) : f->bitsPerSample == 8 ? 2 : 1;
    int format = representation == 3 ? (f->containerSize == 32 ? FLOAT : -1)
        : f->containerSize == 8 && representation == 2 ? U8 : f->containerSize == 16 ? S16
        : f->containerSize == 24 ? S24 : f->containerSize == 32 ? S32 : -1;
    uint32_t rate = f->samplesPerSec / 1000; /* it is in mHz */
    if (format < 0 || f->endianness != SL_BYTEORDER_LITTLEENDIAN || rate < 8000 || rate > 192000
        || !f->numChannels || f->numChannels > 8) return SL_RESULT_CONTENT_UNSUPPORTED;
    if (!q->numBuffers) return SL_RESULT_PARAMETER_INVALID;
    Object *p = create(kind);
    if (!p) return SL_RESULT_MEMORY_FAILURE;
    p->rate = rate;
    p->channels = f->numChannels;
    p->format = format;
    p->sample_bytes = f->containerSize / 8;
    p->state = SL_PLAYSTATE_STOPPED; /* the same number for a recorder */
    p->capacity = q->numBuffers;
    p->blocks = calloc(p->capacity, sizeof(Block));
    if (!p->blocks) {
        dispose(p);
        return SL_RESULT_MEMORY_FAILURE;
    }
    return hand_out(p, out, n, ids, required);
}
static SLresult create_player(SLEngineItf e, SLObjectItf *out, SLDataSource *src, SLDataSink *sink,
                              SLuint32 n, const SLInterfaceID *ids, const SLboolean *required) {
    (void)e; (void)sink;
    return create_queue(PLAYER, out, src, n, ids, required);
}
static SLresult create_recorder(SLEngineItf e, SLObjectItf *out, SLDataSource *src, SLDataSink *sink,
                                SLuint32 n, const SLInterfaceID *ids, const SLboolean *required) {
    (void)e; (void)src;
    return create_queue(RECORDER, out, (const SLDataSource *)sink, n, ids, required); /* the same two pointers */
}
static SLresult create_mix(SLEngineItf e, SLObjectItf *out, SLuint32 n, const SLInterfaceID *ids, const SLboolean *required) {
    (void)e;
    return out ? hand_out(create(MIX), out, n, ids, required) : SL_RESULT_PARAMETER_INVALID;
}

/* Slots without an implementation fail instead of being null. */
static Object *create(enum Kind kind) {
    static const struct SLObjectItf_ object = {
        realize, resume, object_state, get_interface, object_cb, (void *)noop, destroy, NO, NO, NO};
    static const struct SLEngineItf_ engine = {
        NO, NO, create_player, create_recorder, NO, NO, NO, create_mix, NO, NO, NO, NO, NO, NO, NO};
    static const void *const mix[] = {NO, NO, NO};
    static const struct SLPlayItf_ play = {
        set_play, get_play, get_duration, get_position, play_cb, set_events, get_events, NO, NO, NO, NO, NO};
    static const struct SLRecordItf_ record = {
        set_record, get_record, NO, record_position, record_cb, set_record_events, record_events, NO, NO, NO, NO, NO};
    static const struct SLBufferQueueItf_ queue = {enqueue, clear, queue_state, register_cb};
    static const struct SLVolumeItf_ volume = {
        set_level, get_level, get_max_level, set_mute, get_mute, enable_stereo, stereo_enabled, set_stereo, get_stereo};
    static const void *const config[] = {(void *)set_config, NO, NO, NO};
    static const void *const send[] = {NO, NO, NO, NO, NO, NO};
    Object *p = calloc(1, sizeof *p);
    if (!p) return 0;
    p->kind = kind;
    p->object = (Interface){&object, p};
    p->engine = (Interface){&engine, p};
    p->mix = (Interface){mix, p};
    p->play = (Interface){&play, p};
    p->record = (Interface){&record, p};
    p->queue = (Interface){&queue, p};
    p->volume = (Interface){&volume, p};
    p->config = (Interface){config, p};
    p->send = (Interface){send, p};
    if (kind >= PLAYER) {
        pthread_mutex_init(&p->lock, 0);
        pthread_cond_init(&p->wake, 0);
    }
    return p;
}

SLresult slCreateEngine(SLObjectItf *out, SLuint32 count, const SLEngineOption *options,
                        SLuint32 n, const SLInterfaceID *ids, const SLboolean *required) {
    (void)count; (void)options;
    return out ? hand_out(create(ENGINE), out, n, ids, required) : SL_RESULT_PARAMETER_INVALID;
}
SLresult slQueryNumSupportedEngineInterfaces(SLuint32 *out) {
    if (!out) return SL_RESULT_PARAMETER_INVALID;
    *out = 1;
    return SL_RESULT_SUCCESS;
}
SLresult slQuerySupportedEngineInterfaces(SLuint32 index, SLInterfaceID *out) {
    if (!out || index) return SL_RESULT_PARAMETER_INVALID;
    *out = SL_IID_ENGINE;
    return SL_RESULT_SUCCESS;
}
