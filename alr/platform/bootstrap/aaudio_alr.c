/* libaaudio.so for a sysroot without audioserver. Output streams run in real time against
 * CLOCK_MONOTONIC: data callbacks and blocking writes are paced as by hardware. Samples go to the
 * launcher's PCM socket (48 kHz stereo s16, `alr ... --audio`), or nowhere when it is absent.
 * Input streams read the launcher's microphone socket (manager/src/microphone.rs), which gives mono s16 at the
 * stream's own rate. Without the user's permission opening one reports AAUDIO_ERROR_UNAVAILABLE.
 * Built against Bionic without NDK headers; declarations follow AAudio.h. */
#include <errno.h>
#include <poll.h>
#include <pthread.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#define API __attribute__((visibility("default")))

extern int socket(int, int, int);
extern int connect(int, const void *, unsigned);
extern int bind(int, const void *, unsigned);
extern long send(int, const void *, unsigned long, int);
extern long recv(int, void *, unsigned long, int);
extern int ioctl(int, int, ...);
extern int close(int);

typedef int32_t result_t;
enum { OK = 0, E_DISCONNECTED = -899, E_ARG = -898, E_INTERNAL = -896, E_STATE = -895, E_UNIMPL = -890,
       E_UNAVAILABLE = -889, E_NO_MEMORY = -887, E_NULL = -886, E_TIMEOUT = -885, E_FORMAT = -883,
       E_RANGE = -882, E_RATE = -880 };
enum { S_OPEN = 2, S_STARTING = 3, S_STARTED = 4, S_PAUSED = 6, S_FLUSHED = 8, S_STOPPED = 10,
       S_CLOSING = 11, S_CLOSED = 12 };
enum { F_I16 = 1, F_FLOAT = 2, F_I24 = 3, F_I32 = 4 };
enum { BURST_PER_SECOND = 100, OUT_RATE = 48000 };

typedef struct Stream Stream;
typedef int (*data_cb)(Stream *, void *, void *, int32_t);
typedef void (*error_cb)(Stream *, void *, result_t);

typedef struct {
    int32_t device, rate, channels, format, sharing, direction, capacity, perf, usage, content, preset,
        session, capture_policy, frames_per_cb, spatial_behavior;
    uint32_t mask;
    int spatialized, private_sensitive;
    data_cb data;
    void *data_user;
    error_cb error;
    void *error_user;
} Config;
typedef Config Builder;

struct Stream {
    Config c;
    pthread_mutex_t lock;
    pthread_cond_t changed; /* state changed */
    pthread_t thread;
    int has_thread, running, state, fd, burst, frame_bytes;
    int32_t buffer_size;
    int64_t base_ns;     /* time at which frame `base_frame` plays */
    int64_t base_frame;
    int64_t written;     /* frames accepted */
    int64_t frozen_read; /* frames played, while not started */
    double resample_pos;
    float last[2], gain[2];
    /* input; `written` counts the frames the app has read: */
    int64_t heard_ns;    /* when sound last came, or up to when silence was given */
    int silent;
};

static int64_t now_ns(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1000000000LL + t.tv_nsec;
}

static void sleep_until(int64_t ns) {
    struct timespec t = {ns / 1000000000LL, ns % 1000000000LL};
    while (clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME, &t, 0) == EINTR) {}
}

/* Frames played so far. Called with the lock held. */
static int64_t frames_read(Stream *s) {
    if (s->c.direction) return s->written;
    if (s->state != S_STARTED) return s->frozen_read;
    int64_t dt = now_ns() - s->base_ns;
    int64_t n = s->base_frame + (dt > 0 ? (int64_t)((double)dt * s->c.rate / 1e9) : 0);
    return n < s->written ? n : s->written;
}

