# vkthunk report

**Task:** replace the socket-based Vulkan packet bridge for translated ARM64
guests with direct thunks to the host libvulkan.  Standalone Python 3 generator
(no Cargo crate, no external crates).  All files live in
`alr/tachyon/vkthunk/`.

## Files

| file | purpose |
|---|---|
| `gen_thunks.py` | reads `vk.xml`, classifies every command, emits `vkthunks.rs` (Rust, std only), extension policy, pNext/extension filtering, special hooks, coverage JSON. |
| `tests/test_vkthunk.py` | Python unittest suite: runs generator, checks invariants + coverage, compiles generated Rust with `rustc`, runs a Rust dummy-host harness exercising thunks, and cross-checks struct layouts with `gcc`/`vulkan_core.h` when available. |
| `DESIGN.md` | architecture, ABI contract, classification/policy, frame-export integration, remaining translator integration work. |
| `REPORT.md` | this file. |

## Generate

```sh
cd alr/tachyon/vkthunk
python3 gen_thunks.py /usr/share/vulkan/registry/vk.xml -o /tmp/vkthunks.rs \
        --coverage /tmp/vkthunk-coverage.json
# or --print-coverage to print the JSON report to stderr
```

`ALR_VK_XML` / `VK_XML` or the first positional argument can point at a
different registry.  Default fallback is `/usr/share/vulkan/registry/vk.xml`.

## What is implemented

### Generated Rust module (`vkthunks.rs`)

* One `pub unsafe extern "C" fn <vkName>_thunk(args: *const u64, ret: *mut u64)`
  per entry point (874 today: 764 canonical `vk.xml` commands + 108 aliases + 2
  supplemental Android gralloc commands).  The `args` contract is the documented
  AAPCS64 register+stack image: `args[0..8]` = `x0..x7`, `args[8..16]` = raw
  `v0..v7` (float in low 32 bits), `args[16..]` = stack words at guest `SP+8*i`.
  Generated code unpacks each parameter from its AAPCS64 slot; host SysV calls
  are emitted as a typed `unsafe extern "C" fn(...)` pointer call.  Pointers and
  Vulkan structs pass straight through.
* `pub struct CommandInfo { name, class, scope, allowed, thunk, stack_words,
  max_slot, alias_of }` and sorted `pub static COMMANDS: &[CommandInfo]`.
* Per-command cached host pointer in static `HOST_FNS` atomics; lazy resolution
  is cold and uses `dlsym` (`RTLD_DEFAULT`/dlopen `libvulkan.so.1`/`libvulkan.so`)
  and `vkGetInstanceProcAddr`/`vkGetDeviceProcAddr` based on command scope
  (global, `VkInstance` arg0, stored instance, `VkDevice` arg0, stored device).
  Alias fallback retries the canonical name.  Missing symbols return
  `VK_ERROR_EXTENSION_NOT_PRESENT` (low 32 bits `0xfffffff9`) for `VkResult`
  commands and zero otherwise; `MISSING_CALLS` counts them.
* Classification constants and data: `CLASS_PASSTHROUGH`,
  `CLASS_PNEXT_FILTER`, `CLASS_HANDLE_REMAP` (currently 0 commands),
  `CLASS_SPECIAL`; scope constants.
* Extension policy: sorted NUL-terminated `EXTENSION_ALLOW` (456 names),
  `EXTENSION_DENY` (31 names), `STRIP_CREATE_EXTENSIONS`
  (`VK_ANDROID_native_buffer`), and `DENIED_STYPES` (74 `VkStructureType`
  values derived from denied extensions).
* Extension enumeration filtering for
  `vkEnumerateInstanceExtensionProperties`/`vkEnumerateDeviceExtensionProperties`
  preserving the two-call/capacity/`VK_INCOMPLETE` protocol (non-null layer name
  passes through unfiltered); enabled-extension-list filtering for
  `vkCreateInstance`/`vkCreateDevice` with restored guest fields.
* pNext-chain filtering for denied extension structs on all struct-pointer
  parameters that have a pNext member, including arrays using vk.xml `len`
  (including pointer-to-count capacity params).  Unlinks denied sTypes before
  the host call, restores the guest chain after (stack `PatchSet`, no
  allocation, bounded at 32 unlinks per call).  Covers feature structs in
  `VkDeviceCreateInfo`/`VkPhysicalDeviceFeatures2` etc.
