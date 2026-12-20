#!/usr/bin/env python3
import sys, os, struct, random, math
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import q
ROOT=os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
random.seed(0x57e55)
FPCRS=[0, 1<<22, 2<<22, 3<<22, 1<<25, 1<<24, (1<<25)|(1<<24), 1<<19, (1<<19)|(1<<24), (2<<22)|(1<<24), (3<<22)|(1<<25)]
def f32(x): return struct.unpack('<I',struct.pack('<f',x))[0]
def f64(x): return struct.unpack('<Q',struct.pack('<d',x))[0]
def f16_bits_from_exp_sign(sign, exp, frac): return (sign<<15)|((exp&31)<<10)|(frac&0x3ff)

records=[]
def emit(op, insn, width, cases, kind='bits'):
    try: word=q.assemble([insn])[0]
    except Exception as e:
        print('ASM FAIL', insn, e, file=sys.stderr); return
    qcases=[(word,fpcr,0,0,a,b,c) for (a,b,c,fpcr) in cases]
    outs=q.run(qcases)
    for (a,b,c,fpcr),o in zip(cases,outs):
        r0,d0,fpsr,nzcv=o
        if kind=='bits':
            if width==16: res=d0&0xffff
            elif width==32: res=d0&0xffffffff
            else: res=d0
            nz=0
        elif kind=='cmp':
            res=0; nz=(nzcv>>28)&0xf
        elif kind=='x0':
            res=r0
            nz=0
        records.append((op,a,b,c,fpcr,res,fpsr,nz))

def rand_float_bits(width):
    if width==32:
        r=random.random()
        if r<0.55: return random.getrandbits(32)
        # random exponent with bias toward subnormal/normal boundaries
        sign=random.getrandbits(1)
        choice=random.random()
        if choice<0.15: e=random.choice([0,1,2,3,4,0xfd,0xfe,0xfc,0x7f,0x80,0x81])
        else: e=random.randint(1,254)
        frac=random.getrandbits(23)
        if random.random()<0.15: frac=random.choice([0,1,0x7fffff,0x7ffffe,0x400000,0x200000])
        return f32(0) | (sign<<31)|(e<<23)|frac
    elif width==64:
        r=random.random()
        if r<0.55: return random.getrandbits(64)
        sign=random.getrandbits(1)
        choice=random.random()
        if choice<0.15: e=random.choice([0,1,2,3,0x7fd,0x7fe,0x7fc,0x3ff,0x400,0x401,0x3fe])
        else: e=random.randint(1,2046)
        frac=random.getrandbits(52)
        if random.random()<0.15: frac=random.choice([0,1,(1<<52)-1,(1<<52)-2,1<<51,1<<50])
        return (sign<<63)|(e<<52)|frac
    else:
        return random.getrandbits(16)

def rand_pair(width, correlated=False):
    if not correlated:
        return rand_float_bits(width), rand_float_bits(width)
    # correlated exponents / near cancellation
    sign=random.getrandbits(1)
    if width==32:
        e=random.randint(100,150)
        a=(sign<<31)|(e<<23)|random.getrandbits(23)
        eb=min(254,max(0,e+random.randint(-3,3)))
        b=((random.getrandbits(1))<<31)|(eb<<23)|random.getrandbits(23)
        return a,b
    elif width==64:
        e=random.randint(1000,1050)
        a=(sign<<63)|(e<<52)|random.getrandbits(52)
        eb=min(2046,max(0,e+random.randint(-3,3)))
        b=((random.getrandbits(1))<<63)|(eb<<52)|random.getrandbits(52)
        return a,b
    else:
        return random.getrandbits(16), random.getrandbits(16)

