//! Legacy SSE2 / SSE4.1 / SSE4.2 / AES-NI / PCLMUL encodings (no VEX).

use crate::code::Code;
use crate::enc::{ModRmInsn, OpRm};
use crate::mem::Mem;
use crate::reg::*;

const NONE: u8 = 0x00;
const P66: u8 = 0x66;
const PF2: u8 = 0xF2;
const PF3: u8 = 0xF3;

/// Emit one legacy SSE instruction with optional mandatory prefix and imm8.
#[inline]
pub(crate) fn sse_raw(
    c: &mut Code,
    pp: u8,
    map: u8,
    opcode: u8,
    reg: u8,
    rm: OpRm,
    rex_w: bool,
    imm: Option<u8>,
) {
    let mut op = [0u8; 3];
    let oplen = match map {
        1 => { op[0] = 0x0F; op[1] = opcode; 2 }
        2 => { op[0] = 0x0F; op[1] = 0x38; op[2] = opcode; 3 }
        3 => { op[0] = 0x0F; op[1] = 0x3A; op[2] = opcode; 3 }
        _ => panic!("bad SSE opcode map"),
    };
    c.emit_modrm_raw(ModRmInsn {
        lock: false,
        p66: pp == P66,
        pF2: pp == PF2,
        pF3: pp == PF3,
        rex_w,
        force_rex: false,
        op,
        op_len: oplen,
        reg,
        rm,
    });
    if let Some(v) = imm {
        c.push_u8(v);
    }
}

macro_rules! sse_bin {
    ($rr:ident, $rm:ident, $pp:expr, $map:expr, $op:expr) => {
        impl Code {
            #[inline]
            pub fn $rr(&mut self, dst: Xmm, src: Xmm) {
                sse_raw(self, $pp, $map, $op, dst.0, OpRm::Reg(src.0), false, None);
            }
            #[inline]
            pub fn $rm(&mut self, dst: Xmm, m: Mem) {
                sse_raw(self, $pp, $map, $op, dst.0, OpRm::Mem(m), false, None);
            }
        }
    };
}

macro_rules! sse_imm {
    ($rr:ident, $rm:ident, $pp:expr, $map:expr, $op:expr) => {
        impl Code {
            #[inline]
            pub fn $rr(&mut self, dst: Xmm, src: Xmm, imm: u8) {
                sse_raw(self, $pp, $map, $op, dst.0, OpRm::Reg(src.0), false, Some(imm));
            }
            #[inline]
            pub fn $rm(&mut self, dst: Xmm, m: Mem, imm: u8) {
                sse_raw(self, $pp, $map, $op, dst.0, OpRm::Mem(m), false, Some(imm));
            }
        }
    };
}

macro_rules! sse_store {
    ($name:ident, $pp:expr, $map:expr, $op:expr) => {
        impl Code {
            #[inline]
            pub fn $name(&mut self, m: Mem, src: Xmm) {
                sse_raw(self, $pp, $map, $op, src.0, OpRm::Mem(m), false, None);
            }
        }
    };
}

macro_rules! sse_load_store {
    ($rr:ident, $rm:ident, $mr:ident, $pp:expr, $map:expr, $load:expr, $store:expr) => {
        impl Code {
            #[inline]
            pub fn $rr(&mut self, dst: Xmm, src: Xmm) {
                sse_raw(self, $pp, $map, $load, dst.0, OpRm::Reg(src.0), false, None);
            }
            #[inline]
            pub fn $rm(&mut self, dst: Xmm, m: Mem) {
                sse_raw(self, $pp, $map, $load, dst.0, OpRm::Mem(m), false, None);
            }
            #[inline]
            pub fn $mr(&mut self, m: Mem, src: Xmm) {
                sse_raw(self, $pp, $map, $store, src.0, OpRm::Mem(m), false, None);
            }
        }
    };
}

