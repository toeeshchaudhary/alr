// ASTC LDR (2D footprint) block decoder: 16 bytes in, RGBA8 out. Follows the Khronos Data Format
// specification, chapter "ASTC Compressed Texture Image Formats". Invalid blocks and partitions
// with HDR endpoints decode to magenta, as on LDR hardware. Checked by tests/astc_test.c.
#pragma once
#include <stdint.h>
#include <string.h>

typedef struct { uint8_t trits, quints, bits; } AstcQuant;
// Weights use the first 12 ranges, colours all of them.
static const AstcQuant astc_quant[21]={
    {0,0,1},{1,0,0},{0,0,2},{0,1,0},{1,0,1},{0,0,3},{0,1,1},{1,0,2},{0,0,4},{0,1,2},{1,0,3},{0,0,5},
    {0,1,3},{1,0,4},{0,0,6},{0,1,4},{1,0,5},{0,0,7},{0,1,5},{1,0,6},{0,0,8}};
static uint8_t astc_trits[256][5],astc_quints[128][3];
static uint8_t astc_color[21][256],astc_weight[12][32]; // unquantised, by encoded value

static void astc_init(void) {
    for (int T=0;T<256;T++) {
        int C,t[5];
        if (((T>>2)&7)==7) { C=((T>>5)&7)<<2|(T&3); t[4]=t[3]=2; }
        else {
            C=T&31;
            if (((T>>5)&3)==3) { t[4]=2; t[3]=T>>7; } else { t[4]=T>>7; t[3]=(T>>5)&3; }
        }
        if ((C&3)==3) { t[2]=2; t[1]=C>>4&1; t[0]=(C>>3&1)<<1|((C>>2&1)&~(C>>3&1)); }
        else if ((C>>2&3)==3) { t[2]=2; t[1]=2; t[0]=C&3; }
        else { t[2]=C>>4&1; t[1]=C>>2&3; t[0]=(C>>1&1)<<1|((C&1)&~(C>>1&1)); }
        for (int i=0;i<5;i++) astc_trits[T][i]=t[i];
    }
    for (int Q=0;Q<128;Q++) {
        int C,q[3];
        if ((Q>>1&3)==3 && (Q>>5&3)==0) {
            q[2]=(Q&1)<<2|((Q>>4&1)&~(Q&1))<<1|((Q>>3&1)&~(Q&1));
            q[1]=q[0]=4;
        } else {
            if ((Q>>1&3)==3) { q[2]=4; C=(Q>>3&3)<<3|(~(Q>>5)&3)<<1|(Q&1); }
            else { q[2]=Q>>5&3; C=Q&31; }
            if ((C&7)==5) { q[1]=4; q[0]=C>>3&3; } else { q[1]=C>>3&3; q[0]=C&7; }
        }
        for (int i=0;i<3;i++) astc_quints[Q][i]=q[i];
    }
    static const int trit_c[7]={0,204,93,44,22,11,5},quint_c[6]={0,113,54,26,13,6};
    for (int q=0;q<21;q++) {
        int n=astc_quant[q].bits,digits=astc_quant[q].trits?3:astc_quant[q].quints?5:1;
        for (int v=0;v<digits<<n;v++) {
            int m=v&((1<<n)-1),D=v>>n,out;
            if (digits==1) {
                out=0;
                for (int have=0;have<8;have+=n) out|=8-n-have>=0?m<<(8-n-have):m>>(n+have-8);
            } else if (!n) continue; // no colour range without bits is ever used
            else {
                int A=m&1?0x1ff:0,B=0,b=m>>1;
                if (digits==3) switch (n) {
                    case 2: B=b*0x116; break;                                          // b000b0bb0
                    case 3: B=b<<7|b<<2|b; break;                                      // cb000cbcb
                    case 4: B=b<<6|b; break;                                           // dcb000dcb
                    case 5: B=b<<5|b>>2; break;                                        // edcb000ed
                    case 6: B=b<<4|b>>4; break;                                        // fedcb000f
                } else switch (n) {
                    case 2: B=b*0x10c; break;                                          // b0000bb00
                    case 3: B=b<<7|b<<1|b>>1; break;                                   // cb0000cbc
                    case 4: B=b<<6|b>>1; break;                                        // dcb0000dc
                    case 5: B=b<<5|b>>3; break;                                        // edcb0000e
                }
                int T=D*(digits==3?trit_c[n]:quint_c[n])+B;
                T^=A;
                out=(A&0x80)|T>>2;
            }
            astc_color[q][v]=out;
        }
    }
    static const int wt_c[4]={0,50,23,11},wq_c[3]={0,28,13};
    static const uint8_t w3[3]={0,32,63},w5[5]={0,16,32,47,63};
    for (int q=0;q<12;q++) {
        int n=astc_quant[q].bits,digits=astc_quant[q].trits?3:astc_quant[q].quints?5:1;
        for (int v=0;v<digits<<n;v++) {
            int m=v&((1<<n)-1),D=v>>n,out;
            if (digits==1) {
                out=0;
                for (int have=0;have<6;have+=n) out|=6-n-have>=0?m<<(6-n-have):m>>(n+have-6);
            } else if (!n) out=digits==3?w3[D]:w5[D];
            else {
                int A=m&1?0x7f:0,B=0,b=m>>1;
                if (digits==3) { if (n==2) B=b*0x45; else if (n==3) B=b<<5|b; }        // b000b0b, cb000cb
                else if (n==2) B=b*0x42;                                               // b0000b0
                int T=D*(digits==3?wt_c[n]:wq_c[n])+B;
                T^=A;
                out=(A&0x20)|T>>2;
            }
            astc_weight[q][v]=out>32?out+1:out;
        }
    }
}