static float sample(const Stream *s, const uint8_t *p) {
    switch (s->c.format) {
    case F_I16: { int16_t v; memcpy(&v, p, 2); return v / 32768.0f; }
    case F_I24: return (float)((int32_t)((uint32_t)p[0] << 8 | (uint32_t)p[1] << 16 | (uint32_t)p[2] << 24) / 2147483648.0);
    case F_I32: { int32_t v; memcpy(&v, p, 4); return (float)(v / 2147483648.0); }
    default: { float v; memcpy(&v, p, 4); return v; }
    }
}

/* Convert to 48 kHz stereo s16 (linear interpolation) and send. Never blocks: a full socket drops. */
static void emit(Stream *s, const void *data, int32_t frames) {
    if (s->fd < 0) return;
    int16_t out[2 * 1024];
    int n = 0, bytes = s->frame_bytes / s->c.channels;
    double step = (double)s->c.rate / OUT_RATE;
    for (int32_t i = 0; i < frames; i++) {
        const uint8_t *f = (const uint8_t *)data + (long)i * s->frame_bytes;
        float cur[2];
        cur[0] = sample(s, f);
        cur[1] = s->c.channels > 1 ? sample(s, f + bytes) : cur[0];
        while (s->resample_pos < 1.0) {
            for (int c = 0; c < 2; c++) {
                float v = s->gain[c] * (s->last[c] + (cur[c] - s->last[c]) * (float)s->resample_pos);
                v = v > 1 ? 1 : v < -1 ? -1 : v;
                out[2 * n + c] = (int16_t)(v * 32767.0f);
            }
            if (++n == 1024) {
                send(s->fd, out, sizeof out, 0x4040 /* MSG_DONTWAIT | MSG_NOSIGNAL */);
                n = 0;
            }
            s->resample_pos += step;
        }
        s->resample_pos -= 1.0;
        s->last[0] = cur[0];
        s->last[1] = cur[1];
    }
    if (n) send(s->fd, out, 4UL * n, 0x4040);
}

static void set_state(Stream *s, int state) {
    s->state = state;
    pthread_cond_broadcast(&s->changed);
}

/* ---- input ---- */
/* Ask for the microphone. The connection when we may have it, or -1. */
static int microphone(const char *request, int length) {
    struct { unsigned short family; char path[108]; } addr = {1, "/dev/socket/alr-microphone"};
    int fd = socket(1, 1 | 0x80000, 0); /* AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC */
    if (fd < 0) return -1;
    char yes = 0;
    if (connect(fd, &addr, sizeof addr) == 0 && send(fd, request, length, 0x4000 /* MSG_NOSIGNAL */) == length) {
        struct pollfd p = {fd, POLLIN, 0};
        if (poll(&p, 1, 3000) > 0 && recv(fd, &yes, 1, 0) == 1 && yes == 'y') return fd;
    }
    close(fd);
    return -1;
}

static int record(int32_t rate) {
    char text[16] = "r ", digits[12];
    int n = 2, d = 0;
    for (; rate; rate /= 10) digits[d++] = (char)('0' + rate % 10);
    while (d) text[n++] = digits[--d];
    text[n++] = '\n';
    return microphone(text, n);
}

/* Frames that wait to be read. Called with the lock held. */
static int64_t waiting(Stream *s) {
    int bytes = 0;
    return s->fd >= 0 && ioctl(s->fd, 0x541b /* FIONREAD */, &bytes) == 0 ? bytes / 2 : 0;
}

