# Vulkan copy and fence lifecycle audit

Audited files:
- `alr/platform/bootstrap/vulkan_alr.c`
- `alr/bridges/graphics/vk/bridge.c`
- `alr/bridges/graphics/vk/generate.py`
- `alr/bridges/graphics/vk/mapped.h`

This review describes the pre-test bridge. See README.md for the staged changes and measurements.

## Current copy and fence path

`wrap_vkQueueSignalReleaseImageANDROID()` is the copy/release path:

1. It sets `*pFence = -1`, takes the shim `g_lock`, and looks up the
   `swap_img` in `g_imgs`.
2. If an AHB is tracked, it calls `copy_image_to_native()` while **still
   holding `g_lock`**.
3. `copy_image_to_native()` ensures the single staging buffer, records one
   command buffer (`g_cb_copy`) with an image barrier, image-to-buffer copy
   and reverse barrier, and passes it to `submit_present()`.
4. `submit_present()` resets the single `g_fence`, submits through
   `internal_submit` (guest: `alr_internal_submit` RPC in `bridge.c`), and
   immediately calls `g_real_vkWaitForFences(..., ~0UL)`.
5. Only after that wait returns does it invalidate the mapped staging range,
   lock the AHB, copy rows into it, and unlock it.

`wrap_vkAcquireImageANDROID()` similarly waits on the Android native fence with
`sync_wait(nativeFenceFd, -1)` and submits an empty command buffer to signal
the requested Vulkan semaphore/fence. It does not wait for that submission.

The host bridge is one synchronous request/reply loop (`bridge.c`): the guest
mutex in `begin()`/`finish()` serializes all bridge calls, and the helper
processes one packet at a time. In generated code, `vkWaitForFences` runs the
real driver `vkWaitForFences()` directly on this helper loop.

## Blocking waits

- **Application `vkWaitForFences`:** guest `rpc_vkWaitForFences()` holds the
  guest bridge mutex while blocked in `transact()`. The host calls the real
  blocking `vkWaitForFences()` on its only request loop. Therefore every other
  Vulkan call from any guest thread is stalled for the whole wait. If the fence
  can only be signalled by work submitted by another guest thread, that thread
  cannot reach the bridge: a real deadlock/convoy risk.
- **Copy readback fence:** `submit_present()` uses an infinite timeout
  (`~0UL`) and runs under both the shim `g_lock` and the guest bridge mutex
  (the wait is itself an RPC). It blocks all `vulkan_alr.c` wrappers, including
  image creation/destruction, acquire and AHB handling, and blocks the bridge.
- **Acquire native fence:** `sync_wait(nativeFenceFd, -1)` has no timeout. Its
  return value is ignored, and the fd is closed even if the wait failed.
- **AHB access:** `AHardwareBuffer_lock(..., -1, ...)` has no timeout and runs
  while holding `g_lock`. If the consumer still owns the buffer, the whole
  shim stalls. `AHardwareBuffer_unlock()` is also called with a NULL fence and
  its result is ignored.
- **Host socket I/O:** `transfer()` uses blocking `send`/`recv` loops. A helper
  parked in a long Vulkan wait cannot read another request or notice that the
  guest disconnected until the wait returns.
- **No-readback benchmark path:** `copy_image_to_native()` still submits and
  waits on the same infinite fence, so skipping pixel transfer does not remove
  the blocking wait.

## Failure handling findings

- `wrap_vkQueueSignalReleaseImageANDROID()` sets `*pFence = -1` before doing
  anything and returns `VK_SUCCESS` for every tracked-image path, even when
  `copy_image_to_native()` logs `copy FAILED`. `-1` means the release fence is
  already signalled, so a failed copy can expose stale/unfinished pixels as
  ready.
