// Optional Android OpenSL ES output backend. One PCM buffer queue per player.
// Bionic symbols are linked directly by the freestanding bootstrap compiler.
#include "OpenSLES.h"

typedef unsigned long word;
extern void *calloc(word, word);
extern void free(void *);
extern void *memcpy(void *, const void *, word);
extern int socket(int, int, int);
extern int connect(int, const void *, unsigned);
extern int bind(int, const void *, unsigned);
extern long send(int, const void *, word, int);
extern int close(int);
extern int *__errno(void);
extern int usleep(unsigned);
extern int pthread_create(word *, const void *, void *(*)(void *), void *);
extern int pthread_join(word, void **);
extern word pthread_self(void);
extern int pthread_detach(word);
typedef struct { unsigned long storage[5]; } Mutex;
extern int pthread_mutex_lock(Mutex *);
extern int pthread_mutex_unlock(Mutex *);

#define IID(name, id) static const struct SLInterfaceID_ name##_id = {id}; \
    const SLInterfaceID SL_IID_##name = &name##_id
IID(ENGINE, 1);
IID(PLAY, 2);
IID(BUFFERQUEUE, 3);
IID(ANDROIDSIMPLEBUFFERQUEUE, 4);
IID(ANDROIDCONFIGURATION, 5);
IID(RECORD, 6);
IID(VOLUME, 7);
IID(OUTPUTMIX, 8);
IID(OBJECT, 9);

enum Kind { ENGINE, MIX, PLAYER };
typedef struct Object Object;
typedef struct { const void *table; Object *owner; } Interface;
typedef struct { void *bytes; unsigned size, offset; } Block;
struct Object {
    Interface object, engine, play, queue;
    enum Kind kind;
    unsigned realized, state, capacity, head, count, index;
    unsigned stopping, self_destroy;
    Mutex mutex;
    word thread;
    int fd;
    Block blocks[32];
    slBufferQueueCallback callback;
    void *context;
};
#define OWNER(itf) (((const Interface *)(itf))->owner)
#define LOCK(p) pthread_mutex_lock(&(p)->mutex)
#define UNLOCK(p) pthread_mutex_unlock(&(p)->mutex)

static void clear_locked(Object *p) {
    while (p->count) {
        free(p->blocks[p->head].bytes);
        p->head = (p->head + 1) % p->capacity;
        --p->count;
    }
    p->index = 0;
}

static void dispose(Object *p) {
    clear_locked(p);
    if (p->fd >= 0) close(p->fd);
    free(p);
}

static void *pump(void *arg) {
    Object *p = arg;
    for (;;) {
        LOCK(p);
        if (p->stopping) {
            int self = p->self_destroy;
            UNLOCK(p);
            if (self) dispose(p);
            return 0;
        }
        if (!p->count || p->state != SL_PLAYSTATE_PLAYING) {
            UNLOCK(p);
            usleep(2000);
            continue;
        }
        Block *b = &p->blocks[p->head];
        if (b->offset < b->size) {
            // Pace at most 10 ms at a time, rechecking play state and queue
            // ownership after every sleep. Clear may free the block meanwhile.
            unsigned chunk = b->size - b->offset;
            if (chunk > 1920) chunk = 1920;
            long sent = send(p->fd, (char *)b->bytes + b->offset, chunk, 0x40);
            if (sent != chunk) {
                int err = *__errno();
                if (err != 11 /* EAGAIN */ && err != 4 /* EINTR */)
                    p->state = SL_PLAYSTATE_STOPPED;
                UNLOCK(p);
                usleep(2000);
                continue;
            }
            b->offset += chunk;
            UNLOCK(p);
            usleep((word)chunk * 1000000 / 192000);
            continue;
        }
        free(b->bytes);
        p->head = (p->head + 1) % p->capacity;
        p->count--;
        p->index++;
        slBufferQueueCallback cb = p->callback;
        void *ctx = p->context;
        UNLOCK(p);
        if (cb) cb((SLBufferQueueItf)&p->queue, ctx);
    }
}

