# vkthunk design note — direct Vulkan thunks for TACHYON

`vkthunk` replaces the socket-based Vulkan packet bridge
(`alr/bridges/graphics/vk/bridge.c`, `generate.py`, `packets.h`) for translated
ARM64 guests.  Instead of marshalling every call into a packet and sending it to
a host helper process, the translator invokes a generated host-side thunk in the
same process.  The host thunk calls the real host libvulkan entry point.  Guest
and host share one 64-bit little-endian address space, so every pointer is
passed straight through; Vulkan struct layouts are identical on AArch64 and
x86-64 LP64, so no struct copying or layout conversion is performed.

The generator is pure Python 3 (`gen_thunks.py`, stdlib only).  Its output is a
single Rust module (`vkthunks.rs`) using `std` only, with one `thunk` function
per Vulkan entry point.  No Cargo crate is required; tests compile the module
with `rustc`.

## 1. Call contract

Every generated entry point has the exact signature

```rust
pub unsafe extern "C" fn <vkName>_thunk(args: *const u64, ret: *mut u64)
```

`args` is an **AAPCS64 register + stack image**:

| index | contents |
|---|---|
| `args[0..8]` | `x0..x7` — integer/pointer argument registers |
| `args[8..16]` | `v0..v7` — raw 64-bit FP/SIMD register images; a `float` argument occupies bits 0..31 |
| `args[16..]` | stack argument words at guest `SP + 8*i`, one `u64` per word |

The generator assigns each command parameter its AAPCS64 location from the
vk.xml declaration: `float`/`double` parameters consume `vN` registers
(overflowing to the stack), everything else consumes `xN` registers
(overflowing to the stack).  The Vulkan API has no struct-by-value parameters;
array parameters such as `combinerOps[2]` are C-decayed pointers.  The generated
parameter scan verifies this implicitly (all parameters are scalar or pointer).
`float` parameters are the only FP-register arguments; they read
`f32::from_bits(args[8 + N] as u32)`.

`ret` receives the integer/pointer return value in its low bits.  For 32-bit
returns the value is zero-extended (`(r as u32) as u64`); this matches writing
`w0` on AArch64.  `void` commands write zero.  Return values are limited to
`void`, `VkResult` (`i32`), `VkBool32`/`uint32_t`, `VkDeviceSize`/
`VkDeviceAddress`/`uint64_t`, and `PFN_vkVoidFunction`; all are integer or
pointer values.  No Vulkan command returns a float.

`args` is required to be non-null for commands with parameters, and `ret` must be
non-null.  `CommandInfo` records `max_slot` and `stack_words` for every command
(`MAX_ARGS_SLOTS = 16 + max_stack_words = 23` today).  For `vkCmdTraceRaysNV`
(the only command with parameters beyond eight GP registers), stack words are
`args[16..23]`; the `v0..v7` region is still reserved before the stack words so
the layout is uniform across all commands.

Explicit calls to a Vulkan symbol (PLT/direct call) are bound by the translator
to the thunk address.  The thunk ABI itself is not a guest-callable AAPCS64
function; the translator constructs the `args` image from the guest register
file and stack and copies `ret` back to `x0`.

## 2. Host function resolution

All thunks normally have one cached host function pointer per command in a
static `HOST_FNS: [AtomicPtr<c_void>; COMMAND_COUNT]` array.  The fast path is:

```rust
let f = HOST_FNS[IDX].load(Relaxed);
let f = if f.is_null() { resolve_host(IDX, args) } else { f };
// indirect call through typed fn pointer
```

`resolve_host` is `#[cold]`/`#[inline(never)]` and is only run once per command
unless `set_host_fn` is used for testing or custom loaders.  Resolution uses,
in order:

1. For global commands: `dlsym` on the host libvulkan handle (or
   `RTLD_DEFAULT`), then `vkGetInstanceProcAddr(NULL, name)`.
2. For instance / physical-device commands: `vkGetInstanceProcAddr(instance,
   name)` using the first argument when the command is `VkInstance`-first, or
   the stored instance handle.
3. For device / queue / command-buffer commands:
   `vkGetDeviceProcAddr(device, name)` using the `VkDevice` first argument or the
   stored device handle.
4. A `dlsym` fallback for loaders that export commands globally.
5. For command aliases (`*KHR`, `*EXT`), if the alias name is not found the
   canonical `alias_of` name is retried.

