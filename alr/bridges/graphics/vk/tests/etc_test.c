// cc -O3 -Wall etc_test.c -lEGL -lGL -o t && ./t
// Decodes random blocks with ../etc.h and with Mesa's software renderer, which has its own ETC2/EAC
// decoder, and compares. Prints the decoding speed too.
#define GL_GLEXT_PROTOTYPES
#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <GL/gl.h>
#include <GL/glext.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
#include "../etc.h"
#define N 256 /* blocks per side */

int main(void) {
    setenv("LIBGL_ALWAYS_SOFTWARE","1",1);
    setenv("__EGL_VENDOR_LIBRARY_FILENAMES","/usr/share/glvnd/egl_vendor.d/50_mesa.json",1);
    EGLDisplay dpy=eglGetPlatformDisplay(EGL_PLATFORM_SURFACELESS_MESA,EGL_DEFAULT_DISPLAY,NULL);
    if (!eglInitialize(dpy,NULL,NULL) || !eglBindAPI(EGL_OPENGL_API)) { puts("SKIP: no Mesa EGL"); return 0; }
    EGLContext ctx=eglCreateContext(dpy,EGL_NO_CONFIG_KHR,EGL_NO_CONTEXT,NULL);
    if (!eglMakeCurrent(dpy,EGL_NO_SURFACE,EGL_NO_SURFACE,ctx)) { puts("SKIP: no context"); return 0; }
    printf("%s\n",glGetString(GL_RENDERER));
    if (!strstr((const char*)glGetString(GL_EXTENSIONS),"GL_ARB_ES3_compatibility")) { puts("SKIP: no ETC2"); return 0; }
    static const struct { const char *name; int kind; GLenum format,get,type; } f[]={
        {"RGB8",ETC_RGB,GL_COMPRESSED_RGB8_ETC2,GL_RGBA,GL_UNSIGNED_BYTE},
        {"RGB8A1",ETC_RGBA1,GL_COMPRESSED_RGB8_PUNCHTHROUGH_ALPHA1_ETC2,GL_RGBA,GL_UNSIGNED_BYTE},
        {"RGBA8",ETC_RGBA8,GL_COMPRESSED_RGBA8_ETC2_EAC,GL_RGBA,GL_UNSIGNED_BYTE},
        {"R11",EAC_R,GL_COMPRESSED_R11_EAC,GL_RED,GL_UNSIGNED_SHORT},
        {"R11 signed",EAC_R_SIGNED,GL_COMPRESSED_SIGNED_R11_EAC,GL_RED,GL_SHORT},
        {"RG11",EAC_RG,GL_COMPRESSED_RG11_EAC,GL_RG,GL_UNSIGNED_SHORT},
        {"RG11 signed",EAC_RG_SIGNED,GL_COMPRESSED_SIGNED_RG11_EAC,GL_RG,GL_SHORT}};
    srand(5);
    int failed=0,w=4*N-1,h=4*N-2; // not a multiple of the block size
    uint8_t *in=malloc(16*N*N),*mine=malloc(4*16*N*N),*ref=malloc(4*16*N*N);
    glPixelStorei(GL_PACK_ALIGNMENT,1);
    for (int i=0;i<7;i++) {
        for (int k=0;k<16*N*N;k++) in[k]=rand()>>8;
        int block=etc_block_bytes(f[i].kind),texel=etc_texel_bytes(f[i].kind);
        size_t pitch=(size_t)w*texel;
        struct timespec a,b;
        clock_gettime(CLOCK_MONOTONIC,&a);
        for (int y=0;y<N;y++) etc_row(in+y*N*block,f[i].kind,w,h-4*y<4?h-4*y:4,mine+4*y*pitch,pitch);
        clock_gettime(CLOCK_MONOTONIC,&b);
        GLuint tex;
        glGenTextures(1,&tex);
        glBindTexture(GL_TEXTURE_2D,tex);
        glCompressedTexImage2D(GL_TEXTURE_2D,0,f[i].format,w,h,0,N*N*block,in);
        glGetTexImage(GL_TEXTURE_2D,0,f[i].get,f[i].type,ref);
        if (glGetError()) { printf("%s: GL error\n",f[i].name); failed=1; continue; }
        long bad=0; int worst=0,first=-1;
        for (long k=0;k<(long)(pitch*h);k+=texel==4&&i<3?1:2) {
            int d;
            if (i<3) d=mine[k]-ref[k];
            else if (i&1) d=*(uint16_t*)(mine+k)-*(uint16_t*)(ref+k); // unsigned: indices 3 and 5
            else d=*(int16_t*)(mine+k)-*(int16_t*)(ref+k);
            if (d<0) d=-d;
            if (d>(i<3?0:1)) { if (!bad++) first=k; if (d>worst) worst=d; }
        }
        printf("%-12s %ld different (largest %d, first at %d)  %.0f Mtexel/s\n",f[i].name,bad,worst,first,
               w*(double)h/((b.tv_sec-a.tv_sec)*1e6+(b.tv_nsec-a.tv_nsec)/1e3));
        failed|=bad!=0;
    }
    puts(failed?"FAILED":"ok");
    return failed;
}