static SLresult enqueue(SLBufferQueueItf itf, const void *data, SLuint32 size) {
    if (!data || !size || size % 4 || size > 65536) return SL_RESULT_PARAMETER_INVALID;
    Object *p = OWNER(itf);
    LOCK(p);
    if (p->count == p->capacity) { UNLOCK(p); return SL_RESULT_BUFFER_INSUFFICIENT; }
    void *copy = calloc(1, size);
    if (!copy) { UNLOCK(p); return SL_RESULT_MEMORY_FAILURE; }
    memcpy(copy, data, size);
    p->blocks[(p->head + p->count) % p->capacity] = (Block){copy, size, 0};
    p->count++;
    UNLOCK(p);
    return SL_RESULT_SUCCESS;
}

static SLresult clear(SLBufferQueueItf itf) {
    Object *p = OWNER(itf);
    LOCK(p); clear_locked(p); UNLOCK(p);
    return SL_RESULT_SUCCESS;
}
static SLresult queue_state(SLBufferQueueItf itf, SLBufferQueueState *out) {
    if (!out) return SL_RESULT_PARAMETER_INVALID;
    Object *p = OWNER(itf);
    LOCK(p); *out = (SLBufferQueueState){p->count, p->index}; UNLOCK(p);
    return SL_RESULT_SUCCESS;
}
static SLresult register_cb(SLBufferQueueItf itf, slBufferQueueCallback cb, void *ctx) {
    Object *p = OWNER(itf);
    LOCK(p); p->callback = cb; p->context = ctx; UNLOCK(p);
    return SL_RESULT_SUCCESS;
}
static SLresult set_play(SLPlayItf itf, SLuint32 state) {
    if (state < 1 || state > 3) return SL_RESULT_PARAMETER_INVALID;
    Object *p = OWNER(itf);
    LOCK(p); p->state = state; UNLOCK(p);
    return SL_RESULT_SUCCESS;
}
static SLresult get_play(SLPlayItf itf, SLuint32 *out) {
    if (!out) return SL_RESULT_PARAMETER_INVALID;
    Object *p = OWNER(itf);
    LOCK(p); *out = p->state; UNLOCK(p);
    return SL_RESULT_SUCCESS;
}

static SLresult realize(SLObjectItf itf, SLboolean async) {
    if (async) return SL_RESULT_FEATURE_UNSUPPORTED;
    OWNER(itf)->realized = 1;
    return SL_RESULT_SUCCESS;
}
static SLresult object_state(SLObjectItf itf, SLuint32 *out) {
    if (!out) return SL_RESULT_PARAMETER_INVALID;
    *out = OWNER(itf)->realized ? SL_OBJECT_STATE_REALIZED : SL_OBJECT_STATE_UNREALIZED;
    return SL_RESULT_SUCCESS;
}
static SLresult get_interface(SLObjectItf itf, SLInterfaceID id, void *out) {
    if (!out || !id) return SL_RESULT_PARAMETER_INVALID;
    Object *p = OWNER(itf);
    void **ret = out;
    *ret = 0;
    if (!p->realized) return SL_RESULT_PRECONDITIONS_VIOLATED;
    if (id == SL_IID_ENGINE && p->kind == ENGINE) *ret = &p->engine;
    if (id == SL_IID_PLAY && p->kind == PLAYER) *ret = &p->play;
    if ((id == SL_IID_BUFFERQUEUE || id == SL_IID_ANDROIDSIMPLEBUFFERQUEUE)
            && p->kind == PLAYER) *ret = &p->queue;
    return *ret ? SL_RESULT_SUCCESS : SL_RESULT_FEATURE_UNSUPPORTED;
}
static void destroy(SLObjectItf itf) {
    Object *p = OWNER(itf);
    if (p->kind == PLAYER) {
        int self = pthread_self() == p->thread;
        LOCK(p); p->self_destroy = self; p->stopping = 1; UNLOCK(p);
        if (self) { pthread_detach(pthread_self()); return; }
        pthread_join(p->thread, 0);
    }
    dispose(p);
}

