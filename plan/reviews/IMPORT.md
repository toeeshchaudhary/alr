# Memory-import audit (source inspection only)

Scope: `vulkan_alr.c`, `mapped.h`, `import.h` in this directory. Line citations are
for the delivered (patched) copies; changed lines were shifted by the small patches
at the end. `dirty.h` and `dirty_diff_test.c` are **not present** in this directory;
no parent path was read.

`vulkan_alr.c` is the Android `hwvulkan` HAL shim and contains no host memory-import
or `mapped.h`/`import.h` code (it includes neither header). Its only mapped GPU
memory is the coherent staging buffer (`vulkan_alr.c:851-852`, `863-864`), invalidated
after a fence wait (`vulkan_alr.c:1019-1026`). It therefore does not change the
verdicts below, which come from `mapped.h` and `import.h`.

## Verdicts

| Area | Verdict |
|---|---|
| Coherent type eligibility | OK (failure gating fixed by patch) |
| Host pointer alignment vs `minImportedHostPointerAlignment` | RISK |
| Size-sealed memfd bounds | OK |
| Offset/size validation | OK (minor RISK notes) |
| Failed-import cleanup | BUG (fixed by patch; handoff still UNKNOWN) |
| Maps/unmaps bookkeeping | BUG (fixed by patch) |
| Non-coherent flush/invalidate handling | RISK / UNKNOWN |
| GPU-written bytes visibility | BUG (coherent non-import fallback); RISK for non-coherent |
| Fallback snapshot scans / dirty tracking | UNKNOWN for dirty tracking; scan ranges OK |
| `ALR_VK_NO_IMPORT=1` fallback equivalence | OK |
| `dirty_diff_test.c` oracle | UNKNOWN (files absent) |

## 1. Coherent type eligibility for `VK_EXT_EXTERNAL_MEMORY_HOST`

**Verdict: OK** (after patch).

- `import.h:63-64` requires both `HOST_VISIBLE_BIT` and `HOST_COHERENT_BIT`;
  `import.h:65` excludes `DEVICE_LOCAL_BIT` and `PROTECTED_BIT`; `import.h:66`
  prefers `HOST_CACHED_BIT`. The synthetic type copies the selected real type's
  properties (`import.h:76-77`), so the extra type remains coherent/visible.
- Per allocation, `import.h:142-143` requires
  `vkGetMemoryHostPointerPropertiesEXT` to succeed and `hp.memoryTypeBits` to
  include `direct.real`. This is the right check that the driver accepts the host
  pointer on the chosen type.
- Coherence is required because imported mappings skip flush/invalidate
  (`mapped.h:132`) and map the import memfd directly (`mapped.h:82-88`).
- Conservative gates: `import.h:53` requires API 1.1; `import.h:58` rejects unknown
  or >4096 alignment; `import.h:49` refuses when all 32 memory types are used.
- Previously, `memory_types` kept appending the extra type after extension/device
  setup failure (see item 5). The patch adds `direct.disabled` (`import.h:16,49,85,93,96`).

## 2. Host pointer alignment against `minImportedHostPointerAlignment`

**Verdict: RISK.**

- `import.h:58` rejects `minImportedHostPointerAlignment == 0` or `> 4096`, but
  does not retain the reported value; `import.h:73` hardcodes `direct.align=4096`.
- `direct.align` is used only to round `allocationSize` up (`import.h:138`). The
  pointer actually imported is `pending_import.base` (`import.h:141`), returned by
  page-aligned `mmap` (`import.h:34`). On a host with a 4096-byte (or larger) page
  and a power-of-two minimum alignment <= 4096, the base is aligned correctly.
- There is no explicit `base % minImportedHostPointerAlignment` assertion, and a
  non-power-of-two minimum <= 4096, or a host page smaller than the minimum, would
  not be guaranteed by the hardcoded value. Use of the actual reported alignment
  (or an explicit check) would remove this assumption.

## 3. Size-sealed memfd bounds

**Verdict: OK.**

- Import memfd: `ftruncate(f,len)` then seals shrink/grow/seal
  (`import.h:29-32`), so its size cannot change. `len` is rounded up to 4096 and at
  least the requested allocation size (`import.h:137-138`). Failure paths close the
  fd (`import.h:31-33,35`).
- Mapping memfd: fallback creates a memfd of exactly `size` bytes and seals it
  (`mapped.h:90-92`), after validating `size` against the allocation bounds
  (`mapped.h:79-81`). `size` is capped at 2 GiB (`mapped.h:81`).
