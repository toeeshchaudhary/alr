/* Pixels of Android's native buffers as 32-bit RGBA, for surface_alr.c and images.h. Freestanding. */
typedef unsigned char u8;
typedef unsigned short u16;
typedef unsigned int u32;
typedef unsigned long u64;

typedef struct { int left, top, right, bottom; } ARect;
typedef struct { u32 width, height, layers, format; u64 usage; u32 stride, rfu0; u64 rfu1; } Desc;
typedef struct { void *data; u32 pixelStride, rowStride; } Plane;
typedef struct { u32 planeCount; Plane planes[4]; } Planes;

enum { CPU_READ_OFTEN = 3, YV12 = 0x32315659, YUV_420 = 0x23, P010 = 0x36, RGBA_8888 = 1, RGBX_8888 = 2, RGB_888 = 3,
       RGB_565 = 4, RGBA_1010102 = 0x2b };

static inline int is_yuv(u32 format) { return format == YV12 || format == YUV_420 || format == P010; }
static inline u32 clamp8(int v) { return v < 0 ? 0 : v > 255 ? 255 : (u32)v; }

#ifdef __SSE2__
#include <emmintrin.h>
/* The first pixels of a row, 16 at a time, for planes of single bytes; how many were done. The factors are those of
 * yuv_rows() with 4 bits below the point. */
static int yuv_row_sse2(const u8 *yp, const u8 *up, const u8 *vp, u32 *to, int w, int rv, int gu, int gv, int bu) {
    const __m128i zero = _mm_setzero_si128(), half = _mm_set1_epi16(8), k = _mm_set1_epi16(298 * 32),
            krv = _mm_set1_epi16((short)(rv * 32)), kgu = _mm_set1_epi16((short)(gu * 32)),
            kgv = _mm_set1_epi16((short)(gv * 32)), kbu = _mm_set1_epi16((short)(bu * 32));
    int x = 0;
    for (; x + 16 <= w; x += 16) {
        __m128i y = _mm_loadu_si128((const __m128i *)(yp + x));
        __m128i u = _mm_unpacklo_epi8(_mm_loadl_epi64((const __m128i *)(up + x / 2)), zero);
        __m128i v = _mm_unpacklo_epi8(_mm_loadl_epi64((const __m128i *)(vp + x / 2)), zero);
        u = _mm_slli_epi16(_mm_sub_epi16(u, _mm_set1_epi16(128)), 7);
        v = _mm_slli_epi16(_mm_sub_epi16(v, _mm_set1_epi16(128)), 7);
        __m128i r = _mm_mulhi_epi16(v, krv), b = _mm_mulhi_epi16(u, kbu);
        __m128i g = _mm_add_epi16(_mm_mulhi_epi16(u, kgu), _mm_mulhi_epi16(v, kgv));
        __m128i y0 = _mm_slli_epi16(_mm_sub_epi16(_mm_unpacklo_epi8(y, zero), _mm_set1_epi16(16)), 7);
        __m128i y1 = _mm_slli_epi16(_mm_sub_epi16(_mm_unpackhi_epi8(y, zero), _mm_set1_epi16(16)), 7);
        y0 = _mm_add_epi16(_mm_mulhi_epi16(y0, k), half);
        y1 = _mm_add_epi16(_mm_mulhi_epi16(y1, k), half);
#define BOTH(op, c) _mm_packus_epi16(_mm_srai_epi16(op(y0, _mm_unpacklo_epi16(c, c)), 4), \
                                     _mm_srai_epi16(op(y1, _mm_unpackhi_epi16(c, c)), 4))
        __m128i red = BOTH(_mm_add_epi16, r), green = BOTH(_mm_sub_epi16, g), blue = BOTH(_mm_add_epi16, b);
#undef BOTH
        __m128i rg0 = _mm_unpacklo_epi8(red, green), rg1 = _mm_unpackhi_epi8(red, green);
        __m128i ba0 = _mm_unpacklo_epi8(blue, _mm_set1_epi8(-1)), ba1 = _mm_unpackhi_epi8(blue, _mm_set1_epi8(-1));
        _mm_storeu_si128((__m128i *)(to + x), _mm_unpacklo_epi16(rg0, ba0));
        _mm_storeu_si128((__m128i *)(to + x + 4), _mm_unpackhi_epi16(rg0, ba0));
        _mm_storeu_si128((__m128i *)(to + x + 8), _mm_unpacklo_epi16(rg1, ba1));
        _mm_storeu_si128((__m128i *)(to + x + 12), _mm_unpackhi_epi16(rg1, ba1));
    }
    return x;
}
#endif

