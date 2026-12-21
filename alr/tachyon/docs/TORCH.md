# Torch Client on Tachyon

`com.torchclient.game` (arm64-v8a only, Rust/wgpu game in `libtorch_client.so`) runs on the x86-64
Android 16 sysroot: ART is native x86-64, the app's ARM64 code is translated by Tachyon through the
NativeBridge, and graphics go to the host GPU through the Vulkan bridge.

![title screen](torch-title-screen.png)

(800x600 frame captured from the runtime's `frame.rgba`; GTX 1060 via `alr-vk-host`.)

## Reproduce

```
alr/tachyon/nb/e2e/build-vk-x86.sh          # x86-64 vulkan.alrhost.so, alr-vk-host, mapper.alr.so + vintf manifest
ACTIVITY=android.app.NativeActivity SECS=120 alr/tachyon/nb/e2e/torch.sh
WINDOW=1 ...                                 # open the ALR window instead of headless
NOJIT=1 ...                                  # force the interpreter
ALR_VK_TRACE=1 ...                           # host Vulkan call trace
```

## What had to be fixed to get here (in order)

1. `ANativeActivity_onCreate` fills `activity->callbacks` with guest pointers that libandroid calls
   natively -> wrapped as host thunks (`wrap_activity_callbacks`).
2. libc `syscall()` was passed through with ARM64 numbers -> translated (`abi_syscall`); this fixed
   `futex wait failed with error 22` panics in parking_lot.
3. `__system_property_read_callback`/`foreach` take guest callbacks -> wrapped; guest `dlsym` now
   returns the override when one exists (wgpu fetches these with dlsym).
4. The host-Vulkan ICD (`vulkan_alr.c`) only had AArch64 inline asm -> x86-64 variants.
5. The x86-64 sysroot had no software gralloc mapper: `vkGetSwapchainImagesKHR` -> libui -> HIDL
   mapper@4.0 -> `SystemProperties::Wait` forever. `mapper.alr.so` + vintf manifest fix it.

## Debugging kit

- `/data/tachyon-bridge.log` existing turns on tracing, the libsigchain crash reporter (guest regs)
  and a checked `free`.
- `kill -PWR` a game thread (tgkill) -> `[tachyon-dump]` guest backtrace for that thread.
- `e2e/hangdump.sh`, `e2e/stackscan.sh`: gdb-based native stacks of a hung game process.

## Performance work on this workload

Profile = histogram of instructions the JIT could not translate and handed to the interpreter
(`set_fallback_stats`, printed with the `[tachyon-stats]` dump on SIGPWR).

| step | interpreter fallbacks while Torch runs |
|---|---|
| first JIT | ~152M |
| native LDAR/STLR/LDXR/STXR/barriers | ~47M |
| + ccmp, ext-reg arith, rbit, FP reg-offset ld/st, dup/ins/umov, movi | ~10M |
| + fmov #imm, zip1/2, 2D uzp/trn, scalar addp, vector fadd/fsub/fmul/fdiv | ~6.9M in the first ~50 s |
| + 32-bit uzp/trn, fmul by element, scalar faddp, fcsel | ~3.7M in the first ~50 s |

Next in the histogram: `cmlt #0` (8b), `shrn`, `tbl`, `ushr`/`ushl`, `umaxp`, `mvn`, `fmul` scalar by element.

Code invalidation: `ic`, `munmap`/`mprotect`/`mremap`/`MAP_FIXED` over translated pages bump a global
epoch; every Machine flushes its cache at the next dispatch. A full 64 MiB cache flushes instead of
panicking.

## GLES

With `ALR_HOST_VULKAN=1` the property service sets `ro.hardware.egl=angle` (ANGLE over the Vulkan HAL;
`ALR_EGL=emulation` overrides). `nb/e2e/glprobe/run.sh` creates a pbuffer ES2 context, clears and reads
the pixel back: GL_RENDERER is `ANGLE (NVIDIA, Vulkan 1.3.0 (GTX 1060))`, result PASS. `run-arm64.sh` runs the same
probe built for AArch64 as translated code through the bridge (JIT and `NOJIT=1` both PASS: float arguments
to GL calls survive the generic thunks, clear colour reads back 255,127,0,255).

## Torch is frame-paced, not CPU-bound

120 s of play = ~31.4k queue submissions both before and after the JIT work above, with the game's busiest
threads at ~26% / ~20% of a core: it runs at its frame cap, and the JIT work shows up as headroom
(and faster warm-up), not as more frames.