/* Up to `frames` of what has come, in the stream's format. Called with the lock held. */
static int32_t take(Stream *s, uint8_t *out, int32_t frames) {
    int16_t in[1024];
    if (frames > 1024) frames = 1024;
    long n = 0;
    if (s->fd >= 0) {
        int64_t have = waiting(s); /* never half a sample */
        if (have > frames) have = frames;
        n = have ? recv(s->fd, in, 2UL * have, 0x40 /* MSG_DONTWAIT */) : 0;
        struct pollfd p = {s->fd, POLLIN, 0};
        if (!have && poll(&p, 1, 0) > 0 && (p.revents & (POLLHUP | POLLERR)) && !waiting(s)) { /* permission taken back, or no recorder */
            close(s->fd);
            s->fd = -1;
        }
    }
    int64_t now = now_ns();
    if (n > 0) {
        n /= 2;
        s->heard_ns = now;
        s->silent = 0;
    } else {
        /* No microphone gives silence, not an application that waits forever. */
        if (!s->silent) {
            if (now - s->heard_ns < 500000000LL) return 0;
            s->silent = 1;
        }
        n = (long)((double)(now - s->heard_ns) * s->c.rate / 1e9);
        if (n > frames) n = frames;
        if (n <= 0) return 0;
        memset(in, 0, 2UL * n);
        s->heard_ns += (int64_t)((double)n * 1e9 / s->c.rate);
        if (now - s->heard_ns > 1000000000LL) s->heard_ns = now;
    }
    for (long i = 0; i < n; i++) {
        for (int c = 0; c < s->c.channels; c++) {
            switch (s->c.format) {
            case F_I16: memcpy(out, &in[i], 2); out += 2; break;
            case F_I24: out[0] = 0; memcpy(out + 1, &in[i], 2); out += 3; break;
            case F_I32: { int32_t v = in[i] * 65536; memcpy(out, &v, 4); out += 4; break; }
            default: { float v = in[i] / 32768.0f; memcpy(out, &v, 4); out += 4; }
            }
        }
    }
    s->written += n;
    return (int32_t)n;
}

static void *input_thread(void *arg) {
    Stream *s = arg;
    int32_t frames = s->c.frames_per_cb > 0 ? s->c.frames_per_cb : s->burst, have = 0;
    uint8_t *buf = calloc(frames, s->frame_bytes);
    pthread_mutex_lock(&s->lock);
    while (buf && s->running) {
        int32_t n = take(s, buf + (long)have * s->frame_bytes, frames - have);
        have += n;
        if (have < frames) {
            if (n) continue;
            pthread_mutex_unlock(&s->lock);
            sleep_until(now_ns() + 3000000);
            pthread_mutex_lock(&s->lock);
            continue;
        }
        have = 0;
        pthread_mutex_unlock(&s->lock);
        int r = s->c.data(s, s->c.data_user, buf, frames);
        pthread_mutex_lock(&s->lock);
        if (r != 0 && s->running) { /* AAUDIO_CALLBACK_RESULT_STOP */
            s->running = 0;
            if (s->fd >= 0) close(s->fd);
            s->fd = -1;
            set_state(s, S_STOPPED);
        }
    }
    pthread_mutex_unlock(&s->lock);
    free(buf);
    return 0;
}

static void *callback_thread(void *arg) {
    Stream *s = arg;
    int32_t frames = s->c.frames_per_cb > 0 ? s->c.frames_per_cb : s->burst;
    void *buf = calloc(frames, s->frame_bytes);
    pthread_mutex_lock(&s->lock);
    while (buf && s->running) {
        /* Stay one buffer ahead of the playback position. */
        int64_t due = s->base_ns + (int64_t)((double)(s->written - s->base_frame - s->buffer_size) * 1e9 / s->c.rate);
        pthread_mutex_unlock(&s->lock);
        sleep_until(due);
        memset(buf, 0, (size_t)frames * s->frame_bytes);
        int r = s->c.data(s, s->c.data_user, buf, frames);
        pthread_mutex_lock(&s->lock);
        if (!s->running) break;
        emit(s, buf, frames);
        s->written += frames;
        if (r != 0) { /* AAUDIO_CALLBACK_RESULT_STOP */
            s->running = 0;
            s->frozen_read = s->written;
            set_state(s, S_STOPPED);
        }
        /* After a long stall, resume from now instead of catching up in a burst. */
        int64_t behind = now_ns() - s->base_ns - (int64_t)((double)(s->written - s->base_frame) * 1e9 / s->c.rate);
        if (behind > 200000000LL) s->base_ns += behind;
    }
    pthread_mutex_unlock(&s->lock);
    free(buf);
    return 0;
}