// ---- moves ----
sse_load_store!(movdqa_rr, movdqa_rm, movdqa_mr, P66, 1, 0x6F, 0x7F);
sse_load_store!(movdqu_rr, movdqu_rm, movdqu_mr, PF3, 1, 0x6F, 0x7F);
sse_load_store!(movaps_rr, movaps_rm, movaps_mr, NONE, 1, 0x28, 0x29);
sse_load_store!(movups_rr, movups_rm, movups_mr, NONE, 1, 0x10, 0x11);
sse_load_store!(movapd_rr, movapd_rm, movapd_mr, P66, 1, 0x28, 0x29);
sse_load_store!(movupd_rr, movupd_rm, movupd_mr, P66, 1, 0x10, 0x11);
sse_load_store!(movss_rr, movss_rm, movss_mr, PF3, 1, 0x10, 0x11);
sse_load_store!(movsd_rr, movsd_rm, movsd_mr, PF2, 1, 0x10, 0x11);
sse_load_store!(movlps_rr, movlps_rm, movlps_mr, NONE, 1, 0x12, 0x13);
sse_load_store!(movhps_rr, movhps_rm, movhps_mr, NONE, 1, 0x16, 0x17);
sse_bin!(movsldup_rr, movsldup_rm, PF3, 1, 0x12);
sse_bin!(movshdup_rr, movshdup_rm, PF3, 1, 0x16);
sse_bin!(movddup_rr, movddup_rm, PF2, 1, 0x12);
sse_bin!(lddqu_rr, lddqu_rm, PF2, 1, 0xF0);
impl Code {
    /// `movhlps xmm, xmm` (register form only)
    #[inline]
    pub fn movhlps_rr(&mut self, dst: Xmm, src: Xmm) {
        sse_raw(self, NONE, 1, 0x12, dst.0, OpRm::Reg(src.0), false, None);
    }
    /// `movlhps xmm, xmm` (register form only)
    #[inline]
    pub fn movlhps_rr(&mut self, dst: Xmm, src: Xmm) {
        sse_raw(self, NONE, 1, 0x16, dst.0, OpRm::Reg(src.0), false, None);
    }
    /// `movlpd xmm, [m64]`
    #[inline]
    pub fn movlpd_rm(&mut self, dst: Xmm, m: Mem) {
        sse_raw(self, P66, 1, 0x12, dst.0, OpRm::Mem(m), false, None);
    }
    /// `movlpd [m64], xmm`
    #[inline]
    pub fn movlpd_mr(&mut self, m: Mem, src: Xmm) {
        sse_raw(self, P66, 1, 0x13, src.0, OpRm::Mem(m), false, None);
    }
    /// `movhpd xmm, [m64]`
    #[inline]
    pub fn movhpd_rm(&mut self, dst: Xmm, m: Mem) {
        sse_raw(self, P66, 1, 0x16, dst.0, OpRm::Mem(m), false, None);
    }
    /// `movhpd [m64], xmm`
    #[inline]
    pub fn movhpd_mr(&mut self, m: Mem, src: Xmm) {
        sse_raw(self, P66, 1, 0x17, src.0, OpRm::Mem(m), false, None);
    }
}
sse_store!(movntdq_mr, P66, 1, 0xE7);
sse_store!(movntps_mr, NONE, 1, 0x2B);
sse_store!(movntpd_mr, P66, 1, 0x2B);
sse_bin!(movntdqa_rr, movntdqa_rm, P66, 2, 0x2A);

impl Code {
    /// `movd xmm, r32`
    #[inline]
    pub fn movd_xmm_r32(&mut self, dst: Xmm, src: R32) {
        sse_raw(self, P66, 1, 0x6E, dst.0, OpRm::Reg(src.0), false, None);
    }
    /// `movd xmm, [m32]`
    #[inline]
    pub fn movd_xmm_m(&mut self, dst: Xmm, m: Mem) {
        sse_raw(self, P66, 1, 0x6E, dst.0, OpRm::Mem(m), false, None);
    }
    /// `movd r32, xmm`
    #[inline]
    pub fn movd_r32_xmm(&mut self, dst: R32, src: Xmm) {
        sse_raw(self, P66, 1, 0x7E, src.0, OpRm::Reg(dst.0), false, None);
    }
    /// `movd [m32], xmm`
    #[inline]
    pub fn movd_m_xmm(&mut self, m: Mem, src: Xmm) {
        sse_raw(self, P66, 1, 0x7E, src.0, OpRm::Mem(m), false, None);
    }
    /// `movq xmm, r64`
    #[inline]
    pub fn movq_xmm_r64(&mut self, dst: Xmm, src: R64) {
        sse_raw(self, P66, 1, 0x6E, dst.0, OpRm::Reg(src.0), true, None);
    }
    /// `movq r64, xmm`
    #[inline]
    pub fn movq_r64_xmm(&mut self, dst: R64, src: Xmm) {
        sse_raw(self, P66, 1, 0x7E, src.0, OpRm::Reg(dst.0), true, None);
    }
    /// `movq xmm, xmm` (F3 0F 7E)
    #[inline]
    pub fn movq_xmm_xmm(&mut self, dst: Xmm, src: Xmm) {
        sse_raw(self, PF3, 1, 0x7E, dst.0, OpRm::Reg(src.0), false, None);
    }
    /// `movq xmm, [m64]` (F3 0F 7E)
    #[inline]
    pub fn movq_xmm_m(&mut self, dst: Xmm, m: Mem) {
        sse_raw(self, PF3, 1, 0x7E, dst.0, OpRm::Mem(m), false, None);
    }
    /// `movq [m64], xmm` (66 0F D6)
    #[inline]
    pub fn movq_m_xmm(&mut self, m: Mem, src: Xmm) {
        sse_raw(self, P66, 1, 0xD6, src.0, OpRm::Mem(m), false, None);
    }
}

