//! Minimal static AArch64 ELF writer for the differential harness.
//!
//! Layout (all little-endian):
//!   * ET_EXEC, entry at `CODE_BASE + CODE_OFF`.
//!   * PT_LOAD #0 (RWX): ELF header + program headers + stub + literal pool +
//!     the 800-byte output scratch buffer at `OUTBUF_OFF`.
//!   * PT_LOAD #1 (RW):  the 4 KiB scratch page at `SCRATCH_BASE`
//!     (`state::SCRATCH_BASE`), initialised from `init.mem`.
//!   * PT_LOAD #2 (RW):  a 64 KiB stack region at `STACK_BASE`; tests should
//!     keep SP inside it (the loader/dumper stub uses SP for 16 bytes).

use crate::a64::*;
use crate::state::{State, PAGE_SIZE, SCRATCH_BASE, STATE_SER_LEN};

pub const CODE_BASE: u64 = 0x40_0000;
pub const CODE_OFF: usize = 0x100;
pub const OUTBUF_OFF: usize = 0x2000;
pub const OUTBUF_SIZE: usize = STATE_SER_LEN;
pub const STACK_BASE: u64 = 0x70_0000;
pub const STACK_SIZE: usize = 0x1_0000;

const SCRATCH_FILE_OFF: usize = 0x3000;
const STACK_FILE_OFF: usize = 0x4000;

#[inline]
fn push_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_le_bytes());
}
#[inline]
fn push_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}
#[inline]
fn push_u64(buf: &mut Vec<u8>, v: u64) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn write_phdr(
    buf: &mut Vec<u8>,
    p_type: u32,
    flags: u32,
    offset: u64,
    vaddr: u64,
    filesz: u64,
    memsz: u64,
    align: u64,
) {
    push_u32(buf, p_type);
    push_u32(buf, flags);
    push_u64(buf, offset);
    push_u64(buf, vaddr);
    push_u64(buf, vaddr); // paddr
    push_u64(buf, filesz);
    push_u64(buf, memsz);
    push_u64(buf, align);
}

/// Build the stub words and literal pool into (code_bytes, pool_off, pool_bytes).
fn build_stub(init: &State, words: &[u32]) -> (Vec<u8>, usize, Vec<u8>) {
    let mut a = StubAsm::new();

    // --- load initial register state -------------------------------------
    // x0..x29 via literal loads (no scratch register required).
    for i in 0..30u32 {
        a.ldr_x_lit(i, init.x[i as usize]);
    }
    // Use x30 as scratch to set PSTATE/FPCR/FPSR and SP, then load final x30.
    a.ldr_x_lit(30, init.nzcv);
    a.push(msr_nzcv(30));
    a.ldr_x_lit(30, init.fpcr);
    a.push(msr_fpcr(30));
    a.ldr_x_lit(30, init.fpsr);
    a.push(msr_fpsr(30));
    a.ldr_x_lit(30, init.sp);
    a.push(add_imm64(31, 30, 0)); // add sp, x30, #0
    a.ldr_x_lit(30, init.x[30]);

    // v0..v31 via 128-bit literal loads.
    for i in 0..32u32 {
        a.ldr_q_lit(i, init.v[i as usize]);
    }

    // --- instruction words under test ------------------------------------
    for &w in words {
        a.push(w);
    }

    // --- dump final state -------------------------------------------------
    // Preserve x0/x1 on the stack, then use x0 as the output buffer pointer.
    a.push(stp_x_pre(0, 1, 31, -16)); // stp x0, x1, [sp, #-16]!
    a.ldr_x_lit(0, CODE_BASE + OUTBUF_OFF as u64);

    a.push(ldr_x_imm(1, 31, 0)); // ldr x1, [sp, #0]  (orig x0)
    a.push(str_x_imm(1, 0, 0));
    a.push(ldr_x_imm(1, 31, 8)); // ldr x1, [sp, #8]  (orig x1)
    a.push(str_x_imm(1, 0, 8));
    for i in 2..=30u32 {
        a.push(str_x_imm(i, 0, i * 8));
    }
    // Original SP was decremented by 16 above.
    a.push(add_imm64(1, 31, 16));
    a.push(str_x_imm(1, 0, 248));

    a.push(mrs_nzcv(1));
    a.push(str_x_imm(1, 0, 256));
    a.push(mrs_fpcr(1));
    a.push(str_x_imm(1, 0, 264));
    a.push(mrs_fpsr(1));
    a.push(str_x_imm(1, 0, 272));
    // bytes 280..288 stay zero (outbuf is zero-initialised).
    for i in 0..32u32 {
        a.push(str_q_imm(i, 0, 288 + i * 16));
    }

    // write(1, outbuf, 800)
    a.push(add_imm64(1, 0, 0)); // x1 = outbuf
    a.push(movz(0, 1, 0)); // x0 = 1 (stdout)
    a.ldr_x_lit(2, STATE_SER_LEN as u64);
    a.push(movz(8, 64, 0)); // __NR_write
    a.push(svc(0));

    // write(1, scratch_page, 4096)
    a.ldr_x_lit(1, SCRATCH_BASE);
    a.push(movz(0, 1, 0));
    a.ldr_x_lit(2, PAGE_SIZE as u64);
    a.push(movz(8, 64, 0));
    a.push(svc(0));

    // exit_group(0)
    a.push(movz(0, 0, 0));
    a.push(movz(8, 94, 0));
    a.push(svc(0));

    a.finish(CODE_OFF)
}

