/* ALR software gralloc mapper (AIMapper v5).
 *
 * Loaded by Android's libui (Gralloc5Mapper) as /vendor/lib64/hw/mapper.<suffix>.so
 * for the suffix returned by ALR's IAllocator service. Buffers are plain
 * ashmem/memfd-backed planes; all metadata is carried in the native_handle ints:
 *
 *   ints[0] = width
 *   ints[1] = height
 *   ints[2] = format (android.hardware.graphics.common.PixelFormat)
 *   ints[3] = stride in pixels
 *   ints[4] = layerCount
 *   ints[5] = usage low 32 bits
 *   ints[6] = usage high 32 bits
 *   ints[7] = allocation ID shared by all imports
 *
 * Freestanding build (-nostdlib); libc/libsync symbol calls are resolved from
 * the guest's bionic (libm is not needed).
 */

typedef unsigned char u8;
typedef unsigned short u16;
typedef unsigned int u32;
typedef int i32;
typedef unsigned long u64;
typedef long i64;
typedef unsigned long usize;

typedef struct {
    i32 left;
    i32 top;
    i32 right;
    i32 bottom;
} ARect;

typedef struct native_handle {
    i32 version;
    i32 numFds;
    i32 numInts;
    i32 data[0];
} native_handle_t;
typedef const native_handle_t* buffer_handle_t;

typedef struct AIMapper_MetadataType {
    const char* name;
    i64 value;
} AIMapper_MetadataType;

typedef struct AIMapper_MetadataTypeDescription {
    AIMapper_MetadataType metadataType;
    const char* description;
    _Bool isGettable;
    _Bool isSettable;
    u8 reserved[32];
} AIMapper_MetadataTypeDescription;

typedef void (*AIMapper_DumpBufferCallback)(void* context, AIMapper_MetadataType metadataType,
                                            const void* value, usize valueSize);
typedef void (*AIMapper_BeginDumpBufferCallback)(void* context);

typedef struct AIMapperV5 {
    i32 (*importBuffer)(const native_handle_t* handle, buffer_handle_t* outBufferHandle);
    i32 (*freeBuffer)(buffer_handle_t buffer);
    i32 (*getTransportSize)(buffer_handle_t buffer, u32* outNumFds, u32* outNumInts);
    i32 (*lock)(buffer_handle_t buffer, u64 cpuUsage, ARect accessRegion, i32 acquireFence,
                void** outData);
    i32 (*unlock)(buffer_handle_t buffer, i32* releaseFence);
    i32 (*flushLockedBuffer)(buffer_handle_t buffer);
    i32 (*rereadLockedBuffer)(buffer_handle_t buffer);
    i32 (*getMetadata)(buffer_handle_t buffer, AIMapper_MetadataType metadataType,
                       void* destBuffer, usize destBufferSize);
    i32 (*getStandardMetadata)(buffer_handle_t buffer, i64 standardMetadataType,
                               void* destBuffer, usize destBufferSize);
    i32 (*setMetadata)(buffer_handle_t buffer, AIMapper_MetadataType metadataType,
                       const void* metadata, usize metadataSize);
    i32 (*setStandardMetadata)(buffer_handle_t buffer, i64 standardMetadataType,
                               const void* metadata, usize metadataSize);
    i32 (*listSupportedMetadataTypes)(const AIMapper_MetadataTypeDescription** outDescriptionList,
                                      usize* outNumberOfDescriptions);
    i32 (*dumpBuffer)(buffer_handle_t buffer, AIMapper_DumpBufferCallback dumpBufferCallback,
                      void* context);
    i32 (*dumpAllBuffers)(AIMapper_BeginDumpBufferCallback beginDumpCallback,
                          AIMapper_DumpBufferCallback dumpBufferCallback, void* context);
    i32 (*getReservedRegion)(buffer_handle_t buffer, void** outReservedRegion,
                             u64* outReservedSize);
} AIMapperV5;