// ---- packed integer binary (66 0F xx) ----
sse_bin!(paddb_rr, paddb_rm, P66, 1, 0xFC);
sse_bin!(paddw_rr, paddw_rm, P66, 1, 0xFD);
sse_bin!(paddd_rr, paddd_rm, P66, 1, 0xFE);
sse_bin!(paddq_rr, paddq_rm, P66, 1, 0xD4);
sse_bin!(psubb_rr, psubb_rm, P66, 1, 0xF8);
sse_bin!(psubw_rr, psubw_rm, P66, 1, 0xF9);
sse_bin!(psubd_rr, psubd_rm, P66, 1, 0xFA);
sse_bin!(psubq_rr, psubq_rm, P66, 1, 0xFB);
sse_bin!(paddsb_rr, paddsb_rm, P66, 1, 0xEC);
sse_bin!(paddsw_rr, paddsw_rm, P66, 1, 0xED);
sse_bin!(paddusb_rr, paddusb_rm, P66, 1, 0xDC);
sse_bin!(paddusw_rr, paddusw_rm, P66, 1, 0xDD);
sse_bin!(psubsb_rr, psubsb_rm, P66, 1, 0xE8);
sse_bin!(psubsw_rr, psubsw_rm, P66, 1, 0xE9);
sse_bin!(psubusb_rr, psubusb_rm, P66, 1, 0xD8);
sse_bin!(psubusw_rr, psubusw_rm, P66, 1, 0xD9);
sse_bin!(pcmpeqb_rr, pcmpeqb_rm, P66, 1, 0x74);
sse_bin!(pcmpeqw_rr, pcmpeqw_rm, P66, 1, 0x75);
sse_bin!(pcmpeqd_rr, pcmpeqd_rm, P66, 1, 0x76);
sse_bin!(psadbw_rr, psadbw_rm, P66, 1, 0xF6);
sse_bin!(pcmpgtb_rr, pcmpgtb_rm, P66, 1, 0x64);
sse_bin!(pcmpgtw_rr, pcmpgtw_rm, P66, 1, 0x65);
sse_bin!(pcmpgtd_rr, pcmpgtd_rm, P66, 1, 0x66);
sse_bin!(pmullw_rr, pmullw_rm, P66, 1, 0xD5);
sse_bin!(pmulhw_rr, pmulhw_rm, P66, 1, 0xE5);
sse_bin!(pmulhuw_rr, pmulhuw_rm, P66, 1, 0xE4);
sse_bin!(pmuludq_rr, pmuludq_rm, P66, 1, 0xF4);
sse_bin!(pmaddwd_rr, pmaddwd_rm, P66, 1, 0xF5);
sse_bin!(pavgb_rr, pavgb_rm, P66, 1, 0xE0);
sse_bin!(pavgw_rr, pavgw_rm, P66, 1, 0xE3);
sse_bin!(pminub_rr, pminub_rm, P66, 1, 0xDA);
sse_bin!(pmaxub_rr, pmaxub_rm, P66, 1, 0xDE);
sse_bin!(pminsw_rr, pminsw_rm, P66, 1, 0xEA);
sse_bin!(pmaxsw_rr, pmaxsw_rm, P66, 1, 0xEE);
sse_bin!(pand_rr, pand_rm, P66, 1, 0xDB);
sse_bin!(pandn_rr, pandn_rm, P66, 1, 0xDF);
sse_bin!(por_rr, por_rm, P66, 1, 0xEB);
sse_bin!(pxor_rr, pxor_rm, P66, 1, 0xEF);
sse_bin!(punpcklbw_rr, punpcklbw_rm, P66, 1, 0x60);
sse_bin!(punpcklwd_rr, punpcklwd_rm, P66, 1, 0x61);
sse_bin!(punpckldq_rr, punpckldq_rm, P66, 1, 0x62);
sse_bin!(punpcklqdq_rr, punpcklqdq_rm, P66, 1, 0x6C);
sse_bin!(punpckhbw_rr, punpckhbw_rm, P66, 1, 0x68);
sse_bin!(punpckhwd_rr, punpckhwd_rm, P66, 1, 0x69);
sse_bin!(punpckhdq_rr, punpckhdq_rm, P66, 1, 0x6A);
sse_bin!(punpckhqdq_rr, punpckhqdq_rm, P66, 1, 0x6D);
sse_bin!(packsswb_rr, packsswb_rm, P66, 1, 0x63);
sse_bin!(packssdw_rr, packssdw_rm, P66, 1, 0x6B);
sse_bin!(packuswb_rr, packuswb_rm, P66, 1, 0x67);
sse_bin!(psllw_rr, psllw_rm, P66, 1, 0xF1);
sse_bin!(pslld_rr, pslld_rm, P66, 1, 0xF2);
sse_bin!(psllq_rr, psllq_rm, P66, 1, 0xF3);
sse_bin!(psrlw_rr, psrlw_rm, P66, 1, 0xD1);
sse_bin!(psrld_rr, psrld_rm, P66, 1, 0xD2);
sse_bin!(psrlq_rr, psrlq_rm, P66, 1, 0xD3);
sse_bin!(psraw_rr, psraw_rm, P66, 1, 0xE1);
sse_bin!(psrad_rr, psrad_rm, P66, 1, 0xE2);
// ---- packed integer binary (66 0F 38 xx) ----
sse_bin!(pcmpeqq_rr, pcmpeqq_rm, P66, 2, 0x29);
sse_bin!(pcmpgtq_rr, pcmpgtq_rm, P66, 2, 0x37);
sse_bin!(pmulld_rr, pmulld_rm, P66, 2, 0x40);
sse_bin!(pmaddubsw_rr, pmaddubsw_rm, P66, 2, 0x04);
sse_bin!(pmulhrsw_rr, pmulhrsw_rm, P66, 2, 0x0B);
sse_bin!(pminsb_rr, pminsb_rm, P66, 2, 0x38);
sse_bin!(pmaxsb_rr, pmaxsb_rm, P66, 2, 0x3C);
sse_bin!(pminuw_rr, pminuw_rm, P66, 2, 0x3A);
sse_bin!(pmaxuw_rr, pmaxuw_rm, P66, 2, 0x3E);
sse_bin!(pminsd_rr, pminsd_rm, P66, 2, 0x39);
sse_bin!(pmaxsd_rr, pmaxsd_rm, P66, 2, 0x3D);
sse_bin!(pminud_rr, pminud_rm, P66, 2, 0x3B);
sse_bin!(pmaxud_rr, pmaxud_rm, P66, 2, 0x3F);
sse_bin!(packusdw_rr, packusdw_rm, P66, 2, 0x2B);
sse_bin!(pshufb_rr, pshufb_rm, P66, 2, 0x00);
sse_bin!(pabsb_rr, pabsb_rm, P66, 2, 0x1C);
sse_bin!(pabsw_rr, pabsw_rm, P66, 2, 0x1D);
sse_bin!(pabsd_rr, pabsd_rm, P66, 2, 0x1E);
sse_bin!(psignb_rr, psignb_rm, P66, 2, 0x08);
sse_bin!(psignw_rr, psignw_rm, P66, 2, 0x09);
sse_bin!(psignd_rr, psignd_rm, P66, 2, 0x0A);
sse_bin!(phaddw_rr, phaddw_rm, P66, 2, 0x01);
sse_bin!(phaddd_rr, phaddd_rm, P66, 2, 0x02);
sse_bin!(phaddsw_rr, phaddsw_rm, P66, 2, 0x03);
sse_bin!(phsubw_rr, phsubw_rm, P66, 2, 0x05);
sse_bin!(phsubd_rr, phsubd_rm, P66, 2, 0x06);
sse_bin!(phsubsw_rr, phsubsw_rm, P66, 2, 0x07);
sse_bin!(phminposuw_rr, phminposuw_rm, P66, 2, 0x41);
sse_bin!(pmovsxbw_rr, pmovsxbw_rm, P66, 2, 0x20);
sse_bin!(pmovsxbd_rr, pmovsxbd_rm, P66, 2, 0x21);
sse_bin!(pmovsxbq_rr, pmovsxbq_rm, P66, 2, 0x22);
sse_bin!(pmovsxwd_rr, pmovsxwd_rm, P66, 2, 0x23);
sse_bin!(pmovsxwq_rr, pmovsxwq_rm, P66, 2, 0x24);
sse_bin!(pmovsxdq_rr, pmovsxdq_rm, P66, 2, 0x25);
sse_bin!(pmovzxbw_rr, pmovzxbw_rm, P66, 2, 0x30);
sse_bin!(pmovzxbd_rr, pmovzxbd_rm, P66, 2, 0x31);
sse_bin!(pmovzxbq_rr, pmovzxbq_rm, P66, 2, 0x32);
sse_bin!(pmovzxwd_rr, pmovzxwd_rm, P66, 2, 0x33);
sse_bin!(pmovzxwq_rr, pmovzxwq_rm, P66, 2, 0x34);
sse_bin!(pmovzxdq_rr, pmovzxdq_rm, P66, 2, 0x35);
sse_bin!(pblendvb_rr, pblendvb_rm, P66, 2, 0x10);
sse_bin!(blendvps_rr, blendvps_rm, P66, 2, 0x14);
sse_bin!(blendvpd_rr, blendvpd_rm, P66, 2, 0x15);
sse_bin!(ptest_rr, ptest_rm, P66, 2, 0x17);
// ---- FP binary ----
sse_bin!(addps_rr, addps_rm, NONE, 1, 0x58);
sse_bin!(addpd_rr, addpd_rm, P66, 1, 0x58);
sse_bin!(addss_rr, addss_rm, PF3, 1, 0x58);
sse_bin!(addsd_rr, addsd_rm, PF2, 1, 0x58);
sse_bin!(subps_rr, subps_rm, NONE, 1, 0x5C);
sse_bin!(subpd_rr, subpd_rm, P66, 1, 0x5C);
sse_bin!(subss_rr, subss_rm, PF3, 1, 0x5C);
sse_bin!(subsd_rr, subsd_rm, PF2, 1, 0x5C);
sse_bin!(mulps_rr, mulps_rm, NONE, 1, 0x59);
sse_bin!(mulpd_rr, mulpd_rm, P66, 1, 0x59);
sse_bin!(mulss_rr, mulss_rm, PF3, 1, 0x59);
sse_bin!(mulsd_rr, mulsd_rm, PF2, 1, 0x59);
sse_bin!(divps_rr, divps_rm, NONE, 1, 0x5E);
sse_bin!(divpd_rr, divpd_rm, P66, 1, 0x5E);
sse_bin!(divss_rr, divss_rm, PF3, 1, 0x5E);
sse_bin!(divsd_rr, divsd_rm, PF2, 1, 0x5E);
sse_bin!(minps_rr, minps_rm, NONE, 1, 0x5D);
sse_bin!(minpd_rr, minpd_rm, P66, 1, 0x5D);
sse_bin!(minss_rr, minss_rm, PF3, 1, 0x5D);
sse_bin!(minsd_rr, minsd_rm, PF2, 1, 0x5D);
sse_bin!(maxps_rr, maxps_rm, NONE, 1, 0x5F);
sse_bin!(maxpd_rr, maxpd_rm, P66, 1, 0x5F);
sse_bin!(maxss_rr, maxss_rm, PF3, 1, 0x5F);
sse_bin!(maxsd_rr, maxsd_rm, PF2, 1, 0x5F);
sse_bin!(sqrtps_rr, sqrtps_rm, NONE, 1, 0x51);
sse_bin!(sqrtpd_rr, sqrtpd_rm, P66, 1, 0x51);
sse_bin!(sqrtss_rr, sqrtss_rm, PF3, 1, 0x51);
sse_bin!(sqrtsd_rr, sqrtsd_rm, PF2, 1, 0x51);
sse_bin!(rcpps_rr, rcpps_rm, NONE, 1, 0x53);
sse_bin!(rcpss_rr, rcpss_rm, PF3, 1, 0x53);
sse_bin!(rsqrtps_rr, rsqrtps_rm, NONE, 1, 0x52);
sse_bin!(rsqrtss_rr, rsqrtss_rm, PF3, 1, 0x52);
sse_bin!(andps_rr, andps_rm, NONE, 1, 0x54);
sse_bin!(andpd_rr, andpd_rm, P66, 1, 0x54);
sse_bin!(andnps_rr, andnps_rm, NONE, 1, 0x55);
sse_bin!(andnpd_rr, andnpd_rm, P66, 1, 0x55);
sse_bin!(orps_rr, orps_rm, NONE, 1, 0x56);
sse_bin!(orpd_rr, orpd_rm, P66, 1, 0x56);
sse_bin!(xorps_rr, xorps_rm, NONE, 1, 0x57);
sse_bin!(xorpd_rr, xorpd_rm, P66, 1, 0x57);
sse_bin!(unpcklps_rr, unpcklps_rm, NONE, 1, 0x14);
sse_bin!(unpckhps_rr, unpckhps_rm, NONE, 1, 0x15);
sse_bin!(unpcklpd_rr, unpcklpd_rm, P66, 1, 0x14);
sse_bin!(unpckhpd_rr, unpckhpd_rm, P66, 1, 0x15);
sse_bin!(addsubps_rr, addsubps_rm, PF2, 1, 0xD0);
sse_bin!(addsubpd_rr, addsubpd_rm, P66, 1, 0xD0);
sse_bin!(haddps_rr, haddps_rm, PF2, 1, 0x7C);
sse_bin!(haddpd_rr, haddpd_rm, P66, 1, 0x7C);
sse_bin!(hsubps_rr, hsubps_rm, PF2, 1, 0x7D);
sse_bin!(hsubpd_rr, hsubpd_rm, P66, 1, 0x7D);
sse_bin!(cvtss2sd_rr, cvtss2sd_rm, PF3, 1, 0x5A);
sse_bin!(cvtsd2ss_rr, cvtsd2ss_rm, PF2, 1, 0x5A);
sse_bin!(cvtdq2ps_rr, cvtdq2ps_rm, NONE, 1, 0x5B);
sse_bin!(cvtps2dq_rr, cvtps2dq_rm, P66, 1, 0x5B);
sse_bin!(cvttps2dq_rr, cvttps2dq_rm, PF3, 1, 0x5B);
sse_bin!(cvtdq2pd_rr, cvtdq2pd_rm, PF3, 1, 0xE6);
sse_bin!(cvtpd2dq_rr, cvtpd2dq_rm, PF2, 1, 0xE6);
sse_bin!(cvttpd2dq_rr, cvttpd2dq_rm, P66, 1, 0xE6);
sse_bin!(cvtps2pd_rr, cvtps2pd_rm, NONE, 1, 0x5A);
sse_bin!(cvtpd2ps_rr, cvtpd2ps_rm, P66, 1, 0x5A);
sse_bin!(comiss_rr, comiss_rm, NONE, 1, 0x2F);
sse_bin!(ucomiss_rr, ucomiss_rm, NONE, 1, 0x2E);
sse_bin!(comisd_rr, comisd_rm, P66, 1, 0x2F);
sse_bin!(ucomisd_rr, ucomisd_rm, P66, 1, 0x2E);
// ---- vector ops with imm8 ----
sse_imm!(cmpps_rr_imm, cmpps_rm_imm, NONE, 1, 0xC2);
sse_imm!(cmppd_rr_imm, cmppd_rm_imm, P66, 1, 0xC2);
sse_imm!(cmpss_rr_imm, cmpss_rm_imm, PF3, 1, 0xC2);
sse_imm!(cmpsd_rr_imm, cmpsd_rm_imm, PF2, 1, 0xC2);
sse_imm!(shufps_rr_imm, shufps_rm_imm, NONE, 1, 0xC6);
sse_imm!(shufpd_rr_imm, shufpd_rm_imm, P66, 1, 0xC6);
sse_imm!(pshufd_rr_imm, pshufd_rm_imm, P66, 1, 0x70);
sse_imm!(pshufhw_rr_imm, pshufhw_rm_imm, PF3, 1, 0x70);
sse_imm!(pshuflw_rr_imm, pshuflw_rm_imm, PF2, 1, 0x70);
sse_imm!(palignr_rr_imm, palignr_rm_imm, P66, 3, 0x0F);
sse_imm!(pblendw_rr_imm, pblendw_rm_imm, P66, 3, 0x0E);
sse_imm!(blendps_rr_imm, blendps_rm_imm, P66, 3, 0x0C);
sse_imm!(blendpd_rr_imm, blendpd_rm_imm, P66, 3, 0x0D);
sse_imm!(roundps_rr_imm, roundps_rm_imm, P66, 3, 0x08);
sse_imm!(roundpd_rr_imm, roundpd_rm_imm, P66, 3, 0x09);
sse_imm!(roundss_rr_imm, roundss_rm_imm, P66, 3, 0x0A);
sse_imm!(roundsd_rr_imm, roundsd_rm_imm, P66, 3, 0x0B);
sse_imm!(dpps_rr_imm, dpps_rm_imm, P66, 3, 0x40);
sse_imm!(dppd_rr_imm, dppd_rm_imm, P66, 3, 0x41);
sse_imm!(mpsadbw_rr_imm, mpsadbw_rm_imm, P66, 3, 0x42);
sse_imm!(pclmulqdq_rr_imm, pclmulqdq_rm_imm, P66, 3, 0x44);
sse_imm!(aeskeygenassist_rr_imm, aeskeygenassist_rm_imm, P66, 3, 0xDF);
sse_imm!(insertps_rr_imm, insertps_rm_imm, P66, 3, 0x21);

