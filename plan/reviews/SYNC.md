# ALR Vulkan present-path audit and overlap experiment

Scope: `vulkan_alr.c` (HAL bridge) and `mapped.h` (guest map/import bookkeeping)
as copied here. No code changed. All line numbers refer to the copies in this
directory. Evidence cited from `PERFORMANCE.md`, including the 19–20 December
correction (menu-only logs, skipped readback worth ~1.8 FPS on swipes with worse
p99, `vkWaitForFences` the largest handler item, helper ~9–13% of a core).

## 1. How a swapchain image is currently created and owned

- `wrap_vkCreateDevice` (`739-745`) stores `g_device`, calls `engine_reset()`
  under the global lock. `engine_reset` (`768-774`) frees nothing; it just
  zeroes handles, so any in-flight copy fence is abandoned on device change.
- `wrap_vkCreateImage` (`1050-1092`) strips the Android pNext structs, forces
  `VK_IMAGE_USAGE_TRANSFER_SRC_BIT` (`1061`), allocates its own device-local
  image memory with `image_alloc_bind` (`1070`), records the Android
  `AHardwareBuffer*` in `swap_img` (`1084`) and takes one reference with
  `AHardwareBuffer_acquire` (`1085`). `wrap_vkBindImageMemory2` (`1119-1165`)
  does the same for the bind2 path. The table is a fixed 32-entry array
  (`g_imgs`, `467-473`) with linear lookup (`img_find`, `475-479`). There is no
  per-image in-flight/busy state, only a refcount the bridge itself owns.
- Ownership split: the loader/ImageReader owns the AHB lifetime; the bridge owns
  one AHB reference and the ICD image/memory. `wrap_vkDestroyImage`
  (`1094-1117`) removes the slot (`1104`), frees the ICD image/memory outside
  the lock, then releases the AHB (`1112`). That order is correct for lifetime
  but the release happens after `img_remove`, so a release call that already
  looked up the slot cannot see it disappear concurrently (the global lock is
  the only thing preventing that).
- `mapped.h` is not involved in the swapchain AHB path. It only tracks
  `vkMapMemory` allocations: guest side keeps `views[]` per map id and the host
  side keeps `Map` records with `gpu/shared/shadow` (`mapped.h` host block),
  with memfd/SCM_RIGHTS ownership of mapped allocations. The AHB is a separate,
  gralloc-side object. No shared state between the two paths except that both
  are reached from the same bridge process, so a long lock hold in present also
  delays `sync_range`/`release_map` work.

## 2. Acquire path (semaphore / fence / native fence fd)

`wrap_vkAcquireImageANDROID` (`1187-1224`):

1. If `nativeFenceFd >= 0`, it blocks the guest bridge call in `sync_wait(fd,-1)`
   and closes it (`1190-1192`). This is a host-side wait on the consumer's
   release fence, outside any lock but synchronous on the calling thread.
2. If the app asked for neither a semaphore nor a fence, it returns early
   (`1194`).
3. Under `g_lock` (`1195`) it resets `g_cb_signal` and submits an empty command
   buffer on `g_queue0` (queue family 0, index 0, hardcoded in `engine_init`,
   `779-815`), signalling the app's binary semaphore and/or fence
   (`1213-1220`). The empty submit is how the acquire semaphore is produced
   without any real GPU work.

Consequences:
- The acquire semaphore is signalled on `g_queue0`, while the app's render work
  is submitted through the real `vkQueueSubmit` on the app's queue. Correctness
  depends entirely on those being proper Vulkan semaphores (or the loader using
  the same queue); any change that defers or reorders the signal must preserve
  one-signal/one-wait per binary semaphore.
- `g_cb_signal` is a single global command buffer, so two acquires from
  different queues/threads are serialised by `g_lock`. Since the submit is empty
  this is cheap, but it is on the same global lock as present.

## 3. Release path (time-to-pixels and where the stall is)

`wrap_vkQueueSignalReleaseImageANDROID` (`1226-1255`):

1. `*pFence = -1` (`1229`). The Android contract is that `pFence` is a sync fd
   the consumer can wait on; returning -1 tells the consumer the AHB is already
   ready, so the bridge must make it ready before returning. That is the root of
   the synchronous stall.
2. Takes the **global** lock (`1230`), looks up the image (`1231`), and calls
   `copy_image_to_native` (`1235`) **while still holding it**.
3. If the image is untracked it still submits an empty `g_cb_copy` on the app
   queue to consume the semaphores (`1238-1253`); this branch returns the wait
   result but the tracked branch returns `VK_SUCCESS` even when the copy failed
   (only logs `copy FAILED`, `1236`). Error propagation is asymmetric.