- Guest maps a received fd with length `size+lead` at `offset-lead`
  (`mapped.h:32-39`), so it must be given the correct file offset. For imports the
  fd holds the whole allocation and `header.map_offset=off` is correct
  (`mapped.h:86`). For fallback the memfd holds only the mapped slice starting at
  file offset 0; the original code failed to set `header.map_offset` at all (see
  item 6, patched at `mapped.h:102-103`).
- The invariant that `sizes[id] <= imports[id].len` is maintained outside these
  copies; if violated, the imported mmap could exceed the sealed file. UNKNOWN
  dependency.

## 4. Offset/size validation

**Verdict: OK** bounds; minor RISK notes.

- `mapped.h:79` rejects `id==0`, `id>=LIMIT`, an already-mapped id, and
  `off>sizes[id]`. `mapped.h:80` expands `VK_WHOLE_SIZE`. `mapped.h:81` rejects
  zero size, any `size > sizes[id]-off`, and `size > 2 GiB`. These checks are
  overflow-safe because `off<=sizes[id]` precedes the subtraction.
- `mapped.h:126-131`: `off = r->offset - m->offset` can underflow unsigned when
  `r->offset < m->offset`, but the wrapped value is huge and is rejected by
  `off > m->size` on line 129. `n > m->size-off` on line 131 rejects overlong
  ranges without overflow.
- RISK: invalid ranges call `fail()` (fatal in the helper) rather than returning a
  Vulkan error. `r->size == 0` is accepted as a zero-length no-op (line 130-136),
  and range alignment (`nonCoherentAtomSize`) is not checked here. `sizes[LIMIT]`
  is declared at `mapped.h:60` but populated/set outside the supplied files.

## 5. Failed-import cleanup (partial imports, host-pointer query failures)

**Verdict: BUG originally; fixed for device setup. Handoff still UNKNOWN/RISK.**

- Good: `make_import` closes the fd on every creation failure (`import.h:28-37`).
  `drop_import` unmaps and closes and zeroes the record (`import.h:21-27`). If
  `vkGetMemoryHostPointerPropertiesEXT` fails, rejects the type, or
  `vkAllocateMemory` fails, `import.h:151-154` drops the pending import, clears
  `ci.pNext`, restores the original size, and falls through to an ordinary
  allocation (`import.h:155`). `create_buffer` falls back to a non-external buffer
  if external buffer creation fails (`import.h:119-122`).
- **Original BUG:** on `vkCreateDevice` failure with the added extension,
  `create_device` fell back to the original device without disabling the probe
  state; if the extension succeeded but `vkGetDeviceProcAddr` returned NULL, the
  state was also left usable. `memory_types` would keep exposing the synthetic
  extra type (`import.h:75-78`), and `allocate_memory` would pass the synthetic
  index straight to the driver when `query==NULL || device!=dev` (old
  `allocate_memory` first condition). Fixed by the `disabled` flag
  (`import.h:16,49,85,93,96`) and by substituting `direct.real` for `direct.extra`
  on the fallback path (`import.h:130-135`).
- Remaining UNKNOWN/RISK: on success `pending_import` is not cleared
  (`import.h:146-148`); the omitted wrapper must move it into `imports[id]` exactly
  once, and must call `drop_import(imports[id])` on `vkFreeMemory`. Failure to do
  so would leak an fd/mapping. Partial multi-buffer/page imports are not in the
  supplied files.

## 6. Maps/unmaps bookkeeping

**Verdict: BUG originally; fixed.**

- Guest: `receive_fd` validates the `M` tag, `MSG_CTRUNC` (flag 8), `cmsg_len`
  (`control.len==20`), `SOL_SOCKET`, `SCM_RIGHTS`, and a non-negative fd
  (`mapped.h:23-25`). Note `control.len` is `cmsg_len`; `msg_controllen` is not
  compared to 20, so the 64-bit `CMSG_SPACE` size is not a bug. `mirror` rejects
  duplicate live views and zero id/size (`mapped.h:30`), closes the fd on all
  paths after receipt (`mapped.h:35`), and records the whole mmap for `forget`
  (`mapped.h:37-38,41-46`). `forget` resets `addr` but not `size` (harmless while
  `addr==0` gates remap).
- Host: uniqueness and validity are checked at `mapped.h:79`; fallback maps are
  inserted at the active-list head with `prev` fixed up (`mapped.h:94,100-101`)
  and unlinked correctly on release (`mapped.h:118-120`). Imported maps are not
  placed on the active list (`mapped.h:85`) and `release_map` just zeroes them
  (`mapped.h:116`), leaving the import owned by `imports[id]`. Double release is a
  no-op (`mapped.h:114-115`).
