#!/usr/bin/env python3
import sys, os, struct, random
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import q
ROOT=os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
random.seed(0x7ac4)

FPCRS=[0, 1<<22, 2<<22, 3<<22, 1<<25, 1<<24, (1<<25)|(1<<24), 1<<19, (1<<19)|(1<<24), (2<<22)|(1<<24), (1<<25)|(2<<22)]
def f32(x): return struct.unpack('<I',struct.pack('<f',x))[0]
def f64(x): return struct.unpack('<Q',struct.pack('<d',x))[0]

def gen_vals(nbits, count, specials):
    out=list(specials)
    while len(out)<count:
        r=random.random()
        if nbits==16:
            out.append(random.getrandbits(16))
        elif nbits==32:
            # mix random bit patterns and random floats
            if r<0.5: out.append(random.getrandbits(32))
            else:
                e=random.randint(-150,150); m=random.random()*2-1
                try: out.append(f32(m*(2.0**e)))
                except OverflowError: out.append(random.getrandbits(32))
        else:
            if r<0.5: out.append(random.getrandbits(64))
            else:
                e=random.randint(-1080,1080); m=random.random()*2-1
                try: out.append(f64(m*(2.0**e)))
                except OverflowError: out.append(random.getrandbits(64))
    return out

# special values per width
def specials16():
    vals=[0,0x8000,1,0x8001,0x03ff,0x83ff,0x0400,0x8400,0x3c00,0xbc00,0x4000,0xc000,
          0x3c01,0x3bff,0x7bff,0xfbff,0x7c00,0xfc00,0x7e00,0xfe00,0x7e01,0xfe02,0x7c01,0xfc02,0x7fff,0xffff,
          0x3555,0x0200]
    return vals
def specials32():
    return [0,0x80000000,1,0x80000001,0x007fffff,0x807fffff,0x00800000,0x80800000,
            0x3f800000,0xbf800000,0x40000000,0xc0000000,0x3f800001,0x3f7fffff,
            0x7f7fffff,0xff7fffff,0x7f800000,0xff800000,0x7fc00000,0xffc00000,
            0x7fc00001,0xffc00002,0x7f800011,0xff800022,0x7fffffff,0xffffffff,
            0x33800000,0x00400000,0x36a00000,0x4f000000,0xcf000000,0x5f000000,0xdf000000]
def specials64():
    return [0,0x8000000000000000,1,0x8000000000000001,0x000fffffffffffff,0x800fffffffffffff,
            0x0010000000000000,0x8010000000000000,
            0x3ff0000000000000,0xbff0000000000000,0x4000000000000000,0xc000000000000000,
            0x3ff0000000000001,0x3fefffffffffffff,
            0x7fefffffffffffff,0xffefffffffffffff,0x7ff0000000000000,0xfff0000000000000,
            0x7ff8000000000000,0xfff8000000000000,0x7ff8000000000001,0xfff8000000000002,
            0x7ff0000000000011,0xfff0000000000022,0x7fffffffffffffff,0xffffffffffffffff,
            0x3810000000000000,0x36a0000000000000,0x43e0000000000000,0xc3e0000000000000,
            0x5f80000000000000,0xdf80000000000000]

def emit(lines, rs, cases):
    # cases: list of (word,fpcr,fpsr,nzcv,a,b,c) -> response
    outs=q.run(cases)
    for case,o in zip(cases,outs):
        w,fpcr,fpsr,nzcv,a,b,c=case
        r0,d0,fpsr_o,nzcv_o=o
        lines.append((w,fpcr,a,b,c,r0,d0,fpsr_o,nzcv_o))