4. `copy_image_to_native` (`920-1047`):
   - `engine_init` (`923`) lazily creates one command pool, two command buffers
     (`g_cb_copy`/`g_cb_signal`), one **single** `g_fence`, and `g_queue0`
     (`756-818`). One global fence for all presents.
   - `AHardwareBuffer_describe` (`926`), optional benchmark `skip_readback`
     switch `ALR_FRAME_SINK=no-readback` (`932-939`).
   - One **single** staging buffer sized per frame (`engine_ensure_stage`,
     `939`, `820-855`). A resize destroys and recreates it.
   - Records: layout barrier present→transfer_src (`967-983`), copy image→stage
     (`997-999`), barrier back to present (`1001-1008`).
   - `submit_present` (`1013`, body `898-918`): resets `g_fence` (`911`),
     submits on the **app queue** (`queue` argument), waiting the app's
     render-finished semaphores at `VK_PIPELINE_STAGE_TRANSFER_BIT`, then
     **blocks in `vkWaitForFences(..., ~0UL)`** (`917`). So the GPU copy is
     ordered behind render exactly where it belongs, but the CPU thread is also
     blocked until it finishes.
   - `InvalidateMappedMemoryRanges` (`1025-1026`), then CPU work:
     `AHardwareBuffer_lock(CPU_WRITE_OFTEN, fence -1)` (`1029`), `memcpy`
     staging→AHB (`1041-1044`), `AHardwareBuffer_unlock(..., NULLPTR)` (`1045`).
     The unlock fence is discarded, which is why `pFence=-1` is all that can be
     reported.
   - **All of this — wait, invalidate, AHB lock, 8 MB memcpy, AHB unlock —
     executes under `g_lock`** (released at `1252`).

Line-by-line stall accounting for a 1080p RGBA frame:
- Sync wait for GPU render+copy inside `submit_present` (`917`) — matches the
  profile in `PERFORMANCE.md`: `vkWaitForFences` was 117–128 ms / 240 calls in
  the 2 s host bridge profile, and 569–692 ms per 2 s interval in the slow
  19–20 December run.
- CPU copy of 8,294,400 bytes staging→AHB (`1041-1044`) while holding the lock.
- Both are serialised with `wrap_vkAcquireImageANDROID` (`1195`), `createImage`
  (`1058`), `destroyImage` (`1099`), `bindImageMemory2` (`1130`), all of which
  spin on the same `g_lock` (`101-115`). The guest render thread cannot start
  encoding the next frame until release returns; other helpable guest calls
  queue behind the lock.

Image reuse:
- Swapchain images are recycled by Android/ImageReader, not by the bridge. The
  bridge never blocks reuse; it relies on the guest not being handed image N
  again until the consumer is done. Because release submits the copy on the
  **same app queue** before returning, any later render into the same image is
  queue-ordered after the copy, so the image itself is safe to reuse the moment
  release returns. Only the **AHB contents** depend on the copy having finished
  before the consumer looks, which is why returning early needs a fence.

## 4. Blocker summary

1. `pFence` is hardcoded to -1 (`1229`). Early return is only correct if a sync
   fd is returned that signals after the AHB write. No sync-fd source exists in
   this file: `AHardwareBuffer_unlock`'s out fence is discarded (`1045`) and no
   `VK_KHR_external_fence_fd` symbol is loaded. On this NVIDIA 580/Vulkan 1.4
   host external-fence-fd may be available, but it is not queried here, and a
   GPU fence alone would not cover the CPU `memcpy` into the AHB anyway.
2. Single `g_stage`, single `g_fence`, single `g_cb_copy` (`756-766`): cannot
   have two presents in flight without new per-slot state.
3. Caller-owned `waitSemaphores` array is only valid for the duration of the
   call (`1227`, consumed inside `submit_present`); any deferred submit must
   copy the handles (and never signal a binary semaphore twice).
4. Queue family/index 0 is hardcoded (`791`, `815`); a separate copy queue is
   not available generically and would need acquire/release barriers.
5. The global `g_lock` (`102-115`) spans the wait and the 8 MB CPU copy
   (`1230`…`1252`), and `engine_reset` on device change (`739-745`) discards
   live fences without waiting.
6. `copy FAILED` is logged but release still returns `VK_SUCCESS`
   (`1236-1237`, `1254`); a deferred version must not silently turn failures
   into stale frames.
7. Ownership/usage: AHB is refcounted by the bridge (`1085`, `1112`) and locked
   with `CPU_WRITE_OFTEN` (`1029`) which is why `swapchain_producer_usage`
   (`1167-1171`) adds CPU read/write flags. Changing the producer usage without
   checking the consumer would break the lock.

## 5. Smallest safe experiment (S1)

Goal: let the guest render thread begin encoding frame N+1 while frame N's
GPU copy + AHB CPU memcpy run, without changing pixel results, semaphore
consumption, or layout, and without claiming a gain before measurement.

Hypothesis to test: present-side synchronous wait + serialised 8 MB copy is a
material part of per-frame time (supported indirectly by `vkWaitForFences`
handler time and the A↔D gap in `PERFORMANCE.md`). It is **not** proven to be
the 60 FPS ceiling; the flat ~60 FPS in the Dec 19–20 runs persisted across
vsync/refresh/output changes.