/* struct AIMapper { alignas(alignof(max_align_t)) uint32_t version; AIMapperV5 v5; }; */
typedef struct AIMapper {
    _Alignas(16) u32 version;
    AIMapperV5 v5;
} AIMapper;
_Static_assert(__builtin_offsetof(AIMapper, v5) == 8, "AIMapper v5 ABI");

#define AIMAPPER_VERSION_5 5
#define AIMAPPER_ERROR_NONE 0
#define AIMAPPER_ERROR_BAD_DESCRIPTOR 1
#define AIMAPPER_ERROR_BAD_BUFFER 2
#define AIMAPPER_ERROR_BAD_VALUE 3
#define AIMAPPER_ERROR_NO_RESOURCES 5
#define AIMAPPER_ERROR_UNSUPPORTED 7

/* bionic libc/libsync */
extern void* malloc(u64 size);
extern void free(void* p);
extern int dup(int fd);
extern int close(int fd);
extern void* memcpy(void* dst, const void* src, u64 n);
extern void* mmap(void* addr, u64 len, int prot, int flags, int fd, i64 offset);
extern int munmap(void* addr, u64 len);
extern i64 lseek(int fd, i64 offset, int whence);
extern int sync_wait(int fd, int timeout);

#define PROT_READ 1
#define PROT_WRITE 2
#define MAP_SHARED 1

#define NS_PER_MS 1000000L
#define SYNC_WAIT_FOREVER (-1)

static int eq(const char* a, const char* b) {
    while (*a && *a == *b) { a++; b++; }
    return *a == *b;
}

static void copy_bytes(void* dst, const void* src, usize n) {
    u8* d = (u8*)dst;
    const u8* s = (const u8*)src;
    for (usize i = 0; i < n; i++) d[i] = s[i];
}

static i32 handle_fd(buffer_handle_t h) { return h->data[0]; }
static const i32* handle_ints(buffer_handle_t h) { return &h->data[h->numFds]; }

static u32 bpp_for_format(u32 format) {
    /* android.hardware.graphics.common.PixelFormat */
    switch (format) {
        case 0x38: /* R_8 */
        case 0x23: /* YCBCR_420_888: bytes per luma sample */
        case 0x32315659: /* YV12 */
            return 1;
        case 0x36: /* YCBCR_P010 */
            return 2;
        case 4:  /* RGB_565 */
        case 0x10: /* YCBCR_422_SP */
        case 0x11: /* YCRCB_420_SP */
        case 0x14: /* YCBCR_422_I */
        case 0x30: /* DEPTH_16 */
        case 0x39: /* R_16_UINT */
            return 2;
        case 3: /* RGB_888 */
            return 3;
        case 0x16: /* RGBA_FP16 */
        case 0x3a: /* RG_1616_UINT */
        case 0x3b: /* RGBA_10101010 */
            return 8;
        case 0x1: /* RGBA_8888 */
        case 0x2: /* RGBX_8888 */
        case 0x5: /* BGRA_8888 */
        case 0x2b: /* RGBA_1010102 */
        case 0x21: /* BLOB (stride is bytes) */
        default:
            return 4;
    }
}

/* 4:2:0 video. The allocator makes the stride a multiple of 32 pixels.
 *   YV12 and flexible YUV: Y, then Cr, then Cb, chroma rows half the stride
 *   P010: 16-bit Y, then interleaved CbCr
 * Either way chroma takes stride * ((height + 1) / 2) samples. */
#define FORMAT_YUV_420 0x23
#define FORMAT_P010 0x36
#define FORMAT_YV12 0x32315659
static int is_yuv(u32 format) {
    return format == FORMAT_YUV_420 || format == FORMAT_P010 || format == FORMAT_YV12;
}

static u64 bytes_for(const i32* m) {
    u64 rows = is_yuv((u32)m[2]) ? (u64)m[1] + ((u64)m[1] + 1) / 2 : (u64)m[1];
    return (u64)m[3] * rows * bpp_for_format((u32)m[2]) * (m[4] > 0 ? (u64)m[4] : 1);
}

static u64 handle_size(buffer_handle_t h) {
    return bytes_for(handle_ints(h));
}

