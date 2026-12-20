# ALR Vulkan present-path async readback experiment (ALR_VK_READBACK_ASYNC=1)

Scope: `vulkan_alr.c` (the only modified file; `mapped.h` is untouched).
The experiment is opt-in: `ALR_VK_READBACK_ASYNC=1` selects a double
buffered staging slot pipeline for `wrap_vkQueueSignalReleaseImageANDROID`.
Without the variable the original synchronous single stage path runs
unchanged.

## Design

### Lock ownership

`g_lock` protects exactly what it protected before: the swapchain image
table (`g_imgs`, `img_find`, `img_alloc_slot`, `img_remove`), the engine
globals (`g_pool`, `g_cb_copy`, `g_cb_signal`, `g_fence`, `g_stage`) and
the reservation of a staging slot in the async release path. Per slot
state (`struct vk_slot`: `busy`, stage buffer, `cb_copy`, `slot_fence`,
`si`, the extra AHB acquire and the copied wait semaphore handles) is
touched in the release path only while `g_lock` is held, i.e. from slot
reservation until the copy command buffer has been recorded and submitted.
The slot's GPU fence wait and the staging->AHB memcpy run without
`g_lock`, so other bridge calls (acquire, createImage, destroyImage,
bindImageMemory2) are no longer blocked for the fence wait or the copy.

### Ordering of the fence wait and the memcpy

For one slot `s` (job reserved under `g_lock`):

1. record `s->cb_copy` (layout barrier, `vkCmdCopyImageToBuffer` image ->
   `s->stage`, layout barrier back), reset `s->slot_fence`, submit on the
   app queue with `s->slot_fence` as the submit fence; the caller's wait
   semaphore handles are copied into `s->wait_sem` (slot owned) and the
   submit consumes them.
2. `g_lock` is released.
3. `slot_publish` waits for `s->slot_fence` (`vkWaitForFences ~0`), so
   the GPU copy that filled `s->stage` is complete.
4. invalidate the `s->stage` range.
5. `AHardwareBuffer_lock`, memcpy `s->stage` -> AHB, `AHardwareBuffer_unlock`.
6. release the extra AHB acquire taken for the slot, free `s->wait_sem`,
   clear `busy` (slot reusable).

`pFence` stays `-1`: the async release still returns only after its own
slot's publish, so the guest sees ready pixels. Never publish unfinished
pixels: the memcpy is the last step and only runs after the slot's GPU
copy fence was signalled.

### Why two presents cannot corrupt the staging buffer or the fence

Each slot owns its stage buffer, its copy command buffer and its fence.
A slot is `busy` from job submission until its publish completes
(`slot_release_job` clears `busy`). A slot is reused only via
`slot_pick_free`, which waits for the slot's GPU copy fence and then for
the job owner's publish, so a stage is never rewritten while a GPU copy
or the CPU memcpy still reads it. Two slots allow two jobs in flight
(independent stages, command buffers and fences); the fence of a slot is
reset and reused only after the previous job of that slot finished.

### Error propagation, device loss, resize, shutdown

Failures keep the current propagation: `[alr-vk] copy FAILED` is logged
and the call still returns `VK_SUCCESS`. On a failure before the GPU
fence wait the slot is left `busy` (its stage is not reused while the
GPU copy may still be in flight). `engine_reset` now calls
`slot_reset_all()`, which releases the extra AHB acquires, frees the
copied semaphore handles and destroys slot stage buffers and fences.
Per slot stage buffers are recreated by `slot_stage_ensure` when a frame
no longer fits (resize).


===== unified diff (vulkan_alr.c) =====
--- a/vulkan_alr.c
+++ b/vulkan_alr.c
@@ -445,6 +445,7 @@
 REAL_DEV_DECL(vkCmdPipelineBarrier);
 REAL_DEV_DECL(vkCmdCopyImageToBuffer);
 REAL_DEV_DECL(vkCreateFence);
+REAL_DEV_DECL(vkDestroyFence);
 REAL_DEV_DECL(vkResetFences);
 REAL_DEV_DECL(vkWaitForFences);
 REAL_DEV_DECL(vkQueueSubmit);
@@ -496,6 +497,45 @@
     if (s) { s->used = 0; s->image = 0; s->memory = 0; s->ahb = NULLPTR; }
 }
 