* Special cases with per-command optional hooks (`set_hook`):
  * `vkGetInstanceProcAddr` / `vkGetDeviceProcAddr` return thunk trampolines
    (`gdpa` returns device-scope commands + the two proc-addr thunks; unknown or
    denied-extension commands return null).
  * `vkCreateInstance` / `vkCreateDevice` record stored instance/device.
  * Android `vkGetSwapchainGrallocUsageANDROID`, `...2ANDROID`, supplemental
    `...3ANDROID`/`...4ANDROID`, `vkAcquireImageANDROID`,
    `vkQueueSignalReleaseImageANDROID`, `vkGetAndroidHardwareBufferPropertiesANDROID`,
    `vkGetMemoryAndroidHardwareBufferANDROID` with built-in fallbacks matching
    the existing `vulkan_alr.c` shim where the host lacks the symbol
    (producer usage `0x333`, release fence `-1`, etc.).
  * `vkQueuePresentKHR`, `vkQueueSubmit`, `vkQueueSubmit2`, `vkWaitForFences`,
    `vkCreateImage`, `vkDestroyImage`, `vkBindImageMemory2`, every surface /
    swapchain command, and Android native-buffer/AHB extension commands are
    hookable special commands (default: filtered direct host call) so the
    existing AHardwareBuffer/readback frame-export path can plug in.
* Public runtime/configuration API: `set_host_proc_addrs`, `set_host_fn`,
  `set_hook`, `thunk_by_name`, `command_index`, `command_info`,
  `host_fn_by_name`, `set_stored_instance`/`set_stored_device`,
  `stored_instance`/`stored_device`, `missing_call_count`, `reset_cache`,
  `class_name`, `CommandInfo`/`COMMANDS`/`COMMAND_COUNT`, `MAX_ARGS_SLOTS`,
  `VkExtensionProperties`, extension/deny tables and `DENIED_STYPES`.

### Generator

* Pure stdlib Python 3; parses `vk.xml` types, commands, aliases, features and
  extensions; computes enum values (including extension offset formula), sType
  values and C struct layouts (verified against `vulkan_core.h` for all 1170
  pNext-bearing structs present in the system header with zero mismatches).
* Handles API-specific struct members/params (`api="vulkan,vulkanbase"` vs
  `vulkansc`) so Vulkan SC duplicates are not included.
* Emits deterministic sorted output (commands and extension tables sorted for
  binary search); includes XML hash in header.
* `--coverage` writes JSON with commands per class/scope, special kinds,
  allowed/denied counts, denied extension list, max args slots.

## Coverage (current `/usr/share/vulkan/registry/vk.xml`, sha256 `c063bcdb…`)

| class | commands |
|---|---:|
| passthrough | 382 |
| pnext_filter | 418 |
| handle_remap | 0 |
| special | 74 |
| **total** | **874** (108 aliases, 2 supplemental, 70 denied-ext-only allow=false) |

* scopes: global 4, instance_arg0 29, instance_stored 96, device_arg0 404,
  device_stored 341.
* allowed extensions 456, denied extensions 31, denied sTypes 74.
* commands that filter pNext (normal class or special with filter params): 461.
* special kinds: generic 60, gipa 1, gdpa 1, enum_instance_ext 1,
  enum_device_ext 1, create_instance 1, create_device 1, gralloc_usage1 1,
  gralloc_usage2 1, gralloc_usage34 2, signal_release_android 1,
  acquire_image_android 1, ahb_props 1, ahb_memory 1.
* max args slots 23 (`16 + 7` stack words for `vkCmdTraceRaysNV`).

## Tests and results

Command:

```sh
cd alr/tachyon/vkthunk
python3 tests/test_vkthunk.py
```

Result: **5/5 tests pass** (`Ran 5 tests ... OK`, rustc 1.100.1, Python 3.14.10,
gcc present).  Details:

1. `test_coverage_report_classes` — checks total/class sums, non-empty
   passthrough/pnext_filter/special, zero handle_remap, special commands include
   proc-addr, present, gralloc, AHB entries, supplemental commands present.
2. `test_source_invariants` — 874 `*_thunk(args:*const u64, ret:*mut u64)`
   signatures, required API/extension tables present, float args use v-register
   slots `8..10`, stack args use slots `16..22`, no `dyn` dispatch.
3. `test_compiles_with_rustc` — generated module compiles as an optimized
   `--crate-type lib` rlib with rustc.
