#!/usr/bin/env bash
# stackscan.sh [pid]: for every android_main thread of the game, scan its native stack for return
# addresses into executable mappings and print them symbolised (module+offset, nearest dynsym).
set -u
D="${CLAUDE_JOB_DIR:-/tmp}/tmp"; mkdir -p "$D"
P="${1:-$(ps -eo pid,comm | awk '/orchclient/{print $1; exit}')}"
[ -n "$P" ] || { echo "no game process"; exit 1; }
cp "/proc/$P/maps" "$D/smaps.$P.txt"
args=(-p "$P" -batch)
for t in $(ls /proc/$P/task); do
  [ "$(cat /proc/$P/task/$t/comm)" = android_main ] || continue
  args+=(-ex "thread find $t" )
done
timeout 120 gdb -p "$P" -batch -ex 'info threads' > "$D/sthreads.$P.txt" 2>&1
python3 -I - "$D" "$P" <<'PY'
import re,subprocess,sys
d,P=sys.argv[1]+'/',sys.argv[2]
maps=[]
for l in open(d+'smaps.%s.txt'%P):
    p=l.split(None,5); a,b=[int(x,16) for x in p[0].split('-')]; maps.append((a,b,int(p[2],16),p[1],p[5].strip() if len(p)>5 else ''))
def f(x):
    for a,b,o,pr,n in maps:
        if a<=x<b and 'x' in pr: return '%s+%#x'%(n.split('/')[-1] or 'anon',x-a+o)
    return None
th=[]
for l in open(d+'sthreads.%s.txt'%P):
    m=re.match(r'\s*\*?\s*(\d+)\s+LWP (\d+) "android_main"',l)
    if m: th.append((m.group(1),m.group(2)))
for gid,lwp in th:
    out=subprocess.run(['timeout','60','gdb','-p',P,'-batch','-ex','thread '+gid,'-ex','x/600gx $rsp'],capture_output=True,text=True).stdout
    print('== android_main lwp',lwp)
    seen=0
    for l in out.splitlines():
        for w in re.findall(r'0x[0-9a-f]{16}',l.split(':',1)[-1]):
            s=f(int(w,16))
            if s and seen<40: print('  ',s); seen+=1
PY