The host loader is looked up lazily by `ensure_host()` (`std::sync::Once`):
first `dlsym(RTLD_DEFAULT, "vkGetInstanceProcAddr")`, then `dlopen` of
`libvulkan.so.1` and `libvulkan.so`.  Integration can bypass this with
`set_host_proc_addrs(gipa, gdpa)` (or an existing bridge can call it with the
host loader's proc addresses).  `set_host_fn(name, ptr)` injects a specific host
function pointer (used by the test harness and for a dummy host table).

The current design stores one `STORED_INSTANCE` and one `STORED_DEVICE` (atomics)
for lazy resolution.  `vkCreateInstance` and `vkCreateDevice` update them after
a successful call; the `vkGetInstanceProcAddr`/`vkGetDeviceProcAddr` thunks also
update them when given non-zero handles, and `resolve_host` updates them from
the first argument of `VkInstance`/`VkDevice`-first commands.  This is correct
for the common one-instance/one-device case; see known gaps for multi-device
ICDs.

A missing host function causes the thunk to increment `MISSING_CALLS` (exposed by
`missing_call_count()`) and return `VK_ERROR_EXTENSION_NOT_PRESENT` (low 32 bits
`0xfffffff9`) for `VkResult` commands, or zero for other return types.

## 3. Command classification

The generator classifies all 874 entry points in the current registry
(764 canonical vk.xml commands + 108 aliases + 2 supplemental Android commands):

* **pure pass-through** — no pNext filtering and no special handling; pointers
  and integers pass directly to the host function.
* **needs pNext-chain filtering** — at least one struct-pointer parameter points
  to a struct that has a `pNext` member.
* **needs handle remapping** — class exists in the emitted constants and
  metadata (`CLASS_HANDLE_REMAP`) but is currently empty; all Vulkan handles
  pass through unchanged because guest and host use the same host libvulkan
  loader/handles in the shared address space.
* **special cases** — `vkGetInstanceProcAddr`, `vkGetDeviceProcAddr`,
  extension enumeration, instance/device creation, Android WSI/gralloc/AHB
  entry points, all surface/swapchain commands, and the frame-export-related
  queue/image commands.  Special thunks expose an optional per-command hook.

`CommandInfo` (exported in the generated module) records `name`, `class`,
`scope`, `allowed`, `thunk`, `stack_words`, `max_slot`, and `alias_of`.

### pNext-chain filtering

The registry contains denied-extension structs (74 `VkStructureType` values
today).  For every command parameter that is a pointer to a pNext-bearing struct
(single struct or array using the vk.xml `len` attribute, including `u32*`
capacity counters), the thunk calls:

* `filter_struct(ptr, &mut patches)` for one struct;
* `filter_struct_array(ptr, count, sizeof_struct, &mut patches)` for an array.

`filter_pnext_chain` walks the chain at `struct + 8` (all Vulkan pNext-bearing
structs have `sType` at offset 0 and `pNext` at offset 8; the generator verifies
this for every struct in vk.xml), unlinks nodes whose `sType` is in
`DENIED_STYPES`, and records `(link_address, old_value)` in a stack-local
`PatchSet` (no allocation; capacity `PATCH_MAX = 32`).  After the host call the
chain is restored in reverse order, so the guest's structures are unchanged
after the thunk returns.  If a chain contains more than 32 denied nodes the
remaining ones are left linked (the host usually ignores unknown sTypes); this
is a bounded-corruption-free fallback.

`DENIED_STYPES` is derived from the denied extension list: structs required only
by denied extensions, excluding structs also used by core or allowed
extensions.  Feature structs are therefore stripped from the pNext chains of
calls such as `vkGetPhysicalDeviceFeatures2`, `vkGetPhysicalDeviceProperties2`,
`vkCreateDevice` and `vkCreateInstance` when their extension is denied.

Limitation: filtering walks the pNext chains directly reachable from command
parameters (including arrays of top-level structs).  It does not recursively
descend through nested pointers inside a struct (for example
`VkGraphicsPipelineCreateInfo::pStages[i].pNext`).  Denied extensions are
platform window-system/misc extensions that normal Android apps do not use, so
this is a defensive gap rather than a known failure.

### Extension allow/deny policy

`EXTENSION_ALLOW` and `EXTENSION_DENY` are emitted as sorted arrays of
NUL-terminated byte strings.  Default policy:

* Allow: every extension in vk.xml with `supported` containing `vulkan`
  (including multi-API `vulkan,vulkansc`), plus the internal
  `VK_ANDROID_native_buffer` (which is `supported="disabled"` in vk.xml).
* Deny: extensions whose `platform` is not Android/Linux-compatible
  (`win32`, `xlib`, `xcb`, `wayland`, `metal`, `ios`, `macos`, `ggp`, `fuchsia`,
  `qnx`, `ohos`, `directfb`, `ubm`, `vi`, `screen`, `xlib_xrandr`) plus a small
  explicit list (`VK_KHR_mir_surface`, `VK_MVK_moltenvk`,
  `VK_KHR_portability_subset`, `VK_RFIVE_view_surface`, `VK_RENKU_surface`,
  `VK_ANDROID_extension_738`).  This mirrors the existing bridge's policy of not
  exposing non-Android window systems while leaving all standard compute/
  rendering extensions available.
* `STRIP_CREATE_EXTENSIONS` = `["VK_ANDROID_native_buffer"]`: this internal
  Android loader name is removed from `VkInstanceCreateInfo` /
  `VkDeviceCreateInfo` enabled-extension lists before forwarding to a desktop
  host loader (matching `vulkan_alr.c`'s `wrap_vkCreateDevice`, which strips it
  because standard ICDs do not know the name).

Filtering is applied in:

* `vkEnumerateInstanceExtensionProperties` and
  `vkEnumerateDeviceExtensionProperties`: when `pLayerName == NULL`, the
  enumeration runs the host two-call protocol into a temporary buffer (cold
  path, `Vec` only here), compacts out names not allowed or in the deny list,
  and re-implements the Vulkan capacity/`VK_INCOMPLETE` semantics.  A non-null
  layer name is passed through unfiltered (same as the old shim).
* `vkCreateInstance` and `vkCreateDevice`: the enabled-extension name list is
  temporarily replaced by a filtered stack copy (up to 128 names; `Vec`
  fallback for larger lists) and the original count/pointer fields are restored
  after the host call.  This removes denied names and
  `VK_ANDROID_native_buffer` without mutating the guest's array.
* The pNext filtering above (feature structs).

The allow/deny lists live as constants at the top of `gen_thunks.py` and can be
narrowed/expanded without touching generator logic.

## 4. Special cases

Exactly which commands receive hooks/custom bodies is listed in the coverage
JSON's `special_commands` section.  Current special kinds:

| kind | commands | behaviour |
|---|---|---|
| `gipa` | `vkGetInstanceProcAddr` | updates stored instance; returns `<name>_thunk` pointer for allowed names (including self and gdpa), null for unknown/denied names.  Does not call host gipa for lookup. |
| `gdpa` | `vkGetDeviceProcAddr` | updates stored device; returns `<name>_thunk` for allowed device-scope commands plus the two proc-addr entry points; null otherwise. |
| `enum_instance_ext`, `enum_device_ext` | extension enumeration | host call + allow/deny filter + two-call semantics as above. |
| `create_instance`, `create_device` | creation | pNext filter + enabled-extension filtering + clears/records stored instance/device on success. |
| `gralloc_usage1` | `vkGetSwapchainGrallocUsageANDROID` | optional hook; otherwise host call; if host lacks the symbol, returns `0x333` producer usage (same value as `swapchain_producer_usage()` in `vulkan_alr.c`). |
| `gralloc_usage2` | `vkGetSwapchainGrallocUsage2ANDROID` | fallback writes consumer `0`, producer `0x333`. |
| `gralloc_usage34` | supplemental `vkGetSwapchainGrallocUsage3ANDROID`, `...4ANDROID` | fallback writes usage `0x333`. |
| `signal_release_android` | `vkQueueSignalReleaseImageANDROID` | host call or hook; fallback writes `*pNativeFenceFd = -1`, returns `VK_SUCCESS`. |
| `acquire_image_android` | `vkAcquireImageANDROID` | host call or hook; fallback closes the native fence fd if >= 0 and returns `VK_SUCCESS` (does not signal supplied semaphore/fence — real frame-export wiring must supply a hook or host implementation). |
| `ahb_props`, `ahb_memory` | `vkGetAndroidHardwareBufferPropertiesANDROID`, `vkGetMemoryAndroidHardwareBufferANDROID` | hook or host call; missing host returns `VK_ERROR_EXTENSION_NOT_PRESENT`. |
| `generic` (special + hookable) | `vkQueuePresentKHR`, `vkQueueSubmit`, `vkQueueSubmit2`, `vkWaitForFences`, `vkCreateImage`, `vkDestroyImage`, `vkBindImageMemory2`, all `VkSurfaceKHR`/`VkSwapchainKHR`-touching commands, Android native-buffer/AHB extension commands, Android surface creation | optional hook; if no hook installed, normal filtered host call. |

Every special command checks `HOOKS[IDX].load(Relaxed)` first; if non-null the
hook is called with the raw `(args, ret)` thunk ABI and controls the result
entirely.  `set_hook(name, ptr)` installs one; `set_hook(name, null)` restores
default behaviour.  Hooks are intentionally generic so they can be implemented
in Rust or C without knowing generated Rust types.

### Relation to the existing frame-export path

The existing path (see `plan/PERFORMANCE.md` "Where a frame goes today") is:

1. Torch/Android Vulkan renders into swapchain images backed by
   `AHardwareBuffer`s.  `vulkan_alr.c` wraps `vkCreateImage`,
   `vkDestroyImage`, `vkBindImageMemory2` to recognise
   `VkNativeBufferANDROID` in pNext, allocate/bind ordinary host device memory,
   and remember `(image -> AHardwareBuffer)`.
2. On `vkQueueSignalReleaseImageANDROID`, `copy_image_to_native` runs a GPU
   copy into a staging buffer, waits synchronously, locks the AHardwareBuffer
   and copies pixels into it.
3. `MiniRuntime.java`'s `ImageReader` listener reads the AHardwareBuffer plane
   and atomically publishes `/dev/alr-frames/frame.rgba` (optionally through
   `FrameFilePool`).
4. `alr/manager/src/window.rs` consumes that file via inotify/rename and
   presents it through Wayland.

In direct-thunk mode the guest app still talks Android WSI, but host libvulkan
(typically a desktop ICD loader without `VK_ANDROID_native_buffer`) is called
directly.  The integration therefore needs to install hooks for the same seams
that `vulkan_alr.c` wraps:

* `vkCreateImage`, `vkDestroyImage`, `vkBindImageMemory2` — intercept
  `VkNativeBufferANDROID`, bind backing memory, track image↔AHB (and acquire the
  AHB).
* `vkGetSwapchainGrallocUsage{2,3,4}ANDROID` — return the producer usage flags
  (the built-in fallback already does).
* `vkAcquireImageANDROID`, `vkQueueSignalReleaseImageANDROID` — signal the
  acquire semaphore/fence and perform the rendered-image readback/copy into the
  AHardwareBuffer.
* `vkQueuePresentKHR` / surface and swapchain commands — route presentation
  through the same AHardwareBuffer/readback path, or (future work) a host
  Vulkan swapchain.
* `vkQueueSubmit`, `vkQueueSubmit2`, `vkWaitForFences` — optional hooks if the
  frame-export path wants to mirror the old `alr_internal_submit` /
  `alr_present_wait` bookkeeping.  In direct mode there is no socket/mutex to
  bypass, so the old internal-submit flags are not required.
* `vkGetAndroidHardwareBufferPropertiesANDROID` /
  `vkGetMemoryAndroidHardwareBufferANDROID` — hook if the Android AHB external
  memory extension is needed; otherwise they fall through to the host or return
  `VK_ERROR_EXTENSION_NOT_PRESENT`.

Memory import (`import.h` / `mapped.h` / memfd shared mappings in the old
bridge) becomes unnecessary: `vkMapMemory` returns a host pointer directly into
the shared address space.  The old dirty-tracking/shadow-copy code can be
dropped; normal Vulkan `vkFlushMappedMemoryRanges`/`vkInvalidateMappedMemoryRanges`
still apply for non-coherent memory.

## 5. Remaining integration work with the translator

1. **Thunk call ABI.** When translated guest code calls a libvulkan entry point
   (or a pointer returned by `vkGetInstanceProcAddr`), the translator must:
   capture `x0..x7`, `v0..v7` (raw bits) into a `u64` image array, copy stack
   argument words at guest `SP + 8*k` into `args[16 + k]`, allocate a `ret` slot,
   call the x86-64 `extern "C" fn(*const u64, *mut u64)` thunk, and copy `ret`
   into guest `x0`.  For commands with no parameters the array may be empty/null,
   though passing a 24-word stack array uniformly is simplest.  The translator
   should use `CommandInfo.stack_words`/`max_slot` (or simply a fixed
   `MAX_ARGS_SLOTS` buffer) to know how much stack image to provide.
2. **Indirect calls to thunk addresses.** `vkGetInstanceProcAddr` and
   `vkGetDeviceProcAddr` return real x86-64 addresses of generated `*_thunk`
   functions.  Guest code commonly stores these in a dispatch table and makes
   indirect calls.  The translator must recognise such a target as a host thunk
   (not a guest ARM64 address) and route it through the same argument-image
   trampoline as direct calls.  Practical options:
   * build a hash set/range table from the generated `COMMANDS[].thunk`
     addresses and test indirect targets against it (cold guest calls that hit
     a thunk are usually called every frame; a small sorted-address table or
     direct-mapped cache can make this fast), or
   * the translator's loader hook can allocate a guest-visible thunk stub per
     command whose address is returned instead; the stub marshals and jumps to
     the x86 thunk.
   The generated module exposes `thunk_by_name`, `command_index`,
   `command_info`, `COMMAND_COUNT` and `COMMANDS[].thunk` to support either
   approach.  Direct symbol binding at library-load time does not need this
   step.
3. **Library loading/name resolution.** The translated app's ARM64
   `libvulkan.so` dependency should bind to the thunk table (e.g. the bridge
   loader resolves Vulkan symbols to the generated thunks instead of loading an
   ARM libvulkan).  If the guest still runs the ARM Android libvulkan loader,
   handles/extension behaviour would be the guest loader's, not the host's; the
   direct-thunk model assumes host libvulkan is the only loader and handles are
   passed through unchanged.  Integration should call `set_host_proc_addrs`
   with the host loader's proc addresses if the process already holds a loader
   handle, otherwise let `ensure_host` `dlopen("libvulkan.so.1")`.
4. **Frame-export hooks.** Implement and install the hook thunks described in
   §4 (in Rust or C) before first presentation.  For a first bring-up, leave
   hooks unset and test offscreen rendering; then add swapchain/AHB hooks and
   verify pixels against the current socket bridge.  The old helper's
   `alr-vk-host` process and socket are not used in this mode.
5. **Advertise Android WSI extensions if needed.** `EXTENSION_ALLOW` includes
   `VK_KHR_surface`, `VK_KHR_swapchain`, `VK_KHR_android_surface`,
   `VK_ANDROID_native_buffer`, and
   `VK_ANDROID_external_memory_android_hardware_buffer`, but enumeration
   currently returns only names the host reports (intersected with allow/deny).
   A desktop host does not report `VK_ANDROID_native_buffer` or
   `VK_KHR_android_surface`; the frame-export integration should either provide
   them through an enumeration hook (set_hook on
   `vkEnumerateDeviceExtensionProperties` / `vkEnumerateInstanceExtensionProperties`)
   or extend the generated enumeration synthesizer to append known Android
   names with the appropriate spec versions.  This is a deliberate policy
   choice, not an accidental omission.
6. **Optional host Vulkan entry point injection / tracing.** For debugging,
   `set_host_fn` allows replacing any command's host function; `MISSING_CALLS`
   and `command_info` can be used for a fallback/diagnostic path when a command
   cannot be resolved on the host.  A future integration can downgrade an app
   to the qemu packet bridge when that counter grows, per `plan/DBT.md` §8.

## 6. Threading and performance notes

* `HOST_FNS`, `HOOKS`, stored handles and `MISSING_CALLS` are atomics; thunks are
  reentrant with only stack-local `PatchSet`/`FilteredNames` state.  Concurrent
  first calls may both resolve the same host pointer (benign).
* Hot path per call: one atomic load, one predictable null branch, argument
  loads, one indirect call through a typed function pointer, one store to
  `ret`.  No allocation, no `dyn` trait objects, no mutex, no sockets.
  `filter_struct` on common no-pNext chains costs one load and a null check.
* Only extension enumeration/CreateDevice-with->128-extensions use the heap.
* `HOST_FNS` is a flat array indexed by compile-time command id; no hash lookup
  on the call path.  Name lookup (binary search over the sorted `COMMANDS`
  table) only occurs in the proc-addr thunks, tests and configuration API.