- **Original BUG:** the fallback branch of `save_map` (`mapped.h:90-104`) never
  assigned `header.map_offset`. Since `header.map_offset` is global and is set to
  a possibly nonzero `off` by an earlier imported map (`mapped.h:86`), a later
  fallback map could tell the guest to mmap its sealed `size`-byte memfd at that
  stale offset (`mapped.h:32-39`), outside EOF (SIGBUS/failure). If no import had
  ever run, static zero initialization happened to mask it. Patched by explicitly
  setting `header.map_offset=0` at `mapped.h:102-103`.
- RISK if `fail()` ever returns rather than terminating: failure after
  `map_fd` creation (`mapped.h:91-92`) or after `mmap` failure (`mapped.h:97`)
  leaves `map_fd`/partial `mapping[id]` state uncleaned. `fail()` semantics are not
  in the supplied copies. `send_map_fd` closes and clears `map_fd` on success
  (`mapped.h:74-76`).

## 7. Non-coherent flush and invalidate handling

**Verdict: RISK / UNKNOWN (depends on omitted host wrapper).**

- Imported memory is always coherent by type selection (`import.h:63-64`), so the
  early return in `sync_range` (`mapped.h:132`) is correct: flush/invalidate are
  valid no-ops on coherent imported mappings backed by the same physical pages.
- Fallback upload calls `upload_changes(m->gpu+off, m->shared+off, m->shadow+off, size)`
  (`mapped.h:106-107`), and download copies `m->gpu -> m->shared` and refreshes
  `shadow` (`mapped.h:133-135`). There is **no** call in `mapped.h` to the real
  device's `vkFlushMappedMemoryRanges` or `vkInvalidateMappedMemoryRanges`. If the
  omitted caller does not issue those real Vulkan calls, non-coherent host-visible
  original memory is wrong: CPU writes may not reach the GPU, and CPU reads may
  miss GPU writes. The host wrapper is not in this directory, so whether it calls
  them externally is UNKNOWN. `vulkan_alr.c:1019-1026` invalidates only its own
  coherent staging buffer (`vulkan_alr.c:851-852`) and is not this path.
- `upload_changes` itself is from the missing `dirty.h` (`mapped.h:51`), so its
  shadow-update behavior cannot be verified here.

## 8. GPU-written bytes visibility

**Verdict: BUG for coherent fallback; RISK for non-coherent.**

- Imported mappings: the guest and host share the imported coherent allocation
  (`import.h:34,140-146`; `mapped.h:82-88`); GPU-written bytes are directly
  visible. OK.
- Fallback mappings: GPU writes go to `m->gpu`; the guest reads a separate
  `m->shared` snapshot memfd (`mapped.h:95-99`). GPU bytes reach `shared` only via
  `sync_range(..., download)` (`mapped.h:133-135`). For non-coherent memory Vulkan
  requires invalidate before reads, so explicit invalidate can work if the real
  host invalidate is also issued (see item 7). But when import is disabled
  (`ALR_VK_NO_IMPORT=1`), unsupported, or an import allocation failed, original
  coherent memory types remain exposed; a conforming app may read coherent mapped
  memory without ever calling invalidate, and will read stale `shared` bytes. No
  GPU dirty tracking exists in `mapped.h` to refresh on submission/fence. This is
  a real correctness hole in the fallback design, not patched here because it
  requires a wrapper-level synchronization/visibility change.
- The initial snapshot `memcpy(m->shared,m->gpu,size)` (`mapped.h:98`) also reads
  `m->gpu` without a host invalidate for non-coherent memory.

## 9. Fallback snapshot scans and dirty tracking

**Verdict: UNKNOWN for dirty tracking (`dirty.h` absent); scan range behavior is OK.**

What is copied/scanned in `mapped.h`:

- On first map, only the requested mapping slice `[off, off+size)` is copied from
  `gpu` into `shared` and `shadow` (`mapped.h:98-99`). Bytes of the allocation
  outside the mapped slice are not copied; they are not guest-accessible through
  this mapping. Re-mapping re-snapshots the current slice.
- `flush_all` walks the active list (fallback maps only; imports are never on it,
  `mapped.h:85`) and calls `flush_bytes` for the full `m->size` of every map
  (`mapped.h:109-110`).
- `release_map(id, upload)` uploads the full mapping if `upload` is set
  (`mapped.h:117`).
- `sync_range` uploads (`download==0`) or copies down (`download!=0`) only the
  requested subrange relative to `m->offset` (`mapped.h:128-136`); download also
  resets `shadow` over that subrange so later flushes do not re-upload GPU bytes.