typedef struct { uint64_t lo,hi; } AstcBits;
static inline unsigned astc_get(const AstcBits *b,unsigned at,unsigned n) {
    if (!n || at>=128) return 0;
    uint64_t v=at>=64?b->hi>>(at-64):at?b->lo>>at|b->hi<<(64-at):b->lo;
    return (unsigned)(v&((1ULL<<n)-1));
}
static inline int astc_ise_bits(int n,int q) {
    const AstcQuant *a=&astc_quant[q];
    return n*a->bits+(a->trits?(8*n+4)/5:a->quints?(7*n+2)/3:0);
}
// Integer sequence: n values starting at bit `at`. Bits past the sequence's end read as zero.
static void astc_ise(const AstcBits *b,unsigned at,int n,int q,uint8_t *out) {
    unsigned bits=astc_quant[q].bits,end=at+astc_ise_bits(n,q);
#define NEXT(w) (take=at>=end?0:end-at<(w)?end-at:(w),value=astc_get(b,at,take),at+=(w),value)
    unsigned take,value;
    if (astc_quant[q].trits) {
        static const uint8_t width[5]={2,2,1,2,1},shift[5]={0,2,4,5,7};
        for (int i=0;i<n;i+=5) {
            unsigned T=0,m[5];
            for (int j=0;j<5;j++) { m[j]=NEXT(bits); T|=NEXT(width[j])<<shift[j]; }
            for (int j=0;j<5 && i+j<n;j++) out[i+j]=astc_trits[T][j]<<bits|m[j];
        }
    } else if (astc_quant[q].quints) {
        static const uint8_t width[3]={3,2,2},shift[3]={0,3,5};
        for (int i=0;i<n;i+=3) {
            unsigned Q=0,m[3];
            for (int j=0;j<3;j++) { m[j]=NEXT(bits); Q|=NEXT(width[j])<<shift[j]; }
            for (int j=0;j<3 && i+j<n;j++) out[i+j]=astc_quints[Q][j]<<bits|m[j];
        }
    } else for (int i=0;i<n;i++) out[i]=NEXT(bits);
#undef NEXT
}