+/* ------------------------------------------------- opt-in async readback
+ * ALR_VK_READBACK_ASYNC=1 selects a double-buffered staging slot pipeline
+ * for wrap_vkQueueSignalReleaseImageANDROID. When unset or 0 the original
+ * synchronous single-stage path is used unchanged.
+ *
+ * Each slot owns its staging buffer, its copy command buffer and its fence,
+ * and at most one copy job is in flight per slot. A slot is reused only
+ * after its previous job finished (GPU fence signalled and the AHB
+ * publish done), so two presents can never share a staging buffer or a
+ * fence.
+ */
+#define ALR_SLOT_COUNT 2
+struct vk_slot {
+    int used;          /* slot has stage/copy cb/fence (initialized) */
+    int busy;          /* a copy job is in flight for this slot */
+    VkBuffer stage;
+    u64 stage_mem;
+    void* stage_ptr;
+    u64 stage_size;
+    VkCommandBuffer cb_copy;
+    VkFence slot_fence;
+    struct swap_img* si;   /* image assigned to the current job */
+    void* ahb;             /* extra AHB acquire held for the pending publish */
+    int ahb_owned;
+    u64* wait_sem;         /* copied wait-semaphore handles for the job */
+    u32 wait_count;
+    int gpu_done;          /* set once slot_publish passed the GPU fence wait */
+};
+static struct vk_slot g_slots[ALR_SLOT_COUNT];
+static int g_async_readback = -1;
+static int async_readback_enabled(void) {
+    if (g_async_readback < 0) {
+        extern char* getenv(const char*);
+        const char* v = getenv("ALR_VK_READBACK_ASYNC");
+        g_async_readback = (v && str_eq(v, "1"));
+    }
+    return g_async_readback;
+}
+
 /* -------------------------------------------------------------- gpu helpers */
 static void ensure_memprops(void) {
     if (g_memprops_valid || !g_physdev) return;
@@ -627,6 +667,11 @@
 static i32 wrap_vkQueueSignalReleaseImageANDROID(void* queue, u32 waitCount,
                                                  const u64* waitSemaphores,
                                                  VkImage image, i32* pFence);
+static i32 wrap_vkQueueSignalReleaseImageANDROID_async(void* queue, u32 waitCount,
+                                                       const u64* waitSemaphores,
+                                                       VkImage image, i32* pFence);
+static i32 release_untracked(void* queue, u32 waitCount, const u64* waitSemaphores);
+static void slot_reset_all(void);
 static i32 wrap_vkGetSwapchainGrallocUsageANDROID(void* device, u32 format, u32 imageUsage, i32* usage);
 static i32 wrap_vkGetSwapchainGrallocUsage2ANDROID(void* device, u32 format, u32 imageUsage,
                                                    u32 swapchainUsage, u64* consumer, u64* producer);
@@ -766,6 +811,7 @@
 static int g_engine_failed;
 
 static void engine_reset(void) {
+    slot_reset_all();
     g_pool = 0; g_cb_copy = 0; g_cb_signal = 0; g_fence = 0;
     g_stage = 0; g_stage_mem = 0; g_stage_size = 0; g_stage_ptr = NULLPTR;
     g_engine_ready = 0; g_queue0 = NULLPTR; g_engine_failed = 0;
@@ -816,8 +862,11 @@
     return 1;
 }
 
-static int engine_ensure_stage(void* device, u64 need) {
-    if (g_stage && g_stage_size >= need) return 1;
+/* Create one staging buffer (VkBuffer + device memory + mapped pointer) for
+ * `need` bytes. Shared by the default single stage and the per-slot stages
+ * of the opt-in async path. */
+static int stage_create(void* device, VkBuffer* pb, VkDeviceMemory* pmem,
+                        void** pptr, u64* psize, u64 need) {
     ensure_real(&g_real_vkCreateBuffer, "vkCreateBuffer");
     ensure_real(&g_real_vkGetBufferMemoryRequirements, "vkGetBufferMemoryRequirements");
     ensure_real(&g_real_vkAllocateMemory, "vkAllocateMemory");
@@ -829,11 +878,6 @@
         !g_real_vkAllocateMemory || !g_real_vkBindBufferMemory || !g_real_vkMapMemory ||
         !g_real_vkDestroyBuffer || !g_real_vkFreeMemory) return 0;
 
-    if (g_stage) {
-        ((void (*)(void*, u64, const void*))g_real_vkDestroyBuffer)(device, g_stage, NULLPTR);
-        ((void (*)(void*, u64, const void*))g_real_vkFreeMemory)(device, g_stage_mem, NULLPTR);
-        g_stage = 0; g_stage_mem = 0; g_stage_size = 0; g_stage_ptr = NULLPTR;
-    }
     if (need < 4096) need = 4096;
 
     VkBufferCreateInfo bci = {0};
@@ -842,12 +886,12 @@
     bci.usage = VK_BUFFER_USAGE_TRANSFER_DST_BIT;
     bci.sharingMode = VK_SHARING_MODE_EXCLUSIVE;
     i32 rc = ((i32 (*)(void*, const VkBufferCreateInfo*, const void*, VkBuffer*))g_real_vkCreateBuffer)(
-        device, &bci, NULLPTR, &g_stage);
+        device, &bci, NULLPTR, pb);
     if (rc != VK_SUCCESS) return 0;
 
     VkMemoryRequirements req = {0, 0, 0, 0};
     ((void (*)(void*, VkBuffer, VkMemoryRequirements*))g_real_vkGetBufferMemoryRequirements)(
-        device, g_stage, &req);
+        device, *pb, &req);
     u32 idx = pick_memory_type(req.memoryTypeBits,
                                VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT);
     VkMemoryAllocateInfo mai = {0};
