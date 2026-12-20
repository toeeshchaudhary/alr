//! Architectural state captured around a single A64 instruction sequence.

use std::fmt;

pub const PAGE_SIZE: usize = 4096;
/// Guest virtual address of the scratch memory page dumped after every case.
pub const SCRATCH_BASE: u64 = 0x600000;
/// Serialized state size (bytes): x0..x30, sp, nzcv, fpcr, fpsr, pad, v0..v31.
pub const STATE_SER_LEN: usize = 800;

/// Full architectural state used by the differential harness.
///
/// `x` holds x0..=x30 (index 30 is x30/LR). The stack pointer is separate
/// because A64 treats SP specially. `nzcv` uses the architectural PSTATE
/// layout: N is bit 31, Z bit 30, C bit 29, V bit 28.
#[derive(Clone, PartialEq, Eq)]
pub struct State {
    pub x: [u64; 31],
    pub sp: u64,
    pub nzcv: u64,
    pub fpcr: u64,
    pub fpsr: u64,
    pub v: [u128; 32],
    pub mem: Box<[u8; PAGE_SIZE]>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            x: [0; 31],
            sp: 0,
            nzcv: 0,
            fpcr: 0,
            fpsr: 0,
            v: [0; 32],
            mem: Box::new([0u8; PAGE_SIZE]),
        }
    }
}

impl State {
    pub fn new() -> Self {
        Self::default()
    }

    /// Serialize into the 800-byte blob layout expected by the ARM64 harness.
    pub fn serialize(&self) -> [u8; STATE_SER_LEN] {
        let mut out = [0u8; STATE_SER_LEN];
        let mut off = 0usize;
        for r in &self.x {
            out[off..off + 8].copy_from_slice(&r.to_le_bytes());
            off += 8;
        }
        out[off..off + 8].copy_from_slice(&self.sp.to_le_bytes());
        off += 8;
        out[off..off + 8].copy_from_slice(&self.nzcv.to_le_bytes());
        off += 8;
        out[off..off + 8].copy_from_slice(&self.fpcr.to_le_bytes());
        off += 8;
        out[off..off + 8].copy_from_slice(&self.fpsr.to_le_bytes());
        // bytes 280..288 stay zero (reserved padding)
        off = 288;
        for q in &self.v {
            out[off..off + 16].copy_from_slice(&q.to_le_bytes());
            off += 16;
        }
        debug_assert_eq!(off, STATE_SER_LEN);
        out
    }

    /// Parse serialized register state. Memory is left zeroed.
    pub fn deserialize_regs(bytes: &[u8]) -> State {
        assert!(bytes.len() >= STATE_SER_LEN);
        let mut s = State::default();
        let mut off = 0usize;
        for r in &mut s.x {
            *r = u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap());
            off += 8;
        }
        s.sp = u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap());
        off += 8;
        s.nzcv = u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap());
        off += 8;
        s.fpcr = u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap());
        off += 8;
        s.fpsr = u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap());
        off = 288;
        for q in &mut s.v {
            *q = u128::from_le_bytes(bytes[off..off + 16].try_into().unwrap());
            off += 16;
        }
        s
    }

    /// Parse the full 4896-byte per-case output (800 bytes state + 4096 memory).
    pub fn deserialize_full(bytes: &[u8]) -> State {
        assert!(bytes.len() >= STATE_SER_LEN + PAGE_SIZE);
        let mut s = State::deserialize_regs(&bytes[..STATE_SER_LEN]);
        s.mem.copy_from_slice(&bytes[STATE_SER_LEN..STATE_SER_LEN + PAGE_SIZE]);
        s
    }

    #[inline]
    pub fn flags_n(&self) -> bool {
        (self.nzcv >> 31) & 1 != 0
    }
    #[inline]
    pub fn flags_z(&self) -> bool {
        (self.nzcv >> 30) & 1 != 0
    }
    #[inline]
    pub fn flags_c(&self) -> bool {
        (self.nzcv >> 29) & 1 != 0
    }
    #[inline]
    pub fn flags_v(&self) -> bool {
        (self.nzcv >> 28) & 1 != 0
    }

    /// Write a little-endian u64 into the scratch page at `offset`.
    pub fn mem_write_u64(&mut self, offset: usize, val: u64) {
        self.mem[offset..offset + 8].copy_from_slice(&val.to_le_bytes());
    }

    pub fn mem_read_u64(&self, offset: usize) -> u64 {
        u64::from_le_bytes(self.mem[offset..offset + 8].try_into().unwrap())
    }
}

