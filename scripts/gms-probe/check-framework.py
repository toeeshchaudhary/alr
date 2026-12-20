#!/usr/bin/env python3
"""Verify the Binder method shapes used by ServiceBinding against framework.jar DEX."""
import argparse
from pathlib import Path
import struct
import zipfile

EXPECTED = {
    "IActivityManager.bindService": "I IApplicationThread IBinder Intent String IServiceConnection J String I",
    "IActivityManager.bindServiceInstance": "I IApplicationThread IBinder Intent String IServiceConnection J String String I",
    "IActivityManager.publishService": "V IBinder Intent IBinder",
    "IActivityManager.unbindService": "Z IServiceConnection",
    "IApplicationThread.scheduleCreateService": "V IBinder ServiceInfo CompatibilityInfo I",
    "IApplicationThread.scheduleBindService": "V IBinder Intent Z I J",
    "IApplicationThread.scheduleUnbindService": "V IBinder Intent",
    "IApplicationThread.scheduleStopService": "V IBinder",
    "IServiceConnection.connected": "V ComponentName IBinder Z",
    "IPackageManager.resolveService": "ResolveInfo Intent String J I",
    "IPackageManager.getServiceInfo": "ServiceInfo ComponentName J I",
}


def methods(data):
    def u32(offset):
        return struct.unpack_from("<I", data, offset)[0]

    def u16(offset):
        return struct.unpack_from("<H", data, offset)[0]

    def string(index):
        pos = u32(u32(60) + 4 * index)
        while data[pos] & 128:
            pos += 1
        return data[pos+1:data.index(0, pos+1)].decode(errors="replace")

    def typename(index):
        return string(u32(u32(68) + 4 * index)).split("/")[-1].rstrip(";")

    for i in range(u32(88)):
        entry = u32(92) + 8*i
        key = typename(u16(entry)) + "." + string(u32(entry+4))
        if key in EXPECTED:
            proto = u32(76) + u16(entry+2)*12
            params = u32(proto+8)
            args = [typename(u16(params+4+2*k)) for k in range(u32(params) if params else 0)]
            yield key, " ".join([typename(u32(proto+4)), *args])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("framework", type=Path)
    seen = set()
    with zipfile.ZipFile(parser.parse_args().framework) as jar:
        for name in jar.namelist():
            if name.endswith(".dex"):
                for key, signature in methods(jar.read(name)):
                    if signature == EXPECTED[key]:
                        seen.add(key)
    if seen != set(EXPECTED):
        raise SystemExit("Missing or incompatible interfaces: " + str(sorted(set(EXPECTED)-seen)))
    print(f"Matched {len(seen)} Android Binder method signatures")