/* ------------------------------------------------------- metadata encoding */
struct writer {
    u8* dest;
    usize cap;
    usize pos;
};
static void w_raw(struct writer* w, const void* src, usize n) {
    if (w->dest && w->pos + n <= w->cap) copy_bytes(w->dest + w->pos, src, n);
    w->pos += n;
}
static void w_u64(struct writer* w, u64 v) { w_raw(w, &v, 8); }
static void w_u32(struct writer* w, u32 v) { w_raw(w, &v, 4); }
static void w_str(struct writer* w, const char* s) {
    u64 len = 0;
    while (s[len]) len++;
    w_u64(w, len);
    w_raw(w, s, len);
}

static const char kStdName[] = "android.hardware.graphics.common.StandardMetadataType";

static i32 encode_header(struct writer* w, i64 type) {
    w_u64(w, sizeof(kStdName) - 1);
    w_raw(w, kStdName, sizeof(kStdName) - 1);
    w_u64(w, (u64)type);
    return 0;
}

/* StandardMetadataType enum values */
#define SMT_BUFFER_ID 1
#define SMT_NAME 2
#define SMT_WIDTH 3
#define SMT_HEIGHT 4
#define SMT_LAYER_COUNT 5
#define SMT_PIXEL_FORMAT_REQUESTED 6
#define SMT_USAGE 9
#define SMT_ALLOCATION_SIZE 10
#define SMT_PROTECTED_CONTENT 11
#define SMT_COMPRESSION 12
#define SMT_INTERLACED 13
#define SMT_CHROMA_SITING 14
#define SMT_PLANE_LAYOUTS 15
#define SMT_DATASPACE 17
#define SMT_BLEND_MODE 18
#define SMT_STRIDE 23

static void encode_component(struct writer* w, u64 channel, u64 offset, u64 bits) {
    w_str(w, "android.hardware.graphics.common.PlaneLayoutComponentType");
    w_u64(w, channel);
    w_u64(w, offset);
    w_u64(w, bits);
}

static void encode_plane(struct writer* w, u64 offset, u64 increment, u64 stride, u64 width, u64 height, u64 sub) {
    w_u64(w, offset);
    w_u64(w, increment);
    w_u64(w, stride);
    w_u64(w, width);
    w_u64(w, height);
    w_u64(w, stride * height);
    w_u64(w, sub);
    w_u64(w, sub);
}

static void encode_yuv_planes(struct writer* w, const i32* m) {
    enum { Y = 1, CB = 2, CR = 4 };
    u64 width = m[0], height = m[1], stride = m[3], cw = (width + 1) / 2, ch = (height + 1) / 2;
    if (m[2] == FORMAT_P010) {
        w_u64(w, 2);
        w_u64(w, 1);
        encode_component(w, Y, 6, 10);
        encode_plane(w, 0, 16, stride * 2, width, height, 1);
        w_u64(w, 2);
        encode_component(w, CB, 6, 10);
        encode_component(w, CR, 22, 10);
        encode_plane(w, stride * 2 * height, 32, stride * 2, cw, ch, 2);
        return;
    }
    w_u64(w, 3);
    w_u64(w, 1);
    encode_component(w, Y, 0, 8);
    encode_plane(w, 0, 8, stride, width, height, 1);
    for (int i = 0; i < 2; i++) {
        w_u64(w, 1);
        encode_component(w, i ? CB : CR, 0, 8);
        encode_plane(w, stride * height + i * (stride / 2 * ch), 8, stride / 2, cw, ch, 2);
    }
}

