# RPC2: wire protocol / coalesced no-reply (source inspection)

Scope: copies only (`bridge.c`, `generate.py`, `alr_vk_profile.py`, `PERFORMANCE.md`). No parent paths read/edited. No build/run; lead generates/builds/tests.

## 1) Wire protocol as implemented today (line refs = this copy)

### Framing
- One LP64 little-endian socket stream (`_Static_assert(sizeof(void*)==8)`, `bridge.c:46`). Socket path `ALR_VK_SOCKET` default `/dev/socket/alr-vulkan` (`bridge.c:39-41`).
- Request/reply header (`bridge.c:47-55`):
  - `command` (u32) = opcode index into generated `entries[]`.
  - `length` (u32) = argument payload bytes.
  - `result` (i64) = VkResult/return value (host->guest).
  - `internal_submit` (u64) = guest sets 1 for HAL private `vkQueueSubmit` (`generate.py:149-152`); host ORs `CAP_RELEASE_BATCH` bit in replies when batch-releases is enabled (`bridge.c:541`).
  - `copy_back` (u64) = guest: 0 no output payload needed back, 1 output payload returned; guest uses `NO_REPLY=2` only for negotiated ordered void releases (`bridge.c:52-55,218,253`). Host echoes 0/1 for normal replies; NO_REPLY is a request-side sentinel handled before reply.
  - `map_offset` (u64) exists in header (unused by this path here).
- Constants: `CAP (32u<<20)` max payload, `LIMIT 262144` handle/token slots, `MAX_RANGES 65536` copy/output/range slots (`bridge.c:42-45`). `take()` bounds payload layout (`bridge.c:137-142`).

### Guest -> host request flow
- `begin()` locks one global mutex (`pthread_mutex_lock`, `bridge.c:158-161`), connects once, allocates arena with `sizeof(header)` prefix for combined read (`bridge.c:162-176`), resets per-call state (`bridge.c:177-180`). `finish()` unlocks and returns `header.result` (`bridge.c:182-187`).
- Per argument walk (`generated.h` via `generate.py`) serializes pointed-to data into arena; outputs register copy-back/object slots (`block/string/objects`, `bridge.c:303-365`).
- Three send modes:
  - `record()` for deferred `vkCmd*` void commands: requires no copies/outputs, enqueues only (`generate.py:121,139,143`, `bridge.c:209-212`).
  - `release_packet()` for selected void no-output releases: if host capability not negotiated falls back to `transact()`; else sets `copy_back=NO_REPLY` and enqueues (`bridge.c:251-255`, `generate.py:123-143`).
  - `transact()` for synchronous calls: sets `copy_back = ncopy!=0`, enqueues request, drains pending, waits for reply, validates header, optionally reads output payload, records negotiated `batch_releases` capability bit, applies dispatch IDs and output copies (`bridge.c:214-250`).
- Pending coalescing (socket write coalescing): `pending[256*1024]` accumulates serialized packets. `enqueue_packet()` appends header+payload, draining first if it would overflow; oversized single packet is sent directly (`bridge.c:190-208`). `drain()` sends the whole pending buffer with one `transfer()`/`send()` loop (`bridge.c:192-195`). `transact()` piggybacks any queued records/releases before the synchronous request and then drains once (`bridge.c:216-220`).

### Host receive/dispatch/reply flow
- Main loop reads header then payload via `receive_request()` (`bridge.c:517-523`). Without batching it does one recv per request part (`bridge.c:91-97`). With batching it reads into a 64 KiB read-ahead buffer and copies out (`bridge.c:88-115`) - read-ahead is host-side only (comment `bridge.c:86-88`).
- Dispatch by opcode (`bridge.c:526`), profile timing (`bridge.c:525-535`).
- Reply rules (`bridge.c:536-547`):
  - `vkCmd*`: no reply (`continue`).
  - `copy_back==NO_REPLY`: accepted only when batch_releases enabled and no `map_fd` pending and no object outputs (`nobj==0`); no reply (`bridge.c:537-540`).
  - Otherwise host advertises `CAP_RELEASE_BATCH` in `internal_submit` when batch_releases enabled, logs negative results, increments submit counter on successful `vkQueueSubmit`, sends reply (`bridge.c:541-546`).
