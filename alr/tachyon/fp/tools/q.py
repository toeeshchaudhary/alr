#!/usr/bin/env python3
import subprocess, struct, os, sys, tempfile
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CLANG = os.path.expanduser('~/.cache/alr/qemu/cross/arm64-clang')
QEMU = os.path.expanduser('~/.cache/alr/qemu/qemu-aarch64-static')
ORACLE = os.path.join(ROOT, 'scratch', 'oracle')
_cache = {}
_acache = {}
def assemble(lines):
    global _acache
    k=tuple(lines)
    if k in _acache: return _acache[k]
    # lines: list of asm instructions
    src = '.arch armv8.2-a+fp16+dotprod+crypto\n.text\n' + '\n'.join(lines) + '\n'
    with tempfile.TemporaryDirectory() as d:
        s = os.path.join(d,'a.s'); o = os.path.join(d,'a.o')
        open(s,'w').write(src)
        subprocess.run([CLANG,'-c',s,'-o',o], check=True, capture_output=True)
        data = subprocess.run(['readelf','-x','.text',o], check=True, capture_output=True, text=True).stdout
        words=[]
        for line in data.splitlines():
            line=line.strip()
            if line.startswith('0x'):
                hexs=''.join(t for t in line.split()[1:] if len(t)==8 and all(c in '0123456789abcdef' for c in t))
                b=bytes.fromhex(hexs)
                for i in range(0,len(b),4):
                    words.append(struct.unpack('<I', b[i:i+4])[0])
        _acache[k]=words
        return words
def run(cases):
    # cases: list of (word, fpcr, fpsr, nzcv, a, b, c)
    inp = bytearray()
    for (w,fpcr,fpsr,nzcv,a,b,c) in cases:
        inp += struct.pack('<IIIIQQQ', w, fpcr, fpsr, nzcv, a & ((1<<64)-1), b & ((1<<64)-1), c & ((1<<64)-1))
    p = subprocess.run([QEMU, ORACLE], input=bytes(inp), capture_output=True)
    if p.returncode != 0:
        print('qemu rc', p.returncode, p.stderr[:200], file=sys.stderr)
    out = p.stdout
    res=[]
    for i in range(0, len(out), 32):
        r0,d0,fpsr,nzcv,_,_ = struct.unpack('<QQIIII', out[i:i+32])
        res.append((r0,d0,fpsr,nzcv))
    return res
def one(insn, a=0, b=0, c=0, fpcr=0, fpsr=0, nzcv=0):
    w = assemble([insn])[0]
    return run([(w,fpcr,fpsr,nzcv,a,b,c)])[0]
if __name__ == '__main__':
    print(assemble(['fadd s0,s0,s1','fadd h0,h0,h1','fmla v0.4s,v1.4s,v2.4s']))
    print(one('fadd s0,s0,s1', 0x3f800000, 0x33800000))

ORACLE_VEC = os.path.join(ROOT, 'scratch', 'oracle_vec')
def run_vec(cases):
    # cases: (word,fpcr,fpsr,nzcv, vecs) where vecs is list of up to 6 16-byte vectors
    inp=bytearray()
    for (w,fpcr,fpsr,nzcv,vecs) in cases:
        inp += struct.pack('<IIII', w,fpcr,fpsr,nzcv)
        for k in range(6):
            v = vecs[k] if k < len(vecs) else b'\0'*16
            if isinstance(v,int): v=v.to_bytes(16,'little')
            inp += bytes(v).ljust(16,b'\0')[:16]
    p = subprocess.run([QEMU, ORACLE_VEC], input=bytes(inp), capture_output=True)
    out=p.stdout; res=[]
    for i in range(0,len(out),32):
        q0=out[i:i+16]; fpsr,nzcv=struct.unpack('<II', out[i+16:i+24])
        res.append((q0,fpsr,nzcv))
    return res
def one_vec(insn, vecs, fpcr=0, fpsr=0, nzcv=0):
    w = assemble([insn])[0]
    return run_vec([(w,fpcr,fpsr,nzcv,vecs)])[0]
