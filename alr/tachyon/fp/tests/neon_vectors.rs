// NEON vector-file differential test (generated against the qemu oracle).
use tachyon_fp::*;

fn get_lanes(v: &[u8; 16], i: usize, sz: usize) -> u64 {
    let mut x = 0u64;
    for k in 0..sz {
        x |= (v[i * sz + k] as u64) << (8 * k);
    }
    x
}
fn put_lanes(v: &mut [u8; 16], i: usize, sz: usize, x: u64) {
    for k in 0..sz {
        v[i * sz + k] = (x >> (8 * k)) as u8;
    }
}

macro_rules! sat_vec {
    ($name:literal, $vs:expr, $sz:expr, $lane:expr) => {{
        let mut out = [0u8; 16];
        let mut fl = 0u32;
        let n = 16 / $sz;
        for i in 0..n {
            let a = get_lanes(&$vs[1], i, $sz);
            let b = get_lanes(&$vs[2], i, $sz);
            let r = $lane(a, b);
            put_lanes(&mut out, i, $sz, r.value as u64);
            fl |= r.flags;
        }
        (out, fl)
    }};
}

fn eval(op: &str, vs: &[[u8; 16]; 6]) -> ([u8; 16], u32) {
    match op {
        // 8-bit lanes
        "sqadd_16b" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..16 { let r=sqadd_s8(vs[1][i] as i8, vs[2][i] as i8); out[i]=r.value as u8; fl|=r.flags; } (out,fl) }
        "uqadd_16b" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..16 { let r=uqadd_u8(vs[1][i], vs[2][i]); out[i]=r.value; fl|=r.flags; } (out,fl) }
        "sqsub_16b" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..16 { let r=sqsub_s8(vs[1][i] as i8, vs[2][i] as i8); out[i]=r.value as u8; fl|=r.flags; } (out,fl) }
        "uqsub_16b" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..16 { let r=uqsub_u8(vs[1][i], vs[2][i]); out[i]=r.value; fl|=r.flags; } (out,fl) }
        "sqneg_16b" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..16 { let r=sqneg_s8(vs[1][i] as i8); out[i]=r.value as u8; fl|=r.flags; } (out,fl) }
        "sqabs_16b" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..16 { let r=sqabs_s8(vs[1][i] as i8); out[i]=r.value as u8; fl|=r.flags; } (out,fl) }
        // 16-bit lanes
        "sqadd_8h" => sat_vec!("", vs, 2, |a:u64,b:u64| sqadd_s16(a as i16, b as i16)),
        "uqadd_8h" => sat_vec!("", vs, 2, |a:u64,b:u64| { let r=uqadd_u16(a as u16,b as u16); FpResult::new(r.value as i16, r.flags) }),
        "sqsub_8h" => sat_vec!("", vs, 2, |a:u64,b:u64| sqsub_s16(a as i16, b as i16)),
        "uqsub_8h" => sat_vec!("", vs, 2, |a:u64,b:u64| { let r=uqsub_u16(a as u16,b as u16); FpResult::new(r.value as i16, r.flags) }),
        "sqneg_8h" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..8 { let r=sqneg_s16(get_lanes(&vs[1],i,2) as i16); put_lanes(&mut out,i,2,r.value as u16 as u64); fl|=r.flags; } (out,fl) }
        "sqabs_8h" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..8 { let r=sqabs_s16(get_lanes(&vs[1],i,2) as i16); put_lanes(&mut out,i,2,r.value as u16 as u64); fl|=r.flags; } (out,fl) }
        // 32-bit lanes
        "sqadd_4s" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..4 { let r=sqadd_s32(get_lanes(&vs[1],i,4) as i32, get_lanes(&vs[2],i,4) as i32); put_lanes(&mut out,i,4,r.value as u32 as u64); fl|=r.flags; } (out,fl) }
        "uqadd_4s" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..4 { let r=uqadd_u32(get_lanes(&vs[1],i,4) as u32, get_lanes(&vs[2],i,4) as u32); put_lanes(&mut out,i,4,r.value as u64); fl|=r.flags; } (out,fl) }
        "sqsub_4s" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..4 { let r=sqsub_s32(get_lanes(&vs[1],i,4) as i32, get_lanes(&vs[2],i,4) as i32); put_lanes(&mut out,i,4,r.value as u32 as u64); fl|=r.flags; } (out,fl) }
        "uqsub_4s" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..4 { let r=uqsub_u32(get_lanes(&vs[1],i,4) as u32, get_lanes(&vs[2],i,4) as u32); put_lanes(&mut out,i,4,r.value as u64); fl|=r.flags; } (out,fl) }
        "sqneg_4s" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..4 { let r=sqneg_s32(get_lanes(&vs[1],i,4) as i32); put_lanes(&mut out,i,4,r.value as u32 as u64); fl|=r.flags; } (out,fl) }
        "sqabs_4s" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..4 { let r=sqabs_s32(get_lanes(&vs[1],i,4) as i32); put_lanes(&mut out,i,4,r.value as u32 as u64); fl|=r.flags; } (out,fl) }
        // 64-bit lanes
        "sqadd_2d" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..2 { let r=sqadd_s64(get_lanes(&vs[1],i,8) as i64, get_lanes(&vs[2],i,8) as i64); put_lanes(&mut out,i,8,r.value as u64); fl|=r.flags; } (out,fl) }
        "uqadd_2d" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..2 { let r=uqadd_u64(get_lanes(&vs[1],i,8), get_lanes(&vs[2],i,8)); put_lanes(&mut out,i,8,r.value); fl|=r.flags; } (out,fl) }
        "sqsub_2d" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..2 { let r=sqsub_s64(get_lanes(&vs[1],i,8) as i64, get_lanes(&vs[2],i,8) as i64); put_lanes(&mut out,i,8,r.value as u64); fl|=r.flags; } (out,fl) }
        "uqsub_2d" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..2 { let r=uqsub_u64(get_lanes(&vs[1],i,8), get_lanes(&vs[2],i,8)); put_lanes(&mut out,i,8,r.value); fl|=r.flags; } (out,fl) }
        "sqneg_2d" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..2 { let r=sqneg_s64(get_lanes(&vs[1],i,8) as i64); put_lanes(&mut out,i,8,r.value as u64); fl|=r.flags; } (out,fl) }
        "sqabs_2d" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..2 { let r=sqabs_s64(get_lanes(&vs[1],i,8) as i64); put_lanes(&mut out,i,8,r.value as u64); fl|=r.flags; } (out,fl) }
        // narrowing
        "sqxtn_8b_h" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..8 { let r=sqxtn_s16_to_s8(get_lanes(&vs[1],i,2) as i16); out[i]=r.value as u8; fl|=r.flags; } (out,fl) }
        "uqxtn_8b_h" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..8 { let r=uqxtn_u16_to_u8(get_lanes(&vs[1],i,2) as u16); out[i]=r.value; fl|=r.flags; } (out,fl) }
        "sqxtun_8b_h" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..8 { let r=sqxtun_s16_to_u8(get_lanes(&vs[1],i,2) as i16); out[i]=r.value; fl|=r.flags; } (out,fl) }
        "sqxtn_4h_s" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..4 { let r=sqxtn_s32_to_s16(get_lanes(&vs[1],i,4) as i32); put_lanes(&mut out,i,2,r.value as u16 as u64); fl|=r.flags; } (out,fl) }
        "uqxtn_4h_s" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..4 { let r=uqxtn_u32_to_u16(get_lanes(&vs[1],i,4) as u32); put_lanes(&mut out,i,2,r.value as u64); fl|=r.flags; } (out,fl) }
        "sqxtun_4h_s" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..4 { let r=sqxtun_s32_to_u16(get_lanes(&vs[1],i,4) as i32); put_lanes(&mut out,i,2,r.value as u64); fl|=r.flags; } (out,fl) }
        "sqxtn_2s_d" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..2 { let r=sqxtn_s64_to_s32(get_lanes(&vs[1],i,8) as i64); put_lanes(&mut out,i,4,r.value as u32 as u64); fl|=r.flags; } (out,fl) }
        "uqxtn_2s_d" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..2 { let r=uqxtn_u64_to_u32(get_lanes(&vs[1],i,8)); put_lanes(&mut out,i,4,r.value as u64); fl|=r.flags; } (out,fl) }
        "sqxtun_2s_d" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..2 { let r=sqxtun_s64_to_u32(get_lanes(&vs[1],i,8) as i64); put_lanes(&mut out,i,4,r.value as u64); fl|=r.flags; } (out,fl) }
        // doubling multiply
        "sqdmulh_8h" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..8 { let r=sqdmulh_s16(get_lanes(&vs[1],i,2) as i16, get_lanes(&vs[2],i,2) as i16); put_lanes(&mut out,i,2,r.value as u16 as u64); fl|=r.flags; } (out,fl) }
        "sqrdmulh_8h" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..8 { let r=sqrdmulh_s16(get_lanes(&vs[1],i,2) as i16, get_lanes(&vs[2],i,2) as i16); put_lanes(&mut out,i,2,r.value as u16 as u64); fl|=r.flags; } (out,fl) }
        "sqdmulh_4s" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..4 { let r=sqdmulh_s32(get_lanes(&vs[1],i,4) as i32, get_lanes(&vs[2],i,4) as i32); put_lanes(&mut out,i,4,r.value as u32 as u64); fl|=r.flags; } (out,fl) }
        "sqrdmulh_4s" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..4 { let r=sqrdmulh_s32(get_lanes(&vs[1],i,4) as i32, get_lanes(&vs[2],i,4) as i32); put_lanes(&mut out,i,4,r.value as u32 as u64); fl|=r.flags; } (out,fl) }
        "sqrdmlah_8h" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..8 { let acc=get_lanes(&vs[0],i,2) as i16; let a=get_lanes(&vs[1],i,2) as i16; let b=get_lanes(&vs[2],i,2) as i16; let r=sqrdmlah_s16(acc,a,b); put_lanes(&mut out,i,2,r.value as u16 as u64); fl|=r.flags; } (out,fl) }
        "sqrdmlsh_8h" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..8 { let acc=get_lanes(&vs[0],i,2) as i16; let a=get_lanes(&vs[1],i,2) as i16; let b=get_lanes(&vs[2],i,2) as i16; let r=sqrdmlsh_s16(acc,a,b); put_lanes(&mut out,i,2,r.value as u16 as u64); fl|=r.flags; } (out,fl) }
        "sqrdmlah_4s" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..4 { let acc=get_lanes(&vs[0],i,4) as i32; let a=get_lanes(&vs[1],i,4) as i32; let b=get_lanes(&vs[2],i,4) as i32; let r=sqrdmlah_s32(acc,a,b); put_lanes(&mut out,i,4,r.value as u32 as u64); fl|=r.flags; } (out,fl) }
        "sqrdmlsh_4s" => { let mut out=[0u8;16]; let mut fl=0; for i in 0..4 { let acc=get_lanes(&vs[0],i,4) as i32; let a=get_lanes(&vs[1],i,4) as i32; let b=get_lanes(&vs[2],i,4) as i32; let r=sqrdmlsh_s32(acc,a,b); put_lanes(&mut out,i,4,r.value as u32 as u64); fl|=r.flags; } (out,fl) }
        // TBL / TBX
        "tbl_1" => do_tbl(vs, 1, false),
        "tbl_2" => do_tbl(vs, 2, false),
        "tbl_3" => do_tbl(vs, 3, false),
        "tbl_4" => do_tbl(vs, 4, false),
        "tbx_1" => do_tbl(vs, 1, true),
        "tbx_2" => do_tbl(vs, 2, true),
        "tbx_3" => do_tbl(vs, 3, true),
        "tbx_4" => do_tbl(vs, 4, true),
        // polynomial multiply
        "pmul_16b" => { let mut out=[0u8;16]; for i in 0..16 { out[i]=pmul_u8(vs[1][i], vs[2][i]); } (out,0) }
        "pmull_8h" => { let mut out=[0u8;16]; for i in 0..8 { let r=pmull_u8(vs[1][i], vs[2][i]); out[2*i..2*i+2].copy_from_slice(&r.to_le_bytes()); } (out,0) }
        "pmull2_8h" => { let mut out=[0u8;16]; for i in 0..8 { let r=pmull_u8(vs[1][8+i], vs[2][8+i]); out[2*i..2*i+2].copy_from_slice(&r.to_le_bytes()); } (out,0) }
        "pmull_1q" => { let a=get_lanes(&vs[1],0,8); let b=get_lanes(&vs[2],0,8); let r=pmull_u64(a,b); (r.to_le_bytes(),0) }
        "pmull2_1q" => { let a=get_lanes(&vs[1],1,8); let b=get_lanes(&vs[2],1,8); let r=pmull_u64(a,b); (r.to_le_bytes(),0) }
        _ => panic!("unknown neon op {}", op),
    }
}

