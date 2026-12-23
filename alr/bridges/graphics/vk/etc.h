// ETC2 and EAC block decoder: 8 or 16 bytes in, 4x4 texels of RGBA8, R16 or RG16 out. Follows the
// Khronos Data Format specification, chapters "ETC2 Compressed Texture Image Formats" and "EAC".
// Checked by tests/etc_test.c.
#pragma once
#include <stdint.h>
#include <string.h>

enum { ETC_RGB=1, ETC_RGBA1, ETC_RGBA8, EAC_R, EAC_R_SIGNED, EAC_RG, EAC_RG_SIGNED };

static inline uint64_t etc_load(const uint8_t *p) {
    uint64_t v;
    memcpy(&v,p,8);
    return __builtin_bswap64(v);
}
static inline int etc_clamp(int v,int lo,int hi) { return v<lo?lo:v>hi?hi:v; }
static inline void etc_put(uint8_t *px,const int *c,int add) {
    for (int k=0;k<3;k++) px[k]=etc_clamp(c[k]+add,0,255);
    px[3]=255;
}
static void etc_rgb(uint64_t b,int punch,uint8_t *out) { // punch: 1-bit alpha
    static const uint8_t table[8][2]={{2,8},{5,17},{9,29},{13,42},{18,60},{24,80},{33,106},{47,183}};
    static const uint8_t dist[8]={3,6,11,16,23,32,41,64};
#define F(at,n) ((int)(b>>(at)&((1u<<(n))-1)))
#define X4(v) ((v)*17)
    int differential=punch || F(33,1),holes=punch && !F(33,1);
    int c[2][3],mode=0; // 1: T, 2: H, 3: planar
    for (int k=0;k<3;k++) {
        int at=59-8*k;
        if (!differential) { c[0][k]=X4(F(at+1,4)); c[1][k]=X4(F(at-3,4)); continue; }
        int one=F(at,5),two=one+(F(at-3,3)^4)-4;
        if ((two<0 || two>31) && !mode) mode=k+1;
        c[0][k]=one<<3|one>>2;
        c[1][k]=(two&31)<<3|(two&31)>>2;
    }
    if (mode==3) {
        int o[3]={F(57,6),F(56,1)<<6|F(49,6),F(48,1)<<5|F(43,2)<<3|F(39,3)};
        int h[3]={F(34,5)<<1|F(32,1),F(25,7),F(19,6)},v[3]={F(13,6),F(6,7),F(0,6)};
        for (int k=0;k<3;k++) {
            int up=k==1?1:2,down=k==1?6:4;
            o[k]=o[k]<<up|o[k]>>down; h[k]=h[k]<<up|h[k]>>down; v[k]=v[k]<<up|v[k]>>down;
        }
        for (int y=0;y<4;y++) for (int x=0;x<4;x++) {
            uint8_t *px=out+16*y+4*x;
            for (int k=0;k<3;k++) px[k]=etc_clamp((x*(h[k]-o[k])+y*(v[k]-o[k])+4*o[k]+2)>>2,0,255);
            px[3]=255;
        }
        return;
    }
    uint8_t paint[2][4][4]; // by half and texel index
    if (mode) {
        int a[3],d[3],step;
        if (mode==1) {
            a[0]=F(59,2)<<2|F(56,2); a[1]=F(52,4); a[2]=F(48,4);
            d[0]=F(44,4); d[1]=F(40,4); d[2]=F(36,4);
            step=dist[F(34,2)<<1|F(32,1)];
        } else {
            a[0]=F(59,4); a[1]=F(56,3)<<1|F(52,1); a[2]=F(51,1)<<3|F(47,3);
            d[0]=F(43,4); d[1]=F(39,4); d[2]=F(35,4);
            step=dist[F(34,1)<<2|F(32,1)<<1|((a[0]<<8|a[1]<<4|a[2])>=(d[0]<<8|d[1]<<4|d[2]))];
        }
        for (int k=0;k<3;k++) { a[k]=X4(a[k]); d[k]=X4(d[k]); }
        etc_put(paint[0][0],a,mode==1?0:step);
        etc_put(paint[0][1],mode==1?d:a,mode==1?step:-step);
        etc_put(paint[0][2],d,mode==1?0:step);
        etc_put(paint[0][3],d,-step);
        memcpy(paint[1],paint[0],16);
    } else for (int i=0;i<2;i++) {
        const uint8_t *t=table[i?F(34,3):F(37,3)];
        etc_put(paint[i][0],c[i],holes?0:t[0]);
        etc_put(paint[i][1],c[i],t[1]);
        etc_put(paint[i][2],c[i],-t[0]);
        etc_put(paint[i][3],c[i],-t[1]);
    }
    if (holes) memset(paint[0][2],0,4),memset(paint[1][2],0,4);
    int flip=F(32,1);
    for (int x=0;x<4;x++) for (int y=0;y<4;y++) {
        int i=4*x+y;
        memcpy(out+16*y+4*x,paint[flip?y>>1:x>>1][F(i+16,1)<<1|F(i,1)],4);
    }
#undef F
#undef X4
}
static const int8_t eac_table[16][8]={
    {-3,-6,-9,-15,2,5,8,14},{-3,-7,-10,-13,2,6,9,12},{-2,-5,-8,-13,1,4,7,12},{-2,-4,-6,-13,1,3,5,12},
    {-3,-6,-8,-12,2,5,7,11},{-3,-7,-9,-11,2,6,8,10},{-4,-7,-8,-11,3,6,7,10},{-3,-5,-8,-11,2,4,7,10},
    {-2,-6,-8,-10,1,5,7,9},{-2,-5,-8,-10,1,4,7,9},{-2,-4,-8,-10,1,3,7,9},{-2,-5,-7,-10,1,4,6,9},
    {-3,-4,-7,-10,2,3,6,9},{-1,-2,-3,-10,0,1,2,9},{-4,-6,-8,-9,3,5,7,8},{-3,-5,-7,-9,2,4,6,8}};
