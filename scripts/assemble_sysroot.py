#!/usr/bin/env python3
"""Assemble an Android 16 x86_64 sysroot from the public AOSP emulator system image.

Input:  system image zip (e.g. x86_64-36_r02.zip from the Android SDK repository)
Output: <out>/sysroot with /system /system_ext /product /vendor /apex /data populated
        so that Bionic's linker64 and ART can run inside a chroot (see `alr bionic`,
        `alr art`). Also writes <out>/build.prop and <out>/source.properties.

Standard library only; requires e2fsprogs `debugfs` to read the ext4 partitions and the
APEX payload images without mounting (works unprivileged). No Android SDK is needed.

Usage: assemble_sysroot.py <x86_64-36_r02.zip> <out-dir>
"""
import io
import json
import os
import shutil
import struct
import subprocess
import sys
import zipfile

APEX_ROOTS = [
    "system/system/apex",
    "system_ext/apex",
    "product/apex",
    "vendor/apex",
]


def parse_gpt_partitions(img_path):
    """Return dict name -> (first_lba, last_lba) for a GPT disk image."""
    with open(img_path, "rb") as f:
        f.seek(512)
        hdr = f.read(92)
        if hdr[:8] != b"EFI PART":
            raise RuntimeError("not a GPT image")
        part_lba = struct.unpack_from("<Q", hdr, 72)[0]
        nparts = struct.unpack_from("<I", hdr, 80)[0]
        esz = struct.unpack_from("<I", hdr, 84)[0]
        f.seek(part_lba * 512)
        parts = {}
        for _ in range(nparts):
            e = f.read(esz)
            if len(e) < 128 or e[:16] == b"\0" * 16:
                continue
            name = e[56:128].decode("utf-16le").rstrip("\0")
            first, last = struct.unpack_from("<QQ", e, 32)
            parts[name] = (first, last)
        return parts


def parse_super_logical(img_path, super_offset, super_size):
    """Parse Android dynamic-partition (liblp) metadata inside a `super` partition.

    Returns dict name -> list of (offset_in_super, length) byte ranges.
    """
    with open(img_path, "rb") as f:
        # geometry is at super+4096; metadata slots start at super+12288
        f.seek(super_offset + 12288)
        hdr = f.read(256)
        magic, major, minor, hsize = struct.unpack_from("<IHHI", hdr, 0)
        if magic != 0x414C5030:
            raise RuntimeError("liblp metadata header magic not found")
        tables_size = struct.unpack_from("<I", hdr, 44)[0]
        poff, pnum, pent = struct.unpack_from("<III", hdr, 80)
        eoff, enum, eenth = struct.unpack_from("<III", hdr, 92)
        f.seek(super_offset + 12288 + hsize)
        tables = f.read(tables_size)
    parts = []
    for i in range(pnum):
        e = tables[poff + i * pent : poff + (i + 1) * pent]
        name = e[:36].split(b"\0")[0].decode()
        attrs, first_ext, num_ext, group = struct.unpack_from("<IIII", e, 36)
        parts.append((name, first_ext, num_ext))
    exts = []
    for i in range(enum):
        e = tables[eoff + i * eenth : eoff + (i + 1) * eenth]
        num_sectors, target_type, target_data, target_source = struct.unpack_from("<QIQI", e, 0)
        exts.append((num_sectors, target_type, target_data))
    out = {}
    for name, first_ext, num_ext in parts:
        segs = [(exts[j][2] * 512, exts[j][0] * 512) for j in range(first_ext, first_ext + num_ext)]
        out[name] = segs
    return out


def dump_partition(img_path, base_offset, segs, dest_img):
    with open(img_path, "rb") as src, open(dest_img, "wb") as dst:
        for off, length in segs:
            src.seek(base_offset + off)
            left = length
            while left > 0:
                chunk = src.read(min(left, 32 * 1024 * 1024))
                if not chunk:
                    break
                dst.write(chunk)
                left -= len(chunk)


