#!/usr/bin/env bash
# Build ALR's patched static qemu-aarch64 (11.1.4) used for the ARM64 framework/APKs.
# Patches linux-user/syscall.c:
#  1) unknown ioctls are passed through to the host driver (Binder's BINDER_* ioctls);
#  2) PR_SET_TAGGED_ADDR_CTRL returns EINVAL so bionic keeps heap pointers untagged
#     (the x86_64 host kernel does not strip ARM64 top-byte tags in binder copy_from_user).
# Requires gcc, meson, ninja, curl, tar, and a static zlib (built into /tmp).
set -euo pipefail
VER=11.1.4
OUT="${ALR_QEMU_CACHE:-$HOME/.cache/alr/qemu}"
mkdir -p "$OUT"
WORK="${TMPDIR:-/tmp}/alr-qemu-build"
if [ ! -x "$OUT/qemu-aarch64-static" ] || [ "${1:-}" = "--force" ]; then
  mkdir -p "$WORK" && cd "$WORK"
  [ -f qemu-$VER.tar.xz ] || curl -fsSL -o qemu-$VER.tar.xz "https://download.qemu.org/qemu-$VER.tar.xz"
  rm -rf qemu-$VER && tar xf qemu-$VER.tar.xz
  [ -f zlib-1.3.1.tar.gz ] || curl -fsSL -o zlib-1.3.1.tar.gz "https://zlib.net/fossils/zlib-1.3.1.tar.gz"
  rm -rf zlib-1.3.1 && tar xf zlib-1.3.1.tar.gz
  (cd zlib-1.3.1 && ./configure --prefix=$WORK/zlib-static --static >/dev/null && make -j$(nproc) >/dev/null && make install >/dev/null)
  cd qemu-$VER
  python3 - <<'PY'
p='linux-user/syscall.c'
s=open(p).read()
old='''        if (ie->target_cmd == 0) {
            qemu_log_mask(
                LOG_UNIMP, "Unsupported ioctl: cmd=0x%04lx\\n", (long)cmd);
            return -TARGET_ENOTTY;
        }'''
new='''        if (ie->target_cmd == 0) {
            /* ALR: pass unknown ioctls through to the host driver (Binder, etc.). */
            return get_errno(safe_ioctl(fd, cmd, arg));
        }'''
assert old in s
s=s.replace(old,new,1)
old='''    case PR_SET_TAGGED_ADDR_CTRL:
        if (arg3 || arg4 || arg5) {
            return -TARGET_EINVAL;
        }
        return do_prctl_set_tagged_addr_ctrl(env, arg2);'''
new='''    case PR_SET_TAGGED_ADDR_CTRL:
        if (arg3 || arg4 || arg5) {
            return -TARGET_EINVAL;
        }
        /* ALR: leave bionic heap pointer tagging disabled (untagged pointers). */
        return -TARGET_EINVAL;'''
assert old in s
s=s.replace(old,new,1)
open(p,'w').write(s)
PY
  rm -rf build && mkdir build && cd build
  PKG_CONFIG_PATH=$WORK/zlib-static/lib/pkgconfig ../configure \
    --target-list=aarch64-linux-user --static --disable-docs --disable-tools --disable-guest-agent \
    --extra-ldflags=-L$WORK/zlib-static/lib >/dev/null
  ninja -j$(nproc) qemu-aarch64 >/dev/null
  strip qemu-aarch64
  [ -f "$OUT/qemu-aarch64-static" ] && [ ! -f "$OUT/qemu-aarch64-static.orig" ] && cp "$OUT/qemu-aarch64-static" "$OUT/qemu-aarch64-static.orig"
  cp qemu-aarch64 "$OUT/qemu-aarch64-static"
  rm -f "$HOME/.cache/alr/android16-arm64/sysroot/qemu-aarch64-static" "$HOME/.cache/alr/android16/sysroot/qemu-aarch64-static"
fi
echo "qemu-aarch64-static ready: $OUT/qemu-aarch64-static ($("$OUT/qemu-aarch64-static" --version | head -1))"
