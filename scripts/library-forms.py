#!/usr/bin/env python3
"""List the distinct instruction forms an AArch64 library uses, a few real examples of each.

usage: library-forms.py LIB.so OUT.txt [EXAMPLES]
then:  TACHYON_FORMS=OUT.txt cd alr/tachyon/core && cargo test --release --test library_forms
"""
import re, subprocess, sys
SKIP = re.compile(r'^(b|bl|blr|br|ret|cbn?z|tbn?z|b\..*|adrp?|svc|brk|hlt|udf|mrs|msr|sys|dc|ic|at|tlbi|isb|dsb|dmb|'
                  r'hint|yield|wfe|wfi|sevl?|clrex|prfu?m|ldx.*|ldax.*|stx.*|stlx.*|\.\w+|<unknown>|pac.*|aut.*|reta.*|bra.*|blra.*|bti)$')
def canonical(op, args):
    head, sep, tail = args.partition('[')
    if not sep or re.match(r'[\d]', tail): return args       # no memory operand (v0.s[1] is a lane)
    m = re.search(r'\[(x\d+|sp)', args)
    if not m: return args
    if re.search(r'\[(x\d+|sp), #0x[0-9a-f]{4,}', args): return None  # beyond the test page
    before, rest = args[:m.start()], args[m.start():]
    before = re.sub(r'\b([xw])([12])\b', r'\g<1>1\2', before)
    rest = re.sub(r'\[(x\d+|sp)', '[x1', rest, count=1)
    return before + re.sub(r'(?<!\[)\b([xw])\d+', r'\g<1>2', rest)
seen = {}
limit = int(sys.argv[3]) if len(sys.argv) > 3 else 4
with subprocess.Popen(['llvm-objdump', '-d', '--mattr=+all', '--no-show-raw-insn', sys.argv[1]], stdout=subprocess.PIPE, text=True) as p:
    for line in p.stdout:
        part = line.rstrip('\n').split('\t')
        if len(part) < 2 or SKIP.match(part[1].strip()): continue
        op = part[1].strip()
        args = (part[2] if len(part) > 2 else '').split('//')[0].split('<')[0].strip()
        args = canonical(op, args)
        if args is None or '<' in op or op.startswith('.'): continue
        form = op + ' ' + re.sub(r'\[\d+\]', '[i]', re.sub(r'#-?[\w.+-]+', '#', re.sub(r'\b([vqdshbxw])\d+', r'\1', args)))
        got = seen.setdefault(form, set())
        if len(got) < limit: got.add(f'{op} {args}')
lines = [x for form in sorted(seen) for x in sorted(seen[form])]
# A few disassembly spellings are not accepted as input: leave them out, but say so.
err = subprocess.run(['llvm-mc', '--triple=aarch64', '-mattr=+all', '--show-encoding', '-o', '/dev/null'],
                     input='\n'.join(lines), stderr=subprocess.PIPE, text=True).stderr
rejected = {int(n) for n in re.findall(r'<stdin>:(\d+):\d+: error', err)}
with open(sys.argv[2], 'w') as f:
    f.writelines(x + '\n' for n, x in enumerate(lines, 1) if n not in rejected)
print(len(seen), 'forms,', len(lines) - len(rejected), 'instructions; not assembled:', [lines[n - 1] for n in sorted(rejected)])