impl Code {
    fn sse_shift_imm(&mut self, opcode: u8, ext: u8, dst: Xmm, imm: u8) {
        sse_raw(self, P66, 1, opcode, ext, OpRm::Reg(dst.0), false, Some(imm));
    }
    /// `psrlw xmm, imm8`
    #[inline]
    pub fn psrlw_ri(&mut self, dst: Xmm, imm: u8) { self.sse_shift_imm(0x71, 2, dst, imm); }
    /// `psraw xmm, imm8`
    #[inline]
    pub fn psraw_ri(&mut self, dst: Xmm, imm: u8) { self.sse_shift_imm(0x71, 4, dst, imm); }
    /// `psllw xmm, imm8`
    #[inline]
    pub fn psllw_ri(&mut self, dst: Xmm, imm: u8) { self.sse_shift_imm(0x71, 6, dst, imm); }
    /// `psrld xmm, imm8`
    #[inline]
    pub fn psrld_ri(&mut self, dst: Xmm, imm: u8) { self.sse_shift_imm(0x72, 2, dst, imm); }
    /// `psrad xmm, imm8`
    #[inline]
    pub fn psrad_ri(&mut self, dst: Xmm, imm: u8) { self.sse_shift_imm(0x72, 4, dst, imm); }
    /// `pslld xmm, imm8`
    #[inline]
    pub fn pslld_ri(&mut self, dst: Xmm, imm: u8) { self.sse_shift_imm(0x72, 6, dst, imm); }
    /// `psrlq xmm, imm8`
    #[inline]
    pub fn psrlq_ri(&mut self, dst: Xmm, imm: u8) { self.sse_shift_imm(0x73, 2, dst, imm); }
    /// `psrldq xmm, imm8`
    #[inline]
    pub fn psrldq_ri(&mut self, dst: Xmm, imm: u8) { self.sse_shift_imm(0x73, 3, dst, imm); }
    /// `psllq xmm, imm8`
    #[inline]
    pub fn psllq_ri(&mut self, dst: Xmm, imm: u8) { self.sse_shift_imm(0x73, 6, dst, imm); }
    /// `pslldq xmm, imm8`
    #[inline]
    pub fn pslldq_ri(&mut self, dst: Xmm, imm: u8) { self.sse_shift_imm(0x73, 7, dst, imm); }
}


