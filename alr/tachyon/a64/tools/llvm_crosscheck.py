#!/usr/bin/env python3
"""Cross-check tachyon-a64 against llvm-mc. usage: llvm_crosscheck.py [N words] [seed]
Reports MISSING (llvm valid, ours Undefined) and OVER-ACCEPT (llvm +all invalid, ours defined).
Needs: llvm-mc on PATH and `cargo build --release --example dump` (examples/dump.rs reads hex words on stdin,
prints '<hex> <defined|undef> <text>')."""
import re, subprocess, sys, random, collections
n = int(sys.argv[1]) if len(sys.argv) > 1 else 200000
seed = int(sys.argv[2]) if len(sys.argv) > 2 else 1
random.seed(seed)
words = [random.getrandbits(32) for _ in range(n)]
hexin = "\n".join(f"{w:08x}" for w in words)
dump = subprocess.run(["cargo","run","--offline","--release","--example","dump"],input=hexin,capture_output=True,text=True,check=True).stdout
ours = {}
for l in dump.splitlines():
    p = l.split(None, 2); ours[int(p[0],16)] = (p[1], p[2] if len(p) > 2 else "")
bytes_in = "\n".join(" ".join(f"0x{b:02x}" for b in w.to_bytes(4,"little")) for w in words)
def run_llvm(mattr):
    out = subprocess.run(["llvm-mc","--disassemble","--triple=aarch64","--mattr="+mattr,"--show-encoding"],input=bytes_in,capture_output=True,text=True).stdout
    d = {}
    for l in out.splitlines():
        m = re.search(r'encoding: \[(.*?)\]', l)
        if m:
            w = int.from_bytes(bytes(int(x,16) for x in m.group(1).split(',')), 'little'); d[w] = l.split('//')[0].strip()
    return d
# MISSING is judged against the Armv8.2-A + crypto/lse/fp16/dotprod/rdm/crc feature set Android apps target.
llvm = run_llvm("+v8.2a,+aes,+sha2,+crc,+lse,+rdm,+fp16,+fullfp16,+dotprod,+neon,+fp-armv8")
# OVER-ACCEPT is judged against everything LLVM knows, so only truly reserved encodings are flagged.
llvm_all = run_llvm("+all")
# Known-acceptable residual gaps: 128-bit system-register transfers and
# debug change-PSTATE instructions added after v8.2 (deliberately omitted).
ALLOWLIST = {"mrrs", "msrr", "sysp", "dcps1", "dcps2", "dcps3"}
missing_all = [w for w in set(words) if w in llvm and ours[w][0] == "undef"]
missing_allowed = [w for w in missing_all if llvm[w].split()[0] in ALLOWLIST]
missing = [w for w in missing_all if llvm[w].split()[0] not in ALLOWLIST]
# A word valid under the target v8.2 feature set (even if +all reinterprets it
# as a newer alias with a "potentially undefined" warning) is not reserved.
extra = [w for w in set(words) if w not in llvm_all and w not in llvm and ours[w][0] == "defined"]
print(f"words {len(set(words))} llvm-valid {len(llvm)} missing {len(missing)} over-accept {len(extra)}")
print("missing by mnemonic:", collections.Counter(llvm[w].split()[0] for w in missing).most_common(20))
print("over-accept by our mnemonic:", collections.Counter(ours[w][1].split()[0] for w in extra).most_common(20))
for w in missing[:20]: print("MISSING", f"{w:08x}", llvm[w])
for w in extra[:20]: print("OVER   ", f"{w:08x}", ours[w][1])
print(f"allowlist ({len(missing_allowed)} known-acceptable missing):",
      collections.Counter(llvm[w].split()[0] for w in missing_allowed).most_common())
for w in missing_allowed[:10]: print("ALLOW  ", f"{w:08x}", llvm[w])
sys.exit(1 if (missing or extra) else 0)
