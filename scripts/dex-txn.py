#!/usr/bin/env python3
"""Binder transaction codes of AIDL interfaces, read from the framework's dex files.

  dex-txn.py DEXDIR android.app.IActivityManager [code ...]   -> "code name" (all, or the given codes)
  dex-txn.py DEXDIR --log LOGFILE                             -> decode "<svc> txn code=N" lines

DEXDIR holds classes*.dex (unzip framework.jar). Values come from the $Stub class's static
TRANSACTION_* initializers, so they match the exact build, never a guessed AOSP ordering.
"""
import glob, re, sys
from collections import Counter

# Service name (as registered by ALRMini) -> AIDL interface.
SERVICES = {
    "activity": "android.app.IActivityManager", "package": "android.content.pm.IPackageManager",
    "packageinstaller": "android.content.pm.IPackageInstaller", "display": "android.hardware.display.IDisplayManager",
    "user": "android.os.IUserManager", "mount": "android.os.storage.IStorageManager",
    "activity_task": "android.app.IActivityTaskManager", "activityClient": "android.app.IActivityClientController",
    "contentprovider": "android.content.IContentProvider",
}


def uleb(d, o):
    r = s = 0
    while True:
        b = d[o]; o += 1; r |= (b & 0x7F) << s; s += 7
        if not b & 0x80:
            return r, o


def u(d, o, n):
    return int.from_bytes(d[o:o + n], "little")


def mutf(d, o):
    _, o = uleb(d, o)
    return d[o:d.index(0, o)].decode("utf-8", "replace")


def encoded_values(d, o):
    """Decode an encoded_array; ints become ints, everything else None."""
    n, o = uleb(d, o)
    out = []
    for _ in range(n):
        b = d[o]; o += 1
        typ, arg = b & 0x1F, b >> 5
        if typ in (0x1E, 0x1F):              # null, boolean: no payload
            out.append(None)
        elif typ == 0x1C:                    # nested array
            _, o = encoded_values(d, o)
            out.append(None)
        elif typ == 0x1D:                    # annotation: not expected in AIDL stubs
            raise ValueError("annotation in static values")
        else:
            raw = d[o:o + arg + 1]; o += arg + 1
            if typ in (0x00, 0x02, 0x04, 0x06):  # byte short int long: sign-extended
                v = int.from_bytes(raw, "little", signed=True)
                out.append(v)
            elif typ == 0x03:
                out.append(int.from_bytes(raw, "little"))
            else:
                out.append(None)
    return out, o


def transactions(dexdir, iface):
    want = "L" + iface.replace(".", "/") + "$Stub;"
    for p in sorted(glob.glob(dexdir + "/classes*.dex")):
        d = open(p, "rb").read()
        so, to, fo = u(d, 60, 4), u(d, 68, 4), u(d, 84, 4)
        S = lambda i: mutf(d, u(d, so + 4 * i, 4))
        T = lambda i: S(u(d, to + 4 * i, 4))
        cn, co = u(d, 96, 4), u(d, 100, 4)
        for c in range(cn):
            base = co + 32 * c
            if T(u(d, base, 4)) != want:
                continue
            data_off, sv_off = u(d, base + 24, 4), u(d, base + 28, 4)
            if not data_off or not sv_off:
                continue
            nstatic, o = uleb(d, data_off)
            _, o = uleb(d, o); _, o = uleb(d, o); _, o = uleb(d, o)
            names, idx = [], 0
            for _ in range(nstatic):
                diff, o = uleb(d, o); _, o = uleb(d, o)
                idx += diff
                names.append(S(u(d, fo + 8 * idx + 4, 4)))
            values, _ = encoded_values(d, sv_off)
            return {v: n[len("TRANSACTION_"):] for n, v in zip(names, values)
                    if n.startswith("TRANSACTION_") and isinstance(v, int)}
    return {}


def main():
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    dexdir = sys.argv[1]
    if sys.argv[2] == "--log":
        text = open(sys.argv[3], "rb").read().replace(b"\0", b" ").decode("utf-8", "replace")
        hits = Counter(re.findall(r"ALRMini\s+(\S+) txn code=(\d+)", text))
        tables = {}
        for (svc, code), n in sorted(hits.items(), key=lambda kv: -kv[1]):
            iface = SERVICES.get(svc)
            if iface and iface not in tables:
                tables[iface] = transactions(dexdir, iface)
            name = tables.get(iface, {}).get(int(code), "?") if iface else "?"
            print(f"{n:5}  {svc:16} {code:>4}  {name}")
        return
    table = transactions(dexdir, sys.argv[2])
    codes = [int(c) for c in sys.argv[3:]] or sorted(table)
    for c in codes:
        print(c, table.get(c, "?"))


if __name__ == "__main__":
    main()
