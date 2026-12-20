#!/usr/bin/env python3
import sys, os, struct
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import q
ROOT=os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT=os.path.join(ROOT,'tests','vectors','f16')
os.makedirs(OUT,exist_ok=True)

INDEX=[]
def write_u16(name, insn, fpcr=0, b=0, c=0, mode='u16', key=None):
    INDEX.append((name, key or name, fpcr, b, c, mode))
    w=q.assemble([insn])[0]
    cases=[(w,fpcr,0,0,v,b,c) for v in range(65536)]
    outs=q.run(cases)
    assert len(outs)==65536, (name,len(outs))
    path=os.path.join(OUT,name+'.bin')
    with open(path,'wb') as f:
        if mode=='u16':
            for o in outs:
                r0,d0,fpsr,nzcv=o
                res=d0 & 0xffff
                nz=(nzcv>>28)&0xf
                f.write(struct.pack('<HBB', res, fpsr & 0xff, nz))
        else:
            # 12-byte wide: u64 result, u32 flags
            for o in outs:
                r0,d0,fpsr,nzcv=o
                if mode=='f32': res=d0 & 0xffffffff
                elif mode=='f64': res=d0
                elif mode=='i32': res=r0 & 0xffffffff
                elif mode=='i64': res=r0
                f.write(struct.pack('<QI', res & ((1<<64)-1), fpsr & 0xffffffff))
    print('wrote',name, file=sys.stderr)

# unary u16-output
for name,insn in [
    ('fsqrt_f16','fsqrt h0,h0'),
    ('frintn_f16','frintn h0,h0'),('frintp_f16','frintp h0,h0'),('frintm_f16','frintm h0,h0'),
    ('frintz_f16','frintz h0,h0'),('frinta_f16','frinta h0,h0'),
    ('frintx_f16','frintx h0,h0'),('frinti_f16','frinti h0,h0'),
    ('frecpe_f16','frecpe h0,h0'),('frsqrte_f16','frsqrte h0,h0'),
    ('fcmp_zero_f16','fcmp h0,#0.0'),('fcmpe_zero_f16','fcmpe h0,#0.0'),
]:
    write_u16(name, insn, mode='u16', key=name)
# binary sweeps with b=1.0 (0x3c00), c=2.0 (0x4000) for fma
b=0x3c00; c=0x4000
for name,insn in [
    ('fadd_f16_b1','fadd h0,h0,h1'),
    ('fsub_f16_b1','fsub h0,h0,h1'),
    ('fmul_f16_b1','fmul h0,h0,h1'),
    ('fdiv_f16_b1','fdiv h0,h0,h1'),
    ('fmax_f16_b1','fmax h0,h0,h1'),
    ('fmin_f16_b1','fmin h0,h0,h1'),
    ('fmaxnm_f16_b1','fmaxnm h0,h0,h1'),
    ('fminnm_f16_b1','fminnm h0,h0,h1'),
    ('fcmp_f16_b1','fcmp h0,h1'),
    ('fcmpe_f16_b1','fcmpe h0,h1'),
    ('frecps_f16_b1','frecps h0,h0,h1'),
    ('frsqrts_f16_b1','frsqrts h0,h0,h1'),
]:
    write_u16(name, insn, b=b, mode='u16', key=name.rsplit('_b1',1)[0])
for name,insn in [
    ('fmadd_f16_b1','fmadd h0,h0,h1,h2'),
    ('fmsub_f16_b1','fmsub h0,h0,h1,h2'),
    ('fnmadd_f16_b1','fnmadd h0,h0,h1,h2'),
    ('fnmsub_f16_b1','fnmsub h0,h0,h1,h2'),
]:
    write_u16(name, insn, b=b, c=c, mode='u16', key=name.rsplit('_b1',1)[0])
# FZ16 exhaustive for representative ops
write_u16('fadd_f16_fz16','fadd h0,h0,h1', fpcr=1<<19, b=b, mode='u16', key='fadd_f16')
write_u16('fmul_f16_fz16','fmul h0,h0,h1', fpcr=1<<19, b=b, mode='u16', key='fmul_f16')
write_u16('fsqrt_f16_fz16','fsqrt h0,h0', fpcr=1<<19, mode='u16', key='fsqrt_f16')
# DN=1 exhaustive for fadd with NaN? b=1; all a including NaNs covers DN for a NaN; add b=NaN sweep maybe
write_u16('fadd_f16_bnan','fadd h0,h0,h1', fpcr=1<<25, b=0x7e01, mode='u16', key='fadd_f16')
write_u16('fmaxnm_f16_bnan','fmaxnm h0,h0,h1', b=0x7e01, mode='u16', key='fmaxnm_f16')
write_u16('fmax_f16_bnan','fmax h0,h0,h1', b=0x7e01, mode='u16', key='fmax_f16')
# wide conversions
for name,insn,mode in [
    ('fcvt_f16_to_f32','fcvt s0,h0','f32'),
    ('fcvt_f16_to_f64','fcvt d0,h0','f64'),
    ('fcvtns_f16_i32','fcvtns w0,h0','i32'),
    ('fcvtps_f16_i32','fcvtps w0,h0','i32'),
    ('fcvtms_f16_i32','fcvtms w0,h0','i32'),
    ('fcvtzs_f16_i32','fcvtzs w0,h0','i32'),
    ('fcvtas_f16_i32','fcvtas w0,h0','i32'),
    ('fcvtnu_f16_u32','fcvtnu w0,h0','i32'),
    ('fcvtpu_f16_u32','fcvtpu w0,h0','i32'),
    ('fcvtmu_f16_u32','fcvtmu w0,h0','i32'),
    ('fcvtzu_f16_u32','fcvtzu w0,h0','i32'),
    ('fcvtau_f16_u32','fcvtau w0,h0','i32'),
]:
    write_u16(name, insn, mode=mode, key=name)
# f16->int64 selected
for name,insn,mode in [
    ('fcvtzs_f16_i64','fcvtzs x0,h0','i64'),
    ('fcvtzu_f16_u64','fcvtzu x0,h0','i64'),
    ('fcvtns_f16_i64','fcvtns x0,h0','i64'),
    ('fcvtas_f16_i64','fcvtas x0,h0','i64'),
]:
    write_u16(name, insn, mode=mode, key=name)
open(os.path.join(OUT,'index.txt'),'w').write('\n'.join('%s %s %x %x %x %s'%e for e in INDEX)+'\n')
print('done')