/* Stop the callback thread and wait for it, unless this is it. */
static void halt(Stream *s, int state) {
    pthread_mutex_lock(&s->lock);
    s->frozen_read = frames_read(s);
    s->running = 0;
    int join = s->has_thread && !pthread_equal(s->thread, pthread_self());
    if (join) s->has_thread = 0;
    pthread_t t = s->thread;
    set_state(s, state);
    if (s->c.direction && s->fd >= 0) { /* nobody listens any longer */
        close(s->fd);
        s->fd = -1;
    }
    pthread_mutex_unlock(&s->lock);
    if (join) pthread_join(t, 0);
}

/* ---- builder ---- */
API result_t AAudio_createStreamBuilder(Builder **out) {
    if (!out) return E_NULL;
    Builder *b = calloc(1, sizeof *b);
    if (!b) return E_NO_MEMORY;
    b->sharing = 1;          /* SHARED */
    b->perf = 10;            /* NONE */
    b->session = -1;         /* AAUDIO_SESSION_ID_NONE */
    b->usage = 1;            /* MEDIA */
    b->content = 2;          /* MUSIC */
    b->preset = 6;           /* VOICE_RECOGNITION */
    b->capture_policy = 1;   /* ALLOW_CAPTURE_BY_ALL */
    b->spatial_behavior = 1; /* AUTO */
    *out = b;
    return OK;
}
API result_t AAudioStreamBuilder_delete(Builder *b) { free(b); return b ? OK : E_NULL; }
#define SETTER(name, type, field) \
    API void AAudioStreamBuilder_##name(Builder *b, type v) { b->field = v; }
SETTER(setDeviceId, int32_t, device)
SETTER(setSampleRate, int32_t, rate)
SETTER(setChannelCount, int32_t, channels)
SETTER(setSamplesPerFrame, int32_t, channels)
SETTER(setFormat, int32_t, format)
SETTER(setSharingMode, int32_t, sharing)
SETTER(setDirection, int32_t, direction)
SETTER(setBufferCapacityInFrames, int32_t, capacity)
SETTER(setPerformanceMode, int32_t, perf)
SETTER(setUsage, int32_t, usage)
SETTER(setContentType, int32_t, content)
SETTER(setInputPreset, int32_t, preset)
SETTER(setSessionId, int32_t, session)
SETTER(setAllowedCapturePolicy, int32_t, capture_policy)
SETTER(setFramesPerDataCallback, int32_t, frames_per_cb)
SETTER(setSpatializationBehavior, int32_t, spatial_behavior)
SETTER(setIsContentSpatialized, _Bool, spatialized)
SETTER(setPrivacySensitive, _Bool, private_sensitive)
API void AAudioStreamBuilder_setChannelMask(Builder *b, uint32_t mask) {
    b->mask = mask;
    b->channels = 0;
    for (uint32_t m = mask & 0x3fffffff; m; m &= m - 1) b->channels++; /* no libgcc popcount here */
}
API void AAudioStreamBuilder_setPackageName(Builder *b, const char *n) { (void)b; (void)n; }
API void AAudioStreamBuilder_setAttributionTag(Builder *b, const char *n) { (void)b; (void)n; }
API result_t AAudioStreamBuilder_addTag(Builder *b, const char *t) { (void)b; (void)t; return OK; }
API void AAudioStreamBuilder_clearTags(Builder *b) { (void)b; }
API void AAudioStreamBuilder_setDataCallback(Builder *b, data_cb f, void *u) { b->data = f; b->data_user = u; }
API void AAudioStreamBuilder_setErrorCallback(Builder *b, error_cb f, void *u) { b->error = f; b->error_user = u; }
API void AAudioStreamBuilder_setPresentationEndCallback(Builder *b, void *f, void *u) { (void)b; (void)f; (void)u; }