static i32 mapper_getStandardMetadata(buffer_handle_t h, i64 type, void* dest, usize destSize) {
    if (!h || h->numFds < 1 || h->numInts < 8) return -AIMAPPER_ERROR_BAD_BUFFER;
    const i32* m = handle_ints(h);
    struct writer w = { (u8*)dest, destSize, 0 };

    switch (type) {
        case SMT_PLANE_LAYOUTS: {
            if (is_yuv(m[2])) {
                encode_header(&w, type);
                encode_yuv_planes(&w, m);
                break;
            }
            // Gralloc5 packed RGB plane, in Android's StandardMetadataType encoding.
            u32 format = m[2], bytes = bpp_for_format(format);
            u32 bits[] = {8, 8, 8, 8};
            u32 channel[] = {1U << 10, 1U << 11, 1U << 12, 1U << 30};
            u32 count = 4;
            switch (format) {
                case 1: case 0x22: break; // RGBA8888, also for "implementation defined"
                case 2: case 3: count = 3; break;
                case 4: // RGB565, low bits first
                    count = 3;
                    bits[0] = bits[2] = 5;
                    bits[1] = 6;
                    // fall through
                case 5:
                    channel[0] = 1U << 12;
                    channel[2] = 1U << 10;
                    break;
                case 0x16: bits[0] = bits[1] = bits[2] = bits[3] = 16; break;
                case 0x2b: bits[0] = bits[1] = bits[2] = 10; bits[3] = 2; break;
                case 0x38: count = 1; break;
                default: return -AIMAPPER_ERROR_UNSUPPORTED;
            }
            encode_header(&w, type);
            w_u64(&w, 1);
            w_u64(&w, count);
            for (u32 i = 0, offset = 0; i < count; ++i) {
                w_str(&w, "android.hardware.graphics.common.PlaneLayoutComponentType");
                w_u64(&w, channel[i]);
                w_u64(&w, offset);
                w_u64(&w, bits[i]);
                offset += bits[i];
            }
            w_u64(&w, 0);
            w_u64(&w, bytes * 8);
            w_u64(&w, (u64)m[3] * bytes);
            w_u64(&w, m[0]);
            w_u64(&w, m[1]);
            w_u64(&w, (u64)m[3] * bytes * m[1]);
            w_u64(&w, 1);
            w_u64(&w, 1);
            break;
        }
        case SMT_BUFFER_ID:
            encode_header(&w, type);
            w_u64(&w, (u32)m[7]);
            break;
        case SMT_NAME:
            encode_header(&w, type);
            w_str(&w, "alr");
            break;
        case SMT_WIDTH:
            encode_header(&w, type);
            w_u64(&w, (u64)(u32)m[0]);
            break;
        case SMT_HEIGHT:
            encode_header(&w, type);
            w_u64(&w, (u64)(u32)m[1]);
            break;
        case SMT_LAYER_COUNT:
            encode_header(&w, type);
            w_u64(&w, (u64)(u32)(m[4] > 0 ? m[4] : 1));
            break;
        case SMT_PIXEL_FORMAT_REQUESTED:
            encode_header(&w, type);
            w_u32(&w, (u32)m[2]);
            break;
        case SMT_USAGE:
            encode_header(&w, type);
            w_u64(&w, ((u64)(u32)m[5]) | (((u64)(u32)m[6]) << 32));
            break;
        case SMT_STRIDE:
            encode_header(&w, type);
            w_u32(&w, (u32)m[3]);
            break;
        case SMT_ALLOCATION_SIZE:
            encode_header(&w, type);
            w_u64(&w, handle_size(h));
            break;
        case SMT_PROTECTED_CONTENT:
            encode_header(&w, type);
            w_u64(&w, 0);
            break;
        case SMT_COMPRESSION:
            encode_header(&w, type);
            w_str(&w, "android.hardware.graphics.common.Compression");
            w_u64(&w, 0); /* NONE */
            break;
        case SMT_INTERLACED:
            encode_header(&w, type);
            w_str(&w, "android.hardware.graphics.common.Interlaced");
            w_u64(&w, 0); /* NONE */
            break;
        case SMT_CHROMA_SITING:
            encode_header(&w, type);
            w_str(&w, "android.hardware.graphics.common.ChromaSiting");
            w_u64(&w, 0); /* NONE */
            break;
        case SMT_DATASPACE:
            encode_header(&w, type);
            w_u32(&w, 0);
            break;
        case SMT_BLEND_MODE:
            encode_header(&w, type);
            w_u32(&w, 0);
            break;
        default:
            return -AIMAPPER_ERROR_UNSUPPORTED;
    }
    if (w.pos > 0x7fffffff) return -AIMAPPER_ERROR_BAD_VALUE;
    return (i32)w.pos;
}

