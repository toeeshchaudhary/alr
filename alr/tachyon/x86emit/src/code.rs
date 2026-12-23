//! Machine-code buffer with labels and fixups.

#[allow(unused_imports)]
use alloc::{boxed::Box, string::String, vec, vec::Vec};

use crate::enc::{ModRmInsn, OpRm};
use crate::mem::Mem;
use crate::reg::*;

/// Label handle returned by [`Code::new_label`].
pub type Label = u32;

/// Fixup handle returned by placeholder jump/call emitters.
pub type FixupId = u32;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FixupKind {
    Rel8,
    Rel32,
}

#[derive(Copy, Clone, Debug)]
struct Fixup {
    kind: FixupKind,
    /// Offset in the code buffer of the relocation field (1 or 4 bytes).
    disp_offset: u32,
    /// Label to resolve against, or `None` for a manually patched fixup.
    label: Option<Label>,
}

/// A growable x86-64 machine-code buffer.
///
/// The buffer itself is a plain `Vec<u8>`; hot-path emission never allocates
/// once capacity has been reserved. For fixed-slice output, use
/// [`Code::with_capacity`] + [`Code::as_slice`] or copy [`Code::bytes`] into
/// the code cache.
pub struct Code {
    buf: Vec<u8>,
    labels: Vec<Option<u32>>,
    fixups: Vec<Fixup>,
}

impl Default for Code {
    fn default() -> Self {
        Self::new()
    }
}

impl Code {
    #[inline]
    pub fn new() -> Code {
        Code {
            buf: Vec::new(),
            labels: Vec::new(),
            fixups: Vec::new(),
        }
    }

    #[inline]
    pub fn with_capacity(cap: usize) -> Code {
        Code {
            buf: Vec::with_capacity(cap),
            labels: Vec::with_capacity(8),
            fixups: Vec::with_capacity(8),
        }
    }

    /// Wrap an existing Vec as the code buffer (its existing contents are kept;
    /// emission appends). Labels/fixups start empty.
    #[inline]
    pub fn with_vec(buf: Vec<u8>) -> Code {
        Code { buf, labels: Vec::new(), fixups: Vec::new() }
    }

    #[inline]
    pub fn len(&self) -> usize { self.buf.len() }

    #[inline]
    pub fn offset(&self) -> usize { self.buf.len() }

    #[inline]
    pub fn is_empty(&self) -> bool { self.buf.is_empty() }

    #[inline]
    pub fn as_slice(&self) -> &[u8] { &self.buf }

    #[inline]
    pub fn bytes(&self) -> &[u8] { &self.buf }

    #[inline]
    pub fn into_vec(self) -> Vec<u8> { self.buf }

    #[inline]
    pub fn as_mut_slice(&mut self) -> &mut [u8] { &mut self.buf }

    /// Clear code, labels and fixups, keeping capacity.
    #[inline]
    pub fn clear(&mut self) {
        self.buf.clear();
        self.labels.clear();
        self.fixups.clear();
    }

    /// Clear only the code bytes and fixups, keeping label ids stable?
    /// Use `clear` for a fresh block; this keeps labels but resets offsets.
    #[inline]
    pub fn clear_code(&mut self) {
        self.buf.clear();
        self.fixups.clear();
        for l in self.labels.iter_mut() { *l = None; }
    }

    #[inline]
    pub fn reserve(&mut self, n: usize) {
        self.buf.reserve(n);
    }

    #[inline]
    pub(crate) fn push_u8(&mut self, b: u8) {
        self.buf.push(b);
    }