/* The top left w x h of a locked YUV buffer. Limited range; BT.709 from 720 lines up, BT.601 below, as decoders
 * leave it when unspecified. */
static void yuv_rows(const Planes *p, u32 format, u32 *to, int w, int h) {
    int hd = h >= 720, shift = format == P010; /* P010: 16-bit little endian, the high byte is enough */
    int rv = hd ? 459 : 409, gu = hd ? 55 : 100, gv = hd ? 136 : 208, bu = hd ? 541 : 516;
    for (int y = 0; y < h; y++, to += w) {
        const u8 *yp = (const u8 *)p->planes[0].data + (u64)y * p->planes[0].rowStride + shift;
        const u8 *up = (const u8 *)p->planes[1].data + (u64)(y / 2) * p->planes[1].rowStride + shift;
        const u8 *vp = (const u8 *)p->planes[2].data + (u64)(y / 2) * p->planes[2].rowStride + shift;
        u32 ys = p->planes[0].pixelStride, us = p->planes[1].pixelStride, vs = p->planes[2].pixelStride;
        int x = 0;
#ifdef __SSE2__
        if (ys == 1 && us == 1 && vs == 1) x = yuv_row_sse2(yp, up, vp, to, w, rv, gu, gv, bu);
#endif
        for (; x < w; x++) {
            int c = 298 * (yp[x * ys] - 16) + 128, u = up[x / 2 * us] - 128, v = vp[x / 2 * vs] - 128;
            to[x] = 0xff000000u | clamp8((c + bu * u) >> 8) << 16
                    | clamp8((c - gu * u - gv * v) >> 8) << 8 | clamp8((c + rv * v) >> 8);
        }
    }
}

/* The same for a locked RGB buffer, `stride` pixels from row to row. 0 for a format not known here. */
static int rgb_rows(const void *p, u32 stride, u32 format, u32 *to, int w, int h) {
    if (format < RGBA_8888 || (format > RGB_565 && format != RGBA_1010102)) return 0;
    for (int y = 0; y < h; y++, to += w) {
        if (format == RGB_565) {
            const u16 *from = (const u16 *)p + (u64)y * stride;
            for (int x = 0; x < w; x++) {
                u32 v = from[x], red = v >> 11, green = v >> 5 & 63, blue = v & 31;
                to[x] = 0xff000000u | (blue << 3 | blue >> 2) << 16 | (green << 2 | green >> 4) << 8 | (red << 3 | red >> 2);
            }
        } else if (format == RGB_888) {
            const u8 *from = (const u8 *)p + (u64)y * stride * 3;
            for (int x = 0; x < w; x++, from += 3) to[x] = 0xff000000u | (u32)from[2] << 16 | (u32)from[1] << 8 | from[0];
        } else {
            const u32 *from = (const u32 *)p + (u64)y * stride;
            u32 opaque = format == RGBX_8888 ? 0xff000000u : 0;
            if (format != RGBA_1010102) for (int x = 0; x < w; x++) to[x] = from[x] | opaque;
            else for (int x = 0; x < w; x++) {
                u32 v = from[x];
                to[x] = (v >> 30) * 0x55000000u | (v >> 22 & 255) << 16 | (v >> 12 & 255) << 8 | (v >> 2 & 255);
            }
        }
    }
    return 1;
}
