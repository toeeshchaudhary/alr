# ALR memory-import audit — full report

Date: 2026-12-20. Source inspection only; no build, runtime, or benchmark test was
run. I read `PERFORMANCE.md` including the Dec 20 correction (historical menu
figures are publication/acquisition only, no gameplay or native baseline), and
made no performance claims or default changes. All cited paths are inside this
directory; parent paths were not read.

Files inspected: `vulkan_alr.c`, `mapped.h`, `import.h`.
Files requested but **absent** from this directory: `dirty.h`,
`dirty_diff_test.c`. Their conclusions are UNKNOWN for that reason.

## Executive summary

- Two concrete correctness bugs were found and patched in the copies with a
  minimal diff (defaults unchanged):
  1. `mapped.h`: the non-import fallback `save_map` path never set
     `header.map_offset`, so a previous imported map's nonzero offset could make
     the guest mmap a small sealed memfd at a stale offset past EOF.
  2. `import.h`: after `vkCreateDevice` extension failure (or missing
     `vkGetDeviceProcAddr` entry point), the synthetic coherent memory type
     remained advertised and `allocate_memory` could pass that invalid synthetic
     index to the driver.
- Additional unpatched risks: fallback coherent mappings can serve stale bytes for
  GPU writes; non-coherent host-visible fallback lacks visible real host
  flush/invalidate calls; alignment relies on an assumption about the reported
  minimum; `pending_import` handoff/free cleanup lives outside these copies.
- `ALR_VK_NO_IMPORT=1` reaches the same fallback path as unsupported/failed import.
- `dirty_diff_test.c` could not be audited because it and `dirty.h` are missing.

`vulkan_alr.c` is the Android `hwvulkan` HAL shim; it includes neither `mapped.h`
nor `import.h` and contains no host memory-import code. Its only mapped GPU memory
is a coherent staging buffer (`vulkan_alr.c:851-852,863-864`) invalidated after a
fence wait (`vulkan_alr.c:1019-1026`). That invalidation is valid for coherent
memory and is unrelated to the fallback snapshot path.

Line citations below are for the delivered patched copies.

## Checklist verdicts with citations

### 1. Coherent type eligibility for `VK_EXT_EXTERNAL_MEMORY_HOST` — OK

`import.h:63-64` requires both `HOST_VISIBLE_BIT` and `HOST_COHERENT_BIT`;
`import.h:65` excludes `DEVICE_LOCAL_BIT` and `PROTECTED_BIT`; `import.h:66`
prefers `HOST_CACHED_BIT`. The extra type copies the chosen type
(`import.h:76-77`). Each allocation requires
`vkGetMemoryHostPointerPropertiesEXT` success and `memoryTypeBits` containing
`direct.real` (`import.h:142-143`). Coherence is necessary because imported
mappings skip flush/invalidate (`mapped.h:132`) and share the import memfd
(`mapped.h:82-88`). API 1.1 (`import.h:53`), alignment (`import.h:58`) and
memory-type capacity (`import.h:49,71`) are gated conservatively. The failure
gating bug is addressed by the `direct.disabled` patch (`import.h:16,49,85,93,96`).

### 2. Host pointer alignment vs `minImportedHostPointerAlignment` — RISK

`import.h:58` rejects zero or >4096 alignment but does not save the value;
`import.h:73` hardcodes `direct.align=4096`. That value rounds `allocationSize`
(`import.h:138`); the imported pointer is `pending_import.base` (`import.h:141`)
from page-aligned `mmap` (`import.h:34`). This is sound on typical Linux hosts
(page >=4096, power-of-two minimum <=4096) but is an unverified assumption: no
runtime `base % minAlignment` check, and a non-power-of-two minimum or smaller
host page would not be guaranteed. Recommended follow-up: store the reported
alignment and check/align explicitly.

### 3. Size-sealed memfd bounds — OK

Import memfd is sized with `ftruncate(f,len)` and sealed shrink/grow/seal
(`import.h:29-32`); failures close it (`import.h:31-33,35`). `len` is rounded up
and at least `allocationSize` (`import.h:137-138`). Fallback memfd is exactly
`size` bytes and sealed (`mapped.h:90-92`) after overlap validation
(`mapped.h:79-81`), with a 2 GiB cap. Guest maps `size+lead` at `offset-lead`
(`mapped.h:32-39`); imports correctly set `header.map_offset=off` (`mapped.h:86`),
and the fallback patch now forces file offset 0 (`mapped.h:102-103`). The
invariant `sizes[id] <= imports[id].len` is set outside these copies (UNKNOWN
dependency).

