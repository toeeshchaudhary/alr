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