Design (env-switched, default off, e.g. `ALR_VK_PRESENT_OVERLAP=1`):

1. Replace the single present state with a small fixed ring of **2 slots**
   (`slot[2]`), each with its own staging buffer+memory, copy command buffer,
   Vulkan fence, and a "pending AHB publish" record (image, AHB, bbox/desc,
   and a copied semaphore handle array). Keep the existing single-slot code as
   slot-ring size 1 for the fallback.
2. In release, under the global lock only:
   - find the image; wait/reap the chosen slot's *previous* fence if still busy
     (bounded two-deep pipeline; never overwrite a slot whose fence is unsignalled);
   - reset slot fence, record the copy (same barriers, same layout transitions,
     same queue: the **app queue**) and submit with the app's wait semaphores;
   - copy the wait semaphore handles, take a temporary `AHardwareBuffer_acquire`
     reference for the deferred publish (so `destroyImage` cannot free it under
     us), mark the slot busy, and unlock;
   - return **immediately** with `*pFence` set to the slot's sync fd.
3. The slot's completion (wait slot fence → invalidate → lock AHB → memcpy →
   unlock) runs on a dedicated bridge thread, and that thread signals the sync
   fd *after* the AHB copy and unlock complete. The AHB reference is released
   on completion. Slot reuse waits for that completion, not just the GPU fence,
   so the staging buffer is never rewritten while the CPU copy reads it.
4. Barrier/layout/semaphore semantics are unchanged; the only ordering change
   is that release returns before the copy finishes, protected by `pFence`.
   Keep the copy on the app queue so image reuse stays queue-ordered.

If the unlock-fence route proves usable, the experiment can be shrunk further
(no helper thread): submit copy, return `*pFence` from a per-slot fence handed
to the consumer, and perform wait+AHB copy inside the next release/acquire
call. That is the smallest variant, but it delays the consumer by up to one
frame and needs the same fd source.

Minimal variant **S1b** (guaranteed safe even if no sync fd exists): keep the
synchronous `pFence=-1` contract but split the lock — move the fence wait
(`917`) and the AHB lock/memcpy/unlock (`1029-1045`) out of `g_lock`, and give
the copy a private fence/staging slot so acquire (`1195`) and create/destroy
are not blocked for ~8 MB of memcpy. This does not let the render thread return
early, but it removes lock convoying on the shared bridge lock. It is the
fallback if S1's fence source is unavailable.

How to resolve the one open question before coding S1: check whether the ALR
`AHardwareBuffer_unlock` implementation returns a pollable fence fd in this
generic runtime, and whether the consumer (MiniRuntime/ImageReader path) waits
on `pFence` (ignoring it would show as torn/stale frames). That is an
integration check outside these two files, not an assumption made here.

## 6. Risks

- Stale/torn frames if the consumer ignores `pFence` or if the fd is not
  signalled after the AHB copy.
- Binary semaphore misuse: reusing a wait handle after the call returns, or
  signalling twice, would hang the app's queue. Copying handles is mandatory.
- GPU/CPU race on a staging slot if slot reuse is gated on the GPU fence only.
- AHB lifetime: the image/AHB can be destroyed while a deferred publish holds
  it; the temp acquire already used at create (`1085`) must be mirrored.
- Device reset/destroy with live slots (`739-745`) would leak or hang; slots
  must be drained or abandoned with references released.
- Any gain must be measured: the experiment must not be counted as a win from
  helper CPU time alone (Dec 20 decision: helper CPU is 9–13% of a core and
  lower helper CPU did not by itself raise FPS).

## 7. Fallback

- Default `ALR_VK_PRESENT_OVERLAP` off: the current single-slot synchronous
  path in `copy_image_to_native` is the correctness reference and fallback.
- If `AHardwareBuffer_unlock` gives no usable fence fd or the consumer ignores
  `pFence`, fall back to S1b (lock split only, still `pFence=-1`), and if that
  is inconclusive or regresses p95/p99, keep the existing path unchanged.
- An independent fallback is `ALR_FRAME_SINK=no-readback` (`932-939`) purely as
  the benchmark ceiling; it must not be mixed with S1 results and does not
  publish pixels.

## 8. Open work / not claimed

- No test was run here; no FPS, latency or p95/p99 gain is claimed.
- The descriptor/pixel equivalence must be verified (screenshots, channels,
  stride, color) before enabling S1.
- Rollout still needs the `PERFORMANCE.md` items: repeated 60 s camera routes,
  30-minute soak with >100,000 submissions, resize/minimize/focus/disconnect/
  relaunch, second Vulkan app, software fallback, bounded handles/RAM.
- If S1/S1b do not move the median, the next target per `PERFORMANCE.md` is
  guest CPU / frame pacing (the flat ~60 FPS ceiling), not further GPU work.