### 4. Offset/size validation — OK bounds, minor RISK

`mapped.h:79-81` rejects id 0/out-of-range/already-mapped, `off > sizes[id]`,
zero size, `size > sizes[id]-off`, and `size > 2 GiB`, expanding `VK_WHOLE_SIZE`
first. Subtraction is guarded after `off <= sizes[id]`, so no overflow.
`mapped.h:126-131` computes mapping-relative `off`; unsigned underflow when
`r->offset < m->offset` wraps to a huge value and is rejected by `off > m->size`.
`n > m->size-off` rejects overlong ranges safely. RISK: invalid calls use fatal
`fail()` rather than a Vulkan error; `r->size == 0` is accepted as a no-op; range
alignment is not checked here. `sizes[LIMIT]` is populated outside the copies.

### 5. Failed-import cleanup — BUG originally, patched; handoff UNKNOWN/RISK

Good paths: `make_import` closes fd on every failure (`import.h:28-37`);
`drop_import` unmaps/closes/zeroes (`import.h:21-27`); host-pointer query failure,
missing memory-type bit, and `vkAllocateMemory` failure drop the pending import,
clear `ci.pNext`, restore size, and retry ordinary allocation
(`import.h:151-155`). `create_buffer` falls back to non-external creation if
external creation fails (`import.h:119-122`).

Original BUG: `create_device` fallback on extension failure (`old import.h:92-93`)
and missing proc address (`old import.h:94-97`) left `direct.phys/extras` active;
`memory_types` kept advertising the extra type (`import.h:75-78`) and
`allocate_memory` passed the synthetic index straight to the driver when
`query==NULL || device!=dev`. Patched with `direct.disabled` and by translating a
stale synthetic index to `direct.real` (`import.h:130-135`).

Remaining UNKNOWN/RISK: `pending_import` is still populated on success
(`import.h:146-148`); the omitted wrapper must transfer it into `imports[id]` and
call `drop_import(imports[id])` on `vkFreeMemory`. Otherwise fd/mapping leaks or
double ownership occur. Partial multi-object cleanup is outside the copies.

### 6. Maps/unmaps bookkeeping — BUG originally, patched

Guest: `receive_fd` validates tag `M`, truncation flag 8, cmsg length 20, level
`SOL_SOCKET`, type `SCM_RIGHTS`, and a valid fd (`mapped.h:23-25`). `control.len`
is `cmsg_len`, not `msg_controllen`, so it is correct on LP64. `mirror` rejects
duplicate live views/zero id or size (`mapped.h:30`), closes the received fd
(`mapped.h:35`), and records the full mapping (`mapped.h:37-38`). `forget` unmaps
and clears `addr` (`mapped.h:41-46`); stale `size` is harmless.

Host: unique id check and validation at `mapped.h:79`; fallback maps are pushed
onto the active doubly-linked list with `prev` fixed (`mapped.h:94,100-101`) and
unlinked cleanly (`mapped.h:118-120`). Imported maps are not on the active list
(`mapped.h:85`) and release just zeroes the map (`mapped.h:116`); double release
is a no-op (`mapped.h:114-115`). `send_map_fd` closes and resets `map_fd`
(`mapped.h:74-76`).

Original BUG: fallback `save_map` (`mapped.h:90-104`) never assigned
`header.map_offset`. Because imported maps set it to nonzero `off`
(`mapped.h:86`), a later fallback map could tell the guest to mmap its
`size`-byte sealed memfd at that stale offset (`mapped.h:32-39`), beyond EOF, and
access would SIGBUS/fail. Static zero initialization hid the bug until an import
with nonzero offset had run. Patched at `mapped.h:102-103`.

Residual RISK: if `fail()` returns rather than terminating, failure at
`mapped.h:91-92` or `mapped.h:97` leaves `map_fd`/partial `mapping[id]` state
uncleaned; `fail()` is not in the supplied copies.

### 7. Non-coherent flush and invalidate handling — RISK / UNKNOWN

Imported mappings are coherent by construction (`import.h:63-64`), so the early
return in `sync_range` (`mapped.h:132`) is correct. Fallback upload calls
`upload_changes` (`mapped.h:106-107`); download copies `m->gpu -> m->shared` and
refreshes `shadow` (`mapped.h:133-135`). No code in the supplied files calls the
real device's `vkFlushMappedMemoryRanges` or `vkInvalidateMappedMemoryRanges`.
Unless the omitted caller issues them around these helpers, non-coherent
host-visible memory can lose CPU writes to the GPU or fail to see GPU writes on
the CPU. UNKNOWN because the host wrapper is absent. `upload_changes` behavior
is also UNKNOWN because `dirty.h` is absent (`mapped.h:51`). `vulkan_alr.c`
only invalidates its own coherent staging buffer (`vulkan_alr.c:851-852,1019-1026`).