fn do_tbl(vs: &[[u8; 16]; 6], nreg: usize, is_tbx: bool) -> ([u8; 16], u32) {
    let mut table = [0u8; 64];
    for i in 0..nreg {
        table[i*16..(i+1)*16].copy_from_slice(&vs[1+i]);
    }
    let mut out = if is_tbx { vs[0] } else { [0u8; 16] };
    if is_tbx {
        tbx(&table[..nreg*16], &vs[5], &mut out);
    } else {
        tbl(&table[..nreg*16], &vs[5], &mut out);
    }
    (out, 0)
}

#[test]
fn neon_oracle_vectors() {
    let text = include_str!("vectors/neon.vec");
    let mut total = 0;
    let mut bad = 0;
    for (line_no, line) in text.lines().enumerate() {
        if line.trim().is_empty() { continue; }
        let f: Vec<&str> = line.split_whitespace().collect();
        assert!(f.len() == 9, "bad neon line {}: len {}", line_no+1, f.len());
        let op = f[0];
        let mut vs = [[0u8; 16]; 6];
        for k in 0..6 {
            let bytes = hex16(f[1+k]);
            vs[k] = bytes;
        }
        let want_out = hex16(f[7]);
        let want_flags = u32::from_str_radix(f[8], 16).unwrap();
        let (out, flags) = eval(op, &vs);
        total += 1;
        if out != want_out || flags != want_flags {
            bad += 1;
            if bad <= 40 {
                eprintln!("NEON MISMATCH {} line {}: got out={} fl={:x} want out={} fl={:x}",
                    op, line_no+1, hexs(&out), flags, hexs(&want_out), want_flags);
                eprintln!("  inputs: {} {} {} {} {} {}", hexs(&vs[0]), hexs(&vs[1]), hexs(&vs[2]), hexs(&vs[3]), hexs(&vs[4]), hexs(&vs[5]));
            }
        }
    }
    eprintln!("neon vectors: {} checked, {} mismatches", total, bad);
    assert_eq!(bad, 0);
}

fn hex16(s: &str) -> [u8; 16] {
    let mut out = [0u8; 16];
    for i in 0..16 {
        out[i] = u8::from_str_radix(&s[2*i..2*i+2], 16).unwrap();
    }
    out
}
fn hexs(b: &[u8; 16]) -> String {
    let mut s = String::new();
    for x in b { s.push_str(&format!("{:02x}", x)); }
    s
}
