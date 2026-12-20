/* AArch64 FP/NEON instruction oracle. Reads 40-byte records from stdin:
 *   { u32 insn; u32 fpcr; u32 fpsr; u32 nzcv; u64 a; u64 b; u64 c; }
 * Writes 32-byte records to stdout:
 *   { u64 x0; u64 d0; u32 fpsr; u32 nzcv; u32 pad0; u32 pad1; }
 * ex_raw sets d0,d1,d2 from a,b,c (and leaves x1,x2,x3 = a,b,c), executes
 * `insn; ret`, captures x0, d0, fpsr, nzcv.
 */
typedef unsigned long u64; typedef unsigned int u32; typedef long i64;
static inline i64 sys_write(int fd, const void *buf, u64 n) { register i64 x0 asm("x0")=fd; register const void* x1 asm("x1")=buf; register u64 x2 asm("x2")=n; register i64 x8 asm("x8")=64; asm volatile("svc #0":"+r"(x0):"r"(x1),"r"(x2),"r"(x8):"memory"); return x0; }
static inline i64 sys_read(int fd, void *buf, u64 n) { register i64 x0 asm("x0")=fd; register void* x1 asm("x1")=buf; register u64 x2 asm("x2")=n; register i64 x8 asm("x8")=63; asm volatile("svc #0":"+r"(x0):"r"(x1),"r"(x2),"r"(x8):"memory"); return x0; }
static inline void sys_exit(int code) { register i64 x0 asm("x0")=code; register i64 x8 asm("x8")=93; asm volatile("svc #0"::"r"(x0),"r"(x8):"memory"); __builtin_unreachable(); }
static inline i64 sys_mmap(void *addr, u64 len, int prot, int flags, int fd, u64 off) {
  register i64 x0 asm("x0")=(i64)addr; register u64 x1 asm("x1")=len; register u64 x2 asm("x2")=(u64)prot; register u64 x3 asm("x3")=(u64)flags; register i64 x4 asm("x4")=fd; register u64 x5 asm("x5")=off; register i64 x8 asm("x8")=222;
  asm volatile("svc #0":"+r"(x0):"r"(x1),"r"(x2),"r"(x3),"r"(x4),"r"(x5),"r"(x8):"memory"); return x0;
}
struct Resp { u64 r0; u64 r1; u32 fpsr; u32 nzcv; u32 pad[2]; };
__attribute__((noinline)) void exec_raw(void *fn, u64 a, u64 b, u64 c, struct Resp *out);
__asm__(
".arch armv8.2-a+fp16+dotprod\n"
".text\n"
".global exec_raw\n"
"exec_raw:\n"
"  stp x29,x30,[sp,#-16]!\n"
"  fmov d0,x1\n"
"  fmov d1,x2\n"
"  fmov d2,x3\n"
"  blr x0\n"
"  fmov x5,d0\n"
"  mrs x6,fpsr\n"
"  mrs x7,nzcv\n"
"  str x0,[x4]\n"
"  str x5,[x4,#8]\n"
"  str w6,[x4,#16]\n"
"  str w7,[x4,#20]\n"
"  ldp x29,x30,[sp],#16\n"
"  ret\n");
static int read_full(int fd, unsigned char *buf, int n) {
  int got = 0;
  while (got < n) { i64 r = sys_read(fd, buf + got, (u64)(n - got)); if (r <= 0) return got; got += (int)r; }
  return got;
}
void _start(void) {
  u64 page = (u64)sys_mmap(0, 4096, 7, 0x22, -1, 0);
  u32 *code = (u32*)page;
  unsigned char in[40];
  struct Resp outbuf[64];
  int outn = 0;
  for (;;) {
    int got = read_full(0, in, 40);
    if (got != 40) break;
    u32 *iw = (u32*)in;
    u64 *ab = (u64*)(in + 16);
    if (code[0] != iw[0]) {
      code[0] = iw[0];
      code[1] = 0xD65F03C0u; /* ret */
      asm volatile("dsb ish\n ic ivau, %0\n dsb ish\n isb" :: "r"((u64)page) : "memory");
    }
    struct Resp *r = &outbuf[outn];
    u64 fpcr = iw[1], fpsr = iw[2], nzcv = iw[3];
    asm volatile("msr fpcr,%0\n msr fpsr,%1\n msr nzcv,%2" :: "r"(fpcr), "r"(fpsr), "r"(nzcv));
    exec_raw((void*)page, ab[0], ab[1], ab[2], r);
    outn++;
    if (outn == 64) { sys_write(1, outbuf, 64 * sizeof(struct Resp)); outn = 0; }
  }
  if (outn) sys_write(1, outbuf, (u64)outn * sizeof(struct Resp));
  sys_exit(0);
}