- If copy setup fails before `internal_submit()` (for example staging
  allocation or command-buffer failure), the caller's wait semaphores are
  **not consumed** because no submit occurred. Returning success leaves the
  Android loader/BufferQueue with an unsignalled binary semaphore. If the
  failure occurs after submit (fence wait or invalidate/AHB lock failure), the
  semaphores were consumed but the AHB was not written; the call still reports
  success.
- The untracked-image path returns the `submit_present()` result only when
  `engine_init()` succeeds. If `g_device` is null, `engine_init()` fails, or no
  tracked image has an AHB, it returns `VK_SUCCESS` without consuming
  semaphores.
- `wrap_vkAcquireImageANDROID()` returns `VK_SUCCESS` when `engine_init()` or
  command recording/proc lookup fails, leaving the requested semaphore/fence
  unsignalled. `vkBeginCommandBuffer()`/`vkEndCommandBuffer()` results and
  `vkResetCommandBuffer()` results are ignored. `sync_wait()` failure is
  ignored and the native fence is closed.
- `submit_present()` returns errors from reset/submit/wait, but
  `wrap_vkQueueSignalReleaseImageANDROID()` discards them. There is no
  device-lost state. The single `g_fence` is reset again on the next call; if a
  wait fails while work may still be pending, the next reset can violate fence
  reuse rules. The copy engine has an infinite wait and no timeout/diagnostic
  for a stuck queue.
- `engine_init()` sets `g_engine_failed = 1` on any early failure and never
  retries until `engine_reset()`; partial command-pool/command-buffer/fence
  allocations made before a later failure are leaked. `engine_reset()` simply
  zeroes handles and does not destroy the old pool, command buffers, fence or
  staging resources. `g_imgs[]` is not cleared on device replacement, so stale
  image/AHB entries can survive a device change.
- `engine_ensure_stage()` destroys the old staging buffer/memory before
  creating the replacement. Any failure in the new create/allocate/bind/map
  sequence loses the old stage and may leave `g_stage`/`g_stage_mem` partially
  set for the next call; there is no destroy-time cleanup of the copy engine.
- `wrap_vkBindImageMemory2()` leaks the allocated memory if the real bind call
  fails, and leaks memory/AHB tracking if `img_alloc_slot()` fails after a
  successful bind. `wrap_vkCreateImage()` has a similar unchecked slot-full
  path after `image_alloc_bind()` (it frees the memory but has already created
  and bound the image).
- Bridge protocol failure handling is fail-fast: guest `fail()` aborts, host
  `fail()` exits with status 2. A helper exit/disconnect therefore terminates
  the guest rather than returning a recoverable Vulkan error. Negative Vulkan
  results are copied back as `header.result`, but the copy/release wrapper does
  not propagate them.

## Proposed safe overlap optimization

### Goal

Overlap one frame's CPU readback (`staging -> AHardwareBuffer` copy) with the
next frame's GPU rendering/copy, without ever letting the consumer observe an
unfinished AHardwareBuffer.

### Key constraint

The current synchronous path is required while `*pFence == -1`, because
Android interprets `-1` as "already signalled". Returning before the AHB copy
is complete would publish stale pixels. Therefore **a real Android native
release fence fd is a prerequisite for early return**. If a valid sync-file
backed fd cannot be produced, keep the current synchronous path and publish
before returning `-1`.

### Specific design: two-slot staging pipeline with a release fence

Use two independent readback slots (opt-in, default off), each owning:

- its own staging `VkBuffer`, `VkDeviceMemory`, mapped pointer and size;
- its own copy command buffer and its own `VkFence`;
- a small state: `FREE`, `SUBMITTED/GPU_PENDING`, `CPU_COPY`, or
  `QUARANTINED` (device lost or teardown uncertainty);
- per-job `AHardwareBuffer` reference and dimensions/stride snapshot.

Per present:

1. Reserve a free slot under `g_lock`; never wait on a fence while holding
   `g_lock`.