    #[inline]
    pub(crate) fn push_i32(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    #[inline]
    pub(crate) fn push_i64(&mut self, v: i64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    #[inline]
    pub(crate) fn push_u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    // ---- raw byte emission ----

    /// Append raw bytes (for data or hand-encoded instructions).
    #[inline]
    pub fn raw(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    // ---- labels and fixups ----

    /// Create a fresh unbound label.
    #[inline]
    pub fn new_label(&mut self) -> Label {
        let id = self.labels.len() as Label;
        self.labels.push(None);
        id
    }

    /// Bind a label to the current code offset.
    #[inline]
    pub fn bind_label(&mut self, l: Label) {
        let off = self.buf.len() as u32;
        self.labels[l as usize] = Some(off);
    }

    /// Whether some label is bound to the current offset: code here has other ways in.
    pub fn bound_here(&self) -> bool {
        let here = Some(self.buf.len() as u32);
        self.labels.iter().any(|&l| l == here)
    }

    /// Bind a label to an explicit code offset (e.g. after moving code).
    #[inline]
    pub fn bind_label_at(&mut self, l: Label, offset: usize) {
        self.labels[l as usize] = Some(offset as u32);
    }

    #[inline]
    pub fn label_offset(&self, l: Label) -> Option<usize> {
        self.labels[l as usize].map(|x| x as usize)
    }

    #[inline]
    pub fn fixup_count(&self) -> usize { self.fixups.len() }

    #[inline]
    pub fn unresolved_fixups(&self) -> usize {
        self.fixups.iter().filter(|f| f.label.is_some()).count()
    }

    /// Resolve every fixup whose label is bound. Unbound labels (and manual
    /// fixups) are left untouched so blocks can be chained later.
    /// Returns the number of fixups resolved.
    #[inline]
    pub fn link(&mut self) -> usize {
        let mut n = 0;
        for i in 0..self.fixups.len() {
            let (label, kind, disp_offset) = {
                let f = &self.fixups[i];
                (f.label, f.kind, f.disp_offset)
            };
            if let Some(l) = label {
                if let Some(target) = self.labels[l as usize] {
                    self.write_rel(kind, disp_offset as usize, target as usize);
                    self.fixups[i].label = None;
                    n += 1;
                }
            }
        }
        n
    }

    /// As [`Code::link`], for code whose bytes from `split` on will lie `gap` bytes further away.
    pub fn link_split(&mut self, split: usize, gap: i64) {
        for f in core::mem::take(&mut self.fixups) {
            let (at, kind) = (f.disp_offset as usize, f.kind);
            let Some(to) = f.label.and_then(|l| self.labels[l as usize]) else { continue };
            let to = to as usize;
            if (at >= split) == (to >= split) {
                self.write_rel(kind, at, to);
                continue;
            }
            let rel = to as i64 - (at as i64 + 4) + if to >= split { gap } else { -gap };
            assert!(kind == FixupKind::Rel32 && rel == rel as i32 as i64, "jump between the parts out of range");
            self.buf[at..at + 4].copy_from_slice(&(rel as i32).to_le_bytes());
        }
    }

    /// Alias for [`Code::link`].
    #[inline]
    pub fn resolve_fixups(&mut self) -> usize { self.link() }

    fn write_rel(&mut self, kind: FixupKind, disp_offset: usize, target: usize) {
        let end = disp_offset + match kind { FixupKind::Rel8 => 1, FixupKind::Rel32 => 4 };
        let rel = target as i64 - end as i64;
        match kind {
            FixupKind::Rel8 => {
                assert!(
                    rel >= i8::MIN as i64 && rel <= i8::MAX as i64,
                    "rel8 fixup out of range: {} (disp_offset {})",
                    rel, disp_offset
                );
                self.buf[disp_offset] = rel as i8 as u8;
            }
            FixupKind::Rel32 => {
                assert!(
                    rel >= i32::MIN as i64 && rel <= i32::MAX as i64,
                    "rel32 fixup out of range: {} (disp_offset {})",
                    rel, disp_offset
                );
                self.buf[disp_offset..disp_offset + 4]
                    .copy_from_slice(&(rel as i32).to_le_bytes());
            }
        }
    }

    /// Patch a fixup (label-based or manual) to an absolute target code offset.
    /// `target` is an offset within this code buffer.
    #[inline]
    pub fn patch_fixup(&mut self, id: FixupId, target: usize) {
        let f = self.fixups[id as usize];
        self.write_rel(f.kind, f.disp_offset as usize, target);
    }

    /// Patch a manual fixup and forget it (not needed; keeps fixup list stable).
    #[inline]
    pub fn patch_fixup_to_label(&mut self, id: FixupId, label: Label) {
        self.fixups[id as usize].label = Some(label);
    }

    /// Offset of the relocation field of a fixup (useful for runtime block
    /// chaining: write `target - (disp_offset + 4)` to that address).
    #[inline]
    pub fn fixup_disp_offset(&self, id: FixupId) -> usize {
        self.fixups[id as usize].disp_offset as usize
    }

    /// Raw patch of a 32-bit relative field at `disp_offset` to `target`.
    #[inline]
    pub fn patch_rel32_at(&mut self, disp_offset: usize, target: usize) {
        self.write_rel(FixupKind::Rel32, disp_offset, target);
    }

    /// Raw patch of an 8-bit relative field at `disp_offset` to `target`.
    #[inline]
    pub fn patch_rel8_at(&mut self, disp_offset: usize, target: usize) {
        self.write_rel(FixupKind::Rel8, disp_offset, target);
    }

    fn add_fixup(&mut self, kind: FixupKind, disp_offset: usize, label: Option<Label>) -> FixupId {
        let id = self.fixups.len() as FixupId;
        self.fixups.push(Fixup { kind, disp_offset: disp_offset as u32, label });
        id
    }

    // ---- control flow ----

    /// `jmp rel8`
    #[inline]
    pub fn jmp_rel8(&mut self, rel: i8) {
        self.push_u8(0xEB);
        self.push_u8(rel as u8);
    }

    /// `jmp rel32`
    #[inline]
    pub fn jmp_rel32(&mut self, rel: i32) {
        self.push_u8(0xE9);
        self.push_i32(rel);
    }

    /// `jmp label` (rel32 fixup, resolved by `link()`).
    #[inline]
    pub fn jmp_label(&mut self, l: Label) -> FixupId {
        self.push_u8(0xE9);
        let off = self.buf.len();
        self.push_i32(0);
        self.add_fixup(FixupKind::Rel32, off, Some(l))
    }

    /// `lea dst, [rip + label]`: the address of the label.
    pub fn lea_label(&mut self, dst: crate::reg::R64, l: Label) -> FixupId {
        self.lea_r64(dst, Mem::rip(0));
        let off = self.buf.len() - 4;
        self.add_fixup(FixupKind::Rel32, off, Some(l))
    }

    /// `jmp short label` (rel8 fixup).
    #[inline]
    pub fn jmp_label_short(&mut self, l: Label) -> FixupId {
        self.push_u8(0xEB);
        let off = self.buf.len();
        self.push_u8(0);
        self.add_fixup(FixupKind::Rel8, off, Some(l))
    }

    /// Emit `jmp rel32` with a 0 displacement placeholder and return a handle
    /// for later block-chaining patches. This fixup is *manual*: `link()`
    /// leaves it alone.
    #[inline]
    pub fn jmp_placeholder(&mut self) -> FixupId {
        self.push_u8(0xE9);
        let off = self.buf.len();
        self.push_i32(0);
        self.add_fixup(FixupKind::Rel32, off, None)
    }

    /// `jcc rel8`
    #[inline]
    pub fn jcc_rel8(&mut self, c: Cond, rel: i8) {
        self.push_u8(0x70 + c.code());
        self.push_u8(rel as u8);
    }

    /// `jcc rel32`
    #[inline]
    pub fn jcc_rel32(&mut self, c: Cond, rel: i32) {
        self.push_u8(0x0F);
        self.push_u8(0x80 + c.code());
        self.push_i32(rel);
    }

    /// `jcc label` (rel32).
    #[inline]
    pub fn jcc_label(&mut self, c: Cond, l: Label) -> FixupId {
        self.push_u8(0x0F);
        self.push_u8(0x80 + c.code());
        let off = self.buf.len();
        self.push_i32(0);
        self.add_fixup(FixupKind::Rel32, off, Some(l))
    }

    /// `jcc short label` (rel8).
    #[inline]
    pub fn jcc_label_short(&mut self, c: Cond, l: Label) -> FixupId {
        self.push_u8(0x70 + c.code());
        let off = self.buf.len();
        self.push_u8(0);
        self.add_fixup(FixupKind::Rel8, off, Some(l))
    }

    /// `jcc rel32` placeholder for patching.
    #[inline]
    pub fn jcc_placeholder(&mut self, c: Cond) -> FixupId {
        self.push_u8(0x0F);
        self.push_u8(0x80 + c.code());
        let off = self.buf.len();
        self.push_i32(0);
        self.add_fixup(FixupKind::Rel32, off, None)
    }

    /// `call rel32`
    #[inline]
    pub fn call_rel32(&mut self, rel: i32) {
        self.push_u8(0xE8);
        self.push_i32(rel);
    }

    /// `call label` (rel32).
    #[inline]
    pub fn call_label(&mut self, l: Label) -> FixupId {
        self.push_u8(0xE8);
        let off = self.buf.len();
        self.push_i32(0);
        self.add_fixup(FixupKind::Rel32, off, Some(l))
    }

    /// `call rel32` placeholder for patching.
    #[inline]
    pub fn call_placeholder(&mut self) -> FixupId {
        self.push_u8(0xE8);
        let off = self.buf.len();
        self.push_i32(0);
        self.add_fixup(FixupKind::Rel32, off, None)
    }

    /// `jmp r64` (FF /4)
    #[inline]
    pub fn jmp_r64(&mut self, r: R64) {
        self.emit_group_rr_raw(0xFF, 4, r.0, false);
    }

    /// `jmp r/m64` (FF /4)
    #[inline]
    pub fn jmp_m64(&mut self, m: Mem) {
        self.emit_group_mem_raw(0xFF, 4, m, false);
    }

    /// `call r64` (FF /2)
    #[inline]
    pub fn call_r64(&mut self, r: R64) {
        self.emit_group_rr_raw(0xFF, 2, r.0, false);
    }

    /// `call r/m64` (FF /2)
    #[inline]
    pub fn call_m64(&mut self, m: Mem) {
        self.emit_group_mem_raw(0xFF, 2, m, false);
    }

    /// `ret`
    #[inline]
    pub fn ret(&mut self) { self.push_u8(0xC3); }

    /// `ret imm16`
    #[inline]
    pub fn ret_imm16(&mut self, imm: u16) {
        self.push_u8(0xC2);
        self.push_u16(imm);
    }

    /// `leave`
    #[inline]
    pub fn leave(&mut self) { self.push_u8(0xC9); }

    /// `nop` (one byte)
    #[inline]
    pub fn nop(&mut self) { self.push_u8(0x90); }

    /// `int3`
    #[inline]
    pub fn int3(&mut self) { self.push_u8(0xCC); }

    /// `ud2`
    #[inline]
    pub fn ud2(&mut self) { self.push_u8(0x0F); self.push_u8(0x0B); }

    /// `pause`
    #[inline]
    pub fn pause(&mut self) { self.push_u8(0xF3); self.push_u8(0x90); }

    /// `mfence`
    #[inline]
    pub fn mfence(&mut self) { self.push_u8(0x0F); self.push_u8(0xAE); self.push_u8(0xF0); }

    /// `lfence`
    #[inline]
    pub fn lfence(&mut self) { self.push_u8(0x0F); self.push_u8(0xAE); self.push_u8(0xE8); }

    /// `sfence`
    #[inline]
    pub fn sfence(&mut self) { self.push_u8(0x0F); self.push_u8(0xAE); self.push_u8(0xF8); }

    /// Emit a standalone `lock` prefix (0xF0). Only valid before a
    /// read-modify-write memory instruction; prefer the `lock_*` helpers.
    #[inline]
    pub fn lock_prefix(&mut self) { self.push_u8(0xF0); }

    /// `push r64`
    #[inline]
    pub fn push_r64(&mut self, r: R64) {
        let force = false;
        let rex = crate::enc::Rex {
            w: false, r: false, x: false, b: r.0 >= 8, force,
        };
        self.emit_rex(rex);
        self.push_u8(0x50 + (r.0 & 7));
    }

    /// `pop r64`
    #[inline]
    pub fn pop_r64(&mut self, r: R64) {
        let rex = crate::enc::Rex { w: false, r: false, x: false, b: r.0 >= 8, force: false };
        self.emit_rex(rex);
        self.push_u8(0x58 + (r.0 & 7));
    }

    /// `push imm8` (sign-extended)
    #[inline]
    pub fn push_imm8(&mut self, imm: i8) {
        self.push_u8(0x6A);
        self.push_u8(imm as u8);
    }

    /// `push imm32` (sign-extended to 64 bits)
    #[inline]
    pub fn push_imm32(&mut self, imm: i32) {
        self.push_u8(0x68);
        self.push_i32(imm);
    }

    /// `push r/m64` (FF /6)
    #[inline]
    pub fn push_m64(&mut self, m: Mem) {
        self.emit_group_mem_raw(0xFF, 6, m, false);
    }

    /// `pop r/m64` (8F /0)
    #[inline]
    pub fn pop_m64(&mut self, m: Mem) {
        self.emit_group_mem_raw(0x8F, 0, m, false);
    }

    // Internal group helpers (no REX.W; the operand is 64-bit by default for
    // control flow / stack ops in 64-bit mode).
    pub(crate) fn emit_group_rr_raw(&mut self, opcode: u8, ext: u8, reg: u8, rex_w: bool) {
        let i = ModRmInsn {
            lock: false, p66: false, pF2: false, pF3: false,
            rex_w, force_rex: false,
            op: [opcode, 0, 0], op_len: 1,
            reg: ext, rm: OpRm::Reg(reg),
        };
        self.emit_modrm_raw(i);
    }

    pub(crate) fn emit_group_mem_raw(&mut self, opcode: u8, ext: u8, m: Mem, rex_w: bool) {
        let i = ModRmInsn {
            lock: false, p66: false, pF2: false, pF3: false,
            rex_w, force_rex: false,
            op: [opcode, 0, 0], op_len: 1,
            reg: ext, rm: OpRm::Mem(m),
        };
        self.emit_modrm_raw(i);
    }

}
