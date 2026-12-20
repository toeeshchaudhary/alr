mod common;
use common::*;
use tachyon_x86emit::*;

#[test]
fn sse_all() {
    let mut cases = Vec::new();
    let mems = mem_cases();
    let xpairs: [(u8, u8); 4] = [(1, 2), (8, 15), (9, 0), (0, 8)];
    let xs: [u8; 5] = [0, 1, 4, 8, 15];
    let gprs: [usize; 5] = [0, 4, 7, 8, 15];

    for &(a, b) in &xpairs {
        cases.push(case(format!("movsldup {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.movsldup_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("movsldup {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.movsldup_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("movshdup {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.movshdup_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("movshdup {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.movshdup_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("movddup {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.movddup_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("movddup {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.movddup_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("lddqu {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.lddqu_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("movntdqa {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.movntdqa_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("paddb {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.paddb_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("paddb {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.paddb_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("paddw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.paddw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("paddw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.paddw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("paddd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.paddd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("paddd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.paddd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("paddq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.paddq_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("paddq {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.paddq_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("psubb {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.psubb_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("psubb {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.psubb_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("psubw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.psubw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("psubw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.psubw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("psubd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.psubd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("psubd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.psubd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("psubq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.psubq_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("psubq {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.psubq_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("paddsb {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.paddsb_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("paddsb {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.paddsb_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("paddsw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.paddsw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("paddsw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.paddsw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("paddusb {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.paddusb_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("paddusb {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.paddusb_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("paddusw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.paddusw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("paddusw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.paddusw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("psubsb {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.psubsb_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("psubsb {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.psubsb_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("psubsw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.psubsw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("psubsw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.psubsw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("psubusb {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.psubusb_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("psubusb {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.psubusb_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("psubusw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.psubusw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("psubusw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.psubusw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pcmpeqb {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pcmpeqb_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pcmpeqb {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pcmpeqb_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pcmpeqw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pcmpeqw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pcmpeqw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pcmpeqw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pcmpeqd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pcmpeqd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pcmpeqd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pcmpeqd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pcmpgtb {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pcmpgtb_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pcmpgtb {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pcmpgtb_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pcmpgtw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pcmpgtw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pcmpgtw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pcmpgtw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pcmpgtd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pcmpgtd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pcmpgtd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pcmpgtd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmullw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmullw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmullw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmullw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmulhw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmulhw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmulhw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmulhw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmulhuw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmulhuw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmulhuw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmulhuw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmuludq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmuludq_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmuludq {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmuludq_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmaddwd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmaddwd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmaddwd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmaddwd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pavgb {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pavgb_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pavgb {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pavgb_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pavgw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pavgw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pavgw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pavgw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pminub {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pminub_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pminub {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pminub_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmaxub {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmaxub_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmaxub {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmaxub_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pminsw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pminsw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pminsw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pminsw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmaxsw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmaxsw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmaxsw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmaxsw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pand {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pand_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pand {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pand_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pandn {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pandn_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pandn {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pandn_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("por {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.por_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("por {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.por_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pxor {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pxor_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pxor {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pxor_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("punpcklbw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.punpcklbw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("punpcklbw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.punpcklbw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("punpcklwd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.punpcklwd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("punpcklwd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.punpcklwd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("punpckldq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.punpckldq_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("punpckldq {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.punpckldq_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("punpcklqdq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.punpcklqdq_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("punpcklqdq {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.punpcklqdq_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("punpckhbw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.punpckhbw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("punpckhbw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.punpckhbw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("punpckhwd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.punpckhwd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("punpckhwd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.punpckhwd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("punpckhdq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.punpckhdq_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("punpckhdq {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.punpckhdq_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("punpckhqdq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.punpckhqdq_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("punpckhqdq {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.punpckhqdq_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("packsswb {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.packsswb_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("packsswb {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.packsswb_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("packssdw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.packssdw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("packssdw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.packssdw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("packuswb {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.packuswb_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("packuswb {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.packuswb_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("psllw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.psllw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("psllw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.psllw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pslld {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pslld_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pslld {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pslld_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("psllq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.psllq_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("psllq {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.psllq_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("psrlw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.psrlw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("psrlw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.psrlw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("psrld {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.psrld_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("psrld {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.psrld_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("psrlq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.psrlq_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("psrlq {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.psrlq_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("psraw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.psraw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("psraw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.psraw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("psrad {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.psrad_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("psrad {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.psrad_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pcmpeqq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pcmpeqq_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pcmpeqq {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pcmpeqq_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pcmpgtq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pcmpgtq_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pcmpgtq {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pcmpgtq_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmulld {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmulld_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmulld {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmulld_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmaddubsw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmaddubsw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmaddubsw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmaddubsw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmulhrsw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmulhrsw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmulhrsw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmulhrsw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pminsb {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pminsb_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pminsb {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pminsb_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmaxsb {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmaxsb_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmaxsb {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmaxsb_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pminuw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pminuw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pminuw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pminuw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmaxuw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmaxuw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmaxuw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmaxuw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pminsd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pminsd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pminsd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pminsd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmaxsd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmaxsd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmaxsd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmaxsd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pminud {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pminud_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pminud {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pminud_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmaxud {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmaxud_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmaxud {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmaxud_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("packusdw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.packusdw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("packusdw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.packusdw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pshufb {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pshufb_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pshufb {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pshufb_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pabsb {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pabsb_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pabsb {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pabsb_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pabsw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pabsw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pabsw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pabsw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pabsd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pabsd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pabsd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pabsd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("psignb {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.psignb_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("psignb {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.psignb_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("psignw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.psignw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("psignw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.psignw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("psignd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.psignd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("psignd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.psignd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("phaddw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.phaddw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("phaddw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.phaddw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("phaddd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.phaddd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("phaddd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.phaddd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("phaddsw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.phaddsw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("phaddsw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.phaddsw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("phsubw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.phsubw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("phsubw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.phsubw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("phsubd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.phsubd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("phsubd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.phsubd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("phsubsw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.phsubsw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("phsubsw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.phsubsw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("phminposuw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.phminposuw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("phminposuw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.phminposuw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmovsxbw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmovsxbw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmovsxbw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmovsxbw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmovsxbd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmovsxbd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmovsxbd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmovsxbd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmovsxbq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmovsxbq_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmovsxbq {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmovsxbq_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmovsxwd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmovsxwd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmovsxwd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmovsxwd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmovsxwq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmovsxwq_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmovsxwq {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmovsxwq_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmovsxdq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmovsxdq_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmovsxdq {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmovsxdq_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmovzxbw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmovzxbw_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmovzxbw {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmovzxbw_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmovzxbd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmovzxbd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmovzxbd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmovzxbd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmovzxbq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmovzxbq_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmovzxbq {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmovzxbq_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmovzxwd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmovzxwd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmovzxwd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmovzxwd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmovzxwq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmovzxwq_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmovzxwq {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmovzxwq_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pmovzxdq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pmovzxdq_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pmovzxdq {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pmovzxdq_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("pblendvb {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.pblendvb_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("pblendvb {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.pblendvb_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("blendvps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.blendvps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("blendvps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.blendvps_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("blendvpd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.blendvpd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("blendvpd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.blendvpd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("ptest {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.ptest_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("ptest {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.ptest_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("addps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.addps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("addps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.addps_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("addpd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.addpd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("addpd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.addpd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("addss {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.addss_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("addss {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.addss_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("addsd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.addsd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("addsd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.addsd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("subps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.subps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("subps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.subps_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("subpd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.subpd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("subpd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.subpd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("subss {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.subss_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("subss {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.subss_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("subsd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.subsd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("subsd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.subsd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("mulps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.mulps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("mulps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.mulps_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("mulpd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.mulpd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("mulpd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.mulpd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("mulss {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.mulss_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("mulss {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.mulss_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("mulsd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.mulsd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("mulsd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.mulsd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("divps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.divps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("divps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.divps_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("divpd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.divpd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("divpd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.divpd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("divss {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.divss_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("divss {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.divss_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("divsd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.divsd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("divsd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.divsd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("minps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.minps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("minps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.minps_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("minpd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.minpd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("minpd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.minpd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("minss {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.minss_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("minss {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.minss_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("minsd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.minsd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("minsd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.minsd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("maxps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.maxps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("maxps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.maxps_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("maxpd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.maxpd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("maxpd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.maxpd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("maxss {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.maxss_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("maxss {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.maxss_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("maxsd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.maxsd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("maxsd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.maxsd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("sqrtps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.sqrtps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("sqrtps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.sqrtps_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("sqrtpd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.sqrtpd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("sqrtpd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.sqrtpd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("sqrtss {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.sqrtss_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("sqrtss {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.sqrtss_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("sqrtsd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.sqrtsd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("sqrtsd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.sqrtsd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("rcpps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.rcpps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("rcpps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.rcpps_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("rcpss {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.rcpss_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("rcpss {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.rcpss_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("rsqrtps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.rsqrtps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("rsqrtps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.rsqrtps_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("rsqrtss {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.rsqrtss_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("rsqrtss {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.rsqrtss_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("andps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.andps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("andps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.andps_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("andpd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.andpd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("andpd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.andpd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("andnps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.andnps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("andnps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.andnps_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("andnpd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.andnpd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("andnpd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.andnpd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("orps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.orps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("orps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.orps_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("orpd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.orpd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("orpd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.orpd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("xorps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.xorps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("xorps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.xorps_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("xorpd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.xorpd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("xorpd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.xorpd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("unpcklps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.unpcklps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("unpcklps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.unpcklps_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("unpckhps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.unpckhps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("unpckhps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.unpckhps_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("unpcklpd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.unpcklpd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("unpcklpd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.unpcklpd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("unpckhpd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.unpckhpd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("unpckhpd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.unpckhpd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("addsubps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.addsubps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("addsubps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.addsubps_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("addsubpd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.addsubpd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("addsubpd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.addsubpd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("haddps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.haddps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("haddps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.haddps_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("haddpd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.haddpd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("haddpd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.haddpd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("hsubps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.hsubps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("hsubps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.hsubps_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("hsubpd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.hsubpd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("hsubpd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.hsubpd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("cvtss2sd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.cvtss2sd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("cvtss2sd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.cvtss2sd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("cvtsd2ss {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.cvtsd2ss_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("cvtsd2ss {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.cvtsd2ss_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("cvtdq2ps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.cvtdq2ps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("cvtdq2ps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.cvtdq2ps_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("cvtps2dq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.cvtps2dq_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("cvtps2dq {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.cvtps2dq_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("cvttps2dq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.cvttps2dq_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("cvttps2dq {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.cvttps2dq_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("cvtdq2pd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.cvtdq2pd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("cvtdq2pd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.cvtdq2pd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("cvtpd2dq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.cvtpd2dq_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("cvtpd2dq {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.cvtpd2dq_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("cvttpd2dq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.cvttpd2dq_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("cvttpd2dq {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.cvttpd2dq_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("cvtps2pd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.cvtps2pd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("cvtps2pd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.cvtps2pd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("cvtpd2ps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.cvtpd2ps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("cvtpd2ps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.cvtpd2ps_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("comiss {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.comiss_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("comiss {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.comiss_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("ucomiss {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.ucomiss_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("ucomiss {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.ucomiss_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("comisd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.comisd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("comisd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.comisd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("ucomisd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.ucomisd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("ucomisd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.ucomisd_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("movdqa {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.movdqa_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("movdqa {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.movdqa_rm(xmm_n(a), *mem)));
            cases.push(case(format!("movdqa {}, {}", mem_s, XMM_NAMES[a as usize]), |c| c.movdqa_mr(*mem, xmm_n(a))));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("movdqu {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.movdqu_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("movdqu {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.movdqu_rm(xmm_n(a), *mem)));
            cases.push(case(format!("movdqu {}, {}", mem_s, XMM_NAMES[a as usize]), |c| c.movdqu_mr(*mem, xmm_n(a))));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("movaps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.movaps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("movaps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.movaps_rm(xmm_n(a), *mem)));
            cases.push(case(format!("movaps {}, {}", mem_s, XMM_NAMES[a as usize]), |c| c.movaps_mr(*mem, xmm_n(a))));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("movups {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.movups_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("movups {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.movups_rm(xmm_n(a), *mem)));
            cases.push(case(format!("movups {}, {}", mem_s, XMM_NAMES[a as usize]), |c| c.movups_mr(*mem, xmm_n(a))));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("movapd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.movapd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("movapd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.movapd_rm(xmm_n(a), *mem)));
            cases.push(case(format!("movapd {}, {}", mem_s, XMM_NAMES[a as usize]), |c| c.movapd_mr(*mem, xmm_n(a))));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("movupd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.movupd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("movupd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.movupd_rm(xmm_n(a), *mem)));
            cases.push(case(format!("movupd {}, {}", mem_s, XMM_NAMES[a as usize]), |c| c.movupd_mr(*mem, xmm_n(a))));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("movss {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.movss_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("movss {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.movss_rm(xmm_n(a), *mem)));
            cases.push(case(format!("movss {}, {}", mem_s, XMM_NAMES[a as usize]), |c| c.movss_mr(*mem, xmm_n(a))));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("movsd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.movsd_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("movsd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.movsd_rm(xmm_n(a), *mem)));
            cases.push(case(format!("movsd {}, {}", mem_s, XMM_NAMES[a as usize]), |c| c.movsd_mr(*mem, xmm_n(a))));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("movhlps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.movlps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("movlps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.movlps_rm(xmm_n(a), *mem)));
            cases.push(case(format!("movlps {}, {}", mem_s, XMM_NAMES[a as usize]), |c| c.movlps_mr(*mem, xmm_n(a))));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("movlhps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.movhps_rr(xmm_n(a), xmm_n(b))));
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("movhps {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.movhps_rm(xmm_n(a), *mem)));
            cases.push(case(format!("movhps {}, {}", mem_s, XMM_NAMES[a as usize]), |c| c.movhps_mr(*mem, xmm_n(a))));
        }
    }

    for &(a, b) in &xpairs {
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("movlpd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.movlpd_rm(xmm_n(a), *mem)));
            cases.push(case(format!("movlpd {}, {}", mem_s, XMM_NAMES[a as usize]), |c| c.movlpd_mr(*mem, xmm_n(a))));
        }
    }

    for &(a, b) in &xpairs {
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("movhpd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.movhpd_rm(xmm_n(a), *mem)));
            cases.push(case(format!("movhpd {}, {}", mem_s, XMM_NAMES[a as usize]), |c| c.movhpd_mr(*mem, xmm_n(a))));
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("movntdq {}, {}", mem_s, XMM_NAMES[a as usize]), |c| c.movntdq_mr(*mem, xmm_n(a))));
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("movntps {}, {}", mem_s, XMM_NAMES[a as usize]), |c| c.movntps_mr(*mem, xmm_n(a))));
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("movntpd {}, {}", mem_s, XMM_NAMES[a as usize]), |c| c.movntpd_mr(*mem, xmm_n(a))));
        }
    }

    for &(a, b) in &xpairs {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("cmpps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |c| c.cmpps_rr_imm(xmm_n(a), xmm_n(b), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("cmpps {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.cmpps_rm_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &(a, b) in &xpairs {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("cmppd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |c| c.cmppd_rr_imm(xmm_n(a), xmm_n(b), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("cmppd {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.cmppd_rm_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &(a, b) in &xpairs {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("cmpss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |c| c.cmpss_rr_imm(xmm_n(a), xmm_n(b), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("cmpss {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.cmpss_rm_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &(a, b) in &xpairs {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("cmpsd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |c| c.cmpsd_rr_imm(xmm_n(a), xmm_n(b), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("cmpsd {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.cmpsd_rm_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &(a, b) in &xpairs {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("shufps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |c| c.shufps_rr_imm(xmm_n(a), xmm_n(b), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("shufps {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.shufps_rm_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &(a, b) in &xpairs {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("shufpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |c| c.shufpd_rr_imm(xmm_n(a), xmm_n(b), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("shufpd {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.shufpd_rm_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &(a, b) in &xpairs {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("pshufd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |c| c.pshufd_rr_imm(xmm_n(a), xmm_n(b), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("pshufd {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.pshufd_rm_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &(a, b) in &xpairs {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("pshufhw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |c| c.pshufhw_rr_imm(xmm_n(a), xmm_n(b), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("pshufhw {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.pshufhw_rm_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &(a, b) in &xpairs {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("pshuflw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |c| c.pshuflw_rr_imm(xmm_n(a), xmm_n(b), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("pshuflw {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.pshuflw_rm_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &(a, b) in &xpairs {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("palignr {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |c| c.palignr_rr_imm(xmm_n(a), xmm_n(b), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("palignr {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.palignr_rm_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &(a, b) in &xpairs {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("pblendw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |c| c.pblendw_rr_imm(xmm_n(a), xmm_n(b), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("pblendw {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.pblendw_rm_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &(a, b) in &xpairs {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("blendps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |c| c.blendps_rr_imm(xmm_n(a), xmm_n(b), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("blendps {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.blendps_rm_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &(a, b) in &xpairs {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("blendpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |c| c.blendpd_rr_imm(xmm_n(a), xmm_n(b), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("blendpd {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.blendpd_rm_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &(a, b) in &xpairs {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("roundps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |c| c.roundps_rr_imm(xmm_n(a), xmm_n(b), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("roundps {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.roundps_rm_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &(a, b) in &xpairs {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("roundpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |c| c.roundpd_rr_imm(xmm_n(a), xmm_n(b), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("roundpd {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.roundpd_rm_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &(a, b) in &xpairs {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("roundss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |c| c.roundss_rr_imm(xmm_n(a), xmm_n(b), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("roundss {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.roundss_rm_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &(a, b) in &xpairs {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("roundsd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |c| c.roundsd_rr_imm(xmm_n(a), xmm_n(b), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("roundsd {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.roundsd_rm_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &(a, b) in &xpairs {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("dpps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |c| c.dpps_rr_imm(xmm_n(a), xmm_n(b), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("dpps {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.dpps_rm_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &(a, b) in &xpairs {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("dppd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |c| c.dppd_rr_imm(xmm_n(a), xmm_n(b), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("dppd {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.dppd_rm_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &(a, b) in &xpairs {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("mpsadbw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |c| c.mpsadbw_rr_imm(xmm_n(a), xmm_n(b), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("mpsadbw {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.mpsadbw_rm_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &(a, b) in &xpairs {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("pclmulqdq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |c| c.pclmulqdq_rr_imm(xmm_n(a), xmm_n(b), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("pclmulqdq {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.pclmulqdq_rm_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &(a, b) in &xpairs {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("aeskeygenassist {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |c| c.aeskeygenassist_rr_imm(xmm_n(a), xmm_n(b), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("aeskeygenassist {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.aeskeygenassist_rm_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &(a, b) in &xpairs {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("insertps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |c| c.insertps_rr_imm(xmm_n(a), xmm_n(b), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("insertps {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.insertps_rm_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &a in &xs {
        for imm in [0u8, 1, 7] {
            cases.push(case(format!("psrlw {}, {}", XMM_NAMES[a as usize], imm), |c| c.psrlw_ri(xmm_n(a), imm)));
        }
    }

    for &a in &xs {
        for imm in [0u8, 1, 7] {
            cases.push(case(format!("psraw {}, {}", XMM_NAMES[a as usize], imm), |c| c.psraw_ri(xmm_n(a), imm)));
        }
    }

    for &a in &xs {
        for imm in [0u8, 1, 7] {
            cases.push(case(format!("psllw {}, {}", XMM_NAMES[a as usize], imm), |c| c.psllw_ri(xmm_n(a), imm)));
        }
    }

    for &a in &xs {
        for imm in [0u8, 1, 7] {
            cases.push(case(format!("psrld {}, {}", XMM_NAMES[a as usize], imm), |c| c.psrld_ri(xmm_n(a), imm)));
        }
    }

    for &a in &xs {
        for imm in [0u8, 1, 7] {
            cases.push(case(format!("psrad {}, {}", XMM_NAMES[a as usize], imm), |c| c.psrad_ri(xmm_n(a), imm)));
        }
    }

    for &a in &xs {
        for imm in [0u8, 1, 7] {
            cases.push(case(format!("pslld {}, {}", XMM_NAMES[a as usize], imm), |c| c.pslld_ri(xmm_n(a), imm)));
        }
    }

    for &a in &xs {
        for imm in [0u8, 1, 7] {
            cases.push(case(format!("psrlq {}, {}", XMM_NAMES[a as usize], imm), |c| c.psrlq_ri(xmm_n(a), imm)));
        }
    }

    for &a in &xs {
        for imm in [0u8, 1, 7] {
            cases.push(case(format!("psrldq {}, {}", XMM_NAMES[a as usize], imm), |c| c.psrldq_ri(xmm_n(a), imm)));
        }
    }

    for &a in &xs {
        for imm in [0u8, 1, 7] {
            cases.push(case(format!("psllq {}, {}", XMM_NAMES[a as usize], imm), |c| c.psllq_ri(xmm_n(a), imm)));
        }
    }

    for &a in &xs {
        for imm in [0u8, 1, 7] {
            cases.push(case(format!("pslldq {}, {}", XMM_NAMES[a as usize], imm), |c| c.pslldq_ri(xmm_n(a), imm)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("movhlps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.movhlps_rr(xmm_n(a), xmm_n(b))));
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("movlhps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.movlhps_rr(xmm_n(a), xmm_n(b))));
    }

    for &a in &xs {
        for &b in &gprs {
            cases.push(case(format!("movd {}, {}", XMM_NAMES[a as usize], R32_NAMES[b]), |c| c.movd_xmm_r32(xmm_n(a), r32_n(b as u8))));
        }
    }

    for &a in &xs {
        for &b in &gprs {
            cases.push(case(format!("movq {}, {}", XMM_NAMES[a as usize], R64_NAMES[b]), |c| c.movq_xmm_r64(xmm_n(a), r64_n(b as u8))));
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("movd {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.movd_xmm_m(xmm_n(a), *mem)));
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("movd {}, {}", mem_s, XMM_NAMES[a as usize]), |c| c.movd_m_xmm(*mem, xmm_n(a))));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("movq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.movq_xmm_xmm(xmm_n(a), xmm_n(b))));
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("movq {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.movq_xmm_m(xmm_n(a), *mem)));
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("movq {}, {}", mem_s, XMM_NAMES[a as usize]), |c| c.movq_m_xmm(*mem, xmm_n(a))));
        }
    }

    for &a in &gprs {
        for &b in &xs {
            cases.push(case(format!("pmovmskb {}, {}", R32_NAMES[a], XMM_NAMES[b as usize]), |c| c.pmovmskb_r32(r32_n(a as u8), xmm_n(b))));
        }
    }

    for &a in &gprs {
        for &b in &xs {
            cases.push(case(format!("pmovmskb {}, {}", R64_NAMES[a], XMM_NAMES[b as usize]), |c| c.pmovmskb_r64(r64_n(a as u8), xmm_n(b))));
        }
    }

    for &a in &gprs {
        for &b in &xs {
            cases.push(case(format!("movmskps {}, {}", R32_NAMES[a], XMM_NAMES[b as usize]), |c| c.movmskps_r32(r32_n(a as u8), xmm_n(b))));
        }
    }

    for &a in &gprs {
        for &b in &xs {
            cases.push(case(format!("movmskpd {}, {}", R32_NAMES[a], XMM_NAMES[b as usize]), |c| c.movmskpd_r32(r32_n(a as u8), xmm_n(b))));
        }
    }

    for &a in &gprs {
        for &b in &xs {
            for imm in [0u8, 1, 7] {
                cases.push(case(format!("pextrb {}, {}, {}", R32_NAMES[a], XMM_NAMES[b as usize], imm), |c| c.pextrb_r32_imm(r32_n(a as u8), xmm_n(b), imm)));
            }
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 7] {
                cases.push(case(format!("pextrb {}, {}, {}", mem_s, XMM_NAMES[a as usize], imm), |c| c.pextrb_m_imm(*mem, xmm_n(a), imm)));
            }
        }
    }

    for &a in &gprs {
        for &b in &xs {
            for imm in [0u8, 1, 7] {
                cases.push(case(format!("pextrw {}, {}, {}", R32_NAMES[a], XMM_NAMES[b as usize], imm), |c| c.pextrw_r32_imm(r32_n(a as u8), xmm_n(b), imm)));
            }
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 7] {
                cases.push(case(format!("pextrw {}, {}, {}", mem_s, XMM_NAMES[a as usize], imm), |c| c.pextrw_m_imm(*mem, xmm_n(a), imm)));
            }
        }
    }

    for &a in &gprs {
        for &b in &xs {
            for imm in [0u8, 1, 7] {
                cases.push(case(format!("pextrd {}, {}, {}", R32_NAMES[a], XMM_NAMES[b as usize], imm), |c| c.pextrd_r32_imm(r32_n(a as u8), xmm_n(b), imm)));
            }
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 7] {
                cases.push(case(format!("pextrd {}, {}, {}", mem_s, XMM_NAMES[a as usize], imm), |c| c.pextrd_m_imm(*mem, xmm_n(a), imm)));
            }
        }
    }

    for &a in &gprs {
        for &b in &xs {
            for imm in [0u8, 1, 7] {
                cases.push(case(format!("pextrq {}, {}, {}", R64_NAMES[a], XMM_NAMES[b as usize], imm), |c| c.pextrq_r64_imm(r64_n(a as u8), xmm_n(b), imm)));
            }
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 7] {
                cases.push(case(format!("pextrq {}, {}, {}", mem_s, XMM_NAMES[a as usize], imm), |c| c.pextrq_m_imm(*mem, xmm_n(a), imm)));
            }
        }
    }

    for &a in &gprs {
        for &b in &xs {
            for imm in [0u8, 1, 7] {
                cases.push(case(format!("extractps {}, {}, {}", R32_NAMES[a], XMM_NAMES[b as usize], imm), |c| c.extractps_r32_imm(r32_n(a as u8), xmm_n(b), imm)));
            }
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 7] {
                cases.push(case(format!("extractps {}, {}, {}", mem_s, XMM_NAMES[a as usize], imm), |c| c.extractps_m_imm(*mem, xmm_n(a), imm)));
            }
        }
    }

    for &a in &xs {
        for &b in &gprs {
            for imm in [0u8, 1, 7] {
                cases.push(case(format!("pinsrb {}, {}, {}", XMM_NAMES[a as usize], R32_NAMES[b], imm), |c| c.pinsrb_xmm_r32_imm(xmm_n(a), r32_n(b as u8), imm)));
            }
        }
    }

    for &a in &xs {
        for &b in &gprs {
            for imm in [0u8, 1, 7] {
                cases.push(case(format!("pinsrw {}, {}, {}", XMM_NAMES[a as usize], R32_NAMES[b], imm), |c| c.pinsrw_r32_imm(xmm_n(a), r32_n(b as u8), imm)));
            }
        }
    }

    for &a in &xs {
        for &b in &gprs {
            for imm in [0u8, 1, 7] {
                cases.push(case(format!("pinsrd {}, {}, {}", XMM_NAMES[a as usize], R32_NAMES[b], imm), |c| c.pinsrd_xmm_r32_imm(xmm_n(a), r32_n(b as u8), imm)));
            }
        }
    }

    for &a in &xs {
        for &b in &gprs {
            for imm in [0u8, 1, 7] {
                cases.push(case(format!("pinsrq {}, {}, {}", XMM_NAMES[a as usize], R64_NAMES[b], imm), |c| c.pinsrq_xmm_r64_imm(xmm_n(a), r64_n(b as u8), imm)));
            }
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 7] {
                cases.push(case(format!("pinsrb {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.pinsrb_xmm_m_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 7] {
                cases.push(case(format!("pinsrw {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.pinsrw_m_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 7] {
                cases.push(case(format!("pinsrd {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.pinsrd_xmm_m_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            for imm in [0u8, 1, 7] {
                cases.push(case(format!("pinsrq {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |c| c.pinsrq_xmm_m_imm(xmm_n(a), *mem, imm)));
            }
        }
    }

    for &a in &gprs {
        for &b in &xs {
            cases.push(case(format!("cvtss2si {}, {}", R32_NAMES[a], XMM_NAMES[b as usize]), |c| c.cvtss2si_r32_r(r32_n(a as u8), xmm_n(b))));
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &gprs {
            cases.push(case(format!("cvtss2si {}, {}", R32_NAMES[a], mem_s), |c| c.cvtss2si_r32_m(r32_n(a as u8), *mem)));
        }
    }

    for &a in &gprs {
        for &b in &xs {
            cases.push(case(format!("cvtss2si {}, {}", R64_NAMES[a], XMM_NAMES[b as usize]), |c| c.cvtss2si_r64_r(r64_n(a as u8), xmm_n(b))));
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &gprs {
            cases.push(case(format!("cvtss2si {}, {}", R64_NAMES[a], mem_s), |c| c.cvtss2si_r64_m(r64_n(a as u8), *mem)));
        }
    }

    for &a in &gprs {
        for &b in &xs {
            cases.push(case(format!("cvtsd2si {}, {}", R32_NAMES[a], XMM_NAMES[b as usize]), |c| c.cvtsd2si_r32_r(r32_n(a as u8), xmm_n(b))));
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &gprs {
            cases.push(case(format!("cvtsd2si {}, {}", R32_NAMES[a], mem_s), |c| c.cvtsd2si_r32_m(r32_n(a as u8), *mem)));
        }
    }

    for &a in &gprs {
        for &b in &xs {
            cases.push(case(format!("cvtsd2si {}, {}", R64_NAMES[a], XMM_NAMES[b as usize]), |c| c.cvtsd2si_r64_r(r64_n(a as u8), xmm_n(b))));
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &gprs {
            cases.push(case(format!("cvtsd2si {}, {}", R64_NAMES[a], mem_s), |c| c.cvtsd2si_r64_m(r64_n(a as u8), *mem)));
        }
    }

    for &a in &gprs {
        for &b in &xs {
            cases.push(case(format!("cvttss2si {}, {}", R32_NAMES[a], XMM_NAMES[b as usize]), |c| c.cvttss2si_r32_r(r32_n(a as u8), xmm_n(b))));
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &gprs {
            cases.push(case(format!("cvttss2si {}, {}", R32_NAMES[a], mem_s), |c| c.cvttss2si_r32_m(r32_n(a as u8), *mem)));
        }
    }

    for &a in &gprs {
        for &b in &xs {
            cases.push(case(format!("cvttss2si {}, {}", R64_NAMES[a], XMM_NAMES[b as usize]), |c| c.cvttss2si_r64_r(r64_n(a as u8), xmm_n(b))));
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &gprs {
            cases.push(case(format!("cvttss2si {}, {}", R64_NAMES[a], mem_s), |c| c.cvttss2si_r64_m(r64_n(a as u8), *mem)));
        }
    }

    for &a in &gprs {
        for &b in &xs {
            cases.push(case(format!("cvttsd2si {}, {}", R32_NAMES[a], XMM_NAMES[b as usize]), |c| c.cvttsd2si_r32_r(r32_n(a as u8), xmm_n(b))));
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &gprs {
            cases.push(case(format!("cvttsd2si {}, {}", R32_NAMES[a], mem_s), |c| c.cvttsd2si_r32_m(r32_n(a as u8), *mem)));
        }
    }

    for &a in &gprs {
        for &b in &xs {
            cases.push(case(format!("cvttsd2si {}, {}", R64_NAMES[a], XMM_NAMES[b as usize]), |c| c.cvttsd2si_r64_r(r64_n(a as u8), xmm_n(b))));
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &gprs {
            cases.push(case(format!("cvttsd2si {}, {}", R64_NAMES[a], mem_s), |c| c.cvttsd2si_r64_m(r64_n(a as u8), *mem)));
        }
    }

    for &a in &xs {
        for &b in &gprs {
            cases.push(case(format!("cvtsi2ss {}, {}", XMM_NAMES[a as usize], R32_NAMES[b]), |c| c.cvtsi2ss_r32(xmm_n(a), r32_n(b as u8))));
        }
    }

    for &a in &xs {
        for &b in &gprs {
            cases.push(case(format!("cvtsi2ss {}, {}", XMM_NAMES[a as usize], R64_NAMES[b]), |c| c.cvtsi2ss_r64(xmm_n(a), r64_n(b as u8))));
        }
    }

    for &a in &xs {
        for &b in &gprs {
            cases.push(case(format!("cvtsi2sd {}, {}", XMM_NAMES[a as usize], R32_NAMES[b]), |c| c.cvtsi2sd_r32(xmm_n(a), r32_n(b as u8))));
        }
    }

    for &a in &xs {
        for &b in &gprs {
            cases.push(case(format!("cvtsi2sd {}, {}", XMM_NAMES[a as usize], R64_NAMES[b]), |c| c.cvtsi2sd_r64(xmm_n(a), r64_n(b as u8))));
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("cvtsi2ss {}, dword ptr {}", XMM_NAMES[a as usize], mem_s), |c| c.cvtsi2ss_m32(xmm_n(a), *mem)));
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("cvtsi2ss {}, qword ptr {}", XMM_NAMES[a as usize], mem_s), |c| c.cvtsi2ss_m64(xmm_n(a), *mem)));
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("cvtsi2sd {}, dword ptr {}", XMM_NAMES[a as usize], mem_s), |c| c.cvtsi2sd_m32(xmm_n(a), *mem)));
        }
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("cvtsi2sd {}, qword ptr {}", XMM_NAMES[a as usize], mem_s), |c| c.cvtsi2sd_m64(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("aesenc {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.aesenc_rr(xmm_n(a), xmm_n(b))));
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("aesenc {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.aesenc_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("aesenclast {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.aesenclast_rr(xmm_n(a), xmm_n(b))));
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("aesenclast {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.aesenclast_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("aesdec {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.aesdec_rr(xmm_n(a), xmm_n(b))));
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("aesdec {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.aesdec_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("aesdeclast {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.aesdeclast_rr(xmm_n(a), xmm_n(b))));
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("aesdeclast {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.aesdeclast_rm(xmm_n(a), *mem)));
        }
    }

    for &(a, b) in &xpairs {
        cases.push(case(format!("aesimc {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |c| c.aesimc_rr(xmm_n(a), xmm_n(b))));
    }

    for (mem_s, mem) in &mems {
        for &a in &xs {
            cases.push(case(format!("aesimc {}, {}", XMM_NAMES[a as usize], mem_s), |c| c.aesimc_rm(xmm_n(a), *mem)));
        }
    }

    verify(&cases);
}

#[test]
fn lddqu_movntdqa_register_forms() {
    // GNU as only accepts the memory-source mnemonic forms for these two,
    // so verify the (architecturally valid) register encodings directly
    // against known bytes: F2 0F F0 /r and 66 0F 38 2A /r.
    let mut c = Code::new();
    c.lddqu_rr(Xmm::XMM1, Xmm::XMM2);
    assert_eq!(c.as_slice(), &[0xF2, 0x0F, 0xF0, 0xCA]);
    let mut c = Code::new();
    c.movntdqa_rr(Xmm::XMM9, Xmm::XMM10);
    assert_eq!(c.as_slice(), &[0x66, 0x45, 0x0F, 0x38, 0x2A, 0xCA]);
}