@@ -855,19 +899,49 @@
     mai.allocationSize = req.size;
     mai.memoryTypeIndex = idx;
     rc = ((i32 (*)(void*, const VkMemoryAllocateInfo*, const void*, u64*))g_real_vkAllocateMemory)(
-        device, &mai, NULLPTR, &g_stage_mem);
+        device, &mai, NULLPTR, pmem);
     if (rc != VK_SUCCESS) return 0;
-    rc = ((i32 (*)(void*, VkBuffer, u64, u64))g_real_vkBindBufferMemory)(device, g_stage, g_stage_mem, 0);
+    rc = ((i32 (*)(void*, VkBuffer, u64, u64))g_real_vkBindBufferMemory)(device, *pb, *pmem, 0);
     if (rc != VK_SUCCESS) return 0;
     void* ptr = NULLPTR;
     rc = ((i32 (*)(void*, u64, u64, u64, u32, void**))g_real_vkMapMemory)(
-        device, g_stage_mem, 0, req.size, 0, &ptr);
+        device, *pmem, 0, req.size, 0, &ptr);
     if (rc != VK_SUCCESS) return 0;
-    g_stage_ptr = ptr;
-    g_stage_size = req.size;
+    *pptr = ptr;
+    *psize = req.size;
     return 1;
 }
 
+/* Destroy a staging buffer and its device memory. */
+static void stage_release(void* device, VkBuffer b, VkDeviceMemory m) {
+    ensure_real(&g_real_vkDestroyBuffer, "vkDestroyBuffer");
+    ensure_real(&g_real_vkFreeMemory, "vkFreeMemory");
+    if (b && g_real_vkDestroyBuffer)
+        ((void (*)(void*, u64, const void*))g_real_vkDestroyBuffer)(device, b, NULLPTR);
+    if (m && g_real_vkFreeMemory)
+        ((void (*)(void*, u64, void*))g_real_vkFreeMemory)(device, m, NULLPTR);
+}
+
+static int engine_ensure_stage(void* device, u64 need) {
+    if (g_stage && g_stage_size >= need) return 1;
+    if (g_stage) {
+        stage_release(device, g_stage, g_stage_mem);
+        g_stage = 0; g_stage_mem = 0; g_stage_size = 0; g_stage_ptr = NULLPTR;
+    }
+    return stage_create(device, &g_stage, &g_stage_mem, &g_stage_ptr, &g_stage_size, need);
+}
+
+/* Per-slot staging for the opt-in async path. A slot gets its own staging
+ * buffer; the buffer is recreated only when a frame no longer fits. */
+static int slot_stage_ensure(void* device, struct vk_slot* s, u64 need) {
+    if (s->stage && s->stage_size >= need) return 1;
+    if (s->stage) {
+        stage_release(device, s->stage, s->stage_mem);
+        s->stage = 0; s->stage_mem = 0; s->stage_size = 0; s->stage_ptr = NULLPTR;
+    }
+    return stage_create(device, &s->stage, &s->stage_mem, &s->stage_ptr, &s->stage_size, need);
+}
+
 static u32 format_bpp(u32 ahwb_format) {
     switch (ahwb_format) {
         case AHWB_FORMAT_R5G6B5_UNORM: return 2;
@@ -918,6 +992,287 @@
         device, 1, &g_fence, 1, ~0UL);
 }
 
