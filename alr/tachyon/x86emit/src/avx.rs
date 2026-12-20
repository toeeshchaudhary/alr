//! VEX-encoded AVX / AVX2 / FMA3 / BMI2 / VAES / VPCLMUL encodings (EVEX-free).
//!
//! Packed 128/256-bit instructions are generic over `VecReg` (Xmm/Ymm);
//! scalar instructions take Xmm only. Unused VEX.vvvv is encoded as 0
//! (the inverted field is 1111b, matching GNU as).

use crate::code::Code;
use crate::enc::{OpRm, VexInsn};
use crate::mem::Mem;
use crate::reg::*;

const M0F: u8 = 1;
const M0F38: u8 = 2;
const M0F3A: u8 = 3;

const PP0: u8 = 0;
const PP66: u8 = 1;
const PPF3: u8 = 2;
const PPF2: u8 = 3;

#[inline]
pub(crate) fn vex(
    c: &mut Code,
    map: u8,
    pp: u8,
    l: bool,
    w: bool,
    vvvv: u8,
    op: u8,
    reg: u8,
    rm: OpRm,
    imm: Option<u8>,
) {
    c.emit_vex_raw(VexInsn { map, pp, l, w, vvvv, opcode: op, reg, rm });
    if let Some(v) = imm {
        c.push_u8(v);
    }
}

macro_rules! vbin_w {
    ($name:ident, $name_m:ident, $pp:expr, $map:expr, $op:expr, $w:expr) => {
        impl Code {
            /// Packed VEX 3-operand instruction (VEX.vvvv = src1).
            #[inline]
            pub fn $name<V: VecReg>(&mut self, dst: V, src1: V, src2: V) {
                vex(self, $map, $pp, V::L, $w, src1.vnum(), $op, dst.vnum(), OpRm::Reg(src2.vnum()), None);
            }
            #[inline]
            pub fn $name_m<V: VecReg>(&mut self, dst: V, src1: V, m: Mem) {
                vex(self, $map, $pp, V::L, $w, src1.vnum(), $op, dst.vnum(), OpRm::Mem(m), None);
            }
        }
    };
}
macro_rules! vbin {
    ($name:ident, $name_m:ident, $pp:expr, $map:expr, $op:expr) => {
        vbin_w!($name, $name_m, $pp, $map, $op, false);
    };
}
macro_rules! vbin_x_w {
    ($name:ident, $name_m:ident, $pp:expr, $map:expr, $op:expr, $w:expr) => {
        impl Code {
            /// Scalar Xmm-only VEX 3-operand instruction.
            #[inline]
            pub fn $name(&mut self, dst: Xmm, src1: Xmm, src2: Xmm) {
                vex(self, $map, $pp, false, $w, src1.0, $op, dst.0, OpRm::Reg(src2.0), None);
            }
            #[inline]
            pub fn $name_m(&mut self, dst: Xmm, src1: Xmm, m: Mem) {
                vex(self, $map, $pp, false, $w, src1.0, $op, dst.0, OpRm::Mem(m), None);
            }
        }
    };
}
macro_rules! vbin_x {
    ($name:ident, $name_m:ident, $pp:expr, $map:expr, $op:expr) => {
        vbin_x_w!($name, $name_m, $pp, $map, $op, false);
    };
}
macro_rules! vbin_imm_w {
    ($name:ident, $name_m:ident, $pp:expr, $map:expr, $op:expr, $w:expr) => {
        impl Code {
            #[inline]
            pub fn $name<V: VecReg>(&mut self, dst: V, src1: V, src2: V, imm: u8) {
                vex(self, $map, $pp, V::L, $w, src1.vnum(), $op, dst.vnum(), OpRm::Reg(src2.vnum()), Some(imm));
            }
            #[inline]
            pub fn $name_m<V: VecReg>(&mut self, dst: V, src1: V, m: Mem, imm: u8) {
                vex(self, $map, $pp, V::L, $w, src1.vnum(), $op, dst.vnum(), OpRm::Mem(m), Some(imm));
            }
        }
    };
}
macro_rules! vbin_imm {
    ($name:ident, $name_m:ident, $pp:expr, $map:expr, $op:expr) => {
        vbin_imm_w!($name, $name_m, $pp, $map, $op, false);
    };
}
macro_rules! vbin_x_imm {
    ($name:ident, $name_m:ident, $pp:expr, $map:expr, $op:expr) => {
        impl Code {
            #[inline]
            pub fn $name(&mut self, dst: Xmm, src1: Xmm, src2: Xmm, imm: u8) {
                vex(self, $map, $pp, false, false, src1.0, $op, dst.0, OpRm::Reg(src2.0), Some(imm));
            }
            #[inline]
            pub fn $name_m(&mut self, dst: Xmm, src1: Xmm, m: Mem, imm: u8) {
                vex(self, $map, $pp, false, false, src1.0, $op, dst.0, OpRm::Mem(m), Some(imm));
            }
        }
    };
}
/// Two-operand generic packed instruction (VEX.vvvv unused).
macro_rules! vun {
    ($name:ident, $name_m:ident, $pp:expr, $map:expr, $op:expr) => {
        impl Code {
            #[inline]
            pub fn $name<V: VecReg>(&mut self, dst: V, src: V) {
                vex(self, $map, $pp, V::L, false, 0, $op, dst.vnum(), OpRm::Reg(src.vnum()), None);
            }
            #[inline]
            pub fn $name_m<V: VecReg>(&mut self, dst: V, m: Mem) {
                vex(self, $map, $pp, V::L, false, 0, $op, dst.vnum(), OpRm::Mem(m), None);
            }
        }
    };
}
macro_rules! vun_imm {
    ($name:ident, $name_m:ident, $pp:expr, $map:expr, $op:expr) => {
        impl Code {
            #[inline]
            pub fn $name<V: VecReg>(&mut self, dst: V, src: V, imm: u8) {
                vex(self, $map, $pp, V::L, false, 0, $op, dst.vnum(), OpRm::Reg(src.vnum()), Some(imm));
            }
            #[inline]
            pub fn $name_m<V: VecReg>(&mut self, dst: V, m: Mem, imm: u8) {
                vex(self, $map, $pp, V::L, false, 0, $op, dst.vnum(), OpRm::Mem(m), Some(imm));
            }
        }
    };
}
/// Two-operand generic packed instruction whose source register is always Xmm
/// (broadcast, widening conversions).
macro_rules! vun_xsrc {
    ($name:ident, $name_m:ident, $pp:expr, $map:expr, $op:expr) => {
        impl Code {
            #[inline]
            pub fn $name<V: VecReg>(&mut self, dst: V, src: Xmm) {
                vex(self, $map, $pp, V::L, false, 0, $op, dst.vnum(), OpRm::Reg(src.0), None);
            }
            #[inline]
            pub fn $name_m<V: VecReg>(&mut self, dst: V, m: Mem) {
                vex(self, $map, $pp, V::L, false, 0, $op, dst.vnum(), OpRm::Mem(m), None);
            }
        }
    };
}
macro_rules! vmov3 {
    ($rr:ident, $rm:ident, $mr:ident, $pp:expr, $map:expr, $load:expr, $store:expr) => {
        impl Code {
            #[inline]
            pub fn $rr<V: VecReg>(&mut self, dst: V, src: V) {
                // Gas uses the store opcode (reg = source) when that allows a
                // shorter 2-byte VEX encoding (source extended, dest low).
                if src.vnum() >= 8 && dst.vnum() < 8 {
                    vex(self, $map, $pp, V::L, false, 0, $store, src.vnum(), OpRm::Reg(dst.vnum()), None);
                } else {
                    vex(self, $map, $pp, V::L, false, 0, $load, dst.vnum(), OpRm::Reg(src.vnum()), None);
                }
            }
            #[inline]
            pub fn $rm<V: VecReg>(&mut self, dst: V, m: Mem) {
                vex(self, $map, $pp, V::L, false, 0, $load, dst.vnum(), OpRm::Mem(m), None);
            }
            #[inline]
            pub fn $mr<V: VecReg>(&mut self, m: Mem, src: V) {
                vex(self, $map, $pp, V::L, false, 0, $store, src.vnum(), OpRm::Mem(m), None);
            }
        }
    };
}
/// 4-operand blend with mask in imm8[7:4].
macro_rules! vblendv {
    ($name:ident, $name_m:ident, $pp:expr, $map:expr, $op:expr) => {
        impl Code {
            #[inline]
            pub fn $name<V: VecReg>(&mut self, dst: V, src1: V, src2: V, mask: V) {
                vex(self, $map, $pp, V::L, false, src1.vnum(), $op, dst.vnum(), OpRm::Reg(src2.vnum()), Some(mask.vnum() << 4));
            }
            #[inline]
            pub fn $name_m<V: VecReg>(&mut self, dst: V, src1: V, m: Mem, mask: V) {
                vex(self, $map, $pp, V::L, false, src1.vnum(), $op, dst.vnum(), OpRm::Mem(m), Some(mask.vnum() << 4));
            }
        }
    };
}
/// Shift by immediate count: VEX.NDD (destination in vvvv, source in r/m,
/// opcode extension in ModRM.reg).
macro_rules! vshift_imm {
    ($name:ident, $op:expr, $ext:expr) => {
        impl Code {
            #[inline]
            pub fn $name<V: VecReg>(&mut self, dst: V, src: V, imm: u8) {
                vex(self, M0F, PP66, V::L, false, dst.vnum(), $op, $ext, OpRm::Reg(src.vnum()), Some(imm));
            }
        }
    };
}
/// Variable packed shift: count operand is always Xmm/m128.
macro_rules! vshift_var {
    ($name:ident, $name_m:ident, $op:expr) => {
        impl Code {
            #[inline]
            pub fn $name<V: VecReg>(&mut self, dst: V, src1: V, count: Xmm) {
                vex(self, M0F, PP66, V::L, false, src1.vnum(), $op, dst.vnum(), OpRm::Reg(count.0), None);
            }
            #[inline]
            pub fn $name_m<V: VecReg>(&mut self, dst: V, src1: V, m: Mem) {
                vex(self, M0F, PP66, V::L, false, src1.vnum(), $op, dst.vnum(), OpRm::Mem(m), None);
            }
        }
    };
}