### 8. GPU-written bytes visibility — BUG in coherent fallback, RISK non-coherent

Imported mappings share coherent physical pages (`import.h:34,140-146`;
`mapped.h:82-88`), so GPU writes are immediately visible: OK. Fallback mappings
put the guest on a separate `shared` snapshot memfd (`mapped.h:95-99`); GPU
writes only enter `shared` via an explicit `sync_range` download
(`mapped.h:133-135`). With `ALR_VK_NO_IMPORT=1`, unsupported import, or failed
import allocation, original coherent memory types remain exposed and a conforming
app may legally read without invalidate, getting stale data. There is no GPU
dirty tracking or per-submit/fence refresh in `mapped.h`. This is not patched
because a safe fix requires wrapper-level visibility/synchronization changes.
Non-coherent correctness additionally depends on item 7's missing real host
invalidate. The initial snapshot read (`mapped.h:98`) similarly lacks a host
invalidate for non-coherent memory.

### 9. Fallback snapshot scans / dirty-range tracking — UNKNOWN (dirty.h absent); ranges OK

- Initial map copies only `[off, off+size)` from `gpu` into `shared` and
  `shadow` (`mapped.h:98-99`), not the whole allocation; bytes outside the
  mapping are inaccessible to the guest.
- `flush_all` scans the full `m->size` of every active fallback map
  (`mapped.h:109-110`); imports are never in that list (`mapped.h:85`).
- `release_map(id, upload)` uploads the full mapping when requested
  (`mapped.h:117`).
- `sync_range` uploads/downloads only the requested mapping-relative subrange;
  download also updates `shadow` so GPU bytes are not re-uploaded
  (`mapped.h:128-136`).
- CPU dirty detection depends entirely on `upload_changes` comparing `shared`
  against `shadow` and updating `shadow`; `dirty.h` is missing, so missed CPU
  writes from coarse/stale tracking cannot be ruled out. GPU writes are not
  tracked by `mapped.h` at all, so only explicit invalidate/download observes
  them; coherent fallback can miss them (item 8). A blind upload could overwrite
  GPU writes with stale `shared` bytes, but that depends on missing
  `upload_changes`.

### 10. `ALR_VK_NO_IMPORT=1` fallback comparison — OK

`import.h:40` returns 0 from `has_import`, leaving `direct.phys` unset
(`import.h:50`), so no extra type is added (`import.h:75`), device creation takes
the ordinary path (`import.h:85-86`), `importable_buffer` returns 0
(`import.h:101`), `create_buffer` creates a normal buffer (`import.h:113-122`),
`allocate_memory` allocates the real type (`import.h:130-131`), `imports[id]`
stays empty, and `save_map` takes the fallback memfd snapshot path
(`mapped.h:90-104`). This matches unsupported/failed-import fallback. The
`header.map_offset` patch now prevents an earlier imported map from poisoning
this path too.

### 11. `dirty_diff_test.c` oracle assumptions — UNKNOWN (file absent)

Neither `dirty_diff_test.c` nor `dirty.h` is in this directory, and reading
parent paths is forbidden. I cannot determine its assumptions or state whether
it catches a missed write. It would need to verify GPU-side bytes after CPU
writes independently of `shadow`, guest-visible bytes after GPU writes without
relying on the implementation, nonzero map offsets, repeated flush/invalidate,
coherent fallback without invalidate, and release-with-upload. The test should
also be checked so a deliberately skipped byte upload or missed shadow update
fails. This remains open.

## Patch (unified diff applied to the copies)

No defaults changed; no new environment option; success paths unchanged.