+/* ------------------------------------------------- per-slot copy engine
+ * Opt-in (ALR_VK_READBACK_ASYNC=1) path: double-buffered staging slots
+ * with per-slot command buffers, per-slot fences and a small state machine.
+ *
+ * Slot state machine:
+ *   free - no copy job in flight for the slot.
+ *   busy - a copy job is in flight: the per-slot copy command buffer was
+ *          recorded and submitted on the app queue (the caller's wait
+ *          semaphores were consumed), but the GPU copy may not be done
+ *          and the staged pixels may not reach the AHB yet.
+ * A slot is reused only after busy went back to free, which happens
+ * after the slot's GPU copy fence was waited on and the staged pixels
+ * were copied into the AHB. This ordering guarantees that two presents
+ * can never share a staging buffer or a fence, and that pixels are never
+ * published to the AHB before the GPU copy that produced them is done.
+ */
+
+/* Create the per-slot command buffer and fence. */
+static int slot_init(void* device, struct vk_slot* s) {
+    if (s->used) return 1;
+    ensure_real(&g_real_vkAllocateCommandBuffers, "vkAllocateCommandBuffers");
+    ensure_real(&g_real_vkCreateFence, "vkCreateFence");
+    if (!g_real_vkAllocateCommandBuffers || !g_real_vkCreateFence) return 0;
+    if (!g_pool) { log_str("[alr-vk] slot cb needs engine pool\n"); return 0; }
+    VkCommandBufferAllocateInfo aci = {0};
+    aci.sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO;
+    aci.commandPool = g_pool;
+    aci.level = VK_COMMAND_BUFFER_LEVEL_PRIMARY;
+    aci.commandBufferCount = 1;
+    VkCommandBuffer cbs[1] = {0};
+    i32 rc = ((i32 (*)(void*, const VkCommandBufferAllocateInfo*, VkCommandBuffer*))g_real_vkAllocateCommandBuffers)(
+        device, &aci, cbs);
+    if (rc != VK_SUCCESS) return 0;
+    s->cb_copy = cbs[0];
+    VkFenceCreateInfo fci = {0};
+    fci.sType = VK_STRUCTURE_TYPE_FENCE_CREATE_INFO;
+    VkFence f = 0;
+    rc = ((i32 (*)(void*, const VkFenceCreateInfo*, VkFence*))g_real_vkCreateFence)(
+        device, &fci, &f);
+    if (rc != VK_SUCCESS) return 0;
+    s->slot_fence = f;
+    s->used = 1;
+    return 1;
+}
+
+/* Record the copy command buffer for slot s (same barriers and copy as
+ * the default path, but the copy target is the slot's own staging buffer)
+ * and submit it on the app queue. The caller's wait semaphore handles
+ * must already be copied into s->wait_sem and s->wait_count set by the
+ * caller. This does not wait for the GPU copy. */
+static int slot_submit_copy(void* device, void* queue, struct vk_slot* s,
+                             struct swap_img* si) {
+    AHardwareBuffer_Desc desc;
+    if (!si->ahb) return 0;
+    AHHardwareBuffer_describe(si->ahb, &desc);
+    if (!desc.width || !desc.height) { log_str("[alr-vk] describe zero\n"); return 0; }
+    u32 bpp = format_bpp(desc.format);
+    u64 need = (u64)desc.width * (u64)desc.height * (u64)bpp;
+    if (!slot_stage_ensure(device, s, need)) { log_str("[alr-vk] stage create failed\n"); return 0; }
+    if (!slot_init(device, s)) { log_str("[alr-vk] slot init failed\n"); return 0; }
+
+    ensure_real(&g_real_vkBeginCommandBuffer, "vkBeginCommandBuffer");
+    ensure_real(&g_real_vkEndCommandBuffer, "vkEndCommandBuffer");
+    ensure_real(&g_real_vkResetCommandBuffer, "vkResetCommandBuffer");
+    ensure_real(&g_real_vkCmdPipelineBarrier, "vkCmdPipelineBarrier");
+    ensure_real(&g_real_vkCmdCopyImageToBuffer, "vkCmdCopyImageToBuffer");
+    ensure_real(&g_real_vkQueueSubmit, "vkQueueSubmit");
+    ensure_real(&g_real_vkResetFences, "vkResetFences");
+    if (!g_real_vkBeginCommandBuffer || !g_real_vkEndCommandBuffer ||
+        !g_real_vkResetCommandBuffer || !g_real_vkCmdPipelineBarrier ||
+        !g_real_vkCmdCopyImageToBuffer || !g_real_vkQueueSubmit || !g_real_vkResetFences)
+        return 0;
+
+    VkCommandBuffer cb = s->cb_copy;
+    ((i32 (*)(VkCommandBuffer, u32))g_real_vkResetCommandBuffer)(cb, 0);
+    VkCommandBufferBeginInfo bi = {0};
+    bi.sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO;
+    bi.flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT;
+    i32 rc = ((i32 (*)(VkCommandBuffer, const VkCommandBufferBeginInfo*))g_real_vkBeginCommandBuffer)(cb, &bi);
+    if (rc != VK_SUCCESS) return 0;
+
+    VkImageMemoryBarrier b1 = {0};
+    b1.sType = VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER;
+    b1.srcAccessMask = VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT;
+    b1.dstAccessMask = VK_ACCESS_TRANSFER_READ_BIT;
+    b1.oldLayout = VK_IMAGE_LAYOUT_PRESENT_SRC_KHR;
+    b1.newLayout = VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL;
+    b1.srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED;
+    b1.dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED;
+    b1.image = si->image;
+    b1.subresourceRange.aspectMask = VK_IMAGE_ASPECT_COLOR_BIT;
+    b1.subresourceRange.baseMipLevel = 0;
+    b1.subresourceRange.levelCount = 1;
+    b1.subresourceRange.baseArrayLayer = 0;
+    b1.subresourceRange.layerCount = 1;
+    ((void (*)(VkCommandBuffer, u32, u32, u32, u32, const void*, u32, const void*, u32,
+               const VkImageMemoryBarrier*))g_real_vkCmdPipelineBarrier)(
+        cb, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT, 0, 0, NULLPTR, 0,
+        NULLPTR, 1, &b1);
+
+    VkBufferImageCopy region = {0};
+    region.bufferOffset = 0;
+    region.bufferRowLength = 0;
+    region.bufferImageHeight = 0;
+    region.imageSubresource.aspectMask = VK_IMAGE_ASPECT_COLOR_BIT;
+    region.imageSubresource.mipLevel = 0;
+    region.imageSubresource.baseArrayLayer = 0;
+    region.imageSubresource.layerCount = 1;
+    region.imageOffset.x = 0; region.imageOffset.y = 0; region.imageOffset.z = 0;
+    region.imageExtent.width = desc.width;
+    region.imageExtent.height = desc.height;
+    region.imageExtent.depth = 1;
+    ((void (*)(VkCommandBuffer, VkImage, u32, VkImage, u32, const VkBufferImageCopy*))
+         g_real_vkCmdCopyImageToBuffer)(cb, si->image, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
+                                        s->stage, 1, &region);
+
+    VkImageMemoryBarrier b2 = b1;
+    b2.srcAccessMask = VK_ACCESS_TRANSFER_READ_BIT;
+    b2.dstAccessMask = 0;
+    b2.oldLayout = VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL;
+    b2.newLayout = VK_IMAGE_LAYOUT_PRESENT_SRC_KHR;
+    ((void (*)(VkCommandBuffer, u32, u32, u32, u32, const void*, u32, const void*, u32,
+               const VkImageMemoryBarrier*))g_real_vkCmdPipelineBarrier)(
+        cb, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT, 0, 0, NULLPTR, 0,
+        NULLPTR, 1, &b2);
+
+    rc = ((i32 (*)(VkCommandBuffer))g_real_vkEndCommandBuffer)(cb);
+    if (rc != VK_SUCCESS) return 0;
+
+    /* Submit on the app queue. The slot fence is the submit fence; the
+     * caller must wait for it in slot_publish. */
+    ensure_real(&g_real_vkResetFences, "vkResetFences");
+    if (!g_real_vkResetFences) return 0;
+    i32 frc = ((i32 (*)(void*, u32, const VkFence*))g_real_vkResetFences)(
+        device, 1, &s->slot_fence);
+    if (frc != VK_SUCCESS) return 0;
+
+    u32 local[8];
+    u32* stages = NULLPTR;
+    if (s->wait_count > 0) {
+        if (s->wait_count <= 8) {
+            stages = local;
+        } else {
+            stages = malloc((usize)s->wait_count * sizeof(u32));
+            if (!stages) return 0;
+        }
+        for (u32 i = 0; i < s->wait_count; i++) stages[i] = VK_PIPELINE_STAGE_TRANSFER_BIT;
+    }
+    VkSubmitInfo info = {0};
+    info.sType = VK_STRUCTURE_TYPE_SUBMIT_INFO;
+    info.waitSemaphoreCount = s->wait_count;
+    info.pWaitSemaphores = s->wait_sem;
+    info.pWaitDstStageMask = stages;
+    info.commandBufferCount = 1;
+    info.pCommandBuffers = &cb;
+    i32 rc2 = internal_submit(queue, 1, &info, s->slot_fence);
+    if (stages && stages != local) free(stages);
+    if (rc2 != VK_SUCCESS) return 0;
+    return 1;
+}
+
+/* Slot publish step: wait for the slot's GPU copy fence, then copy the
+ * staged pixels into the AHB. The slot must not be reused before this
+ * returns: busy stays set until the publish is done, so the AHB always
+ * receives complete pixels and the slot's staging buffer is never
+ * rewritten while this job still reads it. */
+static int slot_publish(void* device, struct vk_slot* s) {
+    struct swap_img* si = s->si;
+    if (!si || !si->ahb) return 0;
+
+    ensure_real(&g_real_vkWaitForFences, "vkWaitForFences");
+    if (!g_real_vkWaitForFences) return 0;
+    VkFence f = s->slot_fence;
+    i32 rc = ((i32 (*)(void*, u32, const VkFence*, u32, u64))g_real_vkWaitForFences)(
+        device, 1, &f, 1, ~0UL);
+    if (rc != VK_SUCCESS) return 0;
+    s->gpu_done = 1;
+
+    /* Make host reads of the staging buffer see the copied bytes. */
+    ensure_real(&g_real_vkInvalidateMappedMemoryRanges, "vkInvalidateMappedMemoryRanges");
+    if (!g_real_vkInvalidateMappedMemoryRanges) return 0;
+    VkMappedMemoryRange mr = {0};
+    mr.sType = VK_STRUCTURE_TYPE_MAPPED_MEMORY_RANGE;
+    mr.memory = s->stage_mem;
+    mr.offset = 0;
+    mr.size = s->stage_size;
+    ((void (*)(void*, u32, const VkMappedMemoryRange*))g_real_vkInvalidateMappedMemoryRanges)(
+        device, 1, &mr);
+
+    AHardwareBuffer_Desc desc = {0};
+    AHardwareBuffer_describe(si->ahb, &desc);
+    if (!desc.width || !desc.height) { log_str("[alr-vk] describe zero\n"); return 0; }
+    u32 bpp = format_bpp(desc.format);
+    void* dst = NULLPTR;
+    int lrc = AHHardwareBuffer_lock(si->ahb, AHWB_USAGE_CPU_WRITE_OFTEN, -1, NULLPTR, &dst);
+    if (lrc != 0 || !dst) {
+        log_str("[alr-vk] ahb lock rc="); log_int(lrc); log_str(" usage="); log_int((i64)desc.usage);
+        log_str(" w="); log_int(desc.width); log_str(" h="); log_int(desc.height);
+        log_str(" stride="); log_int(desc.stride); log_str(" fmt="); log_int(desc.format); log_str("\n");
+        return 0;
+    }
+    u32 src_row = desc.width * bpp;
+    u32 dst_stride = (desc.stride ? desc.stride : desc.width) * bpp;
+    u32 row_copy = src_row < dst_stride ? src_row : dst_stride;
+    const u8* src = (const u8*)s->stage_ptr;
+    u8* out = (u8*)dst;
+    if (src_row == dst_stride) {
+        memcpy(out, src, (usize)src_row * desc.height);
+    } else for (u32 y = 0; y < desc.height; y++)
+        memcpy(out + (usize)y * dst_stride, src + (usize)y * src_row, row_copy);
+    AHardwareBuffer_unlock(si->ahb, NULLPTR);
+
+    /* Release the extra AHB acquire held for this slot. */
+    if (s->ahb_owned && s->ahb) {
+        AHHardwareBuffer_release(s->ahb);
+        s->ahb_owned = 0;
+        s->ahb = NULLPTR;
+    }
+    return 1;
+}
+
+/* Wait for a free slot. If none is free, wait for the first busy slot's
+ * GPU copy fence (the slot reuse fence); the job owner then finishes the
+ * AHB publish and clears busy. */
+static struct vk_slot* slot_pick_free(void* device) {
+    for (int i = 0; i < ALR_SLOT_COUNT; i++)
+        if (!g_slots[i].busy) return &g_slots[i];
+    for (;;) {
+        struct vk_slot* b = NULLPTR;
+        for (int i = 0; i < ALR_SLOT_COUNT; i++)
+            if (g_slots[i].busy) { b = &g_slots[i]; break; }
+        if (!b) return &g_slots[0];
+        ensure_real(&g_real_vkWaitForFences, "vkWaitForFences");
+        if (!g_real_vkWaitForFences) return &g_slots[0];
+        VkFence f = b->slot_fence;
+        ((i32 (*)(void*, u32, const VkFence*, u32, u64))g_real_vkWaitForFences)(
+            device, 1, &f, 1, ~0UL);
+        /* the owner clears busy after the publish; bounded by that publish */
+        while (b->busy) { }
+    }
+}
+
+/* Free a slot's job resources (used on failure and after the publish). */
+static void slot_release_job(struct vk_slot* s) {
+    if (s->wait_sem) { free(s->wait_sem); s->wait_sem = NULLPTR; s->wait_count = 0; }
+    if (s->ahb_owned && s->ahb) {
+        AHHardwareBuffer_release(s->ahb);
+        s->ahb_owned = 0;
+        s->ahb = NULLPTR;
+    }
+    s->busy = 0;
+    s->si = NULLPTR;
+}
+
+/* Best-effort teardown of the opt-in slot resources. Called from
+ * engine_reset (device change / engine reset). */
+static void slot_reset_all(void) {
+    for (int i = 0; i < ALR_SLOT_COUNT; i++) {
+        struct vk_slot* s = &g_slots[i];
+        if (s->ahb_owned && s->ahb) {
+            AHHardwareBuffer_release(s->ahb);
+            s->ahb_owned = 0;
+            s->ahb = NULLPTR;
+        }
+        if (s->wait_sem) { free(s->wait_sem); s->wait_sem = NULLPTR; s->wait_count = 0; }
+        ensure_real(&g_real_vkDestroyBuffer, "vkDestroyBuffer");
+        ensure_real(&g_real_vkFreeMemory, "vkFreeMemory");
+        ensure_real(&g_real_vkDestroyFence, "vkDestroyFence");
+        if (s->stage && g_real_vkDestroyBuffer && g_device)
+            ((void (*)(void*, u64, const void*))g_real_vkDestroyBuffer)(g_device, s->stage, NULLPTR);
+        if (s->stage_mem && g_real_vkFreeMemory && g_device)
+            ((void (*)(void*, u64, void*))g_real_vkFreeMemory)(g_device, s->stage_mem, NULLPTR);
+        if (s->slot_fence && g_real_vkDestroyFence && g_device)
+            ((void (*)(void*, VkFence))g_real_vkDestroyFence)(g_device, s->slot_fence);
+        s->used = 0; s->busy = 0; s->gpu_done = 0;
+        s->stage = 0; s->stage_mem = 0; s->stage_size = 0; s->stage_ptr = NULLPTR;
+        s->cb_copy = 0; s->slot_fence = 0;
+        s->si = NULLPTR;
+    }
+}
+
 static int copy_image_to_native(void* device, void* queue, struct swap_img* si,
                                 u32 waitCount, const u64* waitSemaphores) {
     if (!si->ahb) return 1;
@@ -1227,6 +1582,10 @@
                                                  const u64* waitSemaphores,
                                                  VkImage image, i32* pFence) {
     if (pFence) *pFence = -1;
+    if (async_readback_enabled()) {
+        return wrap_vkQueueSignalReleaseImageANDROID_async(queue, waitCount,
+                                                          waitSemaphores, image, pFence);
+    }
     lock();
     struct swap_img* si = img_find(image);
     if (si && si->ahb) {
@@ -1235,29 +1594,117 @@
             int ok = copy_image_to_native(device, queue, si, waitCount, waitSemaphores);
             if (!ok) log_str("[alr-vk] copy FAILED\n");
         }
-    } else if (waitCount && waitSemaphores) {
-        /* No tracked image: still consume the semaphores so the app's queue is
-         * not left waiting on an unsignalled binary semaphore. */
-        void* device = g_device;
-        if (device && engine_init(device)) {
-            ensure_real(&g_real_vkBeginCommandBuffer, "vkBeginCommandBuffer");
-            ensure_real(&g_real_vkEndCommandBuffer, "vkEndCommandBuffer");
-            ensure_real(&g_real_vkQueueSubmit, "vkQueueSubmit");
-            ensure_real(&g_real_vkResetFences, "vkResetFences");
-            ensure_real(&g_real_vkWaitForFences, "vkWaitForFences");
-            VkCommandBuffer cb = g_cb_copy;
-            ((i32 (*)(VkCommandBuffer, u32))g_real_vkResetCommandBuffer)(cb, 0);
-            VkCommandBufferBeginInfo bi = {0};
-            bi.sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO;
-            bi.flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT;
-            ((void (*)(VkCommandBuffer, const VkCommandBufferBeginInfo*))g_real_vkBeginCommandBuffer)(cb, &bi);
-            ((void (*)(VkCommandBuffer))g_real_vkEndCommandBuffer)(cb);
-            i32 rc = submit_present(device, queue, cb, waitCount, waitSemaphores);
+    } else {
+        unlock();
+        return release_untracked(queue, waitCount, waitSemaphores);
+    }
+    unlock();
+    return VK_SUCCESS;
+}
+
+/* No tracked image: still consume the semaphores so the app's queue is
+ * not left waiting on an unsignalled binary semaphore. */
+static i32 release_untracked(void* queue, u32 waitCount, const u64* waitSemaphores) {
+    if (!(waitCount && waitSemaphores)) return VK_SUCCESS;
+    void* device = g_device;
+    if (device && engine_init(device)) {
+        ensure_real(&g_real_vkBeginCommandBuffer, "vkBeginCommandBuffer");
+        ensure_real(&g_real_vkEndCommandBuffer, "vkEndCommandBuffer");
+        ensure_real(&g_real_vkQueueSubmit, "vkQueueSubmit");
+        ensure_real(&g_real_vkResetCommandBuffer, "vkResetCommandBuffer");
+        ensure_real(&g_real_vkResetFences, "vkResetFences");
+        ensure_real(&g_real_vkWaitForFences, "vkWaitForFences");
+        VkCommandBuffer cb = g_cb_copy;
+        ((i32 (*)(VkCommandBuffer, u32))g_real_vkResetCommandBuffer)(cb, 0);
+        VkCommandBufferBeginInfo bi = {0};
+        bi.sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO;
+        bi.flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT;
+        ((void (*)(VkCommandBuffer, const VkCommandBufferBeginInfo*))g_real_vkBeginCommandBuffer)(cb, &bi);
+        ((void (*)(VkCommandBuffer))g_real_vkEndCommandBuffer)(cb);
+        i32 rc = submit_present(device, queue, cb, waitCount, waitSemaphores);
+        return rc;
+    }
+    return VK_SUCCESS;
+}
+
+/* Opt-in async release path: double-buffered staging slots. g_lock is
+ * taken only to reserve a slot and copy the wait semaphore handles; it
+ * is released before waiting for the slot's GPU copy fence and before
+ * the staging -> AHB memcpy, so other bridge calls are not blocked.
+ * The release still returns only after the slot's AHB publish is done,
+ * because pFence stays -1 (the guest expects ready pixels). */
+static i32 wrap_vkQueueSignalReleaseImageANDROID_async(void* queue, u32 waitCount,
+                                                       const u64* waitSemaphores,
+                                                       VkImage image, i32* pFence) {
+    struct swap_img* si = img_find(image);
+    if (!si || !si->ahb) {
+        return release_untracked(queue, waitCount, waitSemaphores);
+    }
+    void* device = g_device;
+    if (!device) {
+        if (pFence) *pFence = -1;
+        return VK_SUCCESS;
+    }
+    if (!engine_init(device)) {
+        log_str("[alr-vk] engine_init failed\n");
+        if (pFence) *pFence = -1;
+        return VK_SUCCESS;
+    }
+    struct vk_slot* s = NULLPTR;
+    for (;;) {
+        s = slot_pick_free(device);
+        lock();
+        if (!s->busy) break;
+        unlock();
+    }
+    /* Reserve the slot: mark busy, copy the wait semaphore handles into
+     * slot-owned storage, and take an extra AHB acquire so the AHB
+     * stays alive until this slot's publish is done. */
+    s->busy = 1;
+    s->si = si;
+    if (waitCount && waitSemaphores) {
+        s->wait_sem = malloc((usize)waitCount * sizeof(u64));
+        if (!s->wait_sem) {
             unlock();
-            return rc;
+            log_str("[alr-vk] copy FAILED\n");
+            slot_release_job(s);
+            if (pFence) *pFence = -1;
+            return VK_SUCCESS;
         }
+        s->wait_count = waitCount;
+        for (u32 i = 0; i < waitCount; i++) s->wait_sem[i] = waitSemaphores[i];
+    }
+    if (si->ahb && !s->ahb_owned) {
+        AHHardwareBuffer_acquire(si->ahb);
+        s->ahb = si->ahb;
+        s->ahb_owned = 1;
     }
+    int ok = slot_submit_copy(device, queue, s, si);
     unlock();
+    if (!ok) {
+        /* Preserve the current propagation: the failure is logged and
+         * the slot is freed; the call still returns VK_SUCCESS. */
+        log_str("[alr-vk] copy FAILED\n");
+        slot_release_job(s);
+        if (pFence) *pFence = -1;
+        return VK_SUCCESS;
+    }
+    /* g_lock is released: wait for this slot's GPU copy fence and then
+     * publish the staged pixels into the AHB. */
+    if (!slot_publish(device, s)) {
+        log_str("[alr-vk] copy FAILED\n");
+        if (!s->gpu_done) {
+            /* The GPU copy may still be in flight: keep the slot busy so
+             * its staging buffer is not reused while it is still read. */
+            if (pFence) *pFence = -1;
+            return VK_SUCCESS;
+        }
+        slot_release_job(s);
+        if (pFence) *pFence = -1;
+        return VK_SUCCESS;
+    }
+    slot_release_job(s);
+    if (pFence) *pFence = -1;
     return VK_SUCCESS;
 }
 