- `reply()` sends header, and payload only when `copy_back` nonzero (`bridge.c:116-135`). With `batch_io && copy_back` it uses `sendmsg` iovec for header+payload and handles partial writes (`bridge.c:123-135`).

### Which calls return replies / ordering / sync
- Replies returned: every call except deferred `vkCmd*` void records and negotiated `NO_REPLY` release packets. `vkCmd*` void: no guest wait, no host reply (`generate.py:121,139`, `bridge.c:536`). NO_REPLY: guest does not wait, host does not reply (`bridge.c:251-255,537-540`).
- Ordering: guest holds one mutex across begin/record/transact/finish (`bridge.c:158-187`), so packet emission order is serialized across guest threads. Queued command records are drained before every synchronous transact (`bridge.c:216-220`). Host processes one stream sequentially in one loop (`bridge.c:517-547`).
- Sync points: every `transact()` waits for a header (and maybe output payload) before unlocking. `vkQueueSubmit/2` flush mapped memory on host before real submit (`generate.py:166`). `vkMapMemory` has special fd/mirror handling (`generate.py:144`, host side in mapped/generated code not in this dir).

### BATCH_IO / BATCH_RELEASES current behavior and limits
- `ALR_VK_BATCH_IO`: guest sets `batch_io` (`bridge.c:170`), host sets `batch_io` (`bridge.c:515`). Effect: host read-ahead buffer for requests (`bridge.c:91-115`); guest reads combined header+payload for output-copy replies (`bridge.c:221-227`); host replies with `sendmsg` iovec when `copy_back` is set (`bridge.c:118-135`).
- `ALR_VK_BATCH_RELEASES`: host enables batch_releases and implies batch_io (`bridge.c:514-515`); guest enables batch_io (`bridge.c:170`). Host advertises `CAP_RELEASE_BATCH` on normal replies (`bridge.c:541`). Guest records negotiated capability from reply (`bridge.c:228`). Only then may `release_packet()` elide replies (`bridge.c:251-255`).
- Limits/guards:
  - pending buffer 256 KiB (`bridge.c:190`); full/oversized forces drain/direct send.
  - host read-ahead 64 KiB (`bridge.c:88`).
  - payload cap 32 MiB (`bridge.c:42,519`); token/range limits 262144/65536 (`bridge.c:43-44`).
  - NO_REPLY forbidden when not negotiated, when `map_fd>=0`, or when packet has object outputs (`bridge.c:538`).
  - `release_packet()` only used for void calls; it falls back to `transact()` when negotiation absent (`bridge.c:252`).

## 2) Evidence-quantified avoidable churn (PERFORMANCE.md / host profile)

Source: `PERFORMANCE.md` "A current host bridge profile (2 s windows)... ~44,280 calls and 175–185 ms in handlers (8.8–9.2% of wall time); `vkWaitForFences` was the largest item (117–128 ms / 240 calls)". The same section reports hot counts in that 2 s window:

| Call | Count / 2s | Class (from generate.py / Vulkan) | Sync round-trip today? | Return value consumed by guest? | Notes |
|---|---:|---|---|---|---|
| `vkCmdPipelineBarrier` | 5003 | `vkCmd*`, void (`generate.py:121`) | No (deferred record, no reply) | No (void) | Churn is encode/dispatch frequency, not RPC reply wait. |
| `vkCreateBuffer` | 3218 | VkResult, output `pBuffer` | Yes (`transact`) | Yes (VkResult + handle) | Cannot elide reply without changing result/handle delivery. |
| `vkBeginCommandBuffer` | 3096 | VkResult, no output payload | Yes | Yes by API contract (VkResult returned) | Output-free but not void. |
| `vkResetCommandPool` | 1062 | VkResult, no output payload | Yes | Yes by API contract | Output-free but not void; host also does pool reset side effects. |
| `vkCreatePipelineLayout` | 19 | VkResult, output | Yes | Yes | Small count. |

