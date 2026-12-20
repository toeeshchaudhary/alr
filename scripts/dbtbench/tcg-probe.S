/*
 * tcg-probe.S — standalone freestanding AArch64 hot-loop probe for QEMU TCG.
 *
 * Purpose
 * -------
 * Isolate QEMU user-mode DBT costs for hot loops whose branch shape is the
 * only intended difference:
 *
 *   variant 0  counted-branch        : add, subs, nop, b.ne        (1 cond. branch / iter)
 *   variant 1  indirect-branch       : add, subs, csel, br xN      (1 indirect branch / iter)
 *   variant 2  counted-branch-call   : bl leaf, subs, nop, b.ne    (leaf does the add, ret)
 *   variant 3  indirect-branch-call  : bl leaf, subs, csel, br xN  (leaf does the add, ret)
 *
 * All four run exactly the same trip count (N = 1,000,000) and perform the
 * same arithmetic work per iteration (acc += counter).  Variants 0 and 1 have
 * the same four-instruction body; variants 2 and 3 are identical to them
 * except the add is done inside a guest leaf function reached with bl/ret.
 * The nop in variants 0 and 2 only equalises the per-iteration instruction
 * count so the branch kind is the primary variable.
 *
 * Determinism / self-check
 * ------------------------
 * For all four variants the checksum printed is
 *     sum_{k=N..1} k = N*(N+1)/2 = 500000500000 = 0x746A5A2920.
 * The program verifies every checksum against that constant and against each
 * other.  Output timings vary with host load; checksums do not.  Exit status
 * is 0 only when all checksums match.
 *
 * Syscalls (AArch64 Linux ABI, generic unistd numbers, no libc):
 *     write(64), clock_gettime(113, CLOCK_MONOTONIC = 1), exit_group(94).
 * struct timespec is 16 bytes: { s64 tv_sec; s64 tv_nsec; }.
 *
 * Build (cross toolchain, no libc, no start files):
 *     aarch64-linux-gnu-gcc -nostdlib -static -no-pie \
 *         -o /tmp/tcg-probe scripts/dbtbench/tcg-probe.S
 *   or:
 *     aarch64-linux-gnu-as -o /tmp/tcg-probe.o scripts/dbtbench/tcg-probe.S
 *     aarch64-linux-gnu-ld -static -o /tmp/tcg-probe /tmp/tcg-probe.o
 *
 * Run natively on AArch64 Linux:
 *     /tmp/tcg-probe
 *
 * Run under QEMU user-mode DBT (target QEMU 11.1.4), one model per run:
 *     qemu-aarch64 -cpu max         /tmp/tcg-probe
 *     qemu-aarch64 -cpu cortex-a72  /tmp/tcg-probe
 *     qemu-aarch64 -cpu cortex-a76  /tmp/tcg-probe
 * No -L / sysroot is needed because the binary is static and uses no libc.
 *
 * Output (one line per variant, then a verdict):
 *     counted-branch         checksum=500000500000 ns=<elapsed>
 *     indirect-branch        checksum=500000500000 ns=<elapsed>
 *     counted-branch-call    checksum=500000500000 ns=<elapsed>
 *     indirect-branch-call   checksum=500000500000 ns=<elapsed>
 *     tcg-probe: all checksums matched
 *
 * Limitations
 * -----------
 * Single-threaded, single-core, fixed compile-time trip count, user-mode
 * only.  It measures branch-handling and call/return translation under QEMU
 * TCG; it is not a full benchmark and gives no statistical treatment.  A
 * checksum mismatch means the probe itself is broken and its timings should
 * be discarded.  Host contention makes timings noisy; compare medians across
 * repeated runs, never a single pair.
 */

/* Set --defsym via the assembler for the x16 dispatch variant. */
    .macro DISPATCH
    .ifdef USE_X16
    csel x16, x4, x5, ne
    br x16
    .else
    csel x6, x4, x5, ne
    br x6
    .endif
    .endm

    .set SYS_write, 64
    .set SYS_exit_group, 94
    .set SYS_clock_gettime, 113
    .set CLOCK_MONOTONIC, 1
    .set NAME_LEN, 22           /* all four variant names are 22 bytes */