def fs_magic(img_path):
    with open(img_path, "rb") as f:
        f.seek(1024)
        sb = f.read(64)
    if len(sb) >= 58 and struct.unpack_from("<H", sb, 56)[0] == 0xEF53:
        return "ext4"
    if sb[:4] == bytes.fromhex("e2e1f5e0"):
        return "erofs"
    return "unknown"


def rdump_ext4(img_path, dest_dir):
    os.makedirs(dest_dir, exist_ok=True)
    r = subprocess.run(
        ["debugfs", "-R", f"rdump / {dest_dir}", img_path],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    if r.returncode != 0:
        raise RuntimeError(f"debugfs rdump failed for {img_path}")
    lf = os.path.join(dest_dir, "lost+found")
    if os.path.isdir(lf):
        shutil.rmtree(lf, ignore_errors=True)


def extract_apexes(root_dir, out_dir):
    """Extract every APEX (.apex / compressed .capex) payload into out_dir/<name>/."""
    os.makedirs(out_dir, exist_ok=True)
    count = 0
    for rel in APEX_ROOTS:
        d = os.path.join(root_dir, rel)
        if not os.path.isdir(d):
            continue
        for fn in sorted(os.listdir(d)):
            if not (fn.endswith(".apex") or fn.endswith(".capex")):
                continue
            name = fn.rsplit(".", 1)[0]
            dest = os.path.join(out_dir, name)
            if os.path.exists(os.path.join(dest, "_done")):
                continue
            try:
                z = zipfile.ZipFile(os.path.join(d, fn))
                names = z.namelist()
                payload = None
                if "apex_payload.img" in names:
                    payload = z.read("apex_payload.img")
                elif "original_apex" in names:
                    z2 = zipfile.ZipFile(io.BytesIO(z.read("original_apex")))
                    if "apex_payload.img" in z2.namelist():
                        payload = z2.read("apex_payload.img")
                if payload is None:
                    continue
                os.makedirs(dest, exist_ok=True)
                img = os.path.join(dest, "payload.img")
                with open(img, "wb") as f:
                    f.write(payload)
                if fs_magic(img) == "ext4":
                    rdump_ext4(img, dest)
                os.remove(img)
                open(os.path.join(dest, "_done"), "w").write("ok")
                count += 1
            except Exception as e:  # noqa: BLE001
                print(f"warning: apex {fn}: {e}", file=sys.stderr)
    return count


def main():
    if len(sys.argv) != 3:
        print(__doc__)
        sys.exit(2)
    zip_path, out_dir = sys.argv[1], sys.argv[2]
    work = os.path.join(out_dir, "work")
    root = os.path.join(work, "root")
    sysroot = os.path.join(out_dir, "sysroot")
    for d in (work, root):
        os.makedirs(d, exist_ok=True)

    # 1. unpack the image files we need
    wanted = ["system.img", "vendor.img", "build.prop", "source.properties"]
    with zipfile.ZipFile(zip_path) as z:
        names = z.namelist()
        prefix = next((n.rsplit("/", 1)[0] + "/" for n in names if n.endswith("/system.img")), "")
        for w in wanted:
            member = prefix + w
            if member in names:
                target = os.path.join(work, member)
                if not (os.path.isfile(target) and os.path.getsize(target) > 0):
                    z.extract(member, work)
    img_dir = os.path.join(work, prefix.rstrip("/")) if prefix else work
    system_img = os.path.join(img_dir, "system.img")
    vendor_img = os.path.join(img_dir, "vendor.img")

    # 2. dump the system.img GPT partitions. The main content lives in the dynamic
    #    "super" partition (liblp), which holds system/system_ext/product/vendor.
    gpt = parse_gpt_partitions(system_img)
    if "super" not in gpt:
        raise RuntimeError("system.img has no 'super' partition")
    first, last = gpt["super"]
    super_off = first * 512
    logical = parse_super_logical(system_img, super_off, (last - first + 1) * 512)
    fs_root = os.path.join(work, "fs")
    os.makedirs(fs_root, exist_ok=True)
    dumped = {}
    for name, segs in logical.items():
        img = os.path.join(fs_root, f"{name}.img")
        dump_partition(system_img, super_off, segs, img)
        magic = fs_magic(img)
        dest = os.path.join(root, name)
        if magic == "ext4":
            rdump_ext4(img, dest)
            dumped[name] = "ext4"
        elif magic == "erofs":
            # EROFS partitions (e.g. system_dlkm) are recorded but not needed by the
            # Phase 1 runtime; extraction needs fsck.erofs/bsdtar-erofs.
            os.makedirs(dest, exist_ok=True)
            dumped[name] = "erofs(not extracted)"
        os.remove(img)
    print(f"logical partitions: {json.dumps(dumped)}")

    # vendor.img holds its own GPT with a vendor ext4 partition; keep it for completeness
    try:
        vg = parse_gpt_partitions(vendor_img)
        if "vendor" in vg:
            vf, vl = vg["vendor"]
            vimg = os.path.join(fs_root, "vendor_part.img")
            dump_partition(vendor_img, 0, [(vf * 512, (vl - vf + 1) * 512)], vimg)
            if fs_magic(vimg) == "ext4":
                rdump_ext4(vimg, os.path.join(root, "vendor_gpt"))
            os.remove(vimg)
    except Exception:  # noqa: BLE001
        pass

    # 3. extract all APEX payloads
    n = extract_apexes(root, os.path.join(work, "apex"))
    print(f"apex payloads extracted: {n}")

    # 4. assemble the sysroot layout
    if os.path.exists(sysroot):
        shutil.rmtree(sysroot)
    for d in ("apex", "linkerconfig", "data", "data/dalvik-cache", "tmp", "proc", "dev"):
        os.makedirs(os.path.join(sysroot, d), exist_ok=True)
    # The generic system partition carries a /system directory with the real content;
    # the other partitions are their own root filesystems.
    src_system = os.path.join(root, "system", "system")
    copy_tree = lambda src, dst: shutil.copytree(src, dst, symlinks=True, dirs_exist_ok=True)
    if os.path.isdir(src_system):
        copy_tree(src_system, os.path.join(sysroot, "system"))
    for part in ("system_ext", "product"):
        src = os.path.join(root, part)
        if os.path.isdir(src):
            copy_tree(src, os.path.join(sysroot, part))
    src_vendor = os.path.join(root, "vendor")
    if os.path.isdir(src_vendor):
        # prefer the vendor partition from vendor.img if the super vendor is absent
        copy_tree(src_vendor, os.path.join(sysroot, "vendor"))
    apex_dir = os.path.join(work, "apex")
    for a in sorted(os.listdir(apex_dir)):
        src = os.path.join(apex_dir, a)
        dest = os.path.join(sysroot, "apex", a)
        copy_tree(src, dest)
        done = os.path.join(dest, "_done")
        if os.path.exists(done):
            os.remove(done)
    for f in ("build.prop", "source.properties"):
        src = os.path.join(img_dir, f)
        if os.path.isfile(src):
            shutil.copy2(src, os.path.join(out_dir, f))

    # 5. minimal device nodes backed by files (bind-mounted by `alr bionic`/`alr art`)
    for f in ("null", "zero", "urandom", "random"):
        for base in (os.path.join(sysroot, "dev"),):
            p = os.path.join(base, f)
            if not os.path.exists(p):
                open(p, "w").close()

    total = sum(
        os.lstat(os.path.join(dp, fn)).st_size
        for dp, _, fns in os.walk(sysroot)
        for fn in fns
    )
    print(f"sysroot ready: {sysroot} ({total / 1e6:.0f} MB)")
    print("linker config is generated on first use by `alr bionic` / `alr art`")


if __name__ == "__main__":
    main()