4. `test_runtime_harness` — compiles and runs a Rust harness with a tiny dummy
   host function table and asserts:
   * GP/FP/stack argument mapping (`vkCmdSetDepthBias` floats in v-slots,
     `vkCmdTraceRaysNV` 15 args with stack words);
   * pointer pass-through and negative `VkResult` low-32 encoding;
   * single-struct and array pNext filtering + restore (allowed head / denied
     middle / allowed tail);
   * instance and device extension enumeration filtering, count query, capacity
     one `VK_INCOMPLETE`, layer-name passthrough;
   * `vkCreateDevice` extension list filtering (denied + stripped native buffer
     removed), pNext filtering, field restoration and device handle tracking;
   * `vkGetInstanceProcAddr`/`vkGetDeviceProcAddr` returning thunk addresses and
     scope filtering;
   * hook install/clear on `vkQueuePresentKHR` and fallback to host call;
   * resolution through injected dummy `vkGetInstanceProcAddr`/`vkGetDeviceProcAddr`
     for global, stored-instance and stored-device commands;
   * missing-symbol fallback (`-7`), gralloc usage fallbacks, Android acquire/
     signal-release fallbacks.
5. `test_struct_sizes_match_c_header_sample` — cross-checks 51 common struct
   sizes against `gcc` + `/usr/include/vulkan/vulkan_core.h`.

Additional ad-hoc validation performed during development (not kept as part of
the suite): all 1170 pNext-bearing structs present in the system header matched
the generator's layout calculator; all 874 generated thunks compile.

## Known gaps / unfinished / untested

* **Not yet wired into the translator.** The generator, Rust module compile and
  runtime behavior with a dummy host are tested, but there is no TACHYON
  translator yet calling the thunks in this crate.  The translator must build the
  `args` image, invoke the thunk, copy `ret` back to guest `x0`, and special-case
  indirect calls to thunk addresses returned by `vkGetInstanceProcAddr`/
  `vkGetDeviceProcAddr` (see `DESIGN.md` §5).
* **No real Vulkan driver / Android WSI end-to-end test here.** Auto-resolution
  `dlopen("libvulkan.so.1")` and integration with a real host instance/device
  were not run in the unit tests; the harness uses injected dummy host functions
  and dummy proc-address resolvers.  System `libvulkan.so.1` exists on this
  machine, but no instance/swapchain test was added (would depend on an ICD).
* **Frame-export path is hooks + fallbacks, not connected yet.** AHardwareBuffer
  readback (`copy_image_to_native`), `VkNativeBufferANDROID` image/memory
  wrapping, `MiniRuntime`/`window.rs` publication and the old
  `alr_present_wait`/`alr_internal_submit` behaviour must be re-implemented as
  hook thunks and installed for the frame-export integration.  Current fallbacks
  cover gralloc usage constants and minimal acquire/release results; the
  `vkAcquireImageANDROID` fallback does not signal supplied semaphores/fences.
* **Nested pNext chains are not recursively filtered.** Only pNext chains
  directly reachable from command parameter structs/arrays are walked (feature
  structs at top level are covered).  pNext fields inside nested member structs
  (e.g. pipeline stage create-infos reached through a pointer member) are not
  filtered.
* **Extension synthesis for Android WSI.** Enumeration filters the host's
  reported extensions by allow/deny but does not add `VK_ANDROID_native_buffer`
  / `VK_KHR_android_surface` when the host (desktop loader) does not report
  them.  The allow list contains them; integration must synthesize via an
  enumeration hook or extend the generator.  `EXTENSION_ALLOW` is intentionally
  broad (all non-denied vk.xml extensions); if a narrower compatibility set like
  the old bridge's 37-name list is wanted, edit the policy constants.
* **Single stored instance/device.** Lazy resolution for instance-stored and
  device-stored commands uses one global `STORED_INSTANCE`/`STORED_DEVICE`
  (last created or last seen).  Multi-instance/multi-device apps with different
  ICDs could resolve a command pointer via the wrong device; per-device caches
  would be required for full generality.
* **`STRIP_CREATE_EXTENSIONS` strips `VK_ANDROID_native_buffer` always.** This
  matches the old desktop-ICD shim, but if the host is an Android libvulkan that
  expects the name, adjust the generator constant.
* **Handle remapping class is empty** by design.  Passing dispatchable handles
  through unchanged assumes the guest cannot observe handle values from a
  different loader; if the ARM guest still runs its own libvulkan loader rather
  than binding directly to these thunks, handles would differ.
* **`PATCH_MAX = 32`** caps restored pNext unlinks per call; chains with more
  than 32 denied nodes leave the remaining nodes linked (documented fallback).
* **No `no_std` support** in generated Rust (uses `std::sync::Once`, atomics,
  `Vec` on cold paths, `std::os::raw`).  No Cargo manifest/crate was created, per
  the standalone Python + rustc requirement.
* **Alias hook propagation**: aliases of special commands inherit the special
  kind but have their own command index/hook slot and thunk symbol.  An
  integration that installs a hook only on the canonical name will not intercept
  calls made through the alias name (install hooks on both names if needed).