Avoidable *reply* churn in this list is therefore limited to calls that are truly void/output-free. The listed hot offenders are mostly either already-deferred command records (`vkCmdPipelineBarrier`) or VkResult-returning calls whose results/outputs are API-visible (`vkCreateBuffer`, `vkBeginCommandBuffer`, `vkResetCommandPool`, `vkCreatePipelineLayout`). The existing pending buffer already coalesces multiple deferred/release packets into one socket write before a sync point (`bridge.c:190-220`); the remaining cost for deferred calls is packet encoding/host dispatch, not reply round-trips.

## 3) One smallest opt-in wire change (implemented in copies)

New env switch: `ALR_VK_COALESCE=1` (guest and host).

Change: extend no-reply elision (existing `NO_REPLY` + `CAP_RELEASE_BATCH` negotiation, no new packet format) to additional *void*, *output-free* Vulkan calls whose return value is not consumed by the guest wrapper. Coalescing into one socket write is already provided by the pending buffer; this change removes per-call reply round-trips for the selected calls when negotiated.

Selected expanded set (generated): `vkUpdateDescriptorSets` and `vkDestroy*` except `vkDestroyDevice`/`vkDestroyInstance` (`generate.py:130-143`). Existing release set remains (`vkDestroyBuffer`, `vkDestroyBufferView`, `vkDestroyImageView`, `vkDestroyFramebuffer`, `vkDestroySampler`, `vkFreeCommandBuffers`). Device/instance teardown remain synchronous (`transact`).

Runtime behavior:
- Guest sets `coalesce` and enables batch_io when `ALR_VK_COALESCE` is set (`bridge.c:169-171`).
- Host sets `coalesce`, advertises/accepts batch-releases (and batch_io) when `ALR_VK_COALESCE` or `ALR_VK_BATCH_RELEASES` is set (`bridge.c:513-515`).
- Expanded calls emit `if(coalesce)release_packet();else transact();` (`generate.py:141-143`). `release_packet()` still falls back to `transact()` unless `CAP_RELEASE_BATCH` was negotiated (`bridge.c:251-255`).
- Host-side NO_REPLY handling is unchanged except being reachable under coalesce-enabled negotiation: it rejects NO_REPLY without negotiation, with pending `map_fd`, or with object outputs (`bridge.c:537-540`).

Why this is the smallest safe wire change: no header/layout change, no new opcode, no reply-payload format change. It reuses existing NO_REPLY sentinel and CAP_RELEASE_BATCH capability bit.

## 4) Correctness argument / failure modes

- **Ordering:** guest serializes emission under one mutex (`bridge.c:158-187`). Queued records/releases remain in-order in `pending` and are drained before synchronous transacts (`bridge.c:192-220`). Host processes stream sequentially (`bridge.c:517-547`). No-reply packets do not create out-of-order replies because they create no replies.
- **Return values/errors:** only void commands are selected (`generate.py:137-138` assertions). Guest wrappers for void calls do not return VkResult; host still executes the command and logs negative results only on normal replied paths (`bridge.c:542`) - for NO_REPLY void destroys/updates there is no result to propagate; failure would surface as host-side validation/driver effect (same class as existing no-reply releases). VkResult-returning calls (including BeginCommandBuffer/ResetCommandPool/CreateBuffer) are not elided.
- **Partial writes/reads:** existing `transfer()` loops handle partial send/recv (`bridge.c:73-84`); `drain()` uses `transfer()`; batched reply uses `sendmsg` partial-write handling (`bridge.c:124-135`); host read-ahead copies bounded bytes (`bridge.c:98-114`).
- **Reply association:** unchanged. Synchronous transact reads exactly one reply and validates `length` and `copy_back` match (`bridge.c:221-227`). Coalesced calls produce no reply, so they cannot desynchronize reply association. NO_REPLY is only accepted when negotiated and has no outputs/map fd (`bridge.c:538`).
- **Thread safety:** unchanged single guest mutex; pending buffer is guarded by same mutex. No new shared mutable state.
- **Flush on shutdown:** process/socket teardown is unchanged; pending data is drained before any synchronous transact. A process exit without a following sync call can drop queued no-reply records that were not drained - same exposure class as existing deferred vkCmd records; coalesce is opt-in and limited to void destroy/update calls.
- **Handle retirement/synchronization:** host still runs normal `visit_*`/`checked()`/object retirement logic for every packet, including NO_REPLY packets (`bridge.c:520-536`); only reply is skipped. Memory/device/instance teardown and map/unmap/free-memory special cases remain synchronous (`generate.py:126,145,155-168`).
- **Fallback:** no host advertisement => `release_packet()` falls back to `transact()` (`bridge.c:252`). Guest coalesce also enables batch_io only locally; without host support no NO_REPLY is sent.

