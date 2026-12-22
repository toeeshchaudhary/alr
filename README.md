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
**Present** — per-app Wayland xdg-shell window (`alr run --window`), keyboard/resize, `alr.Canvas` draw bridge into the app's own frame  
**Translate** — ARM64 APKs on x86-64 via QEMU DBT (ARM64 Bionic + ART + JNI under `qemu-aarch64`)  
**Integrate** — notifications · clipboard · permissions (grant/revoke/enforce) · compatibility matrix · signed runtime bundle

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
$ alr run com.example.app --engine framework --seconds 30
$ alr binder test                  transaction · FD passing · death notification
$ alr window                       xdg-shell toplevel on the host compositor
```

### Installed apps on the Android framework

Run `alr framework setup --sysroot DIR` once for the extracted Android 16 image.
For ARM64 software Vulkan, set `ALR_SWIFTSHADER_LIB` to an Android ARM64
`libvk_swiftshader.so` during setup if the vendor image lacks one.
Set `ALR_ANDROID_SYSROOT_ARM64` for a custom ARM64 image location.

`alr run PACKAGE --engine framework` uses the installed APK set and its
manifest launcher. Use `--activity CLASS` to select another activity,
`--sysroot DIR` to select an image, or `--no-window` for a headless run.
NativeActivity windows forward basic keyboard input and left-button drags as
single-touch events. Apps sharing a sysroot run one at a time.

### Experimental host Vulkan for ARM64

Use this mode only with **trusted APKs**. The helper runs as your Linux user and
passes requests to the host driver. Its protocol assumes valid Vulkan calls.
A malicious or malformed guest can crash the helper or compromise the host.
The bridge is opt-in and runs independently of host networking.

On x86-64 Linux, install the Vulkan loader, matching development headers and
Khronos registry XML, a working GPU driver, GCC and Python 3. Use the same
ARM64 Android compiler as the framework bootstrap. Build both ends together.

```sh
ALR_BUILD_VULKAN_BRIDGE=1 alr framework setup --sysroot "$HOME/.cache/alr/android16-arm64/sysroot"
ALR_HOST_VULKAN=1 ALR_MEMORY_MIB=3072 ALR_FRAME_SIZE=640x360 \
  alr run PACKAGE --engine framework --activity android.app.NativeActivity