// ---- GPR <-> XMM element moves ----

impl Code {
    /// `pmovmskb r32, xmm` (gas ignores 64-bit destination; no REX.W)
    #[inline]
    pub fn pmovmskb_r32(&mut self, dst: R32, src: Xmm) {
        sse_raw(self, P66, 1, 0xD7, dst.0, OpRm::Reg(src.0), false, None);
    }
    /// `pmovmskb r64, xmm` (encoded exactly like the r32 form)
    #[inline]
    pub fn pmovmskb_r64(&mut self, dst: R64, src: Xmm) {
        sse_raw(self, P66, 1, 0xD7, dst.0, OpRm::Reg(src.0), false, None);
    }
    /// `movmskps r32, xmm`
    #[inline]
    pub fn movmskps_r32(&mut self, dst: R32, src: Xmm) {
        sse_raw(self, NONE, 1, 0x50, dst.0, OpRm::Reg(src.0), false, None);
    }
    /// `movmskpd r32, xmm`
    #[inline]
    pub fn movmskpd_r32(&mut self, dst: R32, src: Xmm) {
        sse_raw(self, P66, 1, 0x50, dst.0, OpRm::Reg(src.0), false, None);
    }

    #[inline]
    pub fn pextrb_r32_imm(&mut self, dst: R32, src: Xmm, imm: u8) {
        sse_raw(self, P66, 3, 0x14, src.0, OpRm::Reg(dst.0), false, Some(imm));
    }
    #[inline]
    pub fn pextrb_m_imm(&mut self, m: Mem, src: Xmm, imm: u8) {
        sse_raw(self, P66, 3, 0x14, src.0, OpRm::Mem(m), false, Some(imm));
    }
    /// legacy SSE2 form (66 0F C5): ModRM.reg = GPR dest, r/m = xmm source
    #[inline]
    pub fn pextrw_r32_imm(&mut self, dst: R32, src: Xmm, imm: u8) {
        sse_raw(self, P66, 1, 0xC5, dst.0, OpRm::Reg(src.0), false, Some(imm));
    }
    /// SSE4.1 memory-destination form (66 0F 3A 15)
    #[inline]
    pub fn pextrw_m_imm(&mut self, m: Mem, src: Xmm, imm: u8) {
        sse_raw(self, P66, 3, 0x15, src.0, OpRm::Mem(m), false, Some(imm));
    }
    #[inline]
    pub fn pextrd_r32_imm(&mut self, dst: R32, src: Xmm, imm: u8) {
        sse_raw(self, P66, 3, 0x16, src.0, OpRm::Reg(dst.0), false, Some(imm));
    }
    #[inline]
    pub fn pextrd_m_imm(&mut self, m: Mem, src: Xmm, imm: u8) {
        sse_raw(self, P66, 3, 0x16, src.0, OpRm::Mem(m), false, Some(imm));
    }
    #[inline]
    pub fn pextrq_r64_imm(&mut self, dst: R64, src: Xmm, imm: u8) {
        sse_raw(self, P66, 3, 0x16, src.0, OpRm::Reg(dst.0), true, Some(imm));
    }
    #[inline]
    pub fn pextrq_m_imm(&mut self, m: Mem, src: Xmm, imm: u8) {
        sse_raw(self, P66, 3, 0x16, src.0, OpRm::Mem(m), true, Some(imm));
    }
    #[inline]
    pub fn extractps_r32_imm(&mut self, dst: R32, src: Xmm, imm: u8) {
        sse_raw(self, P66, 3, 0x17, src.0, OpRm::Reg(dst.0), false, Some(imm));
    }
    #[inline]
    pub fn extractps_m_imm(&mut self, m: Mem, src: Xmm, imm: u8) {
        sse_raw(self, P66, 3, 0x17, src.0, OpRm::Mem(m), false, Some(imm));
    }
    #[inline]
    pub fn pinsrb_xmm_r32_imm(&mut self, dst: Xmm, src: R32, imm: u8) {
        sse_raw(self, P66, 3, 0x20, dst.0, OpRm::Reg(src.0), false, Some(imm));
    }
    #[inline]
    pub fn pinsrb_xmm_m_imm(&mut self, dst: Xmm, m: Mem, imm: u8) {
        sse_raw(self, P66, 3, 0x20, dst.0, OpRm::Mem(m), false, Some(imm));
    }
    #[inline]
    pub fn pinsrw_r32_imm(&mut self, dst: Xmm, src: R32, imm: u8) {
        sse_raw(self, P66, 1, 0xC4, dst.0, OpRm::Reg(src.0), false, Some(imm));
    }
    #[inline]
    pub fn pinsrw_m_imm(&mut self, dst: Xmm, m: Mem, imm: u8) {
        sse_raw(self, P66, 1, 0xC4, dst.0, OpRm::Mem(m), false, Some(imm));
    }
    #[inline]
    pub fn pinsrd_xmm_r32_imm(&mut self, dst: Xmm, src: R32, imm: u8) {
        sse_raw(self, P66, 3, 0x22, dst.0, OpRm::Reg(src.0), false, Some(imm));
    }
    #[inline]
    pub fn pinsrd_xmm_m_imm(&mut self, dst: Xmm, m: Mem, imm: u8) {
        sse_raw(self, P66, 3, 0x22, dst.0, OpRm::Mem(m), false, Some(imm));
    }
    #[inline]
    pub fn pinsrq_xmm_r64_imm(&mut self, dst: Xmm, src: R64, imm: u8) {
        sse_raw(self, P66, 3, 0x22, dst.0, OpRm::Reg(src.0), true, Some(imm));
    }
    #[inline]
    pub fn pinsrq_xmm_m_imm(&mut self, dst: Xmm, m: Mem, imm: u8) {
        sse_raw(self, P66, 3, 0x22, dst.0, OpRm::Mem(m), true, Some(imm));
    }