API result_t AAudioStreamBuilder_openStream(Builder *b, Stream **out) {
    if (!b || !out) return E_NULL;
    *out = 0;
    if (b->direction != 0 && b->direction != 1) return E_ARG;
    Config c = *b;
    if (c.rate == 0) c.rate = OUT_RATE;
    if (c.channels == 0) c.channels = c.direction ? 1 : 2;
    if (c.format == 0) c.format = F_I16;
    if (c.rate < 8000 || c.rate > (c.direction ? 192000 : 1600000)) return E_RATE;
    if (c.channels < 1 || c.channels > 32 || c.capacity < 0 || c.frames_per_cb < 0) return E_RANGE;
    if (c.format < F_I16 || c.format > F_I32) return E_FORMAT;
    if (c.sharing == 0) c.sharing = 1; /* no exclusive (MMAP) path */
    if (c.session == 0) c.session = 1; /* AAUDIO_SESSION_ID_ALLOCATE */
    if (!c.mask && c.channels <= 2) c.mask = c.channels == 1 ? 1 : 3;
    if (c.direction) {
        int may = microphone("?\n", 2);
        if (may < 0) return E_UNAVAILABLE;
        close(may);
    }
    Stream *s = calloc(1, sizeof *s);
    if (!s) return E_NO_MEMORY;
    static const int width[] = {0, 2, 4, 3, 4};
    s->frame_bytes = width[c.format] * c.channels;
    s->burst = c.rate / BURST_PER_SECOND;
    int32_t unit = c.frames_per_cb > s->burst ? c.frames_per_cb : s->burst;
    if (c.capacity < 4 * unit) c.capacity = 4 * unit;
    s->buffer_size = 2 * unit;
    s->c = c;
    s->state = S_OPEN;
    s->gain[0] = s->gain[1] = 1;
    pthread_mutex_init(&s->lock, 0);
    pthread_cond_init(&s->changed, 0);
    s->fd = -1;
    if (c.direction) { /* the microphone is on from start to stop only */
        *out = s;
        return OK;
    }
    struct { unsigned short family; char path[108]; } addr = {1, "/dev/socket/alr-audio"};
    s->fd = socket(1, 2 | 0x80000, 0); /* AF_UNIX, SOCK_DGRAM | SOCK_CLOEXEC */
    if (s->fd >= 0) bind(s->fd, &addr, 2); /* family only: an address of its own, so the mixer can tell streams apart */
    if (s->fd >= 0 && connect(s->fd, &addr, sizeof addr) != 0) {
        close(s->fd);
        s->fd = -1;
    }
    *out = s;
    return OK;
}