vbin!(vpaddb, vpaddb_m, PP66, M0F, 0xFC);
vbin!(vpaddw, vpaddw_m, PP66, M0F, 0xFD);
vbin!(vpaddd, vpaddd_m, PP66, M0F, 0xFE);
vbin!(vpaddq, vpaddq_m, PP66, M0F, 0xD4);
vbin!(vpsubb, vpsubb_m, PP66, M0F, 0xF8);
vbin!(vpsubw, vpsubw_m, PP66, M0F, 0xF9);
vbin!(vpsubd, vpsubd_m, PP66, M0F, 0xFA);
vbin!(vpsubq, vpsubq_m, PP66, M0F, 0xFB);
vbin!(vpaddsb, vpaddsb_m, PP66, M0F, 0xEC);
vbin!(vpaddsw, vpaddsw_m, PP66, M0F, 0xED);
vbin!(vpaddusb, vpaddusb_m, PP66, M0F, 0xDC);
vbin!(vpaddusw, vpaddusw_m, PP66, M0F, 0xDD);
vbin!(vpsubsb, vpsubsb_m, PP66, M0F, 0xE8);
vbin!(vpsubsw, vpsubsw_m, PP66, M0F, 0xE9);
vbin!(vpsubusb, vpsubusb_m, PP66, M0F, 0xD8);
vbin!(vpsubusw, vpsubusw_m, PP66, M0F, 0xD9);
vbin!(vpcmpeqb, vpcmpeqb_m, PP66, M0F, 0x74);
vbin!(vpcmpeqw, vpcmpeqw_m, PP66, M0F, 0x75);
vbin!(vpcmpeqd, vpcmpeqd_m, PP66, M0F, 0x76);
vbin!(vpsadbw, vpsadbw_m, PP66, M0F, 0xF6);
vbin!(vpcmpgtb, vpcmpgtb_m, PP66, M0F, 0x64);
vbin!(vpcmpgtw, vpcmpgtw_m, PP66, M0F, 0x65);
vbin!(vpcmpgtd, vpcmpgtd_m, PP66, M0F, 0x66);
vbin!(vpmullw, vpmullw_m, PP66, M0F, 0xD5);
vbin!(vpmulhw, vpmulhw_m, PP66, M0F, 0xE5);
vbin!(vpmulhuw, vpmulhuw_m, PP66, M0F, 0xE4);
vbin!(vpmuludq, vpmuludq_m, PP66, M0F, 0xF4);
vbin!(vpmaddwd, vpmaddwd_m, PP66, M0F, 0xF5);
vbin!(vpavgb, vpavgb_m, PP66, M0F, 0xE0);
vbin!(vpavgw, vpavgw_m, PP66, M0F, 0xE3);
vbin!(vpminub, vpminub_m, PP66, M0F, 0xDA);
vbin!(vpmaxub, vpmaxub_m, PP66, M0F, 0xDE);
vbin!(vpminsw, vpminsw_m, PP66, M0F, 0xEA);
vbin!(vpmaxsw, vpmaxsw_m, PP66, M0F, 0xEE);
vbin!(vpand, vpand_m, PP66, M0F, 0xDB);
vbin!(vpandn, vpandn_m, PP66, M0F, 0xDF);
vbin!(vpor, vpor_m, PP66, M0F, 0xEB);
vbin!(vpxor, vpxor_m, PP66, M0F, 0xEF);
vbin!(vpunpcklbw, vpunpcklbw_m, PP66, M0F, 0x60);
vbin!(vpunpcklwd, vpunpcklwd_m, PP66, M0F, 0x61);
vbin!(vpunpckldq, vpunpckldq_m, PP66, M0F, 0x62);
vbin!(vpunpcklqdq, vpunpcklqdq_m, PP66, M0F, 0x6C);
vbin!(vpunpckhbw, vpunpckhbw_m, PP66, M0F, 0x68);
vbin!(vpunpckhwd, vpunpckhwd_m, PP66, M0F, 0x69);
vbin!(vpunpckhdq, vpunpckhdq_m, PP66, M0F, 0x6A);
vbin!(vpunpckhqdq, vpunpckhqdq_m, PP66, M0F, 0x6D);
vbin!(vpacksswb, vpacksswb_m, PP66, M0F, 0x63);
vbin!(vpackssdw, vpackssdw_m, PP66, M0F, 0x6B);
vbin!(vpackuswb, vpackuswb_m, PP66, M0F, 0x67);
vshift_var!(vpsllw, vpsllw_m, 0xF1);
vshift_var!(vpslld, vpslld_m, 0xF2);
vshift_var!(vpsllq, vpsllq_m, 0xF3);
vshift_var!(vpsrlw, vpsrlw_m, 0xD1);
vshift_var!(vpsrld, vpsrld_m, 0xD2);
vshift_var!(vpsrlq, vpsrlq_m, 0xD3);
vshift_var!(vpsraw, vpsraw_m, 0xE1);
vshift_var!(vpsrad, vpsrad_m, 0xE2);
vbin!(vpcmpeqq, vpcmpeqq_m, PP66, M0F38, 0x29);
vbin!(vpcmpgtq, vpcmpgtq_m, PP66, M0F38, 0x37);
vbin!(vpmulld, vpmulld_m, PP66, M0F38, 0x40);
vbin!(vpmaddubsw, vpmaddubsw_m, PP66, M0F38, 0x04);
vbin!(vpmulhrsw, vpmulhrsw_m, PP66, M0F38, 0x0B);
vbin!(vpminsb, vpminsb_m, PP66, M0F38, 0x38);
vbin!(vpmaxsb, vpmaxsb_m, PP66, M0F38, 0x3C);
vbin!(vpminuw, vpminuw_m, PP66, M0F38, 0x3A);
vbin!(vpmaxuw, vpmaxuw_m, PP66, M0F38, 0x3E);
vbin!(vpminsd, vpminsd_m, PP66, M0F38, 0x39);
vbin!(vpmaxsd, vpmaxsd_m, PP66, M0F38, 0x3D);
vbin!(vpminud, vpminud_m, PP66, M0F38, 0x3B);
vbin!(vpmaxud, vpmaxud_m, PP66, M0F38, 0x3F);
vbin!(vpackusdw, vpackusdw_m, PP66, M0F38, 0x2B);
vbin!(vpshufb, vpshufb_m, PP66, M0F38, 0x00);
vbin!(vpsignb, vpsignb_m, PP66, M0F38, 0x08);
vbin!(vpsignw, vpsignw_m, PP66, M0F38, 0x09);
vbin!(vpsignd, vpsignd_m, PP66, M0F38, 0x0A);
vbin!(vphaddw, vphaddw_m, PP66, M0F38, 0x01);
vbin!(vphaddd, vphaddd_m, PP66, M0F38, 0x02);
vbin!(vphaddsw, vphaddsw_m, PP66, M0F38, 0x03);
vbin!(vphsubw, vphsubw_m, PP66, M0F38, 0x05);
vbin!(vphsubd, vphsubd_m, PP66, M0F38, 0x06);
vbin!(vphsubsw, vphsubsw_m, PP66, M0F38, 0x07);
vun!(vpabsb, vpabsb_m, PP66, M0F38, 0x1C);
vun!(vpabsw, vpabsw_m, PP66, M0F38, 0x1D);
vun!(vpabsd, vpabsd_m, PP66, M0F38, 0x1E);
impl Code {
    #[inline]
    pub fn vphminposuw(&mut self, dst: Xmm, src: Xmm) {
        vex(self, M0F38, PP66, false, false, 0, 0x41, dst.0, OpRm::Reg(src.0), None);
    }
    #[inline]
    pub fn vphminposuw_m(&mut self, dst: Xmm, m: Mem) {
        vex(self, M0F38, PP66, false, false, 0, 0x41, dst.0, OpRm::Mem(m), None);
    }
}
vun_xsrc!(vpmovsxbw, vpmovsxbw_m, PP66, M0F38, 0x20);
vun_xsrc!(vpmovsxbd, vpmovsxbd_m, PP66, M0F38, 0x21);
vun_xsrc!(vpmovsxbq, vpmovsxbq_m, PP66, M0F38, 0x22);
vun_xsrc!(vpmovsxwd, vpmovsxwd_m, PP66, M0F38, 0x23);
vun_xsrc!(vpmovsxwq, vpmovsxwq_m, PP66, M0F38, 0x24);
vun_xsrc!(vpmovsxdq, vpmovsxdq_m, PP66, M0F38, 0x25);
vun_xsrc!(vpmovzxbw, vpmovzxbw_m, PP66, M0F38, 0x30);
vun_xsrc!(vpmovzxbd, vpmovzxbd_m, PP66, M0F38, 0x31);
vun_xsrc!(vpmovzxbq, vpmovzxbq_m, PP66, M0F38, 0x32);
vun_xsrc!(vpmovzxwd, vpmovzxwd_m, PP66, M0F38, 0x33);
vun_xsrc!(vpmovzxwq, vpmovzxwq_m, PP66, M0F38, 0x34);
vun_xsrc!(vpmovzxdq, vpmovzxdq_m, PP66, M0F38, 0x35);
vbin!(vaddps, vaddps_m, PP0, M0F, 0x58);
vbin!(vaddpd, vaddpd_m, PP66, M0F, 0x58);
vbin!(vsubps, vsubps_m, PP0, M0F, 0x5C);
vbin!(vsubpd, vsubpd_m, PP66, M0F, 0x5C);
vbin!(vmulps, vmulps_m, PP0, M0F, 0x59);
vbin!(vmulpd, vmulpd_m, PP66, M0F, 0x59);
vbin!(vdivps, vdivps_m, PP0, M0F, 0x5E);
vbin!(vdivpd, vdivpd_m, PP66, M0F, 0x5E);
vbin!(vminps, vminps_m, PP0, M0F, 0x5D);
vbin!(vminpd, vminpd_m, PP66, M0F, 0x5D);
vbin!(vmaxps, vmaxps_m, PP0, M0F, 0x5F);
vbin!(vmaxpd, vmaxpd_m, PP66, M0F, 0x5F);
vbin!(vandps, vandps_m, PP0, M0F, 0x54);
vbin!(vandpd, vandpd_m, PP66, M0F, 0x54);
vbin!(vandnps, vandnps_m, PP0, M0F, 0x55);
vbin!(vandnpd, vandnpd_m, PP66, M0F, 0x55);
vbin!(vorps, vorps_m, PP0, M0F, 0x56);
vbin!(vorpd, vorpd_m, PP66, M0F, 0x56);
vbin!(vxorps, vxorps_m, PP0, M0F, 0x57);
vbin!(vxorpd, vxorpd_m, PP66, M0F, 0x57);
vbin!(vaddsubps, vaddsubps_m, PPF2, M0F, 0xD0);
vbin!(vaddsubpd, vaddsubpd_m, PP66, M0F, 0xD0);
vbin!(vhaddps, vhaddps_m, PPF2, M0F, 0x7C);
vbin!(vhaddpd, vhaddpd_m, PP66, M0F, 0x7C);
vbin!(vhsubps, vhsubps_m, PPF2, M0F, 0x7D);
vbin!(vhsubpd, vhsubpd_m, PP66, M0F, 0x7D);
vbin!(vunpcklps, vunpcklps_m, PP0, M0F, 0x14);
vbin!(vunpckhps, vunpckhps_m, PP0, M0F, 0x15);
vbin!(vunpcklpd, vunpcklpd_m, PP66, M0F, 0x14);
vbin!(vunpckhpd, vunpckhpd_m, PP66, M0F, 0x15);
vbin_x!(vaddss, vaddss_m, PPF3, M0F, 0x58);
vbin_x!(vaddsd, vaddsd_m, PPF2, M0F, 0x58);
vbin_x!(vsubss, vsubss_m, PPF3, M0F, 0x5C);
vbin_x!(vsubsd, vsubsd_m, PPF2, M0F, 0x5C);
vbin_x!(vmulss, vmulss_m, PPF3, M0F, 0x59);
vbin_x!(vmulsd, vmulsd_m, PPF2, M0F, 0x59);
vbin_x!(vdivss, vdivss_m, PPF3, M0F, 0x5E);
vbin_x!(vdivsd, vdivsd_m, PPF2, M0F, 0x5E);
vbin_x!(vminss, vminss_m, PPF3, M0F, 0x5D);
vbin_x!(vminsd, vminsd_m, PPF2, M0F, 0x5D);
vbin_x!(vmaxss, vmaxss_m, PPF3, M0F, 0x5F);
vbin_x!(vmaxsd, vmaxsd_m, PPF2, M0F, 0x5F);
vbin_x!(vsqrtss, vsqrtss_m, PPF3, M0F, 0x51);
vbin_x!(vsqrtsd, vsqrtsd_m, PPF2, M0F, 0x51);
vbin_x!(vrcpss, vrcpss_m, PPF3, M0F, 0x53);
vbin_x!(vrsqrtss, vrsqrtss_m, PPF3, M0F, 0x52);
vbin_x!(vcvtss2sd, vcvtss2sd_m, PPF3, M0F, 0x5A);
vbin_x!(vcvtsd2ss, vcvtsd2ss_m, PPF2, M0F, 0x5A);
vun!(vsqrtps, vsqrtps_m, PP0, M0F, 0x51);
vun!(vsqrtpd, vsqrtpd_m, PP66, M0F, 0x51);
vun!(vrcpps, vrcpps_m, PP0, M0F, 0x53);
vun!(vrsqrtps, vrsqrtps_m, PP0, M0F, 0x52);
vbin_imm!(vcmpps, vcmpps_m, PP0, M0F, 0xC2);
vbin_imm!(vcmppd, vcmppd_m, PP66, M0F, 0xC2);
vbin_imm!(vshufps, vshufps_m, PP0, M0F, 0xC6);
vbin_imm!(vshufpd, vshufpd_m, PP66, M0F, 0xC6);
vbin_x_imm!(vcmpss, vcmpss_m, PPF3, M0F, 0xC2);
vbin_x_imm!(vcmpsd, vcmpsd_m, PPF2, M0F, 0xC2);
vbin_imm!(vblendps, vblendps_m, PP66, M0F3A, 0x0C);
vbin_imm!(vblendpd, vblendpd_m, PP66, M0F3A, 0x0D);
vbin_imm!(vpblendw, vpblendw_m, PP66, M0F3A, 0x0E);
vbin_imm!(vpblendd, vpblendd_m, PP66, M0F3A, 0x02);
vbin_imm!(vpalignr, vpalignr_m, PP66, M0F3A, 0x0F);
vbin_x_imm!(vroundss, vroundss_m, PP66, M0F3A, 0x0A);
vbin_x_imm!(vroundsd, vroundsd_m, PP66, M0F3A, 0x0B);
vun_imm!(vroundps, vroundps_m, PP66, M0F3A, 0x08);
vun_imm!(vroundpd, vroundpd_m, PP66, M0F3A, 0x09);
impl Code {
    #[inline]
    pub fn vinsertps(&mut self, dst: Xmm, src1: Xmm, src2: Xmm, imm: u8) {
        vex(self, M0F3A, PP66, false, false, src1.0, 0x21, dst.0, OpRm::Reg(src2.0), Some(imm));
    }
    #[inline]
    pub fn vinsertps_m(&mut self, dst: Xmm, src1: Xmm, m: Mem, imm: u8) {
        vex(self, M0F3A, PP66, false, false, src1.0, 0x21, dst.0, OpRm::Mem(m), Some(imm));
    }
}
vblendv!(vblendvps, vblendvps_m, PP66, M0F3A, 0x4A);
vblendv!(vblendvpd, vblendvpd_m, PP66, M0F3A, 0x4B);
vblendv!(vpblendvb, vpblendvb_m, PP66, M0F3A, 0x4C);
vun_imm!(vpshufd, vpshufd_m, PP66, M0F, 0x70);
vun_imm!(vpshufhw, vpshufhw_m, PPF3, M0F, 0x70);
vun_imm!(vpshuflw, vpshuflw_m, PPF2, M0F, 0x70);
vun_imm!(vpermilps_imm, vpermilps_imm_m, PP66, M0F3A, 0x04);
vun_imm!(vpermilpd_imm, vpermilpd_imm_m, PP66, M0F3A, 0x05);
vbin!(vpermilps_var, vpermilps_var_m, PP66, M0F38, 0x0C);
vbin!(vpermilpd_var, vpermilpd_var_m, PP66, M0F38, 0x0D);
impl Code {
    #[inline]
    pub fn vpermps(&mut self, dst: Ymm, src1: Ymm, src2: Ymm) {
        vex(self, M0F38, PP66, true, false, src1.0, 0x16, dst.0, OpRm::Reg(src2.0), None);
    }
    #[inline]
    pub fn vpermps_m(&mut self, dst: Ymm, src1: Ymm, m: Mem) {
        vex(self, M0F38, PP66, true, false, src1.0, 0x16, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vpermd(&mut self, dst: Ymm, src1: Ymm, src2: Ymm) {
        vex(self, M0F38, PP66, true, false, src1.0, 0x36, dst.0, OpRm::Reg(src2.0), None);
    }
    #[inline]
    pub fn vpermd_m(&mut self, dst: Ymm, src1: Ymm, m: Mem) {
        vex(self, M0F38, PP66, true, false, src1.0, 0x36, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vpermq(&mut self, dst: Ymm, src: Ymm, imm: u8) {
        vex(self, M0F3A, PP66, true, true, 0, 0x00, dst.0, OpRm::Reg(src.0), Some(imm));
    }
    #[inline]
    pub fn vpermq_m(&mut self, dst: Ymm, m: Mem, imm: u8) {
        vex(self, M0F3A, PP66, true, true, 0, 0x00, dst.0, OpRm::Mem(m), Some(imm));
    }
    #[inline]
    pub fn vpermpd(&mut self, dst: Ymm, src: Ymm, imm: u8) {
        vex(self, M0F3A, PP66, true, true, 0, 0x01, dst.0, OpRm::Reg(src.0), Some(imm));
    }
    #[inline]
    pub fn vpermpd_m(&mut self, dst: Ymm, m: Mem, imm: u8) {
        vex(self, M0F3A, PP66, true, true, 0, 0x01, dst.0, OpRm::Mem(m), Some(imm));
    }
    #[inline]
    pub fn vperm2f128(&mut self, dst: Ymm, src1: Ymm, src2: Ymm, imm: u8) {
        vex(self, M0F3A, PP66, true, false, src1.0, 0x06, dst.0, OpRm::Reg(src2.0), Some(imm));
    }
    #[inline]
    pub fn vperm2f128_m(&mut self, dst: Ymm, src1: Ymm, m: Mem, imm: u8) {
        vex(self, M0F3A, PP66, true, false, src1.0, 0x06, dst.0, OpRm::Mem(m), Some(imm));
    }
    #[inline]
    pub fn vperm2i128(&mut self, dst: Ymm, src1: Ymm, src2: Ymm, imm: u8) {
        vex(self, M0F3A, PP66, true, false, src1.0, 0x46, dst.0, OpRm::Reg(src2.0), Some(imm));
    }
    #[inline]
    pub fn vperm2i128_m(&mut self, dst: Ymm, src1: Ymm, m: Mem, imm: u8) {
        vex(self, M0F3A, PP66, true, false, src1.0, 0x46, dst.0, OpRm::Mem(m), Some(imm));
    }
    #[inline]
    pub fn vinsertf128(&mut self, dst: Ymm, src1: Ymm, src2: Xmm, imm: u8) {
        vex(self, M0F3A, PP66, true, false, src1.0, 0x18, dst.0, OpRm::Reg(src2.0), Some(imm));
    }
    #[inline]
    pub fn vinsertf128_m(&mut self, dst: Ymm, src1: Ymm, m: Mem, imm: u8) {
        vex(self, M0F3A, PP66, true, false, src1.0, 0x18, dst.0, OpRm::Mem(m), Some(imm));
    }
    #[inline]
    pub fn vinserti128(&mut self, dst: Ymm, src1: Ymm, src2: Xmm, imm: u8) {
        vex(self, M0F3A, PP66, true, false, src1.0, 0x38, dst.0, OpRm::Reg(src2.0), Some(imm));
    }
    #[inline]
    pub fn vinserti128_m(&mut self, dst: Ymm, src1: Ymm, m: Mem, imm: u8) {
        vex(self, M0F3A, PP66, true, false, src1.0, 0x38, dst.0, OpRm::Mem(m), Some(imm));
    }
    // VEXTRACTF128/I128: ModRM.reg = ymm source, r/m = xmm/mem dest.
    #[inline]
    pub fn vextractf128(&mut self, dst: Xmm, src: Ymm, imm: u8) {
        vex(self, M0F3A, PP66, true, false, 0, 0x19, src.0, OpRm::Reg(dst.0), Some(imm));
    }
    #[inline]
    pub fn vextractf128_m(&mut self, m: Mem, src: Ymm, imm: u8) {
        vex(self, M0F3A, PP66, true, false, 0, 0x19, src.0, OpRm::Mem(m), Some(imm));
    }
    #[inline]
    pub fn vextracti128(&mut self, dst: Xmm, src: Ymm, imm: u8) {
        vex(self, M0F3A, PP66, true, false, 0, 0x39, src.0, OpRm::Reg(dst.0), Some(imm));
    }
    #[inline]
    pub fn vextracti128_m(&mut self, m: Mem, src: Ymm, imm: u8) {
        vex(self, M0F3A, PP66, true, false, 0, 0x39, src.0, OpRm::Mem(m), Some(imm));
    }
}
vbin_w!(vpsllvd, vpsllvd_m, PP66, M0F38, 0x47, false);
vbin_w!(vpsllvq, vpsllvq_m, PP66, M0F38, 0x47, true);
vbin_w!(vpsrlvd, vpsrlvd_m, PP66, M0F38, 0x45, false);
vbin_w!(vpsrlvq, vpsrlvq_m, PP66, M0F38, 0x45, true);
vbin_w!(vpsravd, vpsravd_m, PP66, M0F38, 0x46, false);
vun_xsrc!(vbroadcastss, vbroadcastss_m, PP66, M0F38, 0x18);
impl Code {
    #[inline]
    pub fn vbroadcastsd(&mut self, dst: Ymm, src: Xmm) {
        vex(self, M0F38, PP66, true, false, 0, 0x19, dst.0, OpRm::Reg(src.0), None);
    }
    #[inline]
    pub fn vbroadcastsd_m(&mut self, dst: Ymm, m: Mem) {
        vex(self, M0F38, PP66, true, false, 0, 0x19, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vbroadcastf128(&mut self, dst: Ymm, m: Mem) {
        vex(self, M0F38, PP66, true, false, 0, 0x1A, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vbroadcasti128(&mut self, dst: Ymm, m: Mem) {
        vex(self, M0F38, PP66, true, false, 0, 0x5A, dst.0, OpRm::Mem(m), None);
    }
}
vun_xsrc!(vpbroadcastb, vpbroadcastb_m, PP66, M0F38, 0x78);
vun_xsrc!(vpbroadcastw, vpbroadcastw_m, PP66, M0F38, 0x79);
vun_xsrc!(vpbroadcastd, vpbroadcastd_m, PP66, M0F38, 0x58);
vun_xsrc!(vpbroadcastq, vpbroadcastq_m, PP66, M0F38, 0x59);
vun!(vtestps, vtestps_m, PP66, M0F38, 0x0E);
vun!(vtestpd, vtestpd_m, PP66, M0F38, 0x0F);
vun!(vptest, vptest_m, PP66, M0F38, 0x17);
vshift_imm!(vpsrlw_imm, 0x71, 2);
vshift_imm!(vpsraw_imm, 0x71, 4);
vshift_imm!(vpsllw_imm, 0x71, 6);
vshift_imm!(vpsrld_imm, 0x72, 2);
vshift_imm!(vpsrad_imm, 0x72, 4);
vshift_imm!(vpslld_imm, 0x72, 6);
vshift_imm!(vpsrlq_imm, 0x73, 2);
vshift_imm!(vpsrldq_imm, 0x73, 3);
vshift_imm!(vpsllq_imm, 0x73, 6);
vshift_imm!(vpslldq_imm, 0x73, 7);
vun_xsrc!(vcvtps2pd, vcvtps2pd_m, PP0, M0F, 0x5A);
vun!(vcvtdq2ps, vcvtdq2ps_m, PP0, M0F, 0x5B);
vun!(vcvtps2dq, vcvtps2dq_m, PP66, M0F, 0x5B);
vun!(vcvttps2dq, vcvttps2dq_m, PPF3, M0F, 0x5B);
vun_xsrc!(vcvtdq2pd, vcvtdq2pd_m, PPF3, M0F, 0xE6);
impl Code {
    #[inline]
    pub fn vcvtpd2ps<S: VecReg>(&mut self, dst: Xmm, src: S) {
        vex(self, M0F, PP66, S::L, false, 0, 0x5A, dst.0, OpRm::Reg(src.vnum()), None);
    }
    #[inline]
    pub fn vcvtpd2ps_m(&mut self, dst: Xmm, m: Mem) {
        vex(self, M0F, PP66, false, false, 0, 0x5A, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vcvtpd2ps_m256(&mut self, dst: Xmm, m: Mem) {
        vex(self, M0F, PP66, true, false, 0, 0x5A, dst.0, OpRm::Mem(m), None);
    }
}
impl Code {
    #[inline]
    pub fn vcvtpd2dq<S: VecReg>(&mut self, dst: Xmm, src: S) {
        vex(self, M0F, PPF2, S::L, false, 0, 0xE6, dst.0, OpRm::Reg(src.vnum()), None);
    }
    #[inline]
    pub fn vcvtpd2dq_m(&mut self, dst: Xmm, m: Mem) {
        vex(self, M0F, PPF2, false, false, 0, 0xE6, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vcvtpd2dq_m256(&mut self, dst: Xmm, m: Mem) {
        vex(self, M0F, PPF2, true, false, 0, 0xE6, dst.0, OpRm::Mem(m), None);
    }
}
impl Code {
    #[inline]
    pub fn vcvttpd2dq<S: VecReg>(&mut self, dst: Xmm, src: S) {
        vex(self, M0F, PP66, S::L, false, 0, 0xE6, dst.0, OpRm::Reg(src.vnum()), None);
    }
    #[inline]
    pub fn vcvttpd2dq_m(&mut self, dst: Xmm, m: Mem) {
        vex(self, M0F, PP66, false, false, 0, 0xE6, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vcvttpd2dq_m256(&mut self, dst: Xmm, m: Mem) {
        vex(self, M0F, PP66, true, false, 0, 0xE6, dst.0, OpRm::Mem(m), None);
    }
}
impl Code {
    #[inline]
    pub fn vcvtsi2ss_r32(&mut self, dst: Xmm, src1: Xmm, src2: R32) {
        vex(self, M0F, PPF3, false, false, src1.0, 0x2A, dst.0, OpRm::Reg(src2.0), None);
    }
    #[inline]
    pub fn vcvtsi2ss_r64(&mut self, dst: Xmm, src1: Xmm, src2: R64) {
        vex(self, M0F, PPF3, false, true, src1.0, 0x2A, dst.0, OpRm::Reg(src2.0), None);
    }
    #[inline]
    pub fn vcvtsi2ss_m32(&mut self, dst: Xmm, src1: Xmm, m: Mem) {
        vex(self, M0F, PPF3, false, false, src1.0, 0x2A, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vcvtsi2ss_m64(&mut self, dst: Xmm, src1: Xmm, m: Mem) {
        vex(self, M0F, PPF3, false, true, src1.0, 0x2A, dst.0, OpRm::Mem(m), None);
    }
}
impl Code {
    #[inline]
    pub fn vcvtsi2sd_r32(&mut self, dst: Xmm, src1: Xmm, src2: R32) {
        vex(self, M0F, PPF2, false, false, src1.0, 0x2A, dst.0, OpRm::Reg(src2.0), None);
    }
    #[inline]
    pub fn vcvtsi2sd_r64(&mut self, dst: Xmm, src1: Xmm, src2: R64) {
        vex(self, M0F, PPF2, false, true, src1.0, 0x2A, dst.0, OpRm::Reg(src2.0), None);
    }
    #[inline]
    pub fn vcvtsi2sd_m32(&mut self, dst: Xmm, src1: Xmm, m: Mem) {
        vex(self, M0F, PPF2, false, false, src1.0, 0x2A, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vcvtsi2sd_m64(&mut self, dst: Xmm, src1: Xmm, m: Mem) {
        vex(self, M0F, PPF2, false, true, src1.0, 0x2A, dst.0, OpRm::Mem(m), None);
    }
}
impl Code {
    #[inline]
    pub fn vcvtss2si_r32_x(&mut self, dst: R32, src: Xmm) {
        vex(self, M0F, PPF3, false, false, 0, 0x2D, dst.0, OpRm::Reg(src.0), None);
    }
    #[inline]
    pub fn vcvtss2si_r32_m(&mut self, dst: R32, m: Mem) {
        vex(self, M0F, PPF3, false, false, 0, 0x2D, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vcvtss2si_r64_x(&mut self, dst: R64, src: Xmm) {
        vex(self, M0F, PPF3, false, true, 0, 0x2D, dst.0, OpRm::Reg(src.0), None);
    }
    #[inline]
    pub fn vcvtss2si_r64_m(&mut self, dst: R64, m: Mem) {
        vex(self, M0F, PPF3, false, true, 0, 0x2D, dst.0, OpRm::Mem(m), None);
    }
}
impl Code {
    #[inline]
    pub fn vcvtsd2si_r32_x(&mut self, dst: R32, src: Xmm) {
        vex(self, M0F, PPF2, false, false, 0, 0x2D, dst.0, OpRm::Reg(src.0), None);
    }
    #[inline]
    pub fn vcvtsd2si_r32_m(&mut self, dst: R32, m: Mem) {
        vex(self, M0F, PPF2, false, false, 0, 0x2D, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vcvtsd2si_r64_x(&mut self, dst: R64, src: Xmm) {
        vex(self, M0F, PPF2, false, true, 0, 0x2D, dst.0, OpRm::Reg(src.0), None);
    }
    #[inline]
    pub fn vcvtsd2si_r64_m(&mut self, dst: R64, m: Mem) {
        vex(self, M0F, PPF2, false, true, 0, 0x2D, dst.0, OpRm::Mem(m), None);
    }
}
impl Code {
    #[inline]
    pub fn vcvttss2si_r32_x(&mut self, dst: R32, src: Xmm) {
        vex(self, M0F, PPF3, false, false, 0, 0x2C, dst.0, OpRm::Reg(src.0), None);
    }
    #[inline]
    pub fn vcvttss2si_r32_m(&mut self, dst: R32, m: Mem) {
        vex(self, M0F, PPF3, false, false, 0, 0x2C, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vcvttss2si_r64_x(&mut self, dst: R64, src: Xmm) {
        vex(self, M0F, PPF3, false, true, 0, 0x2C, dst.0, OpRm::Reg(src.0), None);
    }
    #[inline]
    pub fn vcvttss2si_r64_m(&mut self, dst: R64, m: Mem) {
        vex(self, M0F, PPF3, false, true, 0, 0x2C, dst.0, OpRm::Mem(m), None);
    }
}
impl Code {
    #[inline]
    pub fn vcvttsd2si_r32_x(&mut self, dst: R32, src: Xmm) {
        vex(self, M0F, PPF2, false, false, 0, 0x2C, dst.0, OpRm::Reg(src.0), None);
    }
    #[inline]
    pub fn vcvttsd2si_r32_m(&mut self, dst: R32, m: Mem) {
        vex(self, M0F, PPF2, false, false, 0, 0x2C, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vcvttsd2si_r64_x(&mut self, dst: R64, src: Xmm) {
        vex(self, M0F, PPF2, false, true, 0, 0x2C, dst.0, OpRm::Reg(src.0), None);
    }
    #[inline]
    pub fn vcvttsd2si_r64_m(&mut self, dst: R64, m: Mem) {
        vex(self, M0F, PPF2, false, true, 0, 0x2C, dst.0, OpRm::Mem(m), None);
    }
}
vmov3!(vmovdqa, vmovdqa_m, vmovdqa_mr, PP66, M0F, 0x6F, 0x7F);
vmov3!(vmovdqu, vmovdqu_m, vmovdqu_mr, PPF3, M0F, 0x6F, 0x7F);
vmov3!(vmovaps, vmovaps_m, vmovaps_mr, PP0, M0F, 0x28, 0x29);
vmov3!(vmovups, vmovups_m, vmovups_mr, PP0, M0F, 0x10, 0x11);
vmov3!(vmovapd, vmovapd_m, vmovapd_mr, PP66, M0F, 0x28, 0x29);
vmov3!(vmovupd, vmovupd_m, vmovupd_mr, PP66, M0F, 0x10, 0x11);
vun!(vmovsldup, vmovsldup_m, PPF3, M0F, 0x12);
vun!(vmovshdup, vmovshdup_m, PPF3, M0F, 0x16);
vun!(vmovddup, vmovddup_m, PPF2, M0F, 0x12);
impl Code {
    // vmovss / vmovsd. The 3-operand forms merge the upper lanes from src1.
    #[inline]
    pub fn vmovss_rrr(&mut self, dst: Xmm, src1: Xmm, src2: Xmm) {
        vex(self, M0F, PPF3, false, false, src1.0, 0x10, dst.0, OpRm::Reg(src2.0), None);
    }
    #[inline]
    pub fn vmovss_rm(&mut self, dst: Xmm, m: Mem) {
        vex(self, M0F, PPF3, false, false, 0, 0x10, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vmovss_mr(&mut self, m: Mem, src: Xmm) {
        vex(self, M0F, PPF3, false, false, 0, 0x11, src.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vmovsd_rrr(&mut self, dst: Xmm, src1: Xmm, src2: Xmm) {
        vex(self, M0F, PPF2, false, false, src1.0, 0x10, dst.0, OpRm::Reg(src2.0), None);
    }
    #[inline]
    pub fn vmovsd_rm(&mut self, dst: Xmm, m: Mem) {
        vex(self, M0F, PPF2, false, false, 0, 0x10, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vmovsd_mr(&mut self, m: Mem, src: Xmm) {
        vex(self, M0F, PPF2, false, false, 0, 0x11, src.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vmovhlps(&mut self, dst: Xmm, src1: Xmm, src2: Xmm) {
        vex(self, M0F, PP0, false, false, src1.0, 0x12, dst.0, OpRm::Reg(src2.0), None);
    }
    #[inline]
    pub fn vmovlhps(&mut self, dst: Xmm, src1: Xmm, src2: Xmm) {
        vex(self, M0F, PP0, false, false, src1.0, 0x16, dst.0, OpRm::Reg(src2.0), None);
    }
    #[inline]
    pub fn vmovlps(&mut self, dst: Xmm, src1: Xmm, m: Mem) {
        vex(self, M0F, PP0, false, false, src1.0, 0x12, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vmovlps_mr(&mut self, m: Mem, src: Xmm) {
        vex(self, M0F, PP0, false, false, 0, 0x13, src.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vmovhps(&mut self, dst: Xmm, src1: Xmm, m: Mem) {
        vex(self, M0F, PP0, false, false, src1.0, 0x16, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vmovhps_mr(&mut self, m: Mem, src: Xmm) {
        vex(self, M0F, PP0, false, false, 0, 0x17, src.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vmovlpd(&mut self, dst: Xmm, src1: Xmm, m: Mem) {
        vex(self, M0F, PP66, false, false, src1.0, 0x12, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vmovlpd_mr(&mut self, m: Mem, src: Xmm) {
        vex(self, M0F, PP66, false, false, 0, 0x13, src.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vmovhpd(&mut self, dst: Xmm, src1: Xmm, m: Mem) {
        vex(self, M0F, PP66, false, false, src1.0, 0x16, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vmovhpd_mr(&mut self, m: Mem, src: Xmm) {
        vex(self, M0F, PP66, false, false, 0, 0x17, src.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vmovntdq_mr<V: VecReg>(&mut self, m: Mem, src: V) {
        vex(self, M0F, PP66, V::L, false, 0, 0xE7, src.vnum(), OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vmovntps_mr<V: VecReg>(&mut self, m: Mem, src: V) {
        vex(self, M0F, PP0, V::L, false, 0, 0x2B, src.vnum(), OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vmovntpd_mr<V: VecReg>(&mut self, m: Mem, src: V) {
        vex(self, M0F, PP66, V::L, false, 0, 0x2B, src.vnum(), OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vmovntdqa_m<V: VecReg>(&mut self, dst: V, m: Mem) {
        vex(self, M0F38, PP66, V::L, false, 0, 0x2A, dst.vnum(), OpRm::Mem(m), None);
    }
    // GPR <-> XMM moves
    #[inline]
    pub fn vmovd_xmm_r32(&mut self, dst: Xmm, src: R32) {
        vex(self, M0F, PP66, false, false, 0, 0x6E, dst.0, OpRm::Reg(src.0), None);
    }
    #[inline]
    pub fn vmovd_xmm_m(&mut self, dst: Xmm, m: Mem) {
        vex(self, M0F, PP66, false, false, 0, 0x6E, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vmovd_r32_xmm(&mut self, dst: R32, src: Xmm) {
        vex(self, M0F, PP66, false, false, 0, 0x7E, src.0, OpRm::Reg(dst.0), None);
    }
    #[inline]
    pub fn vmovd_m_xmm(&mut self, m: Mem, src: Xmm) {
        vex(self, M0F, PP66, false, false, 0, 0x7E, src.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vmovq_xmm_r64(&mut self, dst: Xmm, src: R64) {
        vex(self, M0F, PP66, false, true, 0, 0x6E, dst.0, OpRm::Reg(src.0), None);
    }
    #[inline]
    pub fn vmovq_r64_xmm(&mut self, dst: R64, src: Xmm) {
        vex(self, M0F, PP66, false, true, 0, 0x7E, src.0, OpRm::Reg(dst.0), None);
    }
    #[inline]
    pub fn vmovq_xmm_xmm(&mut self, dst: Xmm, src: Xmm) {
        vex(self, M0F, PPF3, false, false, 0, 0x7E, dst.0, OpRm::Reg(src.0), None);
    }
    #[inline]
    pub fn vmovq_xmm_m(&mut self, dst: Xmm, m: Mem) {
        vex(self, M0F, PPF3, false, false, 0, 0x7E, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vmovq_m_xmm(&mut self, m: Mem, src: Xmm) {
        vex(self, M0F, PP66, false, false, 0, 0xD6, src.0, OpRm::Mem(m), None);
    }
    // mask extraction
    #[inline]
    pub fn vmovmskps<V: VecReg>(&mut self, dst: R32, src: V) {
        vex(self, M0F, PP0, V::L, false, 0, 0x50, dst.0, OpRm::Reg(src.vnum()), None);
    }
    #[inline]
    pub fn vmovmskpd<V: VecReg>(&mut self, dst: R32, src: V) {
        vex(self, M0F, PP66, V::L, false, 0, 0x50, dst.0, OpRm::Reg(src.vnum()), None);
    }
    #[inline]
    pub fn vpmovmskb<V: VecReg>(&mut self, dst: R32, src: V) {
        vex(self, M0F, PP66, V::L, false, 0, 0xD7, dst.0, OpRm::Reg(src.vnum()), None);
    }
}
impl Code {
    #[inline]
    pub fn vpextrb_r32_imm(&mut self, dst: R32, src: Xmm, imm: u8) {
        vex(self, M0F3A, PP66, false, false, 0, 0x14, src.0, OpRm::Reg(dst.0), Some(imm));
    }
    #[inline]
    pub fn vpextrb_m_imm(&mut self, m: Mem, src: Xmm, imm: u8) {
        vex(self, M0F3A, PP66, false, false, 0, 0x14, src.0, OpRm::Mem(m), Some(imm));
    }
    /// register-destination form: VEX.128.66.0F C5 /r ib (reg = GPR dest)
    #[inline]
    pub fn vpextrw_r32_imm(&mut self, dst: R32, src: Xmm, imm: u8) {
        vex(self, M0F, PP66, false, false, 0, 0xC5, dst.0, OpRm::Reg(src.0), Some(imm));
    }
    /// memory-destination form: VEX.128.66.0F3A 15 /r ib (reg = xmm source)
    #[inline]
    pub fn vpextrw_m_imm(&mut self, m: Mem, src: Xmm, imm: u8) {
        vex(self, M0F3A, PP66, false, false, 0, 0x15, src.0, OpRm::Mem(m), Some(imm));
    }
    #[inline]
    pub fn vpextrd_r32_imm(&mut self, dst: R32, src: Xmm, imm: u8) {
        vex(self, M0F3A, PP66, false, false, 0, 0x16, src.0, OpRm::Reg(dst.0), Some(imm));
    }
    #[inline]
    pub fn vpextrd_m_imm(&mut self, m: Mem, src: Xmm, imm: u8) {
        vex(self, M0F3A, PP66, false, false, 0, 0x16, src.0, OpRm::Mem(m), Some(imm));
    }
    #[inline]
    pub fn vpextrq_r64_imm(&mut self, dst: R64, src: Xmm, imm: u8) {
        vex(self, M0F3A, PP66, false, true, 0, 0x16, src.0, OpRm::Reg(dst.0), Some(imm));
    }
    #[inline]
    pub fn vpextrq_m_imm(&mut self, m: Mem, src: Xmm, imm: u8) {
        vex(self, M0F3A, PP66, false, true, 0, 0x16, src.0, OpRm::Mem(m), Some(imm));
    }
    #[inline]
    pub fn vextractps_r32_imm(&mut self, dst: R32, src: Xmm, imm: u8) {
        vex(self, M0F3A, PP66, false, false, 0, 0x17, src.0, OpRm::Reg(dst.0), Some(imm));
    }
    #[inline]
    pub fn vextractps_m_imm(&mut self, m: Mem, src: Xmm, imm: u8) {
        vex(self, M0F3A, PP66, false, false, 0, 0x17, src.0, OpRm::Mem(m), Some(imm));
    }
    #[inline]
    pub fn vpinsrb_r32_imm(&mut self, dst: Xmm, src1: Xmm, src2: R32, imm: u8) {
        vex(self, M0F3A, PP66, false, false, src1.0, 0x20, dst.0, OpRm::Reg(src2.0), Some(imm));
    }
    #[inline]
    pub fn vpinsrb_m_imm(&mut self, dst: Xmm, src1: Xmm, m: Mem, imm: u8) {
        vex(self, M0F3A, PP66, false, false, src1.0, 0x20, dst.0, OpRm::Mem(m), Some(imm));
    }
    #[inline]
    pub fn vpinsrw_r32_imm(&mut self, dst: Xmm, src1: Xmm, src2: R32, imm: u8) {
        vex(self, M0F, PP66, false, false, src1.0, 0xC4, dst.0, OpRm::Reg(src2.0), Some(imm));
    }
    #[inline]
    pub fn vpinsrw_m_imm(&mut self, dst: Xmm, src1: Xmm, m: Mem, imm: u8) {
        vex(self, M0F, PP66, false, false, src1.0, 0xC4, dst.0, OpRm::Mem(m), Some(imm));
    }
    #[inline]
    pub fn vpinsrd_r32_imm(&mut self, dst: Xmm, src1: Xmm, src2: R32, imm: u8) {
        vex(self, M0F3A, PP66, false, false, src1.0, 0x22, dst.0, OpRm::Reg(src2.0), Some(imm));
    }
    #[inline]
    pub fn vpinsrd_m_imm(&mut self, dst: Xmm, src1: Xmm, m: Mem, imm: u8) {
        vex(self, M0F3A, PP66, false, false, src1.0, 0x22, dst.0, OpRm::Mem(m), Some(imm));
    }
    #[inline]
    pub fn vpinsrq_r64_imm(&mut self, dst: Xmm, src1: Xmm, src2: R64, imm: u8) {
        vex(self, M0F3A, PP66, false, true, src1.0, 0x22, dst.0, OpRm::Reg(src2.0), Some(imm));
    }
    #[inline]
    pub fn vpinsrq_m_imm(&mut self, dst: Xmm, src1: Xmm, m: Mem, imm: u8) {
        vex(self, M0F3A, PP66, false, true, src1.0, 0x22, dst.0, OpRm::Mem(m), Some(imm));
    }
}
impl Code {
    #[inline]
    pub fn vaesenc(&mut self, dst: Xmm, src1: Xmm, src2: Xmm) {
        vex(self, M0F38, PP66, false, false, src1.0, 0xDC, dst.0, OpRm::Reg(src2.0), None);
    }
    #[inline]
    pub fn vaesenc_m(&mut self, dst: Xmm, src1: Xmm, m: Mem) {
        vex(self, M0F38, PP66, false, false, src1.0, 0xDC, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vaesenclast(&mut self, dst: Xmm, src1: Xmm, src2: Xmm) {
        vex(self, M0F38, PP66, false, false, src1.0, 0xDD, dst.0, OpRm::Reg(src2.0), None);
    }
    #[inline]
    pub fn vaesenclast_m(&mut self, dst: Xmm, src1: Xmm, m: Mem) {
        vex(self, M0F38, PP66, false, false, src1.0, 0xDD, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vaesdec(&mut self, dst: Xmm, src1: Xmm, src2: Xmm) {
        vex(self, M0F38, PP66, false, false, src1.0, 0xDE, dst.0, OpRm::Reg(src2.0), None);
    }
    #[inline]
    pub fn vaesdec_m(&mut self, dst: Xmm, src1: Xmm, m: Mem) {
        vex(self, M0F38, PP66, false, false, src1.0, 0xDE, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vaesdeclast(&mut self, dst: Xmm, src1: Xmm, src2: Xmm) {
        vex(self, M0F38, PP66, false, false, src1.0, 0xDF, dst.0, OpRm::Reg(src2.0), None);
    }
    #[inline]
    pub fn vaesdeclast_m(&mut self, dst: Xmm, src1: Xmm, m: Mem) {
        vex(self, M0F38, PP66, false, false, src1.0, 0xDF, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vaesimc(&mut self, dst: Xmm, src: Xmm) {
        vex(self, M0F38, PP66, false, false, 0, 0xDB, dst.0, OpRm::Reg(src.0), None);
    }
    #[inline]
    pub fn vaesimc_m(&mut self, dst: Xmm, m: Mem) {
        vex(self, M0F38, PP66, false, false, 0, 0xDB, dst.0, OpRm::Mem(m), None);
    }
    #[inline]
    pub fn vaeskeygenassist(&mut self, dst: Xmm, src: Xmm, imm: u8) {
        vex(self, M0F3A, PP66, false, false, 0, 0xDF, dst.0, OpRm::Reg(src.0), Some(imm));
    }
    #[inline]
    pub fn vaeskeygenassist_m(&mut self, dst: Xmm, m: Mem, imm: u8) {
        vex(self, M0F3A, PP66, false, false, 0, 0xDF, dst.0, OpRm::Mem(m), Some(imm));
    }
    #[inline]
    pub fn vpclmulqdq(&mut self, dst: Xmm, src1: Xmm, src2: Xmm, imm: u8) {
        vex(self, M0F3A, PP66, false, false, src1.0, 0x44, dst.0, OpRm::Reg(src2.0), Some(imm));
    }
    #[inline]
    pub fn vpclmulqdq_m(&mut self, dst: Xmm, src1: Xmm, m: Mem, imm: u8) {
        vex(self, M0F3A, PP66, false, false, src1.0, 0x44, dst.0, OpRm::Mem(m), Some(imm));
    }
    /// VEX.128.0F 77
    #[inline]
    pub fn vzeroupper(&mut self) {
        self.emit_vex_no_modrm(M0F, PP0, false, false, 0, 0x77);
    }
    /// VEX.256.0F 77
    #[inline]
    pub fn vzeroall(&mut self) {
        self.emit_vex_no_modrm(M0F, PP0, true, false, 0, 0x77);
    }
    /// `mulx dst1, dst2, src` (BMI2, r32/r64)
    #[inline]
    pub fn mulx<R: Gpr>(&mut self, dst1: R, dst2: R, src: R) {
        assert!(R::WIDTH == 4 || R::WIDTH == 8);
        vex(self, M0F38, PPF2, false, R::WIDTH == 8, dst2.rnum(), 0xF6, dst1.rnum(), OpRm::Reg(src.rnum()), None);
    }
    #[inline]
    pub fn mulx_m<R: Gpr>(&mut self, dst1: R, dst2: R, m: Mem) {
        assert!(R::WIDTH == 4 || R::WIDTH == 8);
        vex(self, M0F38, PPF2, false, R::WIDTH == 8, dst2.rnum(), 0xF6, dst1.rnum(), OpRm::Mem(m), None);
    }
}
// ---- FMA3 ----
vbin_w!(vfmadd132ps, vfmadd132ps_m, PP66, M0F38, 0x98, false);
vbin_w!(vfmadd132pd, vfmadd132pd_m, PP66, M0F38, 0x98, true);
vbin_w!(vfmsub132ps, vfmsub132ps_m, PP66, M0F38, 0x9A, false);
vbin_w!(vfmsub132pd, vfmsub132pd_m, PP66, M0F38, 0x9A, true);
vbin_w!(vfnmadd132ps, vfnmadd132ps_m, PP66, M0F38, 0x9C, false);
vbin_w!(vfnmadd132pd, vfnmadd132pd_m, PP66, M0F38, 0x9C, true);
vbin_w!(vfnmsub132ps, vfnmsub132ps_m, PP66, M0F38, 0x9E, false);
vbin_w!(vfnmsub132pd, vfnmsub132pd_m, PP66, M0F38, 0x9E, true);
vbin_x_w!(vfmadd132ss, vfmadd132ss_m, PP66, M0F38, 0x99, false);
vbin_x_w!(vfmadd132sd, vfmadd132sd_m, PP66, M0F38, 0x99, true);
vbin_x_w!(vfmsub132ss, vfmsub132ss_m, PP66, M0F38, 0x9B, false);
vbin_x_w!(vfmsub132sd, vfmsub132sd_m, PP66, M0F38, 0x9B, true);
vbin_x_w!(vfnmadd132ss, vfnmadd132ss_m, PP66, M0F38, 0x9D, false);
vbin_x_w!(vfnmadd132sd, vfnmadd132sd_m, PP66, M0F38, 0x9D, true);
vbin_x_w!(vfnmsub132ss, vfnmsub132ss_m, PP66, M0F38, 0x9F, false);
vbin_x_w!(vfnmsub132sd, vfnmsub132sd_m, PP66, M0F38, 0x9F, true);
vbin_w!(vfmaddsub132ps, vfmaddsub132ps_m, PP66, M0F38, 0x96, false);
vbin_w!(vfmaddsub132pd, vfmaddsub132pd_m, PP66, M0F38, 0x96, true);
vbin_w!(vfmsubadd132ps, vfmsubadd132ps_m, PP66, M0F38, 0x97, false);
vbin_w!(vfmsubadd132pd, vfmsubadd132pd_m, PP66, M0F38, 0x97, true);
vbin_w!(vfmadd213ps, vfmadd213ps_m, PP66, M0F38, 0xA8, false);
vbin_w!(vfmadd213pd, vfmadd213pd_m, PP66, M0F38, 0xA8, true);
vbin_w!(vfmsub213ps, vfmsub213ps_m, PP66, M0F38, 0xAA, false);
vbin_w!(vfmsub213pd, vfmsub213pd_m, PP66, M0F38, 0xAA, true);
vbin_w!(vfnmadd213ps, vfnmadd213ps_m, PP66, M0F38, 0xAC, false);
vbin_w!(vfnmadd213pd, vfnmadd213pd_m, PP66, M0F38, 0xAC, true);
vbin_w!(vfnmsub213ps, vfnmsub213ps_m, PP66, M0F38, 0xAE, false);
vbin_w!(vfnmsub213pd, vfnmsub213pd_m, PP66, M0F38, 0xAE, true);
vbin_x_w!(vfmadd213ss, vfmadd213ss_m, PP66, M0F38, 0xA9, false);
vbin_x_w!(vfmadd213sd, vfmadd213sd_m, PP66, M0F38, 0xA9, true);
vbin_x_w!(vfmsub213ss, vfmsub213ss_m, PP66, M0F38, 0xAB, false);
vbin_x_w!(vfmsub213sd, vfmsub213sd_m, PP66, M0F38, 0xAB, true);
vbin_x_w!(vfnmadd213ss, vfnmadd213ss_m, PP66, M0F38, 0xAD, false);
vbin_x_w!(vfnmadd213sd, vfnmadd213sd_m, PP66, M0F38, 0xAD, true);
vbin_x_w!(vfnmsub213ss, vfnmsub213ss_m, PP66, M0F38, 0xAF, false);
vbin_x_w!(vfnmsub213sd, vfnmsub213sd_m, PP66, M0F38, 0xAF, true);
vbin_w!(vfmaddsub213ps, vfmaddsub213ps_m, PP66, M0F38, 0xA6, false);
vbin_w!(vfmaddsub213pd, vfmaddsub213pd_m, PP66, M0F38, 0xA6, true);
vbin_w!(vfmsubadd213ps, vfmsubadd213ps_m, PP66, M0F38, 0xA7, false);
vbin_w!(vfmsubadd213pd, vfmsubadd213pd_m, PP66, M0F38, 0xA7, true);
vbin_w!(vfmadd231ps, vfmadd231ps_m, PP66, M0F38, 0xB8, false);
vbin_w!(vfmadd231pd, vfmadd231pd_m, PP66, M0F38, 0xB8, true);
vbin_w!(vfmsub231ps, vfmsub231ps_m, PP66, M0F38, 0xBA, false);
vbin_w!(vfmsub231pd, vfmsub231pd_m, PP66, M0F38, 0xBA, true);
vbin_w!(vfnmadd231ps, vfnmadd231ps_m, PP66, M0F38, 0xBC, false);
vbin_w!(vfnmadd231pd, vfnmadd231pd_m, PP66, M0F38, 0xBC, true);
vbin_w!(vfnmsub231ps, vfnmsub231ps_m, PP66, M0F38, 0xBE, false);
vbin_w!(vfnmsub231pd, vfnmsub231pd_m, PP66, M0F38, 0xBE, true);
vbin_x_w!(vfmadd231ss, vfmadd231ss_m, PP66, M0F38, 0xB9, false);
vbin_x_w!(vfmadd231sd, vfmadd231sd_m, PP66, M0F38, 0xB9, true);
vbin_x_w!(vfmsub231ss, vfmsub231ss_m, PP66, M0F38, 0xBB, false);
vbin_x_w!(vfmsub231sd, vfmsub231sd_m, PP66, M0F38, 0xBB, true);
vbin_x_w!(vfnmadd231ss, vfnmadd231ss_m, PP66, M0F38, 0xBD, false);
vbin_x_w!(vfnmadd231sd, vfnmadd231sd_m, PP66, M0F38, 0xBD, true);
vbin_x_w!(vfnmsub231ss, vfnmsub231ss_m, PP66, M0F38, 0xBF, false);
vbin_x_w!(vfnmsub231sd, vfnmsub231sd_m, PP66, M0F38, 0xBF, true);
vbin_w!(vfmaddsub231ps, vfmaddsub231ps_m, PP66, M0F38, 0xB6, false);
vbin_w!(vfmaddsub231pd, vfmaddsub231pd_m, PP66, M0F38, 0xB6, true);
vbin_w!(vfmsubadd231ps, vfmsubadd231ps_m, PP66, M0F38, 0xB7, false);
vbin_w!(vfmsubadd231pd, vfmsubadd231pd_m, PP66, M0F38, 0xB7, true);