# Arithmetic f32/f64
for suff,width in [('f32',32),('f64',64)]:
    for op,ins in [('fadd','fadd'),('fsub','fsub'),('fmul','fmul'),('fdiv','fdiv'),('fmax','fmax'),('fmin','fmin'),('fmaxnm','fmaxnm'),('fminnm','fminnm')]:
        cases=[]
        for i in range(1200):
            a,b=rand_pair(width, correlated=(i%3==0))
            cases.append((a,b,0,random.choice(FPCRS)))
        emit(f'{op}_{suff}', f'{ins} {"s0,s0,s1" if width==32 else "d0,d0,d1"}', width, cases)
    # sqrt
    cases=[]
    for i in range(800):
        a=rand_float_bits(width)
        if random.random()<0.4: a &= ~(1<<(width-1))  # positive
        cases.append((a,0,0,random.choice(FPCRS)))
    emit(f'fsqrt_{suff}', 'fsqrt s0,s0' if width==32 else 'fsqrt d0,d0', width, cases)
    # fma variants
    for op in ['fmadd','fmsub','fnmadd','fnmsub']:
        cases=[]
        for i in range(1200):
            a,b=rand_pair(width, correlated=True)
            # c near product or random
            if i%2==0:
                c=rand_float_bits(width)
            else:
                # make c exponent near a_exp+b_exp
                if width==32:
                    ea=(a>>23)&0xff; eb=(b>>23)&0xff
                    ec=max(0,min(254, ea+eb-127+random.randint(-2,2)))
                    c=(random.getrandbits(1)<<31)|(ec<<23)|random.getrandbits(23)
                else:
                    ea=(a>>52)&0x7ff; eb=(b>>52)&0x7ff
                    ec=max(0,min(2046, ea+eb-1023+random.randint(-2,2)))
                    c=(random.getrandbits(1)<<63)|(ec<<52)|random.getrandbits(52)
            cases.append((a,b,c,random.choice(FPCRS)))
        emit(f'{op}_{suff}', f'{op} {"s0,s0,s1,s2" if width==32 else "d0,d0,d1,d2"}', width, cases)
    # estimates
    for op,ins in [('frecpe','frecpe'),('frsqrte','frsqrte')]:
        cases=[]
        for i in range(800):
            a=rand_float_bits(width)
            # bias toward subnormal and max finite
            if i%4==0: a = (a & (1<<(width-1))) | random.randint(0, (1<<(23 if width==32 else 52))-1)
            cases.append((a,0,0,random.choice(FPCRS)))
        emit(f'{op}_{suff}', f'{op} {"s0,s0" if width==32 else "d0,d0"}', width, cases)
    for op,ins in [('frecps','frecps'),('frsqrts','frsqrts')]:
        cases=[]
        for i in range(800):
            a,b=rand_pair(width, correlated=(i%2==0))
            cases.append((a,b,0,random.choice(FPCRS)))
        # exact-zero / constants
        for a,b in [(f32(1.5),f32(2.0)) if width==32 else (f64(1.5),f64(2.0)), (0,1), (1,0), (0x7ff0000000000000 if width==64 else 0x7f800000, 0)]:
            cases.append((a,b,0,0))
        emit(f'{op}_{suff}', f'{op} {"s0,s0,s1" if width==32 else "d0,d0,d1"}', width, cases)
    # compare
    for op,ins in [('fcmp','fcmp'),('fcmpe','fcmpe')]:
        cases=[]
        for i in range(800):
            a,b=rand_pair(width, correlated=(i%2==0))
            cases.append((a,b,0,random.choice(FPCRS)))
        emit(f'{op}_{suff}', f'{ins} {"s0,s1" if width==32 else "d0,d1"}', width, cases, kind='cmp')
        cases=[]
        for i in range(400):
            a=rand_float_bits(width); cases.append((a,0,0,random.choice(FPCRS)))
        emit(f'{op}_zero_{suff}', f'{ins} {"s0,#0.0" if width==32 else "d0,#0.0"}', width, cases, kind='cmp')

# Conversions float<->float targeted
def conv_cases(src_width, n=2000):
    cases=[]
    for i in range(n):
        if src_width==64:
            # random + near f32 boundary exponents
            if i%3==0:
                e=random.choice([1023,1022,1021,1020,897,898,899,873,874,875,1150,1151,1149])
                sign=random.getrandbits(1)
                a=(sign<<63)|(e<<52)|random.getrandbits(52)
            else: a=rand_float_bits(64)
        elif src_width==32:
            if i%3==0:
                e=random.choice([0,1,2,127,128,129,140,141,142,143,144])
                a=(random.getrandbits(1)<<31)|(e<<23)|random.getrandbits(23)
            else: a=rand_float_bits(32)
        else:
            a=random.getrandbits(16)
        cases.append((a,0,0,random.choice(FPCRS)))
    return cases
for src,dst,insn,wsrc,wdst in [('f16','f32','fcvt s0,h0',16,32),('f32','f16','fcvt h0,s0',32,16),
                               ('f32','f64','fcvt d0,s0',32,64),('f64','f32','fcvt s0,d0',64,32),
                               ('f16','f64','fcvt d0,h0',16,64),('f64','f16','fcvt h0,d0',64,16)]:
    cases=conv_cases(wsrc)
    # store result kind width = wdst: emit with width=wdst, but input a width wsrc; emit masks based on width parameter; for wdst==64 result d0; wdst==32 low32; wdst==16 low16 works
    emit(f'cvt_{src}_to_{dst}', insn, wdst, cases)