impl fmt::Debug for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "State {{")?;
        for i in 0..31 {
            if i % 4 == 0 {
                write!(f, "  ")?;
            }
            write!(f, "x{:<2}=0x{:016x} ", i, self.x[i])?;
            if i % 4 == 3 {
                writeln!(f)?;
            }
        }
        writeln!(f)?;
        writeln!(f, "  sp=0x{:016x}", self.sp)?;
        writeln!(
            f,
            "  nzcv=0x{:08x} (N={} Z={} C={} V={})",
            self.nzcv,
            self.flags_n() as u8,
            self.flags_z() as u8,
            self.flags_c() as u8,
            self.flags_v() as u8
        )?;
        writeln!(f, "  fpcr=0x{:x} fpsr=0x{:x}", self.fpcr, self.fpsr)?;
        for i in 0..32 {
            writeln!(f, "  v{:<2}=0x{:032x}", i, self.v[i])?;
        }
        write!(f, "  mem[0..8]=0x{:016x}", self.mem_read_u64(0))?;
        Ok(())
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "x:")?;
        for i in 0..31 {
            write!(f, " x{:<2}=0x{:016x}", i, self.x[i])?;
            if i % 4 == 3 && i != 30 {
                write!(f, "\n  ")?;
            }
        }
        writeln!(f)?;
        writeln!(f, "sp=0x{:016x} nzcv=0x{:08x} (N={} Z={} C={} V={})", self.sp, self.nzcv,
                 self.flags_n() as u8, self.flags_z() as u8, self.flags_c() as u8, self.flags_v() as u8)?;
        writeln!(f, "fpcr=0x{:x} fpsr=0x{:x}", self.fpcr, self.fpsr)?;
        for i in 0..32 {
            writeln!(f, "v{:<2}=0x{:032x}", i, self.v[i])?;
        }
        write!(f, "mem[0..32]=0x")?;
        for i in 0..32 {
            write!(f, "{:02x}", self.mem[i])?;
        }
        Ok(())
    }
}

/// Human-readable list of differences between two states. Empty means identical.
pub fn diff(a: &State, b: &State) -> Vec<String> {
    let mut out = Vec::new();
    for i in 0..31 {
        if a.x[i] != b.x[i] {
            out.push(format!(
                "x{}: 0x{:016x} != 0x{:016x}",
                i, a.x[i], b.x[i]
            ));
        }
    }
    if a.sp != b.sp {
        out.push(format!("sp: 0x{:016x} != 0x{:016x}", a.sp, b.sp));
    }
    // Only the architectural NZCV bits (31:28) are comparable; masks off garbage.
    let nz = |s: &State| s.nzcv & 0xF000_0000;
    if nz(a) != nz(b) {
        out.push(format!(
            "nzcv: N={} Z={} C={} V={} != N={} Z={} C={} V={}",
            a.flags_n() as u8,
            a.flags_z() as u8,
            a.flags_c() as u8,
            a.flags_v() as u8,
            b.flags_n() as u8,
            b.flags_z() as u8,
            b.flags_c() as u8,
            b.flags_v() as u8
        ));
    }
    if a.fpcr != b.fpcr {
        out.push(format!("fpcr: 0x{:x} != 0x{:x}", a.fpcr, b.fpcr));
    }
    if a.fpsr != b.fpsr {
        out.push(format!("fpsr: 0x{:x} != 0x{:x}", a.fpsr, b.fpsr));
    }
    for i in 0..32 {
        if a.v[i] != b.v[i] {
            out.push(format!("v{}: 0x{:032x} != 0x{:032x}", i, a.v[i], b.v[i]));
        }
    }
    for i in 0..PAGE_SIZE {
        if a.mem[i] != b.mem[i] {
            out.push(format!(
                "mem[0x{:03x}]: 0x{:02x} != 0x{:02x}",
                i, a.mem[i], b.mem[i]
            ));
        }
    }
    out
}

impl State {
    pub fn diff(&self, other: &State) -> Vec<String> {
        diff(self, other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialize_deserialize_roundtrip() {
        let mut s = State::default();
        for i in 0..31 {
            s.x[i] = 0x1111_0000_0000_0000 + i as u64;
        }
        s.sp = 0x708000;
        s.nzcv = 0xA000_0000;
        s.fpcr = 0x00C0_0000;
        s.fpsr = 0x0000_001F;
        for i in 0..32 {
            s.v[i] = (0xdead_beef_0000_0000u128) | ((i as u128) << 64) | i as u128;
        }
        for i in 0..PAGE_SIZE {
            s.mem[i] = (i * 7) as u8;
        }
        let regs = s.serialize();
        let d = State::deserialize_regs(&regs);
        assert_eq!(d.x, s.x);
        assert_eq!(d.sp, s.sp);
        assert_eq!(d.nzcv, s.nzcv);
        assert_eq!(d.fpcr, s.fpcr);
        assert_eq!(d.fpsr, s.fpsr);
        assert_eq!(d.v, s.v);
        let mut full = regs.to_vec();
        full.extend_from_slice(&s.mem[..]);
        let d2 = State::deserialize_full(&full);
        assert_eq!(&d2.mem[..], &s.mem[..]);
    }

    #[test]
    fn diff_reports_changes() {
        let a = State::default();
        let mut b = State::default();
        assert!(diff(&a, &b).is_empty());
        b.x[3] = 1;
        b.flags_n();
        b.nzcv = 0x8000_0000;
        b.v[5] = 1;
        b.mem[10] = 0xff;
        let d = diff(&a, &b);
        assert_eq!(d.len(), 4, "diffs: {:?}", d);
        assert!(d.iter().any(|l| l.starts_with("x3:")));
        assert!(d.iter().any(|l| l.starts_with("nzcv:")));
        assert!(d.iter().any(|l| l.starts_with("v5:")));
        assert!(d.iter().any(|l| l.starts_with("mem[0x00a]:")));
        let disp = format!("{}", b);
        assert!(disp.contains("x3"));
        assert!(disp.contains("sp="));
    }
}