/* ------------------------------------------------------- lock bookkeeping */
// The mapping belongs to this import. Only the fd and eight ints travel
// over Binder. Keeping the mapping until free also permits concurrent readers.
struct imported_buffer {
    native_handle_t handle;
    i32 payload[9];
    void* base;
    u64 size;
};
_Static_assert(__builtin_offsetof(struct imported_buffer, payload) == sizeof(native_handle_t),
               "native handle payload must be contiguous");

static i32 m_importBuffer(const native_handle_t* raw, buffer_handle_t* out) {
    if (!raw || !out || raw->version != sizeof(native_handle_t) ||
        raw->numFds != 1 || raw->numInts != 8) return AIMAPPER_ERROR_BAD_BUFFER;
    const i32* m = handle_ints(raw);
    if (m[0] <= 0 || m[1] <= 0 || m[3] < m[0] || m[4] <= 0 ||
        (u64)m[3] * m[1] > 0x7fffffffU / (is_yuv(m[2]) ? 4 : bpp_for_format(m[2])) / m[4] ||
        (is_yuv(m[2]) && (m[3] & 31)))
        return AIMAPPER_ERROR_BAD_BUFFER;
    // Reject truncated backing storage before mmap can fault on first use.
    int fd = handle_fd(raw);
    i64 pos = lseek(fd, 0, 1 /* SEEK_CUR */);
    if (pos < 0) return AIMAPPER_ERROR_BAD_BUFFER;
    i64 backing_size = lseek(fd, 0, 2 /* SEEK_END */);
    if (lseek(fd, pos, 0 /* SEEK_SET */) < 0 || backing_size < 0 ||
        (u64)backing_size < handle_size(raw)) return AIMAPPER_ERROR_BAD_BUFFER;
    struct imported_buffer* buf = malloc(sizeof(*buf));
    if (!buf) return AIMAPPER_ERROR_NO_RESOURCES;
    buf->handle = *raw;
    buf->payload[0] = dup(handle_fd(raw));
    if (buf->payload[0] < 0) {
        free(buf);
        return AIMAPPER_ERROR_NO_RESOURCES;
    }
    copy_bytes(buf->payload + 1, m, 8 * sizeof(i32));
    buf->size = handle_size(raw);
    buf->base = 0;
    *out = &buf->handle;
    return AIMAPPER_ERROR_NONE;
}

static i32 m_freeBuffer(buffer_handle_t h) {
    if (!h) return AIMAPPER_ERROR_BAD_BUFFER;
    struct imported_buffer* buf = (struct imported_buffer*)h;
    if (buf->base) munmap(buf->base, buf->size);
    close(handle_fd(h));
    free(buf);
    return AIMAPPER_ERROR_NONE;
}

static i32 m_getTransportSize(buffer_handle_t h, u32* outNumFds, u32* outNumInts) {
    if (!h) return AIMAPPER_ERROR_BAD_BUFFER;
    if (outNumFds) *outNumFds = (u32)h->numFds;
    if (outNumInts) *outNumInts = (u32)h->numInts;
    return AIMAPPER_ERROR_NONE;
}

static i32 m_lock(buffer_handle_t h, u64 cpuUsage, ARect region, i32 acquireFence, void** outData) {
    (void)cpuUsage;
    (void)region;
    if (acquireFence >= 0) {
        int status = sync_wait(acquireFence, SYNC_WAIT_FOREVER);
        close(acquireFence);
        if (status < 0) return AIMAPPER_ERROR_NO_RESOURCES;
    }
    if (!h || !outData) return AIMAPPER_ERROR_BAD_BUFFER;
    struct imported_buffer* buf = (struct imported_buffer*)h;
    void* base = __atomic_load_n(&buf->base, __ATOMIC_ACQUIRE);
    if (!base) {
        void* mapped = mmap(0, buf->size, PROT_READ | PROT_WRITE, MAP_SHARED, handle_fd(h), 0);
        if (mapped == (void*)-1) return AIMAPPER_ERROR_NO_RESOURCES;
        if (__atomic_compare_exchange_n(&buf->base, &base, mapped, 0,
                                        __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE))
            base = mapped;
        else
            munmap(mapped, buf->size);
    }
    *outData = base;
    return AIMAPPER_ERROR_NONE;
}