# rename op? test dispatch expects cvt_src_to_dst names match existing.

# float -> int targeted: boundary + fractional ties across all modes
def int_target_vals(width):
    vals=[]
    # exact integers and midway fractions around powers and bounds
    def bits(x):
        if width==32: return f32(x)
        elif width==64: return f64(x)
        else: return 0
    ints=[0,1,-1,2,-2,3,-3,127,-128,255,-256,32767,-32768,65535,
          2147483647,-2147483648,2147483648,-2147483649,4294967295,4294967296,
          (1<<63)-1,-(1<<63),1<<63,1<<64,-1<<64]
    for iv in ints:
        try: vals.append(bits(float(iv)))
        except Exception: pass
    if width!=16:
        fracs=[0.5,-0.5,1.5,-1.5,2.5,-2.5,0.25,-0.25,0.75,-0.75,
               1e-30,-1e-30,1e30,-1e30,3.5,4.5,-3.5,-4.5]
        for fv in fracs:
            try: vals.append(bits(fv))
            except Exception: pass
    else:
        for v in [0x3c00,0xbc00,0x3c01,0xbc01,0x3e00,0xbe00,0x3800,0xb800,0x7bff,0xfbff,0x7c00,0xfc00,0x7e00,0x7c01]:
            vals.append(v)
    return vals
for src,w in [('f16',16),('f32',32),('f64',64)]:
    sreg='h0' if w==16 else ('s0' if w==32 else 'd0')
    for rm_letters,rmname in [('ns','RN'),('nu','RN'),('ps','RP'),('pu','RP'),('ms','RM'),('mu','RM'),('zs','RZ'),('zu','RZ'),('as','RA'),('au','RA')]:
        base='fcvt'+rm_letters
        for dbits,dreg in [(32,'w0'),(64,'x0')]:
            insn=f'{base} {dreg},{sreg}'
            vals=int_target_vals(w)
            # add random values
            vals += [rand_float_bits(w) for _ in range(300)]
            cases=[]
            for v in vals:
                cases.append((v,0,0,random.choice(FPCRS)))
            emit(f'{base}_{src}_{dbits}_{"s" if rm_letters.endswith("s") else "u"}', insn, w, cases, kind='x0')
# int -> float
for dst,w in [('f16',16),('f32',32),('f64',64)]:
    dreg='h0' if w==16 else ('s0' if w==32 else 'd0')
    for base in ['scvtf','ucvtf']:
        for sbits,sreg in [(32,'w1'),(64,'x1')]:
            insn=f'{base} {dreg},{sreg}'
            vals=[]
            if sbits==32:
                vals=[0,1,2,3,0xffffffff,0x7fffffff,0x80000000,0x80000001,
                      0x00ffffff,0x01000000,0x01000001,0x00fffffe,0x7fffff80,0x7fffff7f,
                      1<<23, (1<<23)+1, (1<<24)-1, 1<<24, (1<<24)+1]
                if base=='scvtf': vals += [(-x)&0xffffffff for x in [1,2,3,0x7fffffff,0x80000000,0x01000001]]
                vals += [random.getrandbits(32) for _ in range(200)]
            else:
                vals=[0,1,2,3,0xffffffffffffffff,0x7fffffffffffffff,0x8000000000000000,0x8000000000000001,
                      (1<<52)-1,1<<52,(1<<53)-1,1<<53,(1<<53)+1,0x00ffffffffffffff,0x0100000000000000,
                      0x001fffffffffffff,0x0020000000000000]
                if base=='scvtf': vals += [(-x)&0xffffffffffffffff for x in [1,2,3,0x7fffffffffffffff,0x8000000000000000,(1<<52)+1]]
                vals += [random.getrandbits(64) for _ in range(200)]
            cases=[]
            for v in vals:
                cases.append((v,0,0,random.choice(FPCRS)))
            emit(f'{base}_{"i" if base=="scvtf" else "u"}{sbits}_to_{dst}', insn, dst, cases)

path=os.path.join(ROOT,'tests','vectors','stress.vec')
with open(path,'w') as f:
    for op,a,b,c,fpcr,res,flags,nz in records:
        f.write(f'{op} {a:x} {b:x} {c:x} {fpcr:x} {res:x} {flags:x} {nz:x}\n')
print('wrote',len(records),'records',path)