/* ---- stream control ---- */
API result_t AAudioStream_requestStart(Stream *s) {
    if (!s) return E_NULL;
    pthread_mutex_lock(&s->lock);
    if (s->state == S_STARTED || s->state >= S_CLOSING) {
        pthread_mutex_unlock(&s->lock);
        return E_STATE;
    }
    /* A callback that returned STOP leaves its finished thread behind. */
    if (s->has_thread && !pthread_equal(s->thread, pthread_self())) {
        pthread_t t = s->thread;
        s->has_thread = 0;
        pthread_mutex_unlock(&s->lock);
        pthread_join(t, 0);
        pthread_mutex_lock(&s->lock);
    }
    if (s->c.direction) {
        s->fd = record(s->c.rate);
        if (s->fd < 0) {
            pthread_mutex_unlock(&s->lock);
            return E_UNAVAILABLE;
        }
        s->silent = 0;
        s->heard_ns = now_ns();
    }
    s->base_ns = now_ns();
    s->base_frame = s->frozen_read;
    set_state(s, S_STARTED);
    result_t r = OK;
    if (s->c.data) {
        s->running = 1;
        if (pthread_create(&s->thread, 0, s->c.direction ? input_thread : callback_thread, s) == 0) {
            s->has_thread = 1;
        } else {
            s->running = 0;
            set_state(s, S_STOPPED);
            r = E_INTERNAL;
        }
    }
    pthread_mutex_unlock(&s->lock);
    return r;
}
API result_t AAudioStream_requestPause(Stream *s) {
    if (!s) return E_NULL;
    if (s->state >= S_CLOSING) return E_STATE;
    halt(s, S_PAUSED);
    return OK;
}
API result_t AAudioStream_requestStop(Stream *s) {
    if (!s) return E_NULL;
    if (s->state >= S_CLOSING) return E_STATE;
    halt(s, S_STOPPED);
    return OK;
}
API result_t AAudioStream_requestFlush(Stream *s) {
    if (!s) return E_NULL;
    pthread_mutex_lock(&s->lock);
    result_t r = s->state == S_STARTED || s->state >= S_CLOSING ? E_STATE : OK;
    if (r == OK) {
        s->frozen_read = s->written;
        set_state(s, S_FLUSHED);
    }
    pthread_mutex_unlock(&s->lock);
    return r;
}
API result_t AAudioStream_release(Stream *s) {
    if (!s) return E_NULL;
    if (s->state < S_CLOSING) halt(s, S_CLOSING);
    return OK;
}
API result_t AAudioStream_close(Stream *s) {
    if (!s) return E_NULL;
    halt(s, S_CLOSED);
    if (s->fd >= 0) close(s->fd);
    s->fd = -1;
    /* Closing from inside the callback is an app error AAudio tolerates; the thread still uses s. */
    if (s->has_thread) {
        pthread_detach(s->thread);
        return OK;
    }
    pthread_cond_destroy(&s->changed);
    pthread_mutex_destroy(&s->lock);
    free(s);
    return OK;
}
API result_t AAudioStream_waitForStateChange(Stream *s, int in, int *next, int64_t timeout) {
    if (!s) return E_NULL;
    struct timespec until;
    clock_gettime(CLOCK_REALTIME, &until);
    if (timeout > 3600000000000LL) timeout = 3600000000000LL;
    int64_t ns = until.tv_nsec + (timeout > 0 ? timeout : 0);
    until.tv_sec += ns / 1000000000LL;
    until.tv_nsec = ns % 1000000000LL;
    pthread_mutex_lock(&s->lock);
    int e = 0;
    while (s->state == in && e == 0 && timeout > 0) e = pthread_cond_timedwait(&s->changed, &s->lock, &until);
    int st = s->state;
    pthread_mutex_unlock(&s->lock);
    if (next) *next = st;
    return st == in ? E_TIMEOUT : OK;
}
API result_t AAudioStream_write(Stream *s, const void *data, int32_t frames, int64_t timeout) {
    if (!s || !data) return E_NULL;
    if (s->c.data || s->c.direction) return E_STATE;
    if (frames < 0) return E_ARG;
    int64_t deadline = now_ns() + timeout;
    int32_t done = 0;
    pthread_mutex_lock(&s->lock);
    while (done < frames && s->state < S_CLOSING) {
        int64_t room = s->buffer_size - (s->written - frames_read(s));
        if (room > 0) {
            int32_t n = frames - done < room ? frames - done : (int32_t)room;
            if (s->state == S_STARTED && s->written == frames_read(s)) { /* underrun: restart the clock */
                s->base_ns = now_ns();
                s->base_frame = s->written;
            }
            emit(s, (const uint8_t *)data + (long)done * s->frame_bytes, n);
            s->written += n;
            done += n;
            continue;
        }
        int64_t t = now_ns(), wake = t + 1000000000LL / BURST_PER_SECOND / 2;
        if (timeout <= 0 || t >= deadline) break;
        pthread_mutex_unlock(&s->lock);
        sleep_until(wake < deadline ? wake : deadline);
        pthread_mutex_lock(&s->lock);
    }
    pthread_mutex_unlock(&s->lock);
    return done;
}
API result_t AAudioStream_read(Stream *s, void *data, int32_t frames, int64_t timeout) {
    if (!s || !data) return E_NULL;
    if (s->c.data || !s->c.direction) return E_STATE;
    if (frames < 0) return E_ARG;
    int64_t deadline = now_ns() + timeout;
    int32_t done = 0;
    pthread_mutex_lock(&s->lock);
    while (done < frames && s->state == S_STARTED) {
        int32_t n = take(s, (uint8_t *)data + (long)done * s->frame_bytes, frames - done);
        done += n;
        if (n) continue;
        int64_t t = now_ns(), wake = t + 3000000;
        if (timeout <= 0 || t >= deadline) break;
        pthread_mutex_unlock(&s->lock);
        sleep_until(wake < deadline ? wake : deadline);
        pthread_mutex_lock(&s->lock);
    }
    pthread_mutex_unlock(&s->lock);
    return done;
}