static SLresult create(SLObjectItf *, enum Kind, unsigned);
static SLresult player(SLEngineItf e, SLObjectItf *out, SLDataSource *src,
                       SLDataSink *sink, SLuint32 n, const SLInterfaceID *ids,
                       const SLboolean *required) {
    if (!src || !src->pLocator || !src->pFormat) return SL_RESULT_PARAMETER_INVALID;
    SLDataFormat_PCM *fmt = src->pFormat;
    SLDataLocator_BufferQueue *q = src->pLocator;
    if ((q->locatorType != SL_DATALOCATOR_BUFFERQUEUE && q->locatorType != 0x800007bd)
        || !q->numBuffers || q->numBuffers > 32 || fmt->formatType != SL_DATAFORMAT_PCM
        || fmt->samplesPerSec != SL_SAMPLINGRATE_48 || fmt->numChannels != 2
        || fmt->bitsPerSample != 16 || fmt->containerSize != 16
        || fmt->endianness != SL_BYTEORDER_LITTLEENDIAN) return SL_RESULT_CONTENT_UNSUPPORTED;
    for (unsigned i = 0; i < n; i++)
        if (required && required[i] && ids[i] != SL_IID_PLAY && ids[i] != SL_IID_BUFFERQUEUE
            && ids[i] != SL_IID_ANDROIDSIMPLEBUFFERQUEUE) return SL_RESULT_FEATURE_UNSUPPORTED;
    return create(out, PLAYER, q->numBuffers);
}
static SLresult mix(SLEngineItf e, SLObjectItf *out, SLuint32 n,
                    const SLInterfaceID *ids, const SLboolean *required) {
    return create(out, MIX, 0);
}
static SLresult unsupported(void) { return SL_RESULT_FEATURE_UNSUPPORTED; }
static void noop(void) {}
// Fill unsupported slots so optional API calls fail without a null branch.
static SLresult create(SLObjectItf *out, enum Kind kind, unsigned capacity) {
    if (!out) return SL_RESULT_PARAMETER_INVALID;
    *out = 0;
    static const struct SLObjectItf_ obj = {
        .Realize=realize, .Resume=realize, .GetState=object_state,
        .GetInterface=get_interface, .Destroy=destroy, .AbortAsyncOperation=(void *)noop,
        .RegisterCallback=(void *)unsupported, .SetPriority=(void *)unsupported,
        .GetPriority=(void *)unsupported, .SetLossOfControlInterfaces=(void *)unsupported,
    };
    static const struct SLBufferQueueItf_ queue = {enqueue, clear, queue_state, register_cb};
    static const struct SLPlayItf_ play = {
        set_play, get_play, (void *)unsupported, (void *)unsupported, (void *)unsupported,
        (void *)unsupported, (void *)unsupported, (void *)unsupported, (void *)unsupported,
        (void *)unsupported, (void *)unsupported, (void *)unsupported,
    };
    static const struct SLEngineItf_ engine = {
        (void *)unsupported, (void *)unsupported, player, (void *)unsupported,
        (void *)unsupported, (void *)unsupported, (void *)unsupported, mix,
        (void *)unsupported, (void *)unsupported, (void *)unsupported, (void *)unsupported,
        (void *)unsupported, (void *)unsupported, (void *)unsupported,
    };
    Object *p = calloc(1, sizeof(*p));
    if (!p) return SL_RESULT_MEMORY_FAILURE;
    p->object = (Interface){&obj, p};
    p->engine = (Interface){&engine, p};
    p->queue = (Interface){&queue, p};
    p->play = (Interface){&play, p};
    p->kind = kind;
    p->capacity = capacity;
    p->state = SL_PLAYSTATE_STOPPED;
    p->fd = -1;
    if (kind == PLAYER) {
        struct { unsigned short family; char path[108]; } addr = {1, "/dev/socket/alr-audio"};
        p->fd = socket(1, 2 | 0x80000, 0);
        if (p->fd >= 0) bind(p->fd, &addr, 2); // family only: tells the mixer this stream from others
        if (p->fd < 0 || connect(p->fd, &addr, sizeof(addr)) ||
            pthread_create(&p->thread, 0, pump, p)) {
            dispose(p);
            return SL_RESULT_RESOURCE_ERROR;
        }
    }
    *out = (SLObjectItf)&p->object;
    return SL_RESULT_SUCCESS;
}

SLresult slCreateEngine(SLObjectItf *out, SLuint32 opts, const SLEngineOption *options,
                        SLuint32 n, const SLInterfaceID *ids, const SLboolean *required) {
    return create(out, ENGINE, 0);
}