2. Record the same barrier/copy/barrier into that slot's command buffer and
   submit with the caller's wait semaphores and the slot's own fence. The wait
   semaphores are consumed exactly once by this submit.
3. Hand the slot to a worker (or inline fallback) to wait for the slot fence,
   invalidate the mapped staging range, lock the AHB, perform the row copy,
   and unlock the AHB. Return a native release fence fd in `*pFence` that is
   signalled **after the unlock** (i.e. after the whole AHB write). The caller
   may then render the next frame using the other slot.
4. Only mark a slot free after the release fence is signalled and the CPU copy
   has completed. A slot's fence is reset only after its previous wait has
   completed successfully.

To avoid parking the single-threaded host bridge, the worker should not call
the blocking `vkWaitForFences` RPC. Use short non-blocking
`vkGetFenceStatus` polls with backoff, or add a host-side asynchronous wait
queue (which would require request IDs/multiple outstanding replies). Polling
keeps every individual bridge RPC short so other application calls can make
progress.

### Safety constraints

- **Pixel completeness:** the release fence must not be signalled until the
  GPU copy fence has completed, the mapped range has been invalidated, and the
  full `memcpy` plus `AHardwareBuffer_unlock` has completed.
- **Buffer lifetime:** take an extra `AHardwareBuffer_acquire()` for every job
  and release it after the CPU copy/release fence completes. This keeps the
  AHB alive even if the image is destroyed after present.
- **Image/stage lifetime:** do not destroy or resize a slot's staging
  buffer/memory while its fence or CPU copy is outstanding. If the GPU wait is
  deferred, also keep the source `VkImage` alive (or wait on the slot fence
  before allowing `vkDestroyImage`). A simple safe first version can wait for
  the GPU fence before returning and overlap only the CPU memcpy.
- **Semaphore consumption:** if slot reservation, recording or submission
  fails before a successful submit, do not silently return success with
  unconsumed wait semaphores. Either submit an empty command buffer using the
  same wait semaphores/fence to consume them, or report the appropriate Vulkan
  error and quarantine the affected slot. Never reuse a slot whose submit
  result is uncertain.
- **Failure/device loss:** on fence wait failure, invalidate failure, AHB lock
  failure or unlock failure, quarantine the slot rather than freeing its stage
  immediately; the GPU copy or CPU copy may still reference it. Signal or
  report failure consistently; do not let the consumer sample stale pixels
  while claiming success.
- **Resize/remap:** stop admitting new jobs, drain/wait for busy slots (or
  quarantine them), then release old stage buffers/fences and AHB references.
  Never destroy a staging buffer from `engine_ensure_stage()`-style resizing
  while any slot is busy.
- **Shutdown/device reset:** `engine_reset()`/`vkDestroyDevice()` must join or
  drain workers and destroy per-slot command buffers, fences, staging buffers
  and captured AHB references, and clear `g_imgs[]`. Respect device-lost
  state; after loss, do not reset/reuse fences whose wait failed.
- **Correct queue ordering:** copy commands still use the application queue
  passed to `vkQueueSignalReleaseImageANDROID()` and wait at the transfer
  stage; preserving the existing barriers and layout transitions is required.
  The worker must not touch the AHB until the slot's GPU fence succeeds.

## Recommended minimal sequence

1. First fix failure propagation and lifecycle bookkeeping in the existing
   synchronous path (return errors instead of unconditional
   `VK_SUCCESS`/`-1`, consume semaphores on setup failure, clean up partial
   allocations, destroy engine resources on reset/device loss).
2. Then add the opt-in two-slot design only with a real release fence contract
   and non-blocking fence polling. If the fence mechanism is unavailable, retain
   the synchronous single-slot path unchanged.

The existing `plan/reviews/ASYNC.md` experiment keeps `*pFence = -1` and waits
for publish inline, so it does not actually overlap across frames; it also
returns success on failures and can free/reuse state while a copy is in
flight. It should not be treated as the safe overlap design.