- Full-range scans can observe CPU changes only if `upload_changes` compares
  `shared` against `shadow` and updates `shadow` for every dirty byte. Because
  `dirty.h` is absent, whether dirty-range tracking can miss CPU writes (e.g.
  failing to update `shadow`, coarse tracking, or range bookkeeping) is UNKNOWN.
  GPU writes are not tracked at all by `mapped.h`; they are only pulled in by an
  explicit download. Thus fallback tracking can miss GPU writes under coherent
  semantics and, if the real invalidate is omitted, under non-coherent semantics.
  A flush that copies unchanged bytes could also overwrite GPU writes with stale
  `shared` data, but that depends on the missing `upload_changes`.

## 10. `ALR_VK_NO_IMPORT=1` fallback equivalence

**Verdict: OK.**

- `has_import` returns 0 when `ALR_VK_NO_IMPORT` is set (`import.h:40`), so
  `direct.phys` is never set (`import.h:50`), `memory_types` adds no extra type
  (`import.h:75`), and `create_device` takes the ordinary path (`import.h:85-86`).
  `importable_buffer` rejects because `direct.device==0` (`import.h:101`), so
  `create_buffer` creates ordinary buffers with `eligible=0` (`import.h:113-122`).
  `allocate_memory` allocates the driver's real type (`import.h:130-131`) and
  `imports[id]` is never populated, so `save_map` takes the non-import memfd
  snapshot path (`mapped.h:90-104`). This reaches the same fallback behavior as an
  unsupported extension, rejected alignment, or failed import allocation.
- After the `header.map_offset` patch, fallback maps always request file offset 0
  regardless of prior imports; before the patch, a prior imported map could poison
  the NO_IMPORT fallback's stale `header.map_offset`.

## 11. `dirty_diff_test.c` oracle assumptions

**Verdict: UNKNOWN — file absent.**

`dirty_diff_test.c` and `dirty.h` are not present in this working directory (only
`vulkan_alr.c`, `mapped.h`, `import.h`, `PERFORMANCE.md`, `TASK`, `report/`).
Reading parent paths is forbidden by TASK. Therefore its oracle cannot be audited
here and I cannot state that it catches a missed write. It could only be credited
with catching a missed write if it independently checks GPU-side bytes after CPU
writes (not through the same shadow logic), guest-visible bytes after GPU writes,
nonzero map offsets, repeated flush/invalidate cycles, coherent fallback without
invalidate, and release-with-upload. Those checks remain to be verified when the
files are supplied.

## 12. Patch (smallest safe correctness fixes; defaults unchanged)

`mapped.h` — set `header.map_offset=0` for the fallback memfd whose mapped slice
starts at file offset 0. `import.h` — remember that import setup failed instead
of advertising a synthetic memory type the created device cannot allocate, and
translate a stale synthetic index to the real type. No new env switch or default
change; success paths behave as before.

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

## 13. What the lead should test

Source inspection only; no build or test was run here. Suggested checks for the
build/test harness:

1. Imported mapping at `vkMapMemory` offset 0 and nonzero aligned offset; verify
   guest bytes and GPU round-trip; then a fallback mapping (or
   `ALR_VK_NO_IMPORT=1`) after an imported nonzero-offset map; read/write the full
   range and check no SIGBUS and correct contents.
2. Force `vkCreateDevice` extension failure and null `vkGetDeviceProcAddr` path
   (mock/negative test if possible); verify no synthetic memory type is advertised
   and any cached synthetic index allocation maps to the real type rather than
   erroring.
3. Test `vkFlushMappedMemoryRanges`/`vkInvalidateMappedMemoryRanges` on non-coherent
   host-visible memory (CPU->GPU and GPU->CPU) and coherent fallback with no
   invalidate to confirm items 7–8.
4. Test failed host-pointer query and failed `vkAllocateMemory` cleanup (fd/mapping
   counts), plus `vkFreeMemory` after successful import.
5. Locate/supply `dirty.h` and `dirty_diff_test.c`; verify the oracle catches a
   deliberately skipped upload of one changed byte, missed GPU write, and missed
   shadow update.

## 14. Remaining work / risks

- Fix or wrap fallback coherent GPU-byte visibility (item 8) and ensure real
  Vulkan flush/invalidate calls surround non-coherent fallback sync (item 7).
- Verify `pending_import` handoff and `drop_import` on free in the omitted host
  wrapper; `sizes[]` population; `fail()` semantics; alignment uses actual
  `minImportedHostPointerAlignment`.
- Audit `dirty.h` and `dirty_diff_test.c` when available.
- No performance claim is made. The fallback full-range scans (`mapped.h:109-110`)
  and shadow copies remain as-is; any optimization must keep correctness and be
  opt-in.