static i32 m_unlock(buffer_handle_t h, i32* releaseFence) {
    if (releaseFence) *releaseFence = -1;
    return h ? AIMAPPER_ERROR_NONE : AIMAPPER_ERROR_BAD_BUFFER;
}

static i32 m_flushLockedBuffer(buffer_handle_t h) {
    return h ? AIMAPPER_ERROR_NONE : AIMAPPER_ERROR_BAD_BUFFER;
}
static i32 m_rereadLockedBuffer(buffer_handle_t h) {
    return h ? AIMAPPER_ERROR_NONE : AIMAPPER_ERROR_BAD_BUFFER;
}

static i32 m_getMetadata(buffer_handle_t h, AIMapper_MetadataType t, void* dest, usize destSize) {
    if (!t.name) return -AIMAPPER_ERROR_BAD_VALUE;
    if (!eq(t.name, kStdName)) return -AIMAPPER_ERROR_UNSUPPORTED;
    return mapper_getStandardMetadata(h, t.value, dest, destSize);
}

static i32 m_getStandardMetadata(buffer_handle_t h, i64 type, void* dest, usize destSize) {
    return mapper_getStandardMetadata(h, type, dest, destSize);
}

static i32 m_setMetadata(buffer_handle_t h, AIMapper_MetadataType t, const void* md, usize n) {
    (void)h; (void)t; (void)md; (void)n;
    return AIMAPPER_ERROR_NONE;
}

static i32 m_setStandardMetadata(buffer_handle_t h, i64 t, const void* md, usize n) {
    (void)h; (void)t; (void)md; (void)n;
    return AIMAPPER_ERROR_NONE;
}

static i32 m_listSupportedMetadataTypes(const AIMapper_MetadataTypeDescription** list, usize* count) {
    if (list) *list = 0;
    if (count) *count = 0;
    return AIMAPPER_ERROR_NONE;
}

static i32 m_dumpBuffer(buffer_handle_t h, AIMapper_DumpBufferCallback cb, void* ctx) {
    (void)h; (void)cb; (void)ctx;
    return AIMAPPER_ERROR_NONE;
}
static i32 m_dumpAllBuffers(AIMapper_BeginDumpBufferCallback b, AIMapper_DumpBufferCallback cb,
                            void* ctx) {
    (void)b; (void)cb; (void)ctx;
    return AIMAPPER_ERROR_NONE;
}
static i32 m_getReservedRegion(buffer_handle_t h, void** region, u64* size) {
    (void)h;
    if (region) *region = 0;
    if (size) *size = 0;
    return AIMAPPER_ERROR_NONE;
}

static AIMapperV5 g_v5 = {
    .importBuffer = m_importBuffer,
    .freeBuffer = m_freeBuffer,
    .getTransportSize = m_getTransportSize,
    .lock = m_lock,
    .unlock = m_unlock,
    .flushLockedBuffer = m_flushLockedBuffer,
    .rereadLockedBuffer = m_rereadLockedBuffer,
    .getMetadata = m_getMetadata,
    .getStandardMetadata = m_getStandardMetadata,
    .setMetadata = m_setMetadata,
    .setStandardMetadata = m_setStandardMetadata,
    .listSupportedMetadataTypes = m_listSupportedMetadataTypes,
    .dumpBuffer = m_dumpBuffer,
    .dumpAllBuffers = m_dumpAllBuffers,
    .getReservedRegion = m_getReservedRegion,
};

static AIMapper g_mapper;

__attribute__((visibility("default"))) i32 AIMapper_loadIMapper(AIMapper** outImplementation) {
    if (!outImplementation) return AIMAPPER_ERROR_BAD_VALUE;
    g_mapper.version = AIMAPPER_VERSION_5;
    g_mapper.v5 = g_v5;
    *outImplementation = &g_mapper;
    return AIMAPPER_ERROR_NONE;
}