/// Assemble a complete static ELF executable which, when run, loads `init`,
/// executes `words`, and writes the final serialized State to stdout.
pub fn build_elf(init: &State, words: &[u32]) -> Vec<u8> {
    let (code, pool_off, pool) = build_stub(init, words);
    let seg1_end = OUTBUF_OFF + OUTBUF_SIZE;
    assert!(
        pool_off + pool.len() <= OUTBUF_OFF,
        "stub code+pool ({} bytes) overflowed into outbuf at 0x{:x}",
        pool_off + pool.len(),
        OUTBUF_OFF
    );

    let file_len = STACK_FILE_OFF;
    let mut buf = Vec::with_capacity(file_len);

    // ELF64 header
    buf.extend_from_slice(b"\x7fELF");
    buf.push(2); // ELFCLASS64
    buf.push(1); // ELFDATA2LSB
    buf.push(1); // EV_CURRENT
    buf.push(0); // ELFOSABI_NONE
    for _ in 0..8 {
        buf.push(0); // padding
    }
    push_u16(&mut buf, 2); // e_type = ET_EXEC
    push_u16(&mut buf, 183); // e_machine = EM_AARCH64
    push_u32(&mut buf, 1); // e_version
    push_u64(&mut buf, CODE_BASE + CODE_OFF as u64); // e_entry
    push_u64(&mut buf, 64); // e_phoff
    push_u64(&mut buf, 0); // e_shoff
    push_u32(&mut buf, 0); // e_flags
    push_u16(&mut buf, 64); // e_ehsize
    push_u16(&mut buf, 56); // e_phentsize
    push_u16(&mut buf, 3); // e_phnum
    push_u16(&mut buf, 0); // e_shentsize
    push_u16(&mut buf, 0); // e_shnum
    push_u16(&mut buf, 0); // e_shstrndx
    debug_assert_eq!(buf.len(), 64);

    // Program headers
    write_phdr(
        &mut buf,
        1,
        7, // PF_R|PF_W|PF_X
        0,
        CODE_BASE,
        seg1_end as u64,
        seg1_end as u64,
        0x1000,
    );
    write_phdr(
        &mut buf,
        1,
        6, // PF_R|PF_W
        SCRATCH_FILE_OFF as u64,
        SCRATCH_BASE,
        PAGE_SIZE as u64,
        PAGE_SIZE as u64,
        0x1000,
    );
    write_phdr(
        &mut buf,
        1,
        6,
        STACK_FILE_OFF as u64,
        STACK_BASE,
        0, // BSS-only: zero-filled by the loader
        STACK_SIZE as u64,
        0x1000,
    );
    debug_assert_eq!(buf.len(), 64 + 3 * 56);

    // pad to CODE_OFF
    buf.resize(CODE_OFF, 0);
    buf.extend_from_slice(&code);
    // pad to literal pool
    buf.resize(pool_off, 0);
    buf.extend_from_slice(&pool);
    // pad to outbuf (zeroed already)
    buf.resize(seg1_end, 0);
    // pad to scratch segment offset
    buf.resize(SCRATCH_FILE_OFF, 0);
    buf.extend_from_slice(&init.mem[..]);
    // pad to stack segment offset (stack is memory-only, no file bytes)
    buf.resize(STACK_FILE_OFF, 0);
    debug_assert_eq!(buf.len(), file_len);
    buf
}

/// Suggested SP value well inside the mapped stack region.
pub const DEFAULT_SP: u64 = STACK_BASE + STACK_SIZE as u64 / 2;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elf_header_and_phdrs_are_well_formed() {
        let mut st = State::default();
        st.sp = DEFAULT_SP;
        let elf = build_elf(&st, &[0xD280_0001]); // movz x0, #0
        assert_eq!(&elf[0..4], b"\x7fELF");
        assert_eq!(elf[4], 2);
        assert_eq!(elf[5], 1);
        assert_eq!(u16::from_le_bytes(elf[16..18].try_into().unwrap()), 2);
        assert_eq!(u16::from_le_bytes(elf[18..20].try_into().unwrap()), 183);
        assert_eq!(u64::from_le_bytes(elf[24..32].try_into().unwrap()), CODE_BASE + CODE_OFF as u64);
        assert_eq!(u64::from_le_bytes(elf[32..40].try_into().unwrap()), 64);
        assert_eq!(u16::from_le_bytes(elf[56..58].try_into().unwrap()), 3);
        // first program header
        let ph = &elf[64..64 + 56];
        assert_eq!(u32::from_le_bytes(ph[0..4].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(ph[4..8].try_into().unwrap()), 7);
        assert_eq!(u64::from_le_bytes(ph[16..24].try_into().unwrap()), CODE_BASE);
    }
}