def main():
    records=[]  # (op, a, b, c, fpcr, res64, flags, nzcv_nibble)
    def run_op(opname, insns, width, binary=True, ternary=False, count=600, special_vals=None, use_r0=False):
        # insns: dict bitwidth -> instruction
        lines=[]
        vals=gen_vals(width, count, special_vals)
        if width==16: # for binary we can't pair all: pair sequential + random
            pass
        cases=[]; meta=[]
        N=count
        for i in range(N):
            wbits=width
            insn=insns if isinstance(insns,str) else random.choice(insns)
            word=q.assemble([insn])[0]
            a=vals[i]
            b=vals[(i*7+13)%len(vals)] if binary or ternary else 0
            c=vals[(i*13+5)%len(vals)] if ternary else 0
            if not binary and not ternary:
                b=0; c=0
            fpcr=random.choice(FPCRS)
            cases.append((word,fpcr,0,0,a,b,c))
            meta.append((insn,a,b,c,fpcr))
        outs=q.run(cases)
        for (insn,a,b,c,fpcr),o in zip(meta,outs):
            r0,d0,fpsr,nzcv=o
            res = r0 if use_r0 else (d0 if width==64 else (d0 & 0xffff))
            if opname.endswith('_f32'): res = d0 & 0xffffffff
            if opname.endswith('_f16'): res = d0 & 0xffff
            if opname.endswith('_f64'): res = d0
            nz = (nzcv >> 28) & 0xf
            records.append((opname, a, b, c, fpcr, res, fpsr, nz))
            if len(records) % 5000 == 0:
                print('...',len(records), file=sys.stderr)

    for suff,w,spec in [('f16',16,specials16()),('f32',32,specials32()),('f64',64,specials64())]:
        # arithmetic binary
        for op,ins in [('fadd','fadd'),('fsub','fsub'),('fmul','fmul'),('fdiv','fdiv'),
                       ('fmax','fmax'),('fmin','fmin'),('fmaxnm','fmaxnm'),('fminnm','fminnm')]:
            insn = f'{ins} h0,h0,h1' if w==16 else (f'{ins} s0,s0,s1' if w==32 else f'{ins} d0,d0,d1')
            run_op(f'{op}_{suff}', insn, w, binary=True, count=900 if w==16 else 700, special_vals=spec)
        # sqrt unary
        insn = 'fsqrt h0,h0' if w==16 else ('fsqrt s0,s0' if w==32 else 'fsqrt d0,d0')
        run_op(f'fsqrt_{suff}', insn, w, binary=False, count=900 if w==16 else 500, special_vals=spec)
        # fma variants ternary
        for op in ['fmadd','fmsub','fnmadd','fnmsub']:
            insn = f'{op} h0,h0,h1,h2' if w==16 else (f'{op} s0,s0,s1,s2' if w==32 else f'{op} d0,d0,d1,d2')
            run_op(f'{op}_{suff}', insn, w, ternary=True, count=800 if w==16 else 600, special_vals=spec)
        # compare
        for op,ins in [('fcmp','fcmp'),('fcmpe','fcmpe')]:
            insn=f'{ins} h0,h1' if w==16 else (f'{ins} s0,s1' if w==32 else f'{ins} d0,d1')
            run_op(f'{op}_{suff}', insn, w, binary=True, count=500, special_vals=spec)
            insn0=f'{ins} h0,#0.0' if w==16 else (f'{ins} s0,#0.0' if w==32 else f'{ins} d0,#0.0')
            run_op(f'{op}_zero_{suff}', insn0, w, binary=False, count=400, special_vals=spec)
        # frint modes
        for op,ins in [('frintn','frintn'),('frintp','frintp'),('frintm','frintm'),('frintz','frintz'),('frinta','frinta'),('frintx','frintx'),('frinti','frinti')]:
            insn=f'{ins} h0,h0' if w==16 else (f'{ins} s0,s0' if w==32 else f'{ins} d0,d0')
            run_op(f'{op}_{suff}', insn, w, binary=False, count=400, special_vals=spec)
        # frecpe/frsqrte
        for op,ins in [('frecpe','frecpe'),('frsqrte','frsqrte')]:
            insn=f'{ins} h0,h0' if w==16 else (f'{ins} s0,s0' if w==32 else f'{ins} d0,d0')
            run_op(f'{op}_{suff}', insn, w, binary=False, count=500, special_vals=spec)
        # frecps/frsqrts
        for op,ins in [('frecps','frecps'),('frsqrts','frsqrts')]:
            insn=f'{ins} h0,h0,h1' if w==16 else (f'{ins} s0,s0,s1' if w==32 else f'{ins} d0,d0,d1')
            run_op(f'{op}_{suff}', insn, w, binary=True, count=500, special_vals=spec)
    # float<->float conversions
    convpairs=[('f16','f32','fcvt s0,h0',16,32),('f32','f16','fcvt h0,s0',32,16),
               ('f32','f64','fcvt d0,s0',32,64),('f64','f32','fcvt s0,d0',64,32),
               ('f16','f64','fcvt d0,h0',16,64),('f64','f16','fcvt h0,d0',64,16)]
    for src,dst,insn,wsrc,wdst in convpairs:
        spec=specials16() if wsrc==16 else (specials32() if wsrc==32 else specials64())
        vals=gen_vals(wsrc, 600 if wsrc!=64 else 500, spec)
        cases=[];meta=[]
        for v in vals:
            fpcr=random.choice(FPCRS)
            word=q.assemble([insn])[0]
            cases.append((word,fpcr,0,0,v,0,0)); meta.append((v,fpcr))
        outs=q.run(cases)
        for (v,fpcr),o in zip(meta,outs):
            r0,d0,fpsr,nzcv=o
            res = d0 if wdst==64 else (d0 & 0xffff if wdst==16 else d0 & 0xffffffff)
            records.append((f'cvt_{src}_to_{dst}', v, 0,0, fpcr, res, fpsr, 0))
    # float->int
    for src,w,spec in [('f16',16,specials16()),('f32',32,specials32()),('f64',64,specials64())]:
        fpref='H' if w==16 else ('S' if w==32 else 'D')
        # instruction mnemonics; destination w0 for 32-bit, x0 for 64-bit
        modes=[('ns',0),('nu',0),('ps',1),('pu',1),('ms',2),('mu',2),('zs',3),('zu',3),('as',4),('au',4)]
        for su,rm in modes:
            base='fcvt'+su
            # source reg h/s/d, dest w or x
            for dbits,dreg in [(32,'w0'),(64,'x0')]:
                sreg='h0' if w==16 else ('s0' if w==32 else 'd0')
                insn=f'{base} {dreg},{sreg}'
                try: word=q.assemble([insn])[0]
                except Exception as e:
                    print('assemble fail',insn, file=sys.stderr); continue
                vals=gen_vals(w, 500 if w!=64 else 400, spec)
                fpcrs=[random.choice(FPCRS) for _ in vals]
                cases=[(word,fpcrs[i],0,0,v,0,0) for i,v in enumerate(vals)]
                outs=q.run(cases)
                signed=su.endswith('s')
                opname=f'{base}_{src}'
                for i,(v,o) in enumerate(zip(vals,outs)):
                    r0,d0,fpsr,nzcv=o
                    if dbits==32:
                        res = (r0 & 0xffffffff)
                        if signed: res = res | 0xffffffff00000000 if res & 0x80000000 else res
                    else:
                        res = r0
                    records.append((f'{opname}_{dbits}_{"s" if signed else "u"}', v,0,0, fpcrs[i], res, fpsr, 0))
    # int->float
    for dst,w in [('f16',16),('f32',32),('f64',64)]:
        for signed,inmn in [(True,'scvtf'),(False,'ucvtf')]:
            for sbits,sreg in [(32,'w1'),(64,'x1')]:
                insn=f'{inmn} {("h0" if w==16 else ("s0" if w==32 else "d0"))},{sreg}'
                word=q.assemble([insn])[0]
                vals=[]
                if sbits==32:
                    vals=[0,1,2,-1 if False else 0xffffffff,0x7fffffff,0x80000000,0x80000001,0xfffffffe,0x00ffffff,0x01000001]
                    vals+= [random.getrandbits(32) for _ in range(300)]
                else:
                    vals=[0,1,2,0xffffffffffffffff,0x7fffffffffffffff,0x8000000000000000,0x8000000000000001,0x00ffffffffffffff,0x0100000000000001]
                    vals+= [random.getrandbits(64) for _ in range(300)]
                cases=[]; metas=[]
                for v in vals:
                    fpcr=random.choice(FPCRS)
                    cases.append((word,fpcr,0,0,v,0,0)); metas.append((v,fpcr))
                outs=q.run(cases)
                for (v,fpcr),o in zip(metas,outs):
                    r0,d0,fpsr,nzcv=o
                    res=d0 if w==64 else (d0&0xffff if w==16 else d0&0xffffffff)
                    records.append((f'{inmn}_{"i" if signed else "u"}{sbits}_to_{dst}', v,0,0,fpcr,res,fpsr,0))
    # write file
    path=os.path.join(ROOT,'tests','vectors','scalar.vec')
    with open(path,'w') as f:
        for op,a,b,c,fpcr,res,flags,nz in records:
            f.write('%s %x %x %x %x %x %x %x\n'%(op,a,b,c,fpcr,res,flags,nz))
    print('wrote',len(records),'records to',path)

if __name__=='__main__':
    main()
