mod common;
use common::*;
use tachyon_x86emit::*;

fn xs() -> [u8; 4] { [0, 1, 8, 15] }
fn ys() -> [u8; 4] { [0, 1, 8, 15] }
const TRIPLES: [(u8, u8, u8); 4] = [(1, 2, 3), (8, 15, 9), (0, 8, 15), (15, 0, 8)];
const YTRIPLES: [(u8, u8, u8); 4] = [(1, 2, 3), (8, 15, 9), (0, 8, 15), (15, 0, 8)];

#[test]
fn avx_macro_families() {
    let mut cases = Vec::new();
    let mems = mem_cases();

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpaddb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpaddb(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpaddb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpaddb(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpaddb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpaddb_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpaddb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpaddb_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpaddw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpaddw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpaddw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpaddw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpaddw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpaddw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpaddw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpaddw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpaddd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpaddd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpaddd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpaddd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpaddd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpaddd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpaddd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpaddd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpaddq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpaddq(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpaddq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpaddq(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpaddq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpaddq_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpaddq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpaddq_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpsubb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsubb(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpsubb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpsubb(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpsubb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpsubb_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpsubb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpsubb_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpsubw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsubw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpsubw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpsubw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpsubw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpsubw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpsubw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpsubw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpsubd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsubd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpsubd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpsubd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpsubd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpsubd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpsubd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpsubd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpsubq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsubq(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpsubq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpsubq(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpsubq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpsubq_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpsubq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpsubq_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpaddsb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpaddsb(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpaddsb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpaddsb(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpaddsb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpaddsb_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpaddsb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpaddsb_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpaddsw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpaddsw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpaddsw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpaddsw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpaddsw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpaddsw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpaddsw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpaddsw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpaddusb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpaddusb(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpaddusb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpaddusb(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpaddusb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpaddusb_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpaddusb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpaddusb_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpaddusw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpaddusw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpaddusw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpaddusw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpaddusw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpaddusw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpaddusw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpaddusw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpsubsb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsubsb(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpsubsb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpsubsb(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpsubsb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpsubsb_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpsubsb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpsubsb_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpsubsw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsubsw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpsubsw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpsubsw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpsubsw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpsubsw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpsubsw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpsubsw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpsubusb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsubusb(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpsubusb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpsubusb(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpsubusb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpsubusb_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpsubusb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpsubusb_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpsubusw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsubusw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpsubusw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpsubusw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpsubusw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpsubusw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpsubusw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpsubusw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpcmpeqb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpcmpeqb(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpcmpeqb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpcmpeqb(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpcmpeqb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpcmpeqb_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpcmpeqb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpcmpeqb_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpcmpeqw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpcmpeqw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpcmpeqw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpcmpeqw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpcmpeqw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpcmpeqw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpcmpeqw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpcmpeqw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpcmpeqd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpcmpeqd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpcmpeqd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpcmpeqd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpcmpeqd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpcmpeqd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpcmpeqd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpcmpeqd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpcmpgtb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpcmpgtb(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpcmpgtb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpcmpgtb(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpcmpgtb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpcmpgtb_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpcmpgtb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpcmpgtb_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpcmpgtw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpcmpgtw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpcmpgtw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpcmpgtw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpcmpgtw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpcmpgtw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpcmpgtw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpcmpgtw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpcmpgtd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpcmpgtd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpcmpgtd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpcmpgtd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpcmpgtd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpcmpgtd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpcmpgtd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpcmpgtd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpmullw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpmullw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpmullw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpmullw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpmullw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpmullw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpmullw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpmullw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpmulhw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpmulhw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpmulhw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpmulhw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpmulhw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpmulhw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpmulhw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpmulhw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpmulhuw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpmulhuw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpmulhuw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpmulhuw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpmulhuw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpmulhuw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpmulhuw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpmulhuw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpmuludq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpmuludq(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpmuludq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpmuludq(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpmuludq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpmuludq_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpmuludq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpmuludq_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpmaddwd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpmaddwd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpmaddwd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpmaddwd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpmaddwd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpmaddwd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpmaddwd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpmaddwd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpavgb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpavgb(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpavgb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpavgb(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpavgb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpavgb_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpavgb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpavgb_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpavgw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpavgw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpavgw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpavgw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpavgw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpavgw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpavgw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpavgw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpminub {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpminub(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpminub {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpminub(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpminub {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpminub_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpminub {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpminub_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpmaxub {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpmaxub(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpmaxub {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpmaxub(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpmaxub {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpmaxub_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpmaxub {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpmaxub_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpminsw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpminsw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpminsw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpminsw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpminsw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpminsw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpminsw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpminsw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpmaxsw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpmaxsw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpmaxsw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpmaxsw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpmaxsw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpmaxsw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpmaxsw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpmaxsw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpand {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpand(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpand {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpand(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpand {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpand_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpand {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpand_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpandn {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpandn(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpandn {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpandn(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpandn {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpandn_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpandn {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpandn_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpor {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpor(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpor {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpor(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpor {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpor_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpor {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpor_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpxor {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpxor(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpxor {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpxor(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpxor {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpxor_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpxor {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpxor_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpunpcklbw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpunpcklbw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpunpcklbw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpunpcklbw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpunpcklbw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpunpcklbw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpunpcklbw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpunpcklbw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpunpcklwd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpunpcklwd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpunpcklwd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpunpcklwd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpunpcklwd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpunpcklwd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpunpcklwd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpunpcklwd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpunpckldq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpunpckldq(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpunpckldq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpunpckldq(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpunpckldq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpunpckldq_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpunpckldq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpunpckldq_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpunpcklqdq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpunpcklqdq(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpunpcklqdq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpunpcklqdq(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpunpcklqdq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpunpcklqdq_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpunpcklqdq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpunpcklqdq_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpunpckhbw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpunpckhbw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpunpckhbw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpunpckhbw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpunpckhbw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpunpckhbw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpunpckhbw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpunpckhbw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpunpckhwd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpunpckhwd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpunpckhwd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpunpckhwd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpunpckhwd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpunpckhwd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpunpckhwd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpunpckhwd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpunpckhdq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpunpckhdq(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpunpckhdq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpunpckhdq(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpunpckhdq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpunpckhdq_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpunpckhdq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpunpckhdq_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpunpckhqdq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpunpckhqdq(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpunpckhqdq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpunpckhqdq(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpunpckhqdq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpunpckhqdq_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpunpckhqdq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpunpckhqdq_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpacksswb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpacksswb(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpacksswb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpacksswb(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpacksswb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpacksswb_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpacksswb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpacksswb_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpackssdw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpackssdw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpackssdw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpackssdw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpackssdw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpackssdw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpackssdw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpackssdw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpackuswb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpackuswb(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpackuswb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpackuswb(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpackuswb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpackuswb_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpackuswb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpackuswb_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpcmpeqq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpcmpeqq(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpcmpeqq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpcmpeqq(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpcmpeqq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpcmpeqq_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpcmpeqq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpcmpeqq_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpcmpgtq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpcmpgtq(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpcmpgtq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpcmpgtq(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpcmpgtq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpcmpgtq_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpcmpgtq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpcmpgtq_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpmulld {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpmulld(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpmulld {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpmulld(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpmulld {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpmulld_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpmulld {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpmulld_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpmaddubsw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpmaddubsw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpmaddubsw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpmaddubsw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpmaddubsw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpmaddubsw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpmaddubsw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpmaddubsw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpmulhrsw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpmulhrsw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpmulhrsw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpmulhrsw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpmulhrsw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpmulhrsw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpmulhrsw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpmulhrsw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpminsb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpminsb(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpminsb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpminsb(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpminsb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpminsb_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpminsb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpminsb_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpmaxsb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpmaxsb(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpmaxsb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpmaxsb(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpmaxsb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpmaxsb_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpmaxsb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpmaxsb_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpminuw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpminuw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpminuw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpminuw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpminuw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpminuw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpminuw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpminuw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpmaxuw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpmaxuw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpmaxuw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpmaxuw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpmaxuw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpmaxuw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpmaxuw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpmaxuw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpminsd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpminsd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpminsd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpminsd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpminsd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpminsd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpminsd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpminsd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpmaxsd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpmaxsd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpmaxsd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpmaxsd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpmaxsd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpmaxsd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpmaxsd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpmaxsd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpminud {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpminud(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpminud {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpminud(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpminud {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpminud_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpminud {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpminud_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpmaxud {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpmaxud(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpmaxud {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpmaxud(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpmaxud {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpmaxud_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpmaxud {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpmaxud_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpackusdw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpackusdw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpackusdw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpackusdw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpackusdw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpackusdw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpackusdw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpackusdw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpshufb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpshufb(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpshufb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpshufb(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpshufb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpshufb_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpshufb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpshufb_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpsignb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsignb(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpsignb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpsignb(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpsignb {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpsignb_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpsignb {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpsignb_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpsignw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsignw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpsignw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpsignw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpsignw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpsignw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpsignw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpsignw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpsignd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsignd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpsignd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpsignd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpsignd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpsignd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpsignd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpsignd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vphaddw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vphaddw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vphaddw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vphaddw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vphaddw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vphaddw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vphaddw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vphaddw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vphaddd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vphaddd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vphaddd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vphaddd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vphaddd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vphaddd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vphaddd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vphaddd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vphaddsw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vphaddsw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vphaddsw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vphaddsw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vphaddsw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vphaddsw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vphaddsw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vphaddsw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vphsubw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vphsubw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vphsubw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vphsubw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vphsubw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vphsubw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vphsubw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vphsubw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vphsubd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vphsubd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vphsubd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vphsubd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vphsubd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vphsubd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vphsubd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vphsubd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vphsubsw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vphsubsw(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vphsubsw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vphsubsw(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vphsubsw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vphsubsw_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vphsubsw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vphsubsw_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vaddps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vaddps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vaddps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vaddps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vaddps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vaddps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vaddps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vaddps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vaddpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vaddpd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vaddpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vaddpd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vaddpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vaddpd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vaddpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vaddpd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vsubps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vsubps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vsubps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vsubps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vsubps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vsubps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vsubps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vsubps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vsubpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vsubpd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vsubpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vsubpd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vsubpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vsubpd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vsubpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vsubpd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vmulps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vmulps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vmulps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vmulps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vmulps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vmulps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vmulps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vmulps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vmulpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vmulpd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vmulpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vmulpd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vmulpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vmulpd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vmulpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vmulpd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vdivps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vdivps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vdivps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vdivps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vdivps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vdivps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vdivps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vdivps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vdivpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vdivpd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vdivpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vdivpd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vdivpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vdivpd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vdivpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vdivpd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vminps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vminps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vminps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vminps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vminps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vminps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vminps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vminps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vminpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vminpd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vminpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vminpd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vminpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vminpd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vminpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vminpd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vmaxps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vmaxps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vmaxps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vmaxps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vmaxps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vmaxps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vmaxps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vmaxps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vmaxpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vmaxpd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vmaxpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vmaxpd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vmaxpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vmaxpd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vmaxpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vmaxpd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vandps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vandps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vandps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vandps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vandps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vandps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vandps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vandps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vandpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vandpd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vandpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vandpd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vandpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vandpd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vandpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vandpd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vandnps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vandnps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vandnps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vandnps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vandnps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vandnps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vandnps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vandnps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vandnpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vandnpd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vandnpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vandnpd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vandnpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vandnpd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vandnpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vandnpd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vorps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vorps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vorps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vorps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vorps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vorps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vorps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vorps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vorpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vorpd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vorpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vorpd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vorpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vorpd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vorpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vorpd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vxorps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vxorps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vxorps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vxorps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vxorps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vxorps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vxorps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vxorps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vxorpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vxorpd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vxorpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vxorpd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vxorpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vxorpd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vxorpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vxorpd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vaddsubps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vaddsubps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vaddsubps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vaddsubps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vaddsubps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vaddsubps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vaddsubps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vaddsubps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vaddsubpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vaddsubpd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vaddsubpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vaddsubpd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vaddsubpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vaddsubpd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vaddsubpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vaddsubpd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vhaddps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vhaddps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vhaddps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vhaddps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vhaddps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vhaddps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vhaddps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vhaddps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vhaddpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vhaddpd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vhaddpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vhaddpd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vhaddpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vhaddpd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vhaddpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vhaddpd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vhsubps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vhsubps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vhsubps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vhsubps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vhsubps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vhsubps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vhsubps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vhsubps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vhsubpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vhsubpd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vhsubpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vhsubpd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vhsubpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vhsubpd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vhsubpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vhsubpd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vunpcklps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vunpcklps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vunpcklps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vunpcklps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vunpcklps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vunpcklps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vunpcklps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vunpcklps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vunpckhps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vunpckhps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vunpckhps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vunpckhps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vunpckhps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vunpckhps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vunpckhps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vunpckhps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vunpcklpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vunpcklpd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vunpcklpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vunpcklpd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vunpcklpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vunpcklpd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vunpcklpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vunpcklpd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vunpckhpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vunpckhpd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vunpckhpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vunpckhpd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vunpckhpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vunpckhpd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vunpckhpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vunpckhpd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpermilps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpermilps_var(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpermilps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpermilps_var(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpermilps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpermilps_var_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpermilps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpermilps_var_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpermilpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpermilpd_var(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpermilpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpermilpd_var(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpermilpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpermilpd_var_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpermilpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpermilpd_var_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpsllvd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsllvd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpsllvd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpsllvd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpsllvd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpsllvd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpsllvd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpsllvd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpsllvq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsllvq(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpsllvq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpsllvq(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpsllvq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpsllvq_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpsllvq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpsllvq_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpsrlvd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsrlvd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpsrlvd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpsrlvd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpsrlvd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpsrlvd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpsrlvd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpsrlvd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpsrlvq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsrlvq(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpsrlvq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpsrlvq(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpsrlvq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpsrlvq_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpsrlvq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpsrlvq_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpsravd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsravd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vpsravd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vpsravd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vpsravd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vpsravd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vpsravd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vpsravd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmadd132ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmadd132ps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmadd132ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmadd132ps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmadd132ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmadd132ps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmadd132ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmadd132ps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmadd132pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmadd132pd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmadd132pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmadd132pd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmadd132pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmadd132pd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmadd132pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmadd132pd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmsub132ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmsub132ps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmsub132ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmsub132ps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmsub132ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmsub132ps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmsub132ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmsub132ps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmsub132pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmsub132pd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmsub132pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmsub132pd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmsub132pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmsub132pd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmsub132pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmsub132pd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmadd132ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmadd132ps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfnmadd132ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfnmadd132ps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmadd132ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmadd132ps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfnmadd132ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfnmadd132ps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmadd132pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmadd132pd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfnmadd132pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfnmadd132pd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmadd132pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmadd132pd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfnmadd132pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfnmadd132pd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmsub132ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmsub132ps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfnmsub132ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfnmsub132ps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmsub132ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmsub132ps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfnmsub132ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfnmsub132ps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmsub132pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmsub132pd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfnmsub132pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfnmsub132pd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmsub132pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmsub132pd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfnmsub132pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfnmsub132pd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmaddsub132ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmaddsub132ps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmaddsub132ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmaddsub132ps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmaddsub132ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmaddsub132ps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmaddsub132ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmaddsub132ps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmaddsub132pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmaddsub132pd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmaddsub132pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmaddsub132pd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmaddsub132pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmaddsub132pd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmaddsub132pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmaddsub132pd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmsubadd132ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmsubadd132ps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmsubadd132ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmsubadd132ps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmsubadd132ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmsubadd132ps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmsubadd132ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmsubadd132ps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmsubadd132pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmsubadd132pd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmsubadd132pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmsubadd132pd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmsubadd132pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmsubadd132pd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmsubadd132pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmsubadd132pd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmadd213ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmadd213ps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmadd213ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmadd213ps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmadd213ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmadd213ps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmadd213ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmadd213ps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmadd213pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmadd213pd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmadd213pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmadd213pd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmadd213pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmadd213pd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmadd213pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmadd213pd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmsub213ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmsub213ps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmsub213ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmsub213ps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmsub213ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmsub213ps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmsub213ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmsub213ps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmsub213pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmsub213pd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmsub213pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmsub213pd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmsub213pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmsub213pd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmsub213pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmsub213pd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmadd213ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmadd213ps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfnmadd213ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfnmadd213ps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmadd213ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmadd213ps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfnmadd213ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfnmadd213ps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmadd213pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmadd213pd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfnmadd213pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfnmadd213pd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmadd213pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmadd213pd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfnmadd213pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfnmadd213pd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmsub213ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmsub213ps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfnmsub213ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfnmsub213ps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmsub213ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmsub213ps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfnmsub213ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfnmsub213ps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmsub213pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmsub213pd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfnmsub213pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfnmsub213pd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmsub213pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmsub213pd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfnmsub213pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfnmsub213pd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmaddsub213ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmaddsub213ps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmaddsub213ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmaddsub213ps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmaddsub213ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmaddsub213ps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmaddsub213ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmaddsub213ps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmaddsub213pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmaddsub213pd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmaddsub213pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmaddsub213pd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmaddsub213pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmaddsub213pd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmaddsub213pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmaddsub213pd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmsubadd213ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmsubadd213ps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmsubadd213ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmsubadd213ps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmsubadd213ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmsubadd213ps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmsubadd213ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmsubadd213ps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmsubadd213pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmsubadd213pd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmsubadd213pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmsubadd213pd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmsubadd213pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmsubadd213pd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmsubadd213pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmsubadd213pd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmadd231ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmadd231ps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmadd231ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmadd231ps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmadd231ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmadd231ps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmadd231ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmadd231ps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmadd231pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmadd231pd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmadd231pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmadd231pd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmadd231pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmadd231pd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmadd231pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmadd231pd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmsub231ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmsub231ps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmsub231ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmsub231ps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmsub231ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmsub231ps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmsub231ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmsub231ps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmsub231pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmsub231pd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmsub231pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmsub231pd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmsub231pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmsub231pd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmsub231pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmsub231pd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmadd231ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmadd231ps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfnmadd231ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfnmadd231ps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmadd231ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmadd231ps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfnmadd231ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfnmadd231ps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmadd231pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmadd231pd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfnmadd231pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfnmadd231pd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmadd231pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmadd231pd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfnmadd231pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfnmadd231pd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmsub231ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmsub231ps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfnmsub231ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfnmsub231ps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmsub231ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmsub231ps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfnmsub231ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfnmsub231ps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmsub231pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmsub231pd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfnmsub231pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfnmsub231pd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmsub231pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmsub231pd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfnmsub231pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfnmsub231pd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmaddsub231ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmaddsub231ps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmaddsub231ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmaddsub231ps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmaddsub231ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmaddsub231ps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmaddsub231ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmaddsub231ps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmaddsub231pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmaddsub231pd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmaddsub231pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmaddsub231pd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmaddsub231pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmaddsub231pd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmaddsub231pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmaddsub231pd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmsubadd231ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmsubadd231ps(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmsubadd231ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmsubadd231ps(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmsubadd231ps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmsubadd231ps_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmsubadd231ps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmsubadd231ps_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmsubadd231pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmsubadd231pd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for &(a, b, c) in &YTRIPLES {
        cases.push(case(format!("vfmsubadd231pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize]), |co| co.vfmsubadd231pd(ymm_n(a), ymm_n(b), ymm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmsubadd231pd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmsubadd231pd_m(xmm_n(a), xmm_n(b), *mem)));
            cases.push(case(format!("vfmsubadd231pd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s), |co| co.vfmsubadd231pd_m(ymm_n(a), ymm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vaddss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vaddss(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vaddss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vaddss_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vaddsd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vaddsd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vaddsd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vaddsd_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vsubss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vsubss(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vsubss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vsubss_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vsubsd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vsubsd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vsubsd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vsubsd_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vmulss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vmulss(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vmulss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vmulss_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vmulsd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vmulsd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vmulsd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vmulsd_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vdivss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vdivss(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vdivss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vdivss_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vdivsd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vdivsd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vdivsd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vdivsd_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vminss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vminss(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vminss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vminss_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vminsd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vminsd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vminsd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vminsd_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vmaxss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vmaxss(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vmaxss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vmaxss_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vmaxsd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vmaxsd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vmaxsd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vmaxsd_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vsqrtss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vsqrtss(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vsqrtss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vsqrtss_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vsqrtsd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vsqrtsd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vsqrtsd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vsqrtsd_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vrcpss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vrcpss(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vrcpss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vrcpss_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vrsqrtss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vrsqrtss(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vrsqrtss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vrsqrtss_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vcvtss2sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vcvtss2sd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vcvtss2sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vcvtss2sd_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vcvtsd2ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vcvtsd2ss(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vcvtsd2ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vcvtsd2ss_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmadd132ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmadd132ss(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmadd132ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmadd132ss_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmadd132sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmadd132sd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmadd132sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmadd132sd_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmsub132ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmsub132ss(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmsub132ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmsub132ss_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmsub132sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmsub132sd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmsub132sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmsub132sd_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmadd132ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmadd132ss(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmadd132ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmadd132ss_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmadd132sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmadd132sd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmadd132sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmadd132sd_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmsub132ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmsub132ss(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmsub132ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmsub132ss_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmsub132sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmsub132sd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmsub132sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmsub132sd_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmadd213ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmadd213ss(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmadd213ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmadd213ss_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmadd213sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmadd213sd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmadd213sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmadd213sd_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmsub213ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmsub213ss(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmsub213ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmsub213ss_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmsub213sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmsub213sd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmsub213sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmsub213sd_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmadd213ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmadd213ss(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmadd213ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmadd213ss_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmadd213sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmadd213sd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmadd213sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmadd213sd_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmsub213ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmsub213ss(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmsub213ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmsub213ss_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmsub213sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmsub213sd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmsub213sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmsub213sd_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmadd231ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmadd231ss(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmadd231ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmadd231ss_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmadd231sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmadd231sd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmadd231sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmadd231sd_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmsub231ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmsub231ss(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmsub231ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmsub231ss_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfmsub231sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfmsub231sd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfmsub231sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfmsub231sd_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmadd231ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmadd231ss(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmadd231ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmadd231ss_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmadd231sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmadd231sd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmadd231sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmadd231sd_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmsub231ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmsub231ss(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmsub231ss {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmsub231ss_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vfnmsub231sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vfnmsub231sd(xmm_n(a), xmm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vfnmsub231sd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vfnmsub231sd_m(xmm_n(a), xmm_n(b), *mem)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("vcmpps {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize], imm), |co| co.vcmpps(xmm_n(a), xmm_n(b), xmm_n(c), imm)));
            cases.push(case(format!("vcmpps {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize], imm), |co| co.vcmpps(ymm_n(a), ymm_n(b), ymm_n(c), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            for imm in [0u8, 1, 3] {
                cases.push(case(format!("vcmpps {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s, imm), |co| co.vcmpps_m(xmm_n(a), xmm_n(b), *mem, imm)));
                cases.push(case(format!("vcmpps {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s, imm), |co| co.vcmpps_m(ymm_n(a), ymm_n(b), *mem, imm)));
            }
        }
    }

    for &(a, b, c) in &TRIPLES {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("vcmppd {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize], imm), |co| co.vcmppd(xmm_n(a), xmm_n(b), xmm_n(c), imm)));
            cases.push(case(format!("vcmppd {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize], imm), |co| co.vcmppd(ymm_n(a), ymm_n(b), ymm_n(c), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            for imm in [0u8, 1, 3] {
                cases.push(case(format!("vcmppd {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s, imm), |co| co.vcmppd_m(xmm_n(a), xmm_n(b), *mem, imm)));
                cases.push(case(format!("vcmppd {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s, imm), |co| co.vcmppd_m(ymm_n(a), ymm_n(b), *mem, imm)));
            }
        }
    }

    for &(a, b, c) in &TRIPLES {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("vshufps {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize], imm), |co| co.vshufps(xmm_n(a), xmm_n(b), xmm_n(c), imm)));
            cases.push(case(format!("vshufps {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize], imm), |co| co.vshufps(ymm_n(a), ymm_n(b), ymm_n(c), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            for imm in [0u8, 1, 3] {
                cases.push(case(format!("vshufps {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s, imm), |co| co.vshufps_m(xmm_n(a), xmm_n(b), *mem, imm)));
                cases.push(case(format!("vshufps {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s, imm), |co| co.vshufps_m(ymm_n(a), ymm_n(b), *mem, imm)));
            }
        }
    }

    for &(a, b, c) in &TRIPLES {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("vshufpd {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize], imm), |co| co.vshufpd(xmm_n(a), xmm_n(b), xmm_n(c), imm)));
            cases.push(case(format!("vshufpd {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize], imm), |co| co.vshufpd(ymm_n(a), ymm_n(b), ymm_n(c), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            for imm in [0u8, 1, 3] {
                cases.push(case(format!("vshufpd {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s, imm), |co| co.vshufpd_m(xmm_n(a), xmm_n(b), *mem, imm)));
                cases.push(case(format!("vshufpd {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s, imm), |co| co.vshufpd_m(ymm_n(a), ymm_n(b), *mem, imm)));
            }
        }
    }

    for &(a, b, c) in &TRIPLES {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("vblendps {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize], imm), |co| co.vblendps(xmm_n(a), xmm_n(b), xmm_n(c), imm)));
            cases.push(case(format!("vblendps {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize], imm), |co| co.vblendps(ymm_n(a), ymm_n(b), ymm_n(c), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            for imm in [0u8, 1, 3] {
                cases.push(case(format!("vblendps {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s, imm), |co| co.vblendps_m(xmm_n(a), xmm_n(b), *mem, imm)));
                cases.push(case(format!("vblendps {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s, imm), |co| co.vblendps_m(ymm_n(a), ymm_n(b), *mem, imm)));
            }
        }
    }

    for &(a, b, c) in &TRIPLES {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("vblendpd {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize], imm), |co| co.vblendpd(xmm_n(a), xmm_n(b), xmm_n(c), imm)));
            cases.push(case(format!("vblendpd {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize], imm), |co| co.vblendpd(ymm_n(a), ymm_n(b), ymm_n(c), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            for imm in [0u8, 1, 3] {
                cases.push(case(format!("vblendpd {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s, imm), |co| co.vblendpd_m(xmm_n(a), xmm_n(b), *mem, imm)));
                cases.push(case(format!("vblendpd {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s, imm), |co| co.vblendpd_m(ymm_n(a), ymm_n(b), *mem, imm)));
            }
        }
    }

    for &(a, b, c) in &TRIPLES {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("vpblendw {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize], imm), |co| co.vpblendw(xmm_n(a), xmm_n(b), xmm_n(c), imm)));
            cases.push(case(format!("vpblendw {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize], imm), |co| co.vpblendw(ymm_n(a), ymm_n(b), ymm_n(c), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            for imm in [0u8, 1, 3] {
                cases.push(case(format!("vpblendw {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s, imm), |co| co.vpblendw_m(xmm_n(a), xmm_n(b), *mem, imm)));
                cases.push(case(format!("vpblendw {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s, imm), |co| co.vpblendw_m(ymm_n(a), ymm_n(b), *mem, imm)));
            }
        }
    }

    for &(a, b, c) in &TRIPLES {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("vpblendd {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize], imm), |co| co.vpblendd(xmm_n(a), xmm_n(b), xmm_n(c), imm)));
            cases.push(case(format!("vpblendd {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize], imm), |co| co.vpblendd(ymm_n(a), ymm_n(b), ymm_n(c), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            for imm in [0u8, 1, 3] {
                cases.push(case(format!("vpblendd {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s, imm), |co| co.vpblendd_m(xmm_n(a), xmm_n(b), *mem, imm)));
                cases.push(case(format!("vpblendd {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s, imm), |co| co.vpblendd_m(ymm_n(a), ymm_n(b), *mem, imm)));
            }
        }
    }

    for &(a, b, c) in &TRIPLES {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("vpalignr {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize], imm), |co| co.vpalignr(xmm_n(a), xmm_n(b), xmm_n(c), imm)));
            cases.push(case(format!("vpalignr {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize], imm), |co| co.vpalignr(ymm_n(a), ymm_n(b), ymm_n(c), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            for imm in [0u8, 1, 3] {
                cases.push(case(format!("vpalignr {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s, imm), |co| co.vpalignr_m(xmm_n(a), xmm_n(b), *mem, imm)));
                cases.push(case(format!("vpalignr {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], mem_s, imm), |co| co.vpalignr_m(ymm_n(a), ymm_n(b), *mem, imm)));
            }
        }
    }

    for &(a, b, c) in &TRIPLES {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("vcmpss {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize], imm), |co| co.vcmpss(xmm_n(a), xmm_n(b), xmm_n(c), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vcmpss {}, {}, {}, 3", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vcmpss_m(xmm_n(a), xmm_n(b), *mem, 3)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("vcmpsd {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize], imm), |co| co.vcmpsd(xmm_n(a), xmm_n(b), xmm_n(c), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vcmpsd {}, {}, {}, 3", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vcmpsd_m(xmm_n(a), xmm_n(b), *mem, 3)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("vroundss {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize], imm), |co| co.vroundss(xmm_n(a), xmm_n(b), xmm_n(c), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vroundss {}, {}, {}, 3", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vroundss_m(xmm_n(a), xmm_n(b), *mem, 3)));
        }
    }

    for &(a, b, c) in &TRIPLES {
        for imm in [0u8, 1, 3, 0x7f] {
            cases.push(case(format!("vroundsd {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize], imm), |co| co.vroundsd(xmm_n(a), xmm_n(b), xmm_n(c), imm)));
        }
    }
    for (mem_s, mem) in &mems {
        for &(a, b) in &[(0u8, 0u8), (8, 15)] {
            cases.push(case(format!("vroundsd {}, {}, {}, 3", XMM_NAMES[a as usize], XMM_NAMES[b as usize], mem_s), |co| co.vroundsd_m(xmm_n(a), xmm_n(b), *mem, 3)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vpabsb {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpabsb(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vpabsb {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vpabsb(ymm_n(a), ymm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vpabsb {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vpabsb_m(xmm_n(a), *mem)));
            cases.push(case(format!("vpabsb {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vpabsb_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vpabsw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpabsw(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vpabsw {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vpabsw(ymm_n(a), ymm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vpabsw {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vpabsw_m(xmm_n(a), *mem)));
            cases.push(case(format!("vpabsw {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vpabsw_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vpabsd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpabsd(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vpabsd {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vpabsd(ymm_n(a), ymm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vpabsd {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vpabsd_m(xmm_n(a), *mem)));
            cases.push(case(format!("vpabsd {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vpabsd_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vsqrtps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vsqrtps(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vsqrtps {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vsqrtps(ymm_n(a), ymm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vsqrtps {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vsqrtps_m(xmm_n(a), *mem)));
            cases.push(case(format!("vsqrtps {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vsqrtps_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vsqrtpd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vsqrtpd(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vsqrtpd {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vsqrtpd(ymm_n(a), ymm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vsqrtpd {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vsqrtpd_m(xmm_n(a), *mem)));
            cases.push(case(format!("vsqrtpd {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vsqrtpd_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vrcpps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vrcpps(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vrcpps {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vrcpps(ymm_n(a), ymm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vrcpps {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vrcpps_m(xmm_n(a), *mem)));
            cases.push(case(format!("vrcpps {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vrcpps_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vrsqrtps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vrsqrtps(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vrsqrtps {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vrsqrtps(ymm_n(a), ymm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vrsqrtps {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vrsqrtps_m(xmm_n(a), *mem)));
            cases.push(case(format!("vrsqrtps {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vrsqrtps_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vtestps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vtestps(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vtestps {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vtestps(ymm_n(a), ymm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vtestps {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vtestps_m(xmm_n(a), *mem)));
            cases.push(case(format!("vtestps {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vtestps_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vtestpd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vtestpd(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vtestpd {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vtestpd(ymm_n(a), ymm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vtestpd {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vtestpd_m(xmm_n(a), *mem)));
            cases.push(case(format!("vtestpd {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vtestpd_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vptest {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vptest(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vptest {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vptest(ymm_n(a), ymm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vptest {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vptest_m(xmm_n(a), *mem)));
            cases.push(case(format!("vptest {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vptest_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vcvtdq2ps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vcvtdq2ps(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vcvtdq2ps {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vcvtdq2ps(ymm_n(a), ymm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vcvtdq2ps {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vcvtdq2ps_m(xmm_n(a), *mem)));
            cases.push(case(format!("vcvtdq2ps {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vcvtdq2ps_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vcvtps2dq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vcvtps2dq(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vcvtps2dq {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vcvtps2dq(ymm_n(a), ymm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vcvtps2dq {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vcvtps2dq_m(xmm_n(a), *mem)));
            cases.push(case(format!("vcvtps2dq {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vcvtps2dq_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vcvttps2dq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vcvttps2dq(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vcvttps2dq {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vcvttps2dq(ymm_n(a), ymm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vcvttps2dq {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vcvttps2dq_m(xmm_n(a), *mem)));
            cases.push(case(format!("vcvttps2dq {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vcvttps2dq_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vmovsldup {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vmovsldup(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vmovsldup {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vmovsldup(ymm_n(a), ymm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vmovsldup {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vmovsldup_m(xmm_n(a), *mem)));
            cases.push(case(format!("vmovsldup {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vmovsldup_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vmovshdup {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vmovshdup(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vmovshdup {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vmovshdup(ymm_n(a), ymm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vmovshdup {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vmovshdup_m(xmm_n(a), *mem)));
            cases.push(case(format!("vmovshdup {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vmovshdup_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vmovddup {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vmovddup(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vmovddup {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vmovddup(ymm_n(a), ymm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vmovddup {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vmovddup_m(xmm_n(a), *mem)));
            cases.push(case(format!("vmovddup {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vmovddup_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("vroundps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |co| co.vroundps(xmm_n(a), xmm_n(b), imm)));
                cases.push(case(format!("vroundps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], imm), |co| co.vroundps(ymm_n(a), ymm_n(b), imm)));
            }
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            for imm in [0u8, 1, 3] {
                cases.push(case(format!("vroundps {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |co| co.vroundps_m(xmm_n(a), *mem, imm)));
                cases.push(case(format!("vroundps {}, {}, {}", YMM_NAMES[a as usize], mem_s, imm), |co| co.vroundps_m(ymm_n(a), *mem, imm)));
            }
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("vroundpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |co| co.vroundpd(xmm_n(a), xmm_n(b), imm)));
                cases.push(case(format!("vroundpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], imm), |co| co.vroundpd(ymm_n(a), ymm_n(b), imm)));
            }
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            for imm in [0u8, 1, 3] {
                cases.push(case(format!("vroundpd {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |co| co.vroundpd_m(xmm_n(a), *mem, imm)));
                cases.push(case(format!("vroundpd {}, {}, {}", YMM_NAMES[a as usize], mem_s, imm), |co| co.vroundpd_m(ymm_n(a), *mem, imm)));
            }
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("vpshufd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |co| co.vpshufd(xmm_n(a), xmm_n(b), imm)));
                cases.push(case(format!("vpshufd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], imm), |co| co.vpshufd(ymm_n(a), ymm_n(b), imm)));
            }
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            for imm in [0u8, 1, 3] {
                cases.push(case(format!("vpshufd {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |co| co.vpshufd_m(xmm_n(a), *mem, imm)));
                cases.push(case(format!("vpshufd {}, {}, {}", YMM_NAMES[a as usize], mem_s, imm), |co| co.vpshufd_m(ymm_n(a), *mem, imm)));
            }
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("vpshufhw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |co| co.vpshufhw(xmm_n(a), xmm_n(b), imm)));
                cases.push(case(format!("vpshufhw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], imm), |co| co.vpshufhw(ymm_n(a), ymm_n(b), imm)));
            }
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            for imm in [0u8, 1, 3] {
                cases.push(case(format!("vpshufhw {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |co| co.vpshufhw_m(xmm_n(a), *mem, imm)));
                cases.push(case(format!("vpshufhw {}, {}, {}", YMM_NAMES[a as usize], mem_s, imm), |co| co.vpshufhw_m(ymm_n(a), *mem, imm)));
            }
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("vpshuflw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |co| co.vpshuflw(xmm_n(a), xmm_n(b), imm)));
                cases.push(case(format!("vpshuflw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], imm), |co| co.vpshuflw(ymm_n(a), ymm_n(b), imm)));
            }
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            for imm in [0u8, 1, 3] {
                cases.push(case(format!("vpshuflw {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |co| co.vpshuflw_m(xmm_n(a), *mem, imm)));
                cases.push(case(format!("vpshuflw {}, {}, {}", YMM_NAMES[a as usize], mem_s, imm), |co| co.vpshuflw_m(ymm_n(a), *mem, imm)));
            }
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("vpermilps {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |co| co.vpermilps_imm(xmm_n(a), xmm_n(b), imm)));
                cases.push(case(format!("vpermilps {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], imm), |co| co.vpermilps_imm(ymm_n(a), ymm_n(b), imm)));
            }
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            for imm in [0u8, 1, 3] {
                cases.push(case(format!("vpermilps {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |co| co.vpermilps_imm_m(xmm_n(a), *mem, imm)));
                cases.push(case(format!("vpermilps {}, {}, {}", YMM_NAMES[a as usize], mem_s, imm), |co| co.vpermilps_imm_m(ymm_n(a), *mem, imm)));
            }
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("vpermilpd {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |co| co.vpermilpd_imm(xmm_n(a), xmm_n(b), imm)));
                cases.push(case(format!("vpermilpd {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], imm), |co| co.vpermilpd_imm(ymm_n(a), ymm_n(b), imm)));
            }
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            for imm in [0u8, 1, 3] {
                cases.push(case(format!("vpermilpd {}, {}, {}", XMM_NAMES[a as usize], mem_s, imm), |co| co.vpermilpd_imm_m(xmm_n(a), *mem, imm)));
                cases.push(case(format!("vpermilpd {}, {}, {}", YMM_NAMES[a as usize], mem_s, imm), |co| co.vpermilpd_imm_m(ymm_n(a), *mem, imm)));
            }
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vpmovsxbw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovsxbw(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vpmovsxbw {}, {}", YMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovsxbw(ymm_n(a), xmm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vpmovsxbw {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vpmovsxbw_m(xmm_n(a), *mem)));
            cases.push(case(format!("vpmovsxbw {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vpmovsxbw_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vpmovsxbd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovsxbd(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vpmovsxbd {}, {}", YMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovsxbd(ymm_n(a), xmm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vpmovsxbd {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vpmovsxbd_m(xmm_n(a), *mem)));
            cases.push(case(format!("vpmovsxbd {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vpmovsxbd_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vpmovsxbq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovsxbq(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vpmovsxbq {}, {}", YMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovsxbq(ymm_n(a), xmm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vpmovsxbq {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vpmovsxbq_m(xmm_n(a), *mem)));
            cases.push(case(format!("vpmovsxbq {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vpmovsxbq_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vpmovsxwd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovsxwd(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vpmovsxwd {}, {}", YMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovsxwd(ymm_n(a), xmm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vpmovsxwd {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vpmovsxwd_m(xmm_n(a), *mem)));
            cases.push(case(format!("vpmovsxwd {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vpmovsxwd_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vpmovsxwq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovsxwq(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vpmovsxwq {}, {}", YMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovsxwq(ymm_n(a), xmm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vpmovsxwq {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vpmovsxwq_m(xmm_n(a), *mem)));
            cases.push(case(format!("vpmovsxwq {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vpmovsxwq_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vpmovsxdq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovsxdq(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vpmovsxdq {}, {}", YMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovsxdq(ymm_n(a), xmm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vpmovsxdq {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vpmovsxdq_m(xmm_n(a), *mem)));
            cases.push(case(format!("vpmovsxdq {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vpmovsxdq_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vpmovzxbw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovzxbw(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vpmovzxbw {}, {}", YMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovzxbw(ymm_n(a), xmm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vpmovzxbw {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vpmovzxbw_m(xmm_n(a), *mem)));
            cases.push(case(format!("vpmovzxbw {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vpmovzxbw_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vpmovzxbd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovzxbd(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vpmovzxbd {}, {}", YMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovzxbd(ymm_n(a), xmm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vpmovzxbd {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vpmovzxbd_m(xmm_n(a), *mem)));
            cases.push(case(format!("vpmovzxbd {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vpmovzxbd_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vpmovzxbq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovzxbq(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vpmovzxbq {}, {}", YMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovzxbq(ymm_n(a), xmm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vpmovzxbq {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vpmovzxbq_m(xmm_n(a), *mem)));
            cases.push(case(format!("vpmovzxbq {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vpmovzxbq_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vpmovzxwd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovzxwd(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vpmovzxwd {}, {}", YMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovzxwd(ymm_n(a), xmm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vpmovzxwd {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vpmovzxwd_m(xmm_n(a), *mem)));
            cases.push(case(format!("vpmovzxwd {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vpmovzxwd_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vpmovzxwq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovzxwq(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vpmovzxwq {}, {}", YMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovzxwq(ymm_n(a), xmm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vpmovzxwq {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vpmovzxwq_m(xmm_n(a), *mem)));
            cases.push(case(format!("vpmovzxwq {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vpmovzxwq_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vpmovzxdq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovzxdq(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vpmovzxdq {}, {}", YMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpmovzxdq(ymm_n(a), xmm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vpmovzxdq {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vpmovzxdq_m(xmm_n(a), *mem)));
            cases.push(case(format!("vpmovzxdq {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vpmovzxdq_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vbroadcastss {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vbroadcastss(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vbroadcastss {}, {}", YMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vbroadcastss(ymm_n(a), xmm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vbroadcastss {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vbroadcastss_m(xmm_n(a), *mem)));
            cases.push(case(format!("vbroadcastss {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vbroadcastss_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vpbroadcastb {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpbroadcastb(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vpbroadcastb {}, {}", YMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpbroadcastb(ymm_n(a), xmm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vpbroadcastb {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vpbroadcastb_m(xmm_n(a), *mem)));
            cases.push(case(format!("vpbroadcastb {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vpbroadcastb_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vpbroadcastw {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpbroadcastw(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vpbroadcastw {}, {}", YMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpbroadcastw(ymm_n(a), xmm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vpbroadcastw {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vpbroadcastw_m(xmm_n(a), *mem)));
            cases.push(case(format!("vpbroadcastw {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vpbroadcastw_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vpbroadcastd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpbroadcastd(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vpbroadcastd {}, {}", YMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpbroadcastd(ymm_n(a), xmm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vpbroadcastd {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vpbroadcastd_m(xmm_n(a), *mem)));
            cases.push(case(format!("vpbroadcastd {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vpbroadcastd_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vpbroadcastq {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpbroadcastq(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vpbroadcastq {}, {}", YMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vpbroadcastq(ymm_n(a), xmm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vpbroadcastq {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vpbroadcastq_m(xmm_n(a), *mem)));
            cases.push(case(format!("vpbroadcastq {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vpbroadcastq_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vcvtps2pd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vcvtps2pd(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vcvtps2pd {}, {}", YMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vcvtps2pd(ymm_n(a), xmm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vcvtps2pd {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vcvtps2pd_m(xmm_n(a), *mem)));
            cases.push(case(format!("vcvtps2pd {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vcvtps2pd_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vcvtdq2pd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vcvtdq2pd(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vcvtdq2pd {}, {}", YMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vcvtdq2pd(ymm_n(a), xmm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vcvtdq2pd {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vcvtdq2pd_m(xmm_n(a), *mem)));
            cases.push(case(format!("vcvtdq2pd {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vcvtdq2pd_m(ymm_n(a), *mem)));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vmovdqa {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vmovdqa(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vmovdqa {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vmovdqa(ymm_n(a), ymm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vmovdqa {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vmovdqa_m(xmm_n(a), *mem)));
            cases.push(case(format!("vmovdqa {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vmovdqa_m(ymm_n(a), *mem)));
            cases.push(case(format!("vmovdqa {}, {}", mem_s, XMM_NAMES[a as usize]), |co| co.vmovdqa_mr(*mem, xmm_n(a))));
            cases.push(case(format!("vmovdqa {}, {}", mem_s, YMM_NAMES[a as usize]), |co| co.vmovdqa_mr(*mem, ymm_n(a))));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vmovdqu {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vmovdqu(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vmovdqu {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vmovdqu(ymm_n(a), ymm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vmovdqu {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vmovdqu_m(xmm_n(a), *mem)));
            cases.push(case(format!("vmovdqu {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vmovdqu_m(ymm_n(a), *mem)));
            cases.push(case(format!("vmovdqu {}, {}", mem_s, XMM_NAMES[a as usize]), |co| co.vmovdqu_mr(*mem, xmm_n(a))));
            cases.push(case(format!("vmovdqu {}, {}", mem_s, YMM_NAMES[a as usize]), |co| co.vmovdqu_mr(*mem, ymm_n(a))));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vmovaps {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vmovaps(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vmovaps {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vmovaps(ymm_n(a), ymm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vmovaps {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vmovaps_m(xmm_n(a), *mem)));
            cases.push(case(format!("vmovaps {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vmovaps_m(ymm_n(a), *mem)));
            cases.push(case(format!("vmovaps {}, {}", mem_s, XMM_NAMES[a as usize]), |co| co.vmovaps_mr(*mem, xmm_n(a))));
            cases.push(case(format!("vmovaps {}, {}", mem_s, YMM_NAMES[a as usize]), |co| co.vmovaps_mr(*mem, ymm_n(a))));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vmovups {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vmovups(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vmovups {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vmovups(ymm_n(a), ymm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vmovups {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vmovups_m(xmm_n(a), *mem)));
            cases.push(case(format!("vmovups {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vmovups_m(ymm_n(a), *mem)));
            cases.push(case(format!("vmovups {}, {}", mem_s, XMM_NAMES[a as usize]), |co| co.vmovups_mr(*mem, xmm_n(a))));
            cases.push(case(format!("vmovups {}, {}", mem_s, YMM_NAMES[a as usize]), |co| co.vmovups_mr(*mem, ymm_n(a))));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vmovapd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vmovapd(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vmovapd {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vmovapd(ymm_n(a), ymm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vmovapd {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vmovapd_m(xmm_n(a), *mem)));
            cases.push(case(format!("vmovapd {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vmovapd_m(ymm_n(a), *mem)));
            cases.push(case(format!("vmovapd {}, {}", mem_s, XMM_NAMES[a as usize]), |co| co.vmovapd_mr(*mem, xmm_n(a))));
            cases.push(case(format!("vmovapd {}, {}", mem_s, YMM_NAMES[a as usize]), |co| co.vmovapd_mr(*mem, ymm_n(a))));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            cases.push(case(format!("vmovupd {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize]), |co| co.vmovupd(xmm_n(a), xmm_n(b))));
            cases.push(case(format!("vmovupd {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize]), |co| co.vmovupd(ymm_n(a), ymm_n(b))));
        }
    }
    for (mem_s, mem) in &mems {
        for &a in &xs() {
            cases.push(case(format!("vmovupd {}, {}", XMM_NAMES[a as usize], mem_s), |co| co.vmovupd_m(xmm_n(a), *mem)));
            cases.push(case(format!("vmovupd {}, {}", YMM_NAMES[a as usize], mem_s), |co| co.vmovupd_m(ymm_n(a), *mem)));
            cases.push(case(format!("vmovupd {}, {}", mem_s, XMM_NAMES[a as usize]), |co| co.vmovupd_mr(*mem, xmm_n(a))));
            cases.push(case(format!("vmovupd {}, {}", mem_s, YMM_NAMES[a as usize]), |co| co.vmovupd_mr(*mem, ymm_n(a))));
        }
    }

    for &(a, b, c) in &TRIPLES {
        for &d in &xs() {
            cases.push(case(format!("vblendvps {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize], XMM_NAMES[d as usize]), |co| co.vblendvps(xmm_n(a), xmm_n(b), xmm_n(c), xmm_n(d))));
            cases.push(case(format!("vblendvps {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize], YMM_NAMES[d as usize]), |co| co.vblendvps(ymm_n(a), ymm_n(b), ymm_n(c), ymm_n(d))));
        }
    }
    for (mem_s, mem) in &mems {
        for &d in &xs() {
            cases.push(case(format!("vblendvps xmm1, xmm2, {}, {}", mem_s, XMM_NAMES[d as usize]), |co| co.vblendvps_m(xmm_n(1), xmm_n(2), *mem, xmm_n(d))));
            cases.push(case(format!("vblendvps ymm8, ymm9, {}, {}", mem_s, YMM_NAMES[d as usize]), |co| co.vblendvps_m(ymm_n(8), ymm_n(9), *mem, ymm_n(d))));
        }
    }

    for &(a, b, c) in &TRIPLES {
        for &d in &xs() {
            cases.push(case(format!("vblendvpd {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize], XMM_NAMES[d as usize]), |co| co.vblendvpd(xmm_n(a), xmm_n(b), xmm_n(c), xmm_n(d))));
            cases.push(case(format!("vblendvpd {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize], YMM_NAMES[d as usize]), |co| co.vblendvpd(ymm_n(a), ymm_n(b), ymm_n(c), ymm_n(d))));
        }
    }
    for (mem_s, mem) in &mems {
        for &d in &xs() {
            cases.push(case(format!("vblendvpd xmm1, xmm2, {}, {}", mem_s, XMM_NAMES[d as usize]), |co| co.vblendvpd_m(xmm_n(1), xmm_n(2), *mem, xmm_n(d))));
            cases.push(case(format!("vblendvpd ymm8, ymm9, {}, {}", mem_s, YMM_NAMES[d as usize]), |co| co.vblendvpd_m(ymm_n(8), ymm_n(9), *mem, ymm_n(d))));
        }
    }

    for &(a, b, c) in &TRIPLES {
        for &d in &xs() {
            cases.push(case(format!("vpblendvb {}, {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize], XMM_NAMES[d as usize]), |co| co.vpblendvb(xmm_n(a), xmm_n(b), xmm_n(c), xmm_n(d))));
            cases.push(case(format!("vpblendvb {}, {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], YMM_NAMES[c as usize], YMM_NAMES[d as usize]), |co| co.vpblendvb(ymm_n(a), ymm_n(b), ymm_n(c), ymm_n(d))));
        }
    }
    for (mem_s, mem) in &mems {
        for &d in &xs() {
            cases.push(case(format!("vpblendvb xmm1, xmm2, {}, {}", mem_s, XMM_NAMES[d as usize]), |co| co.vpblendvb_m(xmm_n(1), xmm_n(2), *mem, xmm_n(d))));
            cases.push(case(format!("vpblendvb ymm8, ymm9, {}, {}", mem_s, YMM_NAMES[d as usize]), |co| co.vpblendvb_m(ymm_n(8), ymm_n(9), *mem, ymm_n(d))));
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("vpsrlw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |co| co.vpsrlw_imm(xmm_n(a), xmm_n(b), imm)));
                cases.push(case(format!("vpsrlw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], imm), |co| co.vpsrlw_imm(ymm_n(a), ymm_n(b), imm)));
            }
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("vpsraw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |co| co.vpsraw_imm(xmm_n(a), xmm_n(b), imm)));
                cases.push(case(format!("vpsraw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], imm), |co| co.vpsraw_imm(ymm_n(a), ymm_n(b), imm)));
            }
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("vpsllw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |co| co.vpsllw_imm(xmm_n(a), xmm_n(b), imm)));
                cases.push(case(format!("vpsllw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], imm), |co| co.vpsllw_imm(ymm_n(a), ymm_n(b), imm)));
            }
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("vpsrld {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |co| co.vpsrld_imm(xmm_n(a), xmm_n(b), imm)));
                cases.push(case(format!("vpsrld {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], imm), |co| co.vpsrld_imm(ymm_n(a), ymm_n(b), imm)));
            }
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("vpsrad {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |co| co.vpsrad_imm(xmm_n(a), xmm_n(b), imm)));
                cases.push(case(format!("vpsrad {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], imm), |co| co.vpsrad_imm(ymm_n(a), ymm_n(b), imm)));
            }
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("vpslld {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |co| co.vpslld_imm(xmm_n(a), xmm_n(b), imm)));
                cases.push(case(format!("vpslld {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], imm), |co| co.vpslld_imm(ymm_n(a), ymm_n(b), imm)));
            }
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("vpsrlq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |co| co.vpsrlq_imm(xmm_n(a), xmm_n(b), imm)));
                cases.push(case(format!("vpsrlq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], imm), |co| co.vpsrlq_imm(ymm_n(a), ymm_n(b), imm)));
            }
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("vpsrldq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |co| co.vpsrldq_imm(xmm_n(a), xmm_n(b), imm)));
                cases.push(case(format!("vpsrldq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], imm), |co| co.vpsrldq_imm(ymm_n(a), ymm_n(b), imm)));
            }
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("vpsllq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |co| co.vpsllq_imm(xmm_n(a), xmm_n(b), imm)));
                cases.push(case(format!("vpsllq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], imm), |co| co.vpsllq_imm(ymm_n(a), ymm_n(b), imm)));
            }
        }
    }

    for &a in &xs() {
        for &b in &xs() {
            for imm in [0u8, 1, 3, 0x7f] {
                cases.push(case(format!("vpslldq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], imm), |co| co.vpslldq_imm(xmm_n(a), xmm_n(b), imm)));
                cases.push(case(format!("vpslldq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], imm), |co| co.vpslldq_imm(ymm_n(a), ymm_n(b), imm)));
            }
        }
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpsllw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsllw(xmm_n(a), xmm_n(b), xmm_n(c))));
        cases.push(case(format!("vpsllw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsllw(ymm_n(a), ymm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        cases.push(case(format!("vpsllw xmm1, xmm2, xmmword ptr {}", mem_s), |co| co.vpsllw_m(xmm_n(1), xmm_n(2), *mem)));
        cases.push(case(format!("vpsllw ymm8, ymm9, xmmword ptr {}", mem_s), |co| co.vpsllw_m(ymm_n(8), ymm_n(9), *mem)));
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpslld {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpslld(xmm_n(a), xmm_n(b), xmm_n(c))));
        cases.push(case(format!("vpslld {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpslld(ymm_n(a), ymm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        cases.push(case(format!("vpslld xmm1, xmm2, xmmword ptr {}", mem_s), |co| co.vpslld_m(xmm_n(1), xmm_n(2), *mem)));
        cases.push(case(format!("vpslld ymm8, ymm9, xmmword ptr {}", mem_s), |co| co.vpslld_m(ymm_n(8), ymm_n(9), *mem)));
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpsllq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsllq(xmm_n(a), xmm_n(b), xmm_n(c))));
        cases.push(case(format!("vpsllq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsllq(ymm_n(a), ymm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        cases.push(case(format!("vpsllq xmm1, xmm2, xmmword ptr {}", mem_s), |co| co.vpsllq_m(xmm_n(1), xmm_n(2), *mem)));
        cases.push(case(format!("vpsllq ymm8, ymm9, xmmword ptr {}", mem_s), |co| co.vpsllq_m(ymm_n(8), ymm_n(9), *mem)));
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpsrlw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsrlw(xmm_n(a), xmm_n(b), xmm_n(c))));
        cases.push(case(format!("vpsrlw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsrlw(ymm_n(a), ymm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        cases.push(case(format!("vpsrlw xmm1, xmm2, xmmword ptr {}", mem_s), |co| co.vpsrlw_m(xmm_n(1), xmm_n(2), *mem)));
        cases.push(case(format!("vpsrlw ymm8, ymm9, xmmword ptr {}", mem_s), |co| co.vpsrlw_m(ymm_n(8), ymm_n(9), *mem)));
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpsrld {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsrld(xmm_n(a), xmm_n(b), xmm_n(c))));
        cases.push(case(format!("vpsrld {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsrld(ymm_n(a), ymm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        cases.push(case(format!("vpsrld xmm1, xmm2, xmmword ptr {}", mem_s), |co| co.vpsrld_m(xmm_n(1), xmm_n(2), *mem)));
        cases.push(case(format!("vpsrld ymm8, ymm9, xmmword ptr {}", mem_s), |co| co.vpsrld_m(ymm_n(8), ymm_n(9), *mem)));
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpsrlq {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsrlq(xmm_n(a), xmm_n(b), xmm_n(c))));
        cases.push(case(format!("vpsrlq {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsrlq(ymm_n(a), ymm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        cases.push(case(format!("vpsrlq xmm1, xmm2, xmmword ptr {}", mem_s), |co| co.vpsrlq_m(xmm_n(1), xmm_n(2), *mem)));
        cases.push(case(format!("vpsrlq ymm8, ymm9, xmmword ptr {}", mem_s), |co| co.vpsrlq_m(ymm_n(8), ymm_n(9), *mem)));
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpsraw {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsraw(xmm_n(a), xmm_n(b), xmm_n(c))));
        cases.push(case(format!("vpsraw {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsraw(ymm_n(a), ymm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        cases.push(case(format!("vpsraw xmm1, xmm2, xmmword ptr {}", mem_s), |co| co.vpsraw_m(xmm_n(1), xmm_n(2), *mem)));
        cases.push(case(format!("vpsraw ymm8, ymm9, xmmword ptr {}", mem_s), |co| co.vpsraw_m(ymm_n(8), ymm_n(9), *mem)));
    }

    for &(a, b, c) in &TRIPLES {
        cases.push(case(format!("vpsrad {}, {}, {}", XMM_NAMES[a as usize], XMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsrad(xmm_n(a), xmm_n(b), xmm_n(c))));
        cases.push(case(format!("vpsrad {}, {}, {}", YMM_NAMES[a as usize], YMM_NAMES[b as usize], XMM_NAMES[c as usize]), |co| co.vpsrad(ymm_n(a), ymm_n(b), xmm_n(c))));
    }
    for (mem_s, mem) in &mems {
        cases.push(case(format!("vpsrad xmm1, xmm2, xmmword ptr {}", mem_s), |co| co.vpsrad_m(xmm_n(1), xmm_n(2), *mem)));
        cases.push(case(format!("vpsrad ymm8, ymm9, xmmword ptr {}", mem_s), |co| co.vpsrad_m(ymm_n(8), ymm_n(9), *mem)));
    }

    verify(&cases);
}
