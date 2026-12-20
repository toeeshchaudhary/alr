# Native-bridge spike (20 Dec 2026)

Proves the plan in ../../plan/DBT.md Phase 0: Android 16's **x86-64** ART loads a custom NativeBridge and
routes an **ARM64-only** `.so` to it.

Build (needs AOSP `native_bridge.h` from ~/.cache/alr/aosp/x/art/libnativebridge/include/nativebridge plus a tiny jni.h
typedef stub; freestanding because the host glibc cannot be loaded by Bionic's linker):

    gcc -shared -fPIC -O1 -nostdlib -fno-stack-protector -Iinc -o libtachyonstub.so stub.c

Run (the bridge is opened from the *system* namespace, so it must sit in the sysroot's /system/lib64 for the test):

    cp libtachyonstub.so $SYSROOT/system/lib64/
    ALR_ART_FLAGS="-XX:NativeBridge=libtachyonstub.so -Xforce-nb-testing" \
      alr art --sysroot $SYSROOT --lib libhello.so demo/fixtures/HelloJni.dex Hello   # libhello.so = an ARM64 ELF
    cat $SYSROOT/data/tachyon.log ; rm $SYSROOT/system/lib64/libtachyonstub.so

Observed call sequence: initialize(isa=x86_64) -> getAppEnv -> isPathSupported(libpath) -> createNamespace -> linkNamespaces
-> loadLibraryExt(/data/alr-run/art-cli/lib/libhello.so) -> getTrampoline(JNI_OnLoad) -> getTrampoline(Java_Hello_stringFromJNI).

Findings
- `-Xforce-nb-testing` is required with plain dalvikvm, otherwise the bridge is unloaded.
- A version-1 bridge is reported "compatible" with every API version, so ART then calls NULL namespace callbacks and
  SIGSEGVs. The bridge must be **v3+** and implement isPathSupported/createNamespace/linkNamespaces/loadLibraryExt;
  answer isCompatibleWith(v) false for v>3 until those callbacks exist.
- Without any bridge ART fails with `"...so" is for EM_AARCH64 (183) instead of EM_X86_64 (62)`.
- Next: loadLibraryExt must really map the ARM ELF; getTrampoline must return host-callable thunks into the translator.

## Build rule for everything that runs inside the Android process (found 20 Dec)
Rust `std` links glibc (`libc.so.6`, `ld-linux`), which Bionic's linker cannot load. The Arch toolchain has no
x86_64-linux-android std. Working recipe: `#![no_std]` + `extern crate alloc`, `-C panic=abort`, a `#[panic_handler]`
that aborts, a `#[global_allocator]` over Bionic `malloc/free`, no std Mutex/HashMap/io, and link against the sysroot's
Bionic stub:

    L=$SYSROOT/apex/com.android.runtime/lib64/bionic/libc.so      # (system/lib64/libc.so is a dangling symlink on the host)
    rustc --edition 2021 --crate-type cdylib -C panic=abort -C opt-level=2 \
      -C link-arg=-nostartfiles -C link-arg=-nodefaultlibs -C link-arg=$L -C link-arg=-Wl,-soname,libtachyon.so lib.rs
    readelf -d libtachyon.so | grep NEEDED     # must show only libc.so (plus libm.so/libdl.so if used)

Unit tests can still run on the host with std via `#![cfg_attr(not(test), no_std)]`.

## UPDATE 21 Dec: real std works — use build-android.sh
With `rust-src` installed, `alr/tachyon/build-android.sh <crate>` builds any crate (with full `std`) as a Bionic-loadable
library (`NEEDED: libc.so libdl.so` only). The no_std route above is no longer required.
Proven: tachyon-bridge loads in Android 16 x86-64 ART, ART routes an AArch64 libhello.so to it, the bridge's own ELF
loader maps it, ART asks for JNI_OnLoad. Fixes needed in the agent's bridge: initialize() must accept the RUNTIME ISA
(x86_64), and isPathSupported must be "any dir has ARM64 libs", not "all". Debug trace: create /data/tachyon-bridge.log
in the sysroot to enable it. It stops at JNI_OnLoad returning 0 because the executor is a no-op: no translator yet.
