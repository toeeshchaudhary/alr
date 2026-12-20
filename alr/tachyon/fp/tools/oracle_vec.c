/* vector oracle: input 112 bytes:
 *   u32 insn, fpcr, fpsr, nzcv; then 6 x 16-byte vectors for q0..q5.
 * output 32 bytes: q0[16], fpsr u32, nzcv u32, pad[2].
 */
typedef unsigned long u64; typedef unsigned int u32; typedef long i64;
static inline i64 sys_write(int fd,const void*b,u64 n){register i64 x0 asm("x0")=fd;register const void*x1 asm("x1")=b;register u64 x2 asm("x2")=n;register i64 x8 asm("x8")=64;asm volatile("svc #0":"+r"(x0):"r"(x1),"r"(x2),"r"(x8):"memory");return x0;}
static inline i64 sys_read(int fd,void*b,u64 n){register i64 x0 asm("x0")=fd;register void*x1 asm("x1")=b;register u64 x2 asm("x2")=n;register i64 x8 asm("x8")=63;asm volatile("svc #0":"+r"(x0):"r"(x1),"r"(x2),"r"(x8):"memory");return x0;}
static inline void sys_exit(int c){register i64 x0 asm("x0")=c;register i64 x8 asm("x8")=93;asm volatile("svc #0"::"r"(x0),"r"(x8):"memory");__builtin_unreachable();}
static inline i64 sys_mmap(void*a,u64 l,int p,int f,int fd,u64 o){register i64 x0 asm("x0")=(i64)a;register u64 x1 asm("x1")=l;register u64 x2 asm("x2")=(u64)p;register u64 x3 asm("x3")=(u64)f;register i64 x4 asm("x4")=fd;register u64 x5 asm("x5")=o;register i64 x8 asm("x8")=222;asm volatile("svc #0":"+r"(x0):"r"(x1),"r"(x2),"r"(x3),"r"(x4),"r"(x5),"r"(x8):"memory");return x0;}
struct Out { unsigned char q0[16]; u32 fpsr; u32 nzcv; u32 pad[2]; };
__attribute__((noinline)) void exec_vec(void *fn, void *in, struct Out *o);
__asm__(
".arch armv8.2-a+fp16+dotprod+crypto\n"
".text\n"
".global exec_vec\n"
"exec_vec:\n"
" stp x29,x30,[sp,#-16]!\n"
" stp x19,x20,[sp,#-16]!\n"
" mov x19,x2\n"
" ldp q0,q1,[x1]\n"
" ldp q2,q3,[x1,#32]\n"
" ldp q4,q5,[x1,#64]\n"
" blr x0\n"
" str q0,[x19]\n"
" mrs x5,fpsr\n"
" mrs x6,nzcv\n"
" str w5,[x19,#16]\n"
" str w6,[x19,#20]\n"
" ldp x19,x20,[sp],#16\n"
" ldp x29,x30,[sp],#16\n"
" ret\n");
static int rfull(int fd,unsigned char*b,int n){int g=0;while(g<n){i64 r=sys_read(fd,b+g,(u64)(n-g));if(r<=0)return g;g+=(int)r;}return g;}
void _start(void){
 u64 page=(u64)sys_mmap(0,4096,7,0x22,-1,0); u32*code=(u32*)page;
 unsigned char in[112]; struct Out ob[32]; int on=0;
 for(;;){
   if(rfull(0,in,112)!=112) break;
   u32*iw=(u32*)in;
   if(code[0]!=iw[0]){
     code[0]=iw[0]; code[1]=0xD65F03C0u;
     asm volatile("dsb ish\n ic ivau, %0\n dsb ish\n isb"::"r"(page):"memory");
   }
   u64 fpcr=iw[1],fpsr=iw[2],nzcv=iw[3];
   asm volatile("msr fpcr,%0\n msr fpsr,%1\n msr nzcv,%2"::"r"(fpcr),"r"(fpsr),"r"(nzcv));
   exec_vec((void*)page, in+16, &ob[on]);
   on++; if(on==32){sys_write(1,ob,32*sizeof(struct Out));on=0;}
 }
 if(on) sys_write(1,ob,(u64)on*sizeof(struct Out));
 sys_exit(0);
}