static inline int astc_clamp(int v) { return v<0?0:v>255?255:v; }
static inline void astc_set(int *e,int r,int g,int b,int a) {
    e[0]=astc_clamp(r); e[1]=astc_clamp(g); e[2]=astc_clamp(b); e[3]=astc_clamp(a);
}
static inline void astc_contract(int *e,int r,int g,int b,int a) { astc_set(e,(r+b)>>1,(g+b)>>1,b,a); }
static inline void astc_transfer(int *a,int *b) {
    *b=*b>>1|(*a&0x80);
    *a=*a>>1&0x3f;
    if (*a&0x20) *a-=0x40;
}
static void astc_endpoints(int mode,const uint8_t *in,int e[2][4]) {
    int v[8]={0};
    for (int i=0;i<(mode/4+1)*2;i++) v[i]=in[i];
    int a0=255,a1=255;
    switch (mode) {
    case 0: astc_set(e[0],v[0],v[0],v[0],255); astc_set(e[1],v[1],v[1],v[1],255); return;
    case 1: {
        int l=v[0]>>2|(v[1]&0xc0),h=l+(v[1]&0x3f);
        astc_set(e[0],l,l,l,255); astc_set(e[1],h,h,h,255);
        return;
    }
    case 4: astc_set(e[0],v[0],v[0],v[0],v[2]); astc_set(e[1],v[1],v[1],v[1],v[3]); return;
    case 5:
        astc_transfer(&v[1],&v[0]); astc_transfer(&v[3],&v[2]);
        astc_set(e[0],v[0],v[0],v[0],v[2]);
        astc_set(e[1],v[0]+v[1],v[0]+v[1],v[0]+v[1],v[2]+v[3]);
        return;
    case 10: a0=v[4]; a1=v[5]; /* fallthrough */
    case 6:
        astc_set(e[0],v[0]*v[3]>>8,v[1]*v[3]>>8,v[2]*v[3]>>8,a0);
        astc_set(e[1],v[0],v[1],v[2],a1);
        return;
    case 12: a0=v[6]; a1=v[7]; /* fallthrough */
    case 8:
        if (v[1]+v[3]+v[5]>=v[0]+v[2]+v[4]) {
            astc_set(e[0],v[0],v[2],v[4],a0); astc_set(e[1],v[1],v[3],v[5],a1);
        } else {
            astc_contract(e[0],v[1],v[3],v[5],a1); astc_contract(e[1],v[0],v[2],v[4],a0);
        }
        return;
    case 13: astc_transfer(&v[7],&v[6]); a0=v[6]; a1=v[6]+v[7]; /* fallthrough */
    case 9:
        astc_transfer(&v[1],&v[0]); astc_transfer(&v[3],&v[2]); astc_transfer(&v[5],&v[4]);
        if (v[1]+v[3]+v[5]>=0) {
            astc_set(e[0],v[0],v[2],v[4],a0); astc_set(e[1],v[0]+v[1],v[2]+v[3],v[4]+v[5],a1);
        } else {
            astc_contract(e[0],v[0]+v[1],v[2]+v[3],v[4]+v[5],a1); astc_contract(e[1],v[0],v[2],v[4],a0);
        }
        return;
    default: astc_set(e[0],255,0,255,255); astc_set(e[1],255,0,255,255); // HDR
    }
}

static void astc_partitions(int seed,int count,int bw,int bh,uint8_t *out) {
    uint32_t p=(uint32_t)seed+(count-1)*1024;
    p^=p>>15; p-=p<<17; p+=p<<7; p+=p<<4; p^=p>>5; p+=p<<16; p^=p>>7; p^=p>>3; p^=p<<6; p^=p>>17;
    int s[8],sh1,sh2;
    for (int i=0;i<8;i++) { s[i]=p>>(4*i)&15; s[i]*=s[i]; }
    if (seed&1) { sh1=seed&2?4:5; sh2=count==3?6:5; } else { sh1=count==3?6:5; sh2=seed&2?4:5; }
    for (int i=0;i<8;i++) s[i]>>=i&1?sh2:sh1;
    int scale=bw*bh<31?2:1;
    for (int y=0;y<bh;y++) for (int x=0;x<bw;x++) {
        int X=x*scale,Y=y*scale;
        int a=(s[0]*X+s[1]*Y+(p>>14))&63,b=(s[2]*X+s[3]*Y+(p>>10))&63;
        int c=count<3?0:(s[4]*X+s[5]*Y+(p>>6))&63,d=count<4?0:(s[6]*X+s[7]*Y+(p>>2))&63;
        out[y*bw+x]=a>=b && a>=c && a>=d?0:b>=c && b>=d?1:c>=d?2:3;
    }
}