/* ---- for audiotrack_alr.c ---- */
__attribute__((visibility("hidden"))) void alr_stream_set_gain(Stream *s, float left, float right) {
    s->gain[0] = left;
    s->gain[1] = right;
}
__attribute__((visibility("hidden"))) void alr_stream_set_rate(Stream *s, int32_t rate) {
    if (rate < 1000 || rate > 1600000) return;
    pthread_mutex_lock(&s->lock);
    if (s->state == S_STARTED) {
        s->base_frame = frames_read(s);
        s->base_ns = now_ns();
    }
    s->c.rate = rate;
    pthread_mutex_unlock(&s->lock);
}

/* ---- stream properties ---- */
#define GETTER(name, type, expr) API type AAudioStream_##name(Stream *s) { return expr; }
GETTER(getState, int, s->state)
GETTER(getSampleRate, int32_t, s->c.rate)
GETTER(getHardwareSampleRate, int32_t, (s ? OUT_RATE : 0))
GETTER(getChannelCount, int32_t, s->c.channels)
GETTER(getSamplesPerFrame, int32_t, s->c.channels)
GETTER(getHardwareChannelCount, int32_t, (s ? 2 : 0))
GETTER(getChannelMask, uint32_t, s->c.mask)
GETTER(getFormat, int32_t, s->c.format)
GETTER(getHardwareFormat, int32_t, (s ? F_I16 : 0))
GETTER(getDeviceId, int32_t, (s->c.device ? s->c.device : 1))
GETTER(getDirection, int32_t, s->c.direction)
GETTER(getSharingMode, int32_t, s->c.sharing)
GETTER(getPerformanceMode, int32_t, s->c.perf)
GETTER(getUsage, int32_t, s->c.usage)
GETTER(getContentType, int32_t, s->c.content)
GETTER(getInputPreset, int32_t, s->c.preset)
GETTER(getSessionId, int32_t, s->c.session)
GETTER(getAllowedCapturePolicy, int32_t, s->c.capture_policy)
GETTER(getSpatializationBehavior, int32_t, s->c.spatial_behavior)
GETTER(isContentSpatialized, _Bool, s->c.spatialized)
GETTER(isPrivacySensitive, _Bool, s->c.private_sensitive)
GETTER(isMMapUsed, _Bool, (s == 0))
GETTER(getFramesPerBurst, int32_t, s->burst)
GETTER(getFramesPerDataCallback, int32_t, s->c.frames_per_cb)
GETTER(getBufferCapacityInFrames, int32_t, s->c.capacity)
GETTER(getBufferSizeInFrames, int32_t, s->buffer_size)
GETTER(getXRunCount, int32_t, (s ? 0 : E_NULL))
API result_t AAudioStream_getDeviceIds(Stream *s, int32_t *ids, int32_t *count) {
    if (!s || !ids || !count) return E_ARG;
    if (*count < 1) { *count = 1; return E_RANGE; }
    ids[0] = AAudioStream_getDeviceId(s);
    *count = 1;
    return OK;
}
API int64_t AAudioStream_getFramesWritten(Stream *s) {
    pthread_mutex_lock(&s->lock);
    int64_t n = s->written + (s->c.direction ? waiting(s) : 0);
    pthread_mutex_unlock(&s->lock);
    return n;
}
API int64_t AAudioStream_getFramesRead(Stream *s) {
    pthread_mutex_lock(&s->lock);
    int64_t n = frames_read(s);
    pthread_mutex_unlock(&s->lock);
    return n;
}
API result_t AAudioStream_setBufferSizeInFrames(Stream *s, int32_t n) {
    if (!s) return E_NULL;
    if (n < s->burst) n = s->burst;
    if (n > s->c.capacity) n = s->c.capacity;
    pthread_mutex_lock(&s->lock);
    s->buffer_size = n;
    pthread_mutex_unlock(&s->lock);
    return n;
}
API result_t AAudioStream_getTimestamp(Stream *s, int clock, int64_t *frame, int64_t *ns) {
    if (!s || !frame || !ns) return E_NULL;
    pthread_mutex_lock(&s->lock);
    result_t r = s->state == S_STARTED && frames_read(s) > 0 ? OK : E_STATE;
    *frame = frames_read(s) + (s->c.direction ? waiting(s) : 0);
    pthread_mutex_unlock(&s->lock);
    struct timespec t;
    clock_gettime(clock, &t);
    *ns = t.tv_sec * 1000000000LL + t.tv_nsec;
    return r;
}
API int32_t AAudioStream_obtainTags(Stream *s, char ***tags) { (void)s; if (tags) *tags = 0; return 0; }
API void AAudioStream_destroyTags(Stream *s, char **tags) { (void)s; (void)tags; }
API result_t AAudioStream_setOffloadDelayPadding(Stream *s, int32_t d, int32_t p) { (void)s; (void)d; (void)p; return E_UNIMPL; }
API int32_t AAudioStream_getOffloadDelay(Stream *s) { (void)s; return E_UNIMPL; }
API int32_t AAudioStream_getOffloadPadding(Stream *s) { (void)s; return E_UNIMPL; }
API result_t AAudioStream_setOffloadEndOfStream(Stream *s) { (void)s; return E_UNIMPL; }