```

Omit `--activity` for the manifest launcher. Omit `ALR_HOST_VULKAN` to return
to the default renderer. The host helper logs the selected adapter and queue
submissions. Set `ALR_VK_TRACE=1` to log individual API calls.

For a 1080p test, set `ALR_FRAME_SIZE=1920x1080` and check the app's own
render scale. Torch Client uses `"renderScalePhysical": 100` in options.json
for 100%. Verify that its log reports a 1920×1080 scene at scale 1.
Wayland can display that frame in a smaller window. To float ALR windows
on Hyprland with Lua configuration, add this rule to hyprland.lua.

```lua
hl.window_rule({
    name = "alr-floating",
    match = { initial_class = "^alr$" },
    float = true,
    center = true,
    size = "1600 900",
})
```

The generated bridge supports a subset of core Vulkan through 1.3. It translates
Android presentation into offscreen images and reads frames back for Wayland.
The host shares each mapped allocation with the guest through a size-sealed
Linux memfd. On compatible drivers the bridge imports eligible coherent
buffer allocations using `VK_EXT_external_memory_host`. The GPU and guest
then use the same pages. Other allocations use a snapshot and copy changed
spans before application submissions. That fallback needs explicit
invalidation for GPU readback. Set `ALR_VK_NO_IMPORT=1` to force the fallback
or `ALR_VK_PROFILE=1` for host timing and allocation logs. Rebuild both
sides together whenever the bridge changes.

Two opt-in transport experiments are available. `ALR_VK_BATCH_IO=1` reads
multiple requests together and coalesces replies. `ALR_VK_BATCH_RELEASES=1`
also queues selected void resource releases in order before the next
synchronous operation. Leave both unset for the baseline. Neither has
demonstrated a repeatable throughput gain in the 1080p gameplay sample.

Each locked sysroot has a private frame directory under `/dev/shm`. ALR prints
the path on stderr and returns `frame_directory` in activity JSON. It is mounted
as `/dev/alr-frames` inside the guest. The manager presents guest frames
directly as wl_shm buffers when the compositor supports `Xbgr8888`/`Abgr8888`
and `wp_viewporter`, letting the compositor scale the image with no host pixel
copy. The previous ARGB8888 shm scaling path remains the fallback; set
`ALR_WINDOW_DIRECT=0` to force it. Set `ALR_PRESENT_STATS=1` to request Wayland
presentation feedback. Supported compositors report presented and discarded
frames, pending feedback, FPS and hitch counts. The p50, p95 and p99 intervals
cover the last 4,096 valid presentation intervals. Pending feedback at shutdown
can leave fewer results than commits. `ALR_DISPLAY_REFRESH` sets both the
Android display mode and display stats period (default 60 Hz).

Live app windows show a MangoHud overlay by default. Run
`scripts/fetch-mangohud.sh` once to unpack the pinned layer without root, or
install your distribution's package. Nearly every useful option is on; copy
`alr/manager/assets/MangoHud.conf` to `~/.config/alr/MangoHud.conf` to change
them. `MANGOHUD_CONFIG` and `MANGOHUD_CONFIGFILE` also work. Right Shift+F12
toggles the overlay. MangoHud needs a Vulkan swapchain, so with it on the
manager uploads each frame and presents it through Vulkan instead of wl_shm.
FPS counts published app frames; an idle app is redrawn twice a second to keep
the sensors live, so it reads about 2 FPS. Set `ALR_MANGOHUD=0` for the wl_shm
path, for example when benchmarking. ALR also uses it if Vulkan setup fails.

For guest Vulkan timing, set `ALR_VK_GUEST_PROFILE=1` and look for
`ALR-VK` in the Android logs. To test input wakeups or background frame
file preparation independently, set `ALR_INPUT_INOTIFY=1` or
`ALR_FRAME_EXPORT_POOL=1`. Both are experimental and disabled by default.
See [the performance handoff](plan/NEXT.md) for tools and test procedures.

For a headless NativeActivity benchmark, use `--no-window`. The default
exports pixels. `ALR_FRAME_SINK=discard` skips Java export after GPU readback.
`ALR_FRAME_SINK=no-readback` also skips the Vulkan transfer to CPU memory
on the rebuilt host bridge. This mode preserves the semaphore wait and
completion fence and intentionally produces no usable pixels. Verify
`benchmark: skipping GPU readback` in the current run's Vulkan shim log.
Set `ALR_FRAME_STATS=1` for a counter or `ALR_FRAME_TRACE=1` for timestamps
of ImageReader callbacks with acquired frames. Analyze a completed trace
before the next launch on that sysroot with
`python3 scripts/alr-frame-trace.py "$FRAME_DIR/frame.trace" --warmup-seconds 10`.

Set `FRAME_DIR` to the printed directory. Measure live publication with
`python3 scripts/alr-frame-rate.py "$FRAME_DIR" --seconds 10`.
This counts completed frame files before Wayland presentation. It can include
identical frames and excludes any subsequent compositor delays.

Device addresses, descriptor update templates, general external memory sharing
and arbitrary extension chains are unsupported. The current implementation
serializes calls and limits packets to 32 MiB and handle tokens to 262143 live slots.
Destroying objects and resetting descriptor pools returns their slots for reuse.

### Framework storage and optional services

Installed NativeActivity windows default to 30 minutes. Use `--seconds N` to
change the duration. Closing the window signals the Android guest to exit.

For CPU rendering, try `ALR_FRAME_SIZE=640x360` before the framework command.
The default is 800x600. Smaller frames trade detail for less rendering work.
The framework accepts widths of 320–2048 and heights of 240–2048.
When cgroup delegation is available, `ALR_MEMORY_MIB=2048` requests a 2 GiB
guest memory limit for that run (default 1024 MiB, range 256–8192 MiB).

Installed apps use `$ALR_ROOT/apps/PACKAGE/data/internal` for Android private
data and `data/external` for the app's emulated storage volume. Updates and
ordinary uninstall retain data. Use `alr uninstall PACKAGE --purge` to remove it.
Direct APK launches still use the sysroot. Existing direct-launch files are
not automatically imported into a registry install.

Install the base and splits together with
`alr install --splits base.apk config.arm64_v8a.apk config.en.apk`.
The framework engine stages split resources, code and native libraries in
manifest split-name order. Isolated feature dependency graphs are unsupported.

Networking is isolated by default. For installed packages declaring
`android.permission.INTERNET`, `--host-network` shares the host network namespace,
including localhost and LAN services. ALR provides a Bionic getaddrinfo proxy
for hostname lookups with numeric ports, HTTP and HTTPS.

For experimental ARM64 OpenSL ES playback, set `ALR_BUILD_OPENSL=1` during setup
to fetch checksum-verified AOSP headers, or set `ALR_OPENSL_HEADERS` to the
directory containing Android NDK `OpenSLES.h` and `OpenSLES_Platform.h` during
framework setup. Use `--audio` on the framework run. This selects a limited
replacement OpenSL library for 48 kHz stereo signed 16-bit little-endian PCM
buffer queues. It sends samples to `pw-cat` on the host. Recording, mixing,
AAudio and Java AudioTrack playback are unsupported.

<div align="center"><sub>Rust · AOSP Android 16 · Apache-2.0<br>x86-64 host: Bionic · ART · JNI · Binder IPC · Wayland window · ARM64 DBT (QEMU)<br>ARM64 host run pending — no ARM device available to test natively yet</sub></div>
