// cc -O3 -Wall astc_test.c -lEGL -lGL -o t && ./t
// Decodes random blocks (every mode, valid or not) with ../astc.h and with Mesa's software renderer,
// which has its own ASTC decoder, and compares. Prints the decoding speed too.
#define GL_GLEXT_PROTOTYPES
#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <GL/gl.h>
#include <GL/glext.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
#include "../astc.h"
#define N 192 /* blocks per side */

int main(void) {
    setenv("LIBGL_ALWAYS_SOFTWARE","1",1);
    setenv("__EGL_VENDOR_LIBRARY_FILENAMES","/usr/share/glvnd/egl_vendor.d/50_mesa.json",1);
    EGLDisplay dpy=eglGetPlatformDisplay(EGL_PLATFORM_SURFACELESS_MESA,EGL_DEFAULT_DISPLAY,NULL);
    if (!eglInitialize(dpy,NULL,NULL) || !eglBindAPI(EGL_OPENGL_API)) { puts("SKIP: no Mesa EGL"); return 0; }
    EGLContext ctx=eglCreateContext(dpy,EGL_NO_CONFIG_KHR,EGL_NO_CONTEXT,NULL);
    if (!eglMakeCurrent(dpy,EGL_NO_SURFACE,EGL_NO_SURFACE,ctx)) { puts("SKIP: no context"); return 0; }
    printf("%s\n",glGetString(GL_RENDERER));
    if (!strstr((const char*)glGetString(GL_EXTENSIONS),"astc_ldr")) { puts("SKIP: no ASTC"); return 0; }
    static const uint8_t size[14][2]={{4,4},{5,4},{5,5},{6,5},{6,6},{8,5},{8,6},{8,8},{10,5},{10,6},{10,8},{10,10},{12,10},{12,12}};
    astc_init();
    srand(3);
    uint8_t *in=malloc(16*N*N);
    int failed=0;
    for (int f=0;f<14;f++) for (int srgb=0;srgb<2;srgb++) {
        int bw=size[f][0],bh=size[f][1],w=N*bw-1,h=N*bh-1; // not a multiple of the block size
        for (int i=0;i<16*N*N;i++) in[i]=rand()>>8;
        // Half the blocks: few partitions and LDR endpoints, so that most of them are valid.
        for (int i=0;i<N*N;i+=2) {
            uint8_t *b=in+16*i;
            static const uint8_t ldr[]={0,1,4,5,6,8,9,10,12,13};
            int mode=ldr[rand()%10],parts=rand()%4;
            uint32_t v; memcpy(&v,b,4);
            if (!parts) v=(v&~(15u<<13|3u<<11))|(uint32_t)mode<<13;
            else v=(v&~(63u<<23|3u<<11))|(uint32_t)mode<<25|(uint32_t)parts<<11;
            memcpy(b,&v,4);
            // one colour, no extent
            if (i%64==0) { memset(b,0xff,8); b[0]=0xfc; b[1]=0xfd; }
            else if (b[0]&3) b[1]&=~(i&4); // more small weight ranges
        }
        uint8_t *want=malloc(4L*w*h),*got=malloc(4L*w*h);
        GLuint t; glGenTextures(1,&t); glBindTexture(GL_TEXTURE_2D,t);
        glPixelStorei(GL_PACK_ALIGNMENT,1);
        glCompressedTexImage2D(GL_TEXTURE_2D,0,(srgb?0x93D0:0x93B0)+f,w,h,0,16*N*N,in);
        glTexParameteri(GL_TEXTURE_2D,GL_TEXTURE_MAX_LEVEL,0);
        glGetTexImage(GL_TEXTURE_2D,0,GL_RGBA,GL_UNSIGNED_BYTE,want);
        if (glGetError()) { puts("SKIP: GL error"); return 0; }
        clock_t c=clock();
        for (int y=0;y<N;y++) astc_row(in+16*N*y,bw,bh,srgb,w,h-y*bh<bh?h-y*bh:bh,got+4L*w*y*bh,4L*w);
        double s=(double)(clock()-c)/CLOCKS_PER_SEC;
        long wrong=0,error=0; int worst=0,first=-1;
        for (long i=0;i<(long)w*h;i++) {
            int d=0;
            for (int k=0;k<4;k++) { int e=abs(want[4*i+k]-got[4*i+k]); if (e>d) d=e; }
            if (d>worst) worst=d;
            if (d>1 && !wrong++) first=i;
            error+=!memcmp(want+4*i,"\xff\0\xff\xff",4);
        }
        printf("%2dx%-2d %s: max diff %d, wrong %ld, error blocks %.0f%%, %.0f Mtexel/s",bw,bh,srgb?"srgb":"unorm",
               worst,wrong,100.0*error/w/h,w*(double)h/s/1e6);
        if (wrong && getenv("SHOW")) for (int i=0,k=0;i<w*h && k<12;i+=bw) if (i/w%bh==0 && i%w/bw*bw==i%w && abs(want[4*i]-got[4*i])+abs(want[4*i+1]-got[4*i+1])>2) {
            uint32_t v; memcpy(&v,in+16*(i/w/bh*N+i%w/bw),4); k++;
            printf("\n  mode %03x parts %d cem %d/%d want %d,%d,%d,%d got %d,%d,%d,%d",v&0x7ff,(v>>11&3)+1,v>>13&15,v>>23&63,
                want[4*i],want[4*i+1],want[4*i+2],want[4*i+3],got[4*i],got[4*i+1],got[4*i+2],got[4*i+3]); }
        if (wrong) printf(", first in block %d mode %03x",first/w/bh*N+first%w/bw,*(uint16_t*)(in+16*(first/w/bh*N+first%w/bw))&0x7ff);
        puts("");
        failed|=wrong!=0;
        glDeleteTextures(1,&t); free(want); free(got);
    }
    return failed;
}