static int astc_try(const uint8_t *block,int bw,int bh,int srgb,uint8_t *out /* bw*bh RGBA */) {
    AstcBits b;
    memcpy(&b,block,16);
    unsigned mode=b.lo&0x7ff;
    int texels=bw*bh;
    if ((mode&0x1ff)==0x1fc) { // one colour
        unsigned s0=b.lo>>12&0x1fff,s1=b.lo>>25&0x1fff,t0=b.lo>>38&0x1fff,t1=b.lo>>51&0x1fff;
        if (mode&0x200) return 0;
        if ((s0&s1&t0&t1)!=0x1fff && (s0>=s1 || t0>=t1)) return 0;
        uint8_t c[4];
        for (int i=0;i<4;i++) {
            uint32_t v=b.hi>>(16*i)&0xffff;
            c[i]=srgb?v>>8:(v*255+32767)/65535;
        }
        for (int i=0;i<texels;i++) memcpy(out+4*i,c,4);
        return 1;
    }
    int R=mode>>4&1,A=mode>>5&3,H=mode>>9&1,dual=mode>>10&1,N,M;
    if (mode&3) {
        int B=mode>>7&3;
        R|=(mode&3)<<1;
        switch (mode>>2&3) {
        case 0: N=B+4; M=A+2; break;
        case 1: N=B+8; M=A+2; break;
        case 2: N=A+2; M=B+8; break;
        default: if (mode&0x100) { N=(B&1)+2; M=A+2; } else { N=A+2; M=(B&1)+6; }
        }
    } else {
        R|=(mode>>2&3)<<1;
        if (!(mode>>2&3)) return 0;
        switch (mode>>7&3) {
        case 0: N=12; M=A+2; break;
        case 1: N=A+2; M=12; break;
        case 2: N=A+6; M=(mode>>9&3)+6; dual=H=0; break;
        default: if (A==0) { N=6; M=10; } else if (A==1) { N=10; M=6; } else return 0;
        }
    }
    int wq=R-2+6*H,planes=dual+1,weights=N*M*planes;
    if (R<2 || weights>64 || N>bw || M>bh) return 0;
    int wbits=astc_ise_bits(weights,wq);
    if (wbits<24 || wbits>96) return 0;

    int parts=(b.lo>>11&3)+1,cem[4],at,extra=0;
    if (parts==4 && dual) return 0;
    if (parts==1) { cem[0]=b.lo>>13&15; at=17; }
    else {
        unsigned t=astc_get(&b,23,6);
        at=29;
        if (!(t&3)) for (int i=0;i<parts;i++) cem[i]=t>>2;
        else {
            extra=3*parts-4;
            t|=astc_get(&b,128-wbits-extra,extra)<<6;
            int base=(t&3)-1;
            for (int i=0;i<parts;i++) cem[i]=(((t>>(2+i))&1)+base)<<2|(t>>(2+parts+2*i)&3);
        }
    }
    int values=0;
    for (int i=0;i<parts;i++) values+=(cem[i]/4+1)*2;
    int room=128-at-wbits-extra-(dual?2:0),cq=20;
    if (values>18) return 0;
    while (cq>=4 && astc_ise_bits(values,cq)>room) cq--;
    if (cq<4) return 0;
    uint8_t raw[24],w[2][64+16];
    astc_ise(&b,at,values,cq,raw);
    for (int i=0;i<values;i++) raw[i]=astc_color[cq][raw[i]];
    int ends[4][2][4];
    for (int i=0,v=0;i<parts;v+=(cem[i]/4+1)*2,i++) astc_endpoints(cem[i],raw+v,ends[i]);

    AstcBits r; // weights are stored from the top, bit-reversed
    r.lo=__builtin_bswap64(b.hi); r.hi=__builtin_bswap64(b.lo);
#define REV(v,m,s) v=(v>>s&m)|(v&m)<<s
    REV(r.lo,0x5555555555555555ULL,1); REV(r.lo,0x3333333333333333ULL,2); REV(r.lo,0x0f0f0f0f0f0f0f0fULL,4);
    REV(r.hi,0x5555555555555555ULL,1); REV(r.hi,0x3333333333333333ULL,2); REV(r.hi,0x0f0f0f0f0f0f0f0fULL,4);
#undef REV
    uint8_t grid[64];
    astc_ise(&r,0,weights,wq,grid);
    memset(w,0,sizeof w);
    for (int i=0;i<weights;i++) w[i%planes][i/planes]=astc_weight[wq][grid[i]];
    int second=dual?(int)astc_get(&b,128-wbits-extra-2,2):-1;
    uint8_t part[144];
    if (parts>1) astc_partitions(astc_get(&b,13,10),parts,bw,bh,part);
    int base[4][4],delta[4][4];
    for (int i=0;i<parts;i++) for (int c=0;c<4;c++) {
        int lo=ends[i][0][c],hi=ends[i][1][c];
        lo=srgb?lo<<8|0x80:lo*257;
        hi=srgb?hi<<8|0x80:hi*257;
        base[i][c]=lo*64+32;
        delta[i][c]=hi-lo;
    }
    int ds=(1024+bw/2)/(bw-1),dt=(1024+bh/2)/(bh-1),direct=N==bw && M==bh;
    for (int y=0;y<bh;y++) {
        int gt=(dt*y*(M-1)+32)>>6,jt=gt>>4,ft=gt&15;
        for (int x=0;x<bw;x++,out+=4) {
            int weight[2];
            if (direct) for (int k=0;k<planes;k++) weight[k]=w[k][y*N+x];
            else {
                int gs=(ds*x*(N-1)+32)>>6,js=gs>>4,fs=gs&15,v=js+jt*N;
                int w11=(fs*ft+8)>>4,w10=ft-w11,w01=fs-w11,w00=16-fs-ft+w11;
                for (int k=0;k<planes;k++)
                    weight[k]=(w[k][v]*w00+w[k][v+1]*w01+w[k][v+N]*w10+w[k][v+N+1]*w11+8)>>4;
            }
            int p=parts>1?part[y*bw+x]:0;
            for (int c=0;c<4;c++) {
                unsigned v=(unsigned)(base[p][c]+delta[p][c]*weight[c==second])>>6;
                out[c]=srgb?v>>8:(v*255+32767)/65535;
            }
        }
    }
    return 1;
}
static void astc_block(const uint8_t *block,int bw,int bh,int srgb,uint8_t *out) {
    static const uint8_t bad[4]={255,0,255,255};
    if (!astc_try(block,bw,bh,srgb,out)) for (int i=0;i<bw*bh;i++) memcpy(out+4*i,bad,4);
}
// One row of blocks, clipped to w x h texels, into `out` with `pitch` bytes per texel row.
static void astc_row(const uint8_t *in,int bw,int bh,int srgb,unsigned w,unsigned h,uint8_t *out,size_t pitch) {
    uint8_t px[144*4];
    for (unsigned x=0;x<w;x+=bw,in+=16) {
        unsigned n=w-x<(unsigned)bw?w-x:(unsigned)bw;
        if (x && !memcmp(in,in-16,16)) ; // same block again
        else astc_block(in,bw,bh,srgb,px);
        for (unsigned y=0;y<h;y++) memcpy(out+y*pitch+4*x,px+4*bw*y,4*n);
    }
}