/* N = 1,000,000 = 0xF4240 */
    .macro SET_ITERS reg
    movz \reg, #0x4240
    movk \reg, #0xF, lsl #16
    .endm

/* clock_gettime(CLOCK_MONOTONIC, ts0) */
    .macro TIME_START
    mov x0, #CLOCK_MONOTONIC
    adrp x1, ts0
    add x1, x1, :lo12:ts0
    mov x8, #SYS_clock_gettime
    svc #0
    cbnz x0, .Lclock_failed
    .endm

/*
 * clock_gettime(CLOCK_MONOTONIC, ts1); elapsed ns = (sec1-sec0)*1e9 +
 * (nsec1-nsec0), stored along with the checksum held in x19 at
 * results + off (16-byte entry: { checksum, elapsed_ns }).
 */
    .macro TIME_STOP off
    mov x0, #CLOCK_MONOTONIC
    adrp x1, ts1
    add x1, x1, :lo12:ts1
    mov x8, #SYS_clock_gettime
    svc #0
    cbnz x0, .Lclock_failed
    adrp x2, ts0
    add x2, x2, :lo12:ts0
    ldp x3, x4, [x2]            /* sec0, nsec0 */
    adrp x2, ts1
    add x2, x2, :lo12:ts1
    ldp x5, x6, [x2]            /* sec1, nsec1 */
    sub x5, x5, x3
    movz x7, #0xCA00
    movk x7, #0x3B9A, lsl #16   /* 1e9 = 0x3B9ACA00 */
    mul x5, x5, x7
    sub x6, x6, x4
    add x9, x5, x6
    add x10, x20, #\off
    str x19, [x10]
    str x9, [x10, #8]
    .endm

    .text
    .balign 4
    .global _start
    .type _start, %function
_start:
    adrp x20, results
    add x20, x20, :lo12:results

/* ---------------- variant 0: counted branch, no guest call ---------------- */
    TIME_START
    mov x0, #0
    SET_ITERS x1
.Lv0_loop:
    add x0, x0, x1
    subs x1, x1, #1
    nop
    b.ne .Lv0_loop
    mov x19, x0
    TIME_STOP 0

/* ---------------- variant 1: indirect branch, no guest call -------------- */
    TIME_START
    mov x0, #0
    SET_ITERS x1
    adr x4, .Lv1_top
    adr x5, .Lv1_done
.Lv1_top:
    add x0, x0, x1
    subs x1, x1, #1
    DISPATCH
.Lv1_done:
    mov x19, x0
    TIME_STOP 16

/* ---------------- variant 2: counted branch with guest call -------------- */
    TIME_START
    mov x0, #0
    SET_ITERS x1
.Lv2_loop:
    bl .Lleaf                   /* leaf performs: add x0, x0, x1; ret */
    subs x1, x1, #1
    nop
    b.ne .Lv2_loop
    mov x19, x0
    TIME_STOP 32

/* ---------------- variant 3: indirect branch with guest call ------------- */
    TIME_START
    mov x0, #0
    SET_ITERS x1
    adr x4, .Lv3_top
    adr x5, .Lv3_done
.Lv3_top:
    bl .Lleaf
    subs x1, x1, #1
    DISPATCH
.Lv3_done:
    mov x19, x0
    TIME_STOP 48

/* ------------------------------- output ---------------------------------- */
    mov x22, #0
.Lprint_loop:
    movz x9, #NAME_LEN
    mul x10, x22, x9
    adrp x11, names
    add x11, x11, :lo12:names
    add x0, x11, x10
    mov x1, #NAME_LEN
    bl print_str

    lsl x12, x22, #4
    add x13, x20, x12

    adrp x0, sep_checksum
    add x0, x0, :lo12:sep_checksum
    mov x1, #10                  /* " checksum=" */
    bl print_str
    ldr x0, [x13]
    bl print_u64

    adrp x0, sep_ns
    add x0, x0, :lo12:sep_ns
    mov x1, #4                   /* " ns=" */
    bl print_str
    ldr x0, [x13, #8]
    bl print_u64

    adrp x0, sep_nl
    add x0, x0, :lo12:sep_nl
    mov x1, #1                   /* "\n" */
    bl print_str

    add x22, x22, #1
    cmp x22, #4
    b.ne .Lprint_loop

/* --------------------------- checksum verification ----------------------- */
    ldr x19, [x20]
    movz x14, #0x2920
    movk x14, #0x6A5A, lsl #16
    movk x14, #0x0074, lsl #32   /* 0x746A5A2920 == 500000500000 */
    cmp x19, x14
    b.ne .Lverify_fail
    ldr x15, [x20, #16]
    cmp x15, x19
    b.ne .Lverify_fail
    ldr x15, [x20, #32]
    cmp x15, x19
    b.ne .Lverify_fail
    ldr x15, [x20, #48]
    cmp x15, x19
    b.ne .Lverify_fail

    adrp x0, msg_ok
    add x0, x0, :lo12:msg_ok
    mov x1, #33                  /* "tcg-probe: all checksums matched\n" */
    bl print_str
    mov x0, #0
    b .Lexit

.Lverify_fail:
    adrp x0, msg_fail
    add x0, x0, :lo12:msg_fail
    mov x1, #29                  /* "tcg-probe: CHECKSUM MISMATCH\n" */
    bl print_str
    mov x0, #1
    b .Lexit

.Lclock_failed:
    mov x0, #2
.Lexit:
    mov x8, #SYS_exit_group
    svc #0
    b .Lexit

/* Shared guest leaf: performs the loop's arithmetic work and returns. */
.Lleaf:
    add x0, x0, x1
    ret

/* ------------------------------------------------------------------------- */
/* print_str: x0 = buffer, x1 = length.  Clobbers x0, x1, x2, x8.           */
/* ------------------------------------------------------------------------- */
print_str:
    mov x2, x1
    mov x1, x0
    mov x0, #1                   /* stdout */
    mov x8, #SYS_write
    svc #0
    ret

/* ------------------------------------------------------------------------- */
/* print_u64: x0 = value; prints unsigned decimal without leading zeros.    */
/* Clobbers x0-x8.  Uses a 32-byte stack scratch buffer.                    */
/* ------------------------------------------------------------------------- */
print_u64:
    sub sp, sp, #32
    add x3, sp, #32              /* one past end of buffer */
    mov x4, x0
    mov x5, #10
.Lpu_loop:
    udiv x6, x4, x5
    msub x7, x6, x5, x4          /* remainder = x4 - x6*x5 */
    add x7, x7, #48              /* '0' */
    sub x3, x3, #1
    strb w7, [x3]
    mov x4, x6
    cbnz x4, .Lpu_loop
    add x1, sp, #32
    sub x2, x1, x3               /* count */
    mov x1, x3                   /* buffer start */
    mov x0, #1                   /* stdout */
    mov x8, #SYS_write
    svc #0
    add sp, sp, #32
    ret

/* ------------------------------------------------------------------------- */
    .section .rodata
    .balign 16
/* Four rows of exactly NAME_LEN (22) bytes each. */
names:
    .ascii "counted-branch        "
    .ascii "indirect-branch       "
    .ascii "counted-branch-call   "
    .ascii "indirect-branch-call  "
sep_checksum:
    .ascii " checksum="
sep_ns:
    .ascii " ns="
sep_nl:
    .ascii "\n"
msg_ok:
    .ascii "tcg-probe: all checksums matched\n"
msg_fail:
    .ascii "tcg-probe: CHECKSUM MISMATCH\n"

/* ------------------------------------------------------------------------- */
    .bss
    .balign 16
/* 4 entries x { u64 checksum, u64 elapsed_ns } */
results:
    .space 64
ts0:
    .space 16
ts1:
    .space 16

    .section .note.GNU-stack,"",@progbits