static inline int eac_modifier(uint64_t b,int x,int y) { return eac_table[b>>48&15][b>>(45-3*(4*x+y))&7]; }
static void eac_alpha(uint64_t b,uint8_t *out) {
    int base=b>>56,mul=b>>52&15;
    for (int y=0;y<4;y++) for (int x=0;x<4;x++) out[16*y+4*x+3]=etc_clamp(base+eac_modifier(b,x,y)*mul,0,255);
}
// One channel of 11 bits, widened to 16; texels are `step` bytes apart.
static void eac_channel(uint64_t b,int is_signed,uint8_t *out,int step) {
    int base=b>>56,mul=b>>52&15;
    mul=mul?8*mul:1;
    if (is_signed) base=base<128?base:base==128?-127:base-256;
    for (int y=0;y<4;y++) for (int x=0;x<4;x++) {
        int m=eac_modifier(b,x,y)*mul;
        uint16_t v;
        if (is_signed) {
            int s=etc_clamp(base*8+m,-1023,1023),a=s<0?-s:s;
            a=a<<5|a>>5;
            v=(uint16_t)(s<0?-a:a);
        } else {
            int u=etc_clamp(base*8+4+m,0,2047);
            v=u<<5|u>>6;
        }
        memcpy(out+(4*y+x)*step,&v,2);
    }
}
static inline int etc_block_bytes(int kind) { return kind==ETC_RGBA8 || kind>=EAC_RG?16:8; }
static inline int etc_texel_bytes(int kind) { return kind==EAC_R || kind==EAC_R_SIGNED?2:4; }
static void etc_block(const uint8_t *in,int kind,uint8_t *out) { // out: 4 rows, packed
    switch (kind) {
        case ETC_RGB: etc_rgb(etc_load(in),0,out); break;
        case ETC_RGBA1: etc_rgb(etc_load(in),1,out); break;
        case ETC_RGBA8: etc_rgb(etc_load(in+8),0,out); eac_alpha(etc_load(in),out); break;
        case EAC_R: case EAC_R_SIGNED: eac_channel(etc_load(in),kind==EAC_R_SIGNED,out,2); break;
        default:
            eac_channel(etc_load(in),kind==EAC_RG_SIGNED,out,4);
            eac_channel(etc_load(in+8),kind==EAC_RG_SIGNED,out+2,4);
    }
}
// One row of blocks, clipped to w x h texels, into `out` with `pitch` bytes per texel row.
static void etc_row(const uint8_t *in,int kind,unsigned w,unsigned h,uint8_t *out,size_t pitch) {
    unsigned size=etc_block_bytes(kind),texel=etc_texel_bytes(kind);
    uint8_t px[64];
    for (unsigned x=0;x<w;x+=4,in+=size) {
        unsigned n=w-x<4?w-x:4;
        if (!x || memcmp(in,in-size,size)) etc_block(in,kind,px); // else the same block again
        for (unsigned y=0;y<h;y++) memcpy(out+y*pitch+texel*x,px+4*texel*y,texel*n);
    }
}
