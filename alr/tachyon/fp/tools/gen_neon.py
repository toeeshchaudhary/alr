#!/usr/bin/env python3
import sys, os, random, struct
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import q
ROOT=os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
random.seed(0x4e304e)

def rnd_bytes(n=16): return bytes(random.getrandbits(8) for _ in range(n))
def edges():
    b=[]
    # extreme bytes, pairs, 16-bit extremes, 32-bit extremes, small values
    b.append(bytes([0x80,0x7f,0xff,0x00,0x01,0x81,0x7e,0x80,0x7f,0xff,0x00,0x01,0x81,0x7e,0x02,0xfe]))
    b.append(bytes([0xff]*4+[0x00]*4+[0x7f]*4+[0x80]*4))
    b.append((0x8000).to_bytes(2,'little')*4 + (0x7fff).to_bytes(2,'little')*4)
    b.append((0xffff).to_bytes(2,'little')*4 + (0x0001).to_bytes(2,'little')*4)
    b.append((0x80000000).to_bytes(4,'little')*2 + (0x7fffffff).to_bytes(4,'little')*2)
    b.append((0xffffffff).to_bytes(4,'little')*2 + (0x00000001).to_bytes(4,'little')*2)
    b.append((0x8000000000000000).to_bytes(8,'little')+(0x7fffffffffffffff).to_bytes(8,'little'))
    b.append((0xffffffffffffffff).to_bytes(8,'little')+(0x0000000000000001).to_bytes(8,'little'))
    return b
EDGES=edges()

records=[]  # (op, vecs[6], out16, flags)
def run_vec_op(op, insn, ncase=350):
    try: word=q.assemble([insn])[0]
    except Exception as e:
        print('asm fail', insn, file=sys.stderr); return
    cases=[]; vals=[]
    for i in range(ncase):
        # choose random or edge vector for each used vector
        vs=[]
        for k in range(6):
            if random.random()<0.45:
                vs.append(random.choice(EDGES))
            else:
                vs.append(rnd_bytes())
        # sometimes force index vector bytes to interesting range for tbl
        if 'tbl' in op or 'tbx' in op:
            idx=bytes(random.choice([0,1,15,16,31,32,33,47,48,49,63,64,65,127,255, random.getrandbits(8)]) for _ in range(16))
            vs[5]=idx
        cases.append((word, random.choice([0, 1<<27]), 0, 0, vs))
        vals.append(vs)
    outs=q.run_vec(cases)
    for vs,o in zip(vals,outs):
        q0,fpsr,nzcv=o
        records.append((op, vs, q0, fpsr))
    print('done', op, insn, file=sys.stderr)

# saturating add/sub per size
for name in ['sqadd','uqadd','sqsub','uqsub']:
    for sz,suffix in [('16b','v0.16b,v1.16b,v2.16b'),('8h','v0.8h,v1.8h,v2.8h'),('4s','v0.4s,v1.4s,v2.4s'),('2d','v0.2d,v1.2d,v2.2d')]:
        run_vec_op(f'{name}_{sz}', f'{name} {suffix}')
for name in ['sqneg','sqabs']:
    for sz,suffix in [('16b','v0.16b,v1.16b'),('8h','v0.8h,v1.8h'),('4s','v0.4s,v1.4s'),('2d','v0.2d,v1.2d')]:
        run_vec_op(f'{name}_{sz}', f'{name} {suffix}')
# narrowing
for name in ['sqxtn','uqxtn','sqxtun']:
    for sz,ins in [('8b_h','v0.8b,v1.8h'),('4h_s','v0.4h,v1.4s'),('2s_d','v0.2s,v1.2d')]:
        run_vec_op(f'{name}_{sz}', f'{name} {ins}')
# doubling multiply
for name in ['sqdmulh','sqrdmulh']:
    for sz,ins in [('8h','v0.8h,v1.8h,v2.8h'),('4s','v0.4s,v1.4s,v2.4s')]:
        run_vec_op(f'{name}_{sz}', f'{name} {ins}')
for name in ['sqrdmlah','sqrdmlsh']:
    for sz,ins in [('8h','v0.8h,v1.8h,v2.8h'),('4s','v0.4s,v1.4s,v2.4s')]:
        run_vec_op(f'{name}_{sz}', f'{name} {ins}')
# TBL/TBX 1..4 regs
for name in ['tbl','tbx']:
    for nreg in [1,2,3,4]:
        regs=','.join(f'v{i}.16b' for i in range(1,nreg+1))
        insn=f'{name} v0.16b,{{{regs}}},v5.16b'
        run_vec_op(f'{name}_{nreg}', insn)
# polynomial
run_vec_op('pmul_16b', 'pmul v0.16b,v1.16b,v2.16b')
run_vec_op('pmull_8h', 'pmull v0.8h,v1.8b,v2.8b')
run_vec_op('pmull2_8h', 'pmull2 v0.8h,v1.16b,v2.16b')
run_vec_op('pmull_1q', 'pmull v0.1q,v1.1d,v2.1d')
run_vec_op('pmull2_1q', 'pmull2 v0.1q,v1.2d,v2.2d')

path=os.path.join(ROOT,'tests','vectors','neon.vec')
with open(path,'w') as f:
    for op,vs,out,flags in records:
        # store op, 6 vecs as 32-hex, out 32-hex, flags
        f.write(op+' '+' '.join(v.hex() for v in vs)+' '+out.hex()+' %x\n'%flags)
print('wrote',len(records),'records to',path)