/* ---- library ---- */
API int AAudio_getMMapPolicy(void) { return 1; /* NEVER */ }
API result_t AAudio_setMMapPolicy(int p) { (void)p; return OK; }
API int AAudio_getPlatformMMapPolicy(int d, int dir) { (void)d; (void)dir; return 1; }
API int AAudio_getPlatformMMapExclusivePolicy(int d, int dir) { (void)d; (void)dir; return 1; }
API const char *AAudio_convertResultToText(result_t r) {
    switch (r) {
    case OK: return "AAUDIO_OK";
    case E_DISCONNECTED: return "AAUDIO_ERROR_DISCONNECTED";
    case E_ARG: return "AAUDIO_ERROR_ILLEGAL_ARGUMENT";
    case E_INTERNAL: return "AAUDIO_ERROR_INTERNAL";
    case E_STATE: return "AAUDIO_ERROR_INVALID_STATE";
    case E_UNIMPL: return "AAUDIO_ERROR_UNIMPLEMENTED";
    case E_UNAVAILABLE: return "AAUDIO_ERROR_UNAVAILABLE";
    case E_NO_MEMORY: return "AAUDIO_ERROR_NO_MEMORY";
    case E_NULL: return "AAUDIO_ERROR_NULL";
    case E_TIMEOUT: return "AAUDIO_ERROR_TIMEOUT";
    case E_FORMAT: return "AAUDIO_ERROR_INVALID_FORMAT";
    case E_RANGE: return "AAUDIO_ERROR_OUT_OF_RANGE";
    case E_RATE: return "AAUDIO_ERROR_INVALID_RATE";
    default: return "Unrecognized AAudio error.";
    }
}
API const char *AAudio_convertStreamStateToText(int s) {
    static const char *const n[] = {"UNINITIALIZED", "UNKNOWN", "OPEN", "STARTING", "STARTED", "PAUSING", "PAUSED",
        "FLUSHING", "FLUSHED", "STOPPING", "STOPPED", "CLOSING", "CLOSED", "DISCONNECTED"};
    return s >= 0 && s < 14 ? n[s] : "Unrecognized AAudio state.";
}