    #[inline]
    pub fn cvtss2si_r32_r(&mut self, dst: R32, src: Xmm) {
        sse_raw(self, PF3, 1, 0x2D, dst.0, OpRm::Reg(src.0), false, None);
    }
    #[inline]
    pub fn cvtss2si_r32_m(&mut self, dst: R32, m: Mem) {
        sse_raw(self, PF3, 1, 0x2D, dst.0, OpRm::Mem(m), false, None);
    }
    #[inline]
    pub fn cvtss2si_r64_r(&mut self, dst: R64, src: Xmm) {
        sse_raw(self, PF3, 1, 0x2D, dst.0, OpRm::Reg(src.0), true, None);
    }
    #[inline]
    pub fn cvtss2si_r64_m(&mut self, dst: R64, m: Mem) {
        sse_raw(self, PF3, 1, 0x2D, dst.0, OpRm::Mem(m), true, None);
    }
    #[inline]
    pub fn cvtsd2si_r32_r(&mut self, dst: R32, src: Xmm) {
        sse_raw(self, PF2, 1, 0x2D, dst.0, OpRm::Reg(src.0), false, None);
    }
    #[inline]
    pub fn cvtsd2si_r32_m(&mut self, dst: R32, m: Mem) {
        sse_raw(self, PF2, 1, 0x2D, dst.0, OpRm::Mem(m), false, None);
    }
    #[inline]
    pub fn cvtsd2si_r64_r(&mut self, dst: R64, src: Xmm) {
        sse_raw(self, PF2, 1, 0x2D, dst.0, OpRm::Reg(src.0), true, None);
    }
    #[inline]
    pub fn cvtsd2si_r64_m(&mut self, dst: R64, m: Mem) {
        sse_raw(self, PF2, 1, 0x2D, dst.0, OpRm::Mem(m), true, None);
    }
    #[inline]
    pub fn cvttss2si_r32_r(&mut self, dst: R32, src: Xmm) {
        sse_raw(self, PF3, 1, 0x2C, dst.0, OpRm::Reg(src.0), false, None);
    }
    #[inline]
    pub fn cvttss2si_r32_m(&mut self, dst: R32, m: Mem) {
        sse_raw(self, PF3, 1, 0x2C, dst.0, OpRm::Mem(m), false, None);
    }
    #[inline]
    pub fn cvttss2si_r64_r(&mut self, dst: R64, src: Xmm) {
        sse_raw(self, PF3, 1, 0x2C, dst.0, OpRm::Reg(src.0), true, None);
    }
    #[inline]
    pub fn cvttss2si_r64_m(&mut self, dst: R64, m: Mem) {
        sse_raw(self, PF3, 1, 0x2C, dst.0, OpRm::Mem(m), true, None);
    }
    #[inline]
    pub fn cvttsd2si_r32_r(&mut self, dst: R32, src: Xmm) {
        sse_raw(self, PF2, 1, 0x2C, dst.0, OpRm::Reg(src.0), false, None);
    }
    #[inline]
    pub fn cvttsd2si_r32_m(&mut self, dst: R32, m: Mem) {
        sse_raw(self, PF2, 1, 0x2C, dst.0, OpRm::Mem(m), false, None);
    }
    #[inline]
    pub fn cvttsd2si_r64_r(&mut self, dst: R64, src: Xmm) {
        sse_raw(self, PF2, 1, 0x2C, dst.0, OpRm::Reg(src.0), true, None);
    }
    #[inline]
    pub fn cvttsd2si_r64_m(&mut self, dst: R64, m: Mem) {
        sse_raw(self, PF2, 1, 0x2C, dst.0, OpRm::Mem(m), true, None);
    }

