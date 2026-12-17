<div align="center">

# ALR

**Android apps on Linux, without the phone.**

*A candidate compatibility runtime for unmodified APKs on x86-64 & ARM64 GNU/Linux.*

</div>

```text
.apk ──▶ verify ──▶ resolve ABI ──▶ Bionic + ART ──▶ Linux kernel
```

**Parse** — from scratch: ZIP · binary XML · `resources.arsc` · DEX · ELF · APK Signature v2 (RSA · PSS · ECDSA)  
**Run** — Android 16's own `linker64` and `dalvikvm64` natively on the host kernel  
**Isolate** — user / mount / net / ipc / uts namespaces, masked `/home`, fresh `/tmp`  
**Connect** — Linux kernel Binder via `binderfs`: probe, real transaction + FD passing + death notification  
**Present** — real Wayland xdg-shell toplevel (`alr window`)

```sh
scripts/fetch-android16-sysroot.sh      # Android 16 sysroot, no SDK required
cd alr && cargo build --workspace
./target/debug/alr-fixtures ../demo/fixtures
./target/debug/alr art --sysroot ~/.cache/alr/android16/sysroot ../demo/fixtures/HelloMain.dex Hello
# hello from real ART on Linux (Android 16 dalvikvm64)
```

```console
$ alr inspect app.apk              signature · ABIs · permissions · native libs
$ alr install app.apk              atomic · verified · desktop entry
$ alr run com.example.app --engine art   Activity lifecycle on real Android 16 ART
$ alr binder test                  transaction · FD passing · death notification
$ alr window                       xdg-shell toplevel on the host compositor
```

<div align="center"><sub>Rust · AOSP Android 16 · Apache-2.0<br>x86-64 verified (Bionic · ART · JNI · Binder IPC · Wayland window) · ARM64 audited statically, no ARM device available to test yet</sub></div>
