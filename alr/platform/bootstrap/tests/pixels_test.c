/* The fast YUV rows against the plain ones: gcc -O2 -I.. pixels_test.c -o /tmp/t && /tmp/t */
#include "../pixels.h"
#include <stdio.h>
#include <stdlib.h>

int main(void) {
    enum { W = 77, H = 1024 };
    static u8 y[W * H], u[W * H], v[W * H], y2[2 * W * H], u2[2 * W * H], v2[2 * W * H];
    static u32 fast[W * H], plain[W * H];
    int worst = 0;
    for (int h = 512; h <= H; h += 512) { /* both colour matrices */
        for (int i = 0; i < W * H; i++) {
            y[i] = y2[2 * i] = (u8)rand(); u[i] = u2[2 * i] = (u8)rand(); v[i] = v2[2 * i] = (u8)rand();
        }
        Planes a = { 3, { { y, 1, W }, { u, 1, W }, { v, 1, W } } }, b = { 3, { { y2, 2, 2 * W }, { u2, 2, 2 * W }, { v2, 2, 2 * W } } };
        yuv_rows(&a, YV12, fast, W, h);
        yuv_rows(&b, YV12, plain, W, h); /* a pixel stride of 2 takes the plain way */
        for (int i = 0; i < W * h; i++)
            for (int s = 0; s < 32; s += 8) {
                int d = abs((int)(fast[i] >> s & 255) - (int)(plain[i] >> s & 255));
                if (d > worst) worst = d;
            }
    }
    printf("largest difference: %d\n", worst);
    return worst > 1;
}