    #[inline]
    pub fn cvtsi2ss_r32(&mut self, dst: Xmm, src: R32) {
        sse_raw(self, PF3, 1, 0x2A, dst.0, OpRm::Reg(src.0), false, None);
    }
    #[inline]
    pub fn cvtsi2ss_r64(&mut self, dst: Xmm, src: R64) {
        sse_raw(self, PF3, 1, 0x2A, dst.0, OpRm::Reg(src.0), true, None);
    }
    #[inline]
    pub fn cvtsi2ss_m32(&mut self, dst: Xmm, m: Mem) {
        sse_raw(self, PF3, 1, 0x2A, dst.0, OpRm::Mem(m), false, None);
    }
    #[inline]
    pub fn cvtsi2ss_m64(&mut self, dst: Xmm, m: Mem) {
        sse_raw(self, PF3, 1, 0x2A, dst.0, OpRm::Mem(m), true, None);
    }
    #[inline]
    pub fn cvtsi2sd_r32(&mut self, dst: Xmm, src: R32) {
        sse_raw(self, PF2, 1, 0x2A, dst.0, OpRm::Reg(src.0), false, None);
    }
    #[inline]
    pub fn cvtsi2sd_r64(&mut self, dst: Xmm, src: R64) {
        sse_raw(self, PF2, 1, 0x2A, dst.0, OpRm::Reg(src.0), true, None);
    }
    #[inline]
    pub fn cvtsi2sd_m32(&mut self, dst: Xmm, m: Mem) {
        sse_raw(self, PF2, 1, 0x2A, dst.0, OpRm::Mem(m), false, None);
    }
    #[inline]
    pub fn cvtsi2sd_m64(&mut self, dst: Xmm, m: Mem) {
        sse_raw(self, PF2, 1, 0x2A, dst.0, OpRm::Mem(m), true, None);
    }

