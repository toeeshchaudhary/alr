#!/usr/bin/env bash
# Attach gdb to the running game process, print native backtraces symbolised against its maps.
set -u
D="${CLAUDE_JOB_DIR:-/tmp}/tmp"; mkdir -p "$D"
P="${1:-$(ps -eo pid,comm | awk '/orchclient/{print $1; exit}')}"
[ -n "$P" ] || { echo "no game process"; exit 1; }
cp "/proc/$P/maps" "$D/maps.$P.txt"
timeout 120 gdb -p "$P" -batch -ex 'thread apply all bt 10' > "$D/gdb.$P.txt" 2>&1
python3 -I - "$D" "$P" <<'PY'
import re,sys
d=sys.argv[1]+'/'
maps=[]
for l in open(d+"maps.%s.txt"%sys.argv[2]):
    p=l.split(None,5); a,b=[int(x,16) for x in p[0].split('-')]; maps.append((a,b,int(p[2],16),p[5].strip() if len(p)>5 else ''))
def f(x):
    for a,b,o,n in maps:
        if a<=x<b: return '%s+%#x'%(n.split('/')[-1],x-a+o)
    return hex(x)
cur=None
for l in open(d+"gdb.%s.txt"%sys.argv[2]):
    m=re.match(r'Thread \d+ \(LWP \d+ "([^"]*)"',l)
    if m: cur=m.group(1); print('==',l.strip()); continue
    m=re.match(r'#(\d+)\s+(0x[0-9a-f]+)',l)
    if m: print('   ',m.group(1),f(int(m.group(2),16)))
PY