```diff
--- mapped.h.orig
+++ mapped.h
@@ -99,6 +99,8 @@
     memcpy(m->shadow,m->shared,size);
     if (active) active->prev=m;
     active=m;
+    /* This memfd holds only the mapped slice starting at file offset 0. */
+    header.map_offset=0;
     *ptr=(void*)size;
 }
 static void flush_bytes(Map *m,size_t off,size_t size) {
--- import.h.orig
+++ import.h
@@ -13,7 +13,7 @@
 static struct {
     VkPhysicalDevice phys;
     VkDevice device;
-    unsigned real, extra, visible;
+    unsigned real, extra, visible, disabled;
     size_t align;
     PFN_vkGetMemoryHostPointerPropertiesEXT query;
 } direct;
@@ -46,7 +46,7 @@
     return 0;
 }
 static void memory_types(VkPhysicalDevice phys,VkPhysicalDeviceMemoryProperties *p) {
-    if (p->memoryTypeCount>=VK_MAX_MEMORY_TYPES) return;
+    if (direct.disabled || p->memoryTypeCount>=VK_MAX_MEMORY_TYPES) return;
     if (!direct.phys && has_import(phys)) {
         VkPhysicalDeviceProperties props;
         vkGetPhysicalDeviceProperties(phys,&props);
@@ -82,7 +82,7 @@
     VkPhysicalDeviceMemoryProperties mem;
     vkGetPhysicalDeviceMemoryProperties(phys,&mem);
     memory_types(phys,&mem);
-    if(direct.phys!=phys || direct.device || info->enabledExtensionCount>=128)
+    if(direct.phys!=phys || direct.device || direct.disabled || info->enabledExtensionCount>=128)
         return vkCreateDevice(phys,info,cb,dev);
     const char *names[129];
     VkDeviceCreateInfo ci=*info;
@@ -90,10 +90,11 @@
     names[ci.enabledExtensionCount++]=VK_EXT_EXTERNAL_MEMORY_HOST_EXTENSION_NAME;
     ci.ppEnabledExtensionNames=names;
     VkResult rc=vkCreateDevice(phys,&ci,cb,dev);
-    if(rc!=VK_SUCCESS)return vkCreateDevice(phys,info,cb,dev);
-    direct.device=*dev;
+    if(rc!=VK_SUCCESS){ direct.disabled=1; return vkCreateDevice(phys,info,cb,dev); }
     direct.query=(PFN_vkGetMemoryHostPointerPropertiesEXT)vkGetDeviceProcAddr(
         *dev,"vkGetMemoryHostPointerPropertiesEXT");
+    if(!direct.query){ direct.disabled=1; return rc; }
+    direct.device=*dev;
     return rc;
 }
 static int importable_buffer(VkDevice device,const VkBufferCreateInfo *info) {
@@ -126,10 +127,12 @@
 }
 static VkResult allocate_memory(VkDevice dev,const VkMemoryAllocateInfo *info,
                                 const VkAllocationCallbacks *cb,VkDeviceMemory *out) {
-    if(!direct.query || direct.device!=dev || info->memoryTypeIndex!=direct.extra)
+    if(info->memoryTypeIndex!=direct.extra)
         return vkAllocateMemory(dev,info,cb,out);
     VkMemoryAllocateInfo ci=*info;
     ci.memoryTypeIndex=direct.real;
+    if(!direct.query || direct.device!=dev)
+        return vkAllocateMemory(dev,&ci,cb,out);
     size_t size=info->allocationSize;
     if (!info->pNext && size && size<=(1UL<<31) &&
         make_import(&pending_import,(size+direct.align-1)&~(direct.align-1))) {
```

## How to test

1. Map an imported allocation at offset 0 and a nonzero page-aligned offset,
   verify guest/host/GPU bytes and unmaps. Then map a fallback allocation (or
   run with `ALR_VK_NO_IMPORT=1`) after a nonzero-offset import; read/write the
   whole range to catch stale `header.map_offset`/SIGBUS.
2. Exercise the import success path, host-pointer query failure, failed
   `vkAllocateMemory`, and (mockable) extension-create failure/null proc lookup;
   verify no synthetic type remains advertised, cached synthetic index maps to the
   real type, and fd/mapping counts return to baseline after `vkFreeMemory`.
3. Test non-coherent host-visible fallback flush/invalidate both directions with
   real host calls, and test coherent fallback after GPU writes without calling
   invalidate to confirm the item 8 stale-read bug.
4. Supply/read `dirty.h` and `dirty_diff_test.c`; verify negative tests for a
   skipped byte upload, missed shadow update, and missed GPU write.

## Remaining work

- Decide and implement a safe wrapper-level fix for coherent fallback
  GPU-written visibility (item 8) and for real Vulkan flush/invalidate of
  non-coherent fallback memory (item 7); keep opt-in until measured.
- Verify omitted host wrapper invariants: `sizes[]` population,
  `pending_import` transfer, `drop_import` on free, `fail()` behavior.
- Replace hardcoded alignment assumption with actual
  `minImportedHostPointerAlignment` check.
- Audit `dirty.h` and `dirty_diff_test.c` when supplied; no claim can be made now
  that the oracle catches a missed write.
- No performance measurements or claims were made; the lead builds and measures.