    #[inline]
    pub fn aesenc_rr(&mut self, dst: Xmm, src: Xmm) { sse_raw(self, P66, 2, 0xDC, dst.0, OpRm::Reg(src.0), false, None); }
    #[inline]
    pub fn aesenc_rm(&mut self, dst: Xmm, m: Mem) { sse_raw(self, P66, 2, 0xDC, dst.0, OpRm::Mem(m), false, None); }
    #[inline]
    pub fn aesenclast_rr(&mut self, dst: Xmm, src: Xmm) { sse_raw(self, P66, 2, 0xDD, dst.0, OpRm::Reg(src.0), false, None); }
    #[inline]
    pub fn aesenclast_rm(&mut self, dst: Xmm, m: Mem) { sse_raw(self, P66, 2, 0xDD, dst.0, OpRm::Mem(m), false, None); }
    #[inline]
    pub fn aesdec_rr(&mut self, dst: Xmm, src: Xmm) { sse_raw(self, P66, 2, 0xDE, dst.0, OpRm::Reg(src.0), false, None); }
    #[inline]
    pub fn aesdec_rm(&mut self, dst: Xmm, m: Mem) { sse_raw(self, P66, 2, 0xDE, dst.0, OpRm::Mem(m), false, None); }
    #[inline]
    pub fn aesdeclast_rr(&mut self, dst: Xmm, src: Xmm) { sse_raw(self, P66, 2, 0xDF, dst.0, OpRm::Reg(src.0), false, None); }
    #[inline]
    pub fn aesdeclast_rm(&mut self, dst: Xmm, m: Mem) { sse_raw(self, P66, 2, 0xDF, dst.0, OpRm::Mem(m), false, None); }
    #[inline]
    pub fn aesimc_rr(&mut self, dst: Xmm, src: Xmm) { sse_raw(self, P66, 2, 0xDB, dst.0, OpRm::Reg(src.0), false, None); }
    #[inline]
    pub fn aesimc_rm(&mut self, dst: Xmm, m: Mem) { sse_raw(self, P66, 2, 0xDB, dst.0, OpRm::Mem(m), false, None); }
}