Failure modes / risks:
- If host advertises batch_releases but a future caller expects a void destroy/update to act as an error-reporting barrier, no guest-visible VkResult exists (void API) but host-side error logging is also skipped for NO_REPLY path; diagnosis relies on later failures/logs.
- Expanding NO_REPLY set increases reliance on negotiation correctness; a mismatched host/guest could misuse NO_REPLY (guarded by host checks).
- Not a win for the cited VkResult hot spots (CreateBuffer/BeginCommandBuffer/ResetCommandPool). Real gain, if any, would be from fewer void destroy/update round-trips and from already-present pending-buffer write coalescing; lead must measure.
- `generated.h` must be regenerated from updated `generate.py` for the guest/host builds to pick up the change.

## Unified diff (copies)

```diff
diff --git a/bridge.c b/bridge.c
--- a/bridge.c
+++ b/bridge.c
@@
 static int fd=-1;
 static int batch_io;
+static int coalesce;
 static size_t used,depth,limit;
@@
-        batch_io=getenv("ALR_VK_BATCH_IO") || getenv("ALR_VK_BATCH_RELEASES");
+        coalesce=getenv("ALR_VK_COALESCE")!=0;
+        batch_io=coalesce || getenv("ALR_VK_BATCH_IO") || getenv("ALR_VK_BATCH_RELEASES");
@@
     int profile=getenv("ALR_VK_PROFILE")!=NULL;
-    int batch_releases=getenv("ALR_VK_BATCH_RELEASES")!=NULL;
+    coalesce=getenv("ALR_VK_COALESCE")!=NULL;
+    int batch_releases=coalesce || getenv("ALR_VK_BATCH_RELEASES")!=NULL;
     batch_io=batch_releases || getenv("ALR_VK_BATCH_IO");

diff --git a/generate.py b/generate.py
--- a/generate.py
+++ b/generate.py
@@
-    deferred = c.startswith('vkCmd') and ret == 'void'
-    # No result or guest output, and no asynchronous update-after-bind
-    # semantics. Keep memory, device and instance teardown synchronous.
-    release = c in {'vkDestroyBuffer', 'vkDestroyBufferView', 'vkDestroyImageView',
-                    'vkDestroyFramebuffer', 'vkDestroySampler', 'vkFreeCommandBuffers'}
-    if release: assert ret == 'void'
-    action = 'record' if deferred else ('release_packet' if release else 'transact')
-    print(f'visit_{c}(a); {action}();')
+    deferred = c.startswith('vkCmd') and ret == 'void'
+    # No result or guest output, and no asynchronous update-after-bind
+    # semantics. Keep memory, device and instance teardown synchronous.
+    release = c in {'vkDestroyBuffer', 'vkDestroyBufferView', 'vkDestroyImageView',
+                    'vkDestroyFramebuffer', 'vkDestroySampler', 'vkFreeCommandBuffers'}
+    # ALR_VK_COALESCE=1: elide replies for additional void, output-free
+    # commands whose return value is not consumed. Ordered by the pending
+    # stream; host still logs/logs-failure and checks packet shape.
+    coalesce = (ret == 'void' and not deferred and not release and (
+        c == 'vkUpdateDescriptorSets' or
+        (c.startswith('vkDestroy') and c not in ('vkDestroyDevice', 'vkDestroyInstance'))
+    ))
+    if release: assert ret == 'void'
+    if coalesce: assert ret == 'void'
+    if deferred: action = 'record()'
+    elif release: action = 'release_packet()'
+    elif coalesce: action = 'if(coalesce)release_packet();else transact()'
+    else: action = 'transact()'
+    print(f'visit_{c}(a); {action};')
```
