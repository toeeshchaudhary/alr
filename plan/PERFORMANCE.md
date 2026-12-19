# ALR performance plan for native-resolution games

## Decision

Measure how fast the guest can submit real frames without CPU readback first.
If removing readback buys substantial time, build a GPU presentation path for
ALR-owned Vulkan windows. If it buys little, tackle CPU translation and bridge
traffic first. Keep the existing path as a correctness reference and fallback.
Torch Client is the first workload. Keep app-specific logic out of ALR.

## Evidence from the Ryzen 3 3300X and GTX 1060 6 GB

The monitor runs at 1920×1080, 240 Hz. Hyprland floats ALR at 1600×900.
Frame rates below count completed frame.rgba publications over ten seconds.
They do not count unique frames actually shown on the monitor.

| Workload | Android output | Scene | FPS | Median interval | p95 interval |
|---|---|---|---:|---:|---:|
| Earlier live world | 640×360 | 320×180 | 55.4 | 17.76 ms | 21.16 ms |
| Earlier live sample | 1920×1080 | 960×540 | 34.1 | 20.50 ms | 43.62 ms |
| Latest live sample | 1920×1080 | 960×540 | 42.3 | 22.23 ms | 32.43 ms |
| Isolated headless menu with live client also running | 1920×1080 | 1920×1080 | 42.6 | 23.44 ms | 26.59 ms |

The two live 1080p samples had uncontrolled scene and input. The game logged
a pause before the latest sample. Ten one-second GPU samples alongside that
run averaged 22.2% busy (18–38%, whole GPU). This leaves room to investigate
CPU work and pipeline stalls. It cannot predict FPS in an active world.

One separate 2.012 s host profile showed 34,312 calls, 229.6 ms in handlers,
165.4 ms across 155 fence waits and 9.61 ms across 309 queue submissions.
These are aggregate handler timings. They exclude guest encoding, travel
between processes and most of the display path. Submissions are not frames.

## Where a frame goes today

1. ARM64 app code runs through QEMU. The generated Vulkan bridge forwards
   commands to the host driver. Shared memory imports already avoid some copies.
2. In alr/platform/bootstrap/vulkan_alr.c, wrap_vkQueueSignalReleaseImageANDROID
   holds a lock through copy_image_to_native. A GPU copy lands in a staging
   buffer. submit_present waits synchronously on a shared fence. The guest
   invalidates mapped memory and writes to a locked Android hardware buffer.
3. MiniRuntime.java acquires the latest ImageReader image, copies it into a
   Java array and publishes a temporary file by rename. This can skip images.
4. alr/manager/src/window.rs performs a Wayland round trip, checks the file,
   reads fresh pixels, scales into shared memory, commits and polls again.
   A 4 ms sleep is significant relative to an 8.33 ms budget.

One 1080p RGBA frame is 8,294,400 bytes. At 60 FPS each full-frame pass
handles 498 MB/s of payload before counting both reads and writes. This is
a reason to measure copies, not a measurement of memory saturation.

## 1. Establish a repeatable baseline and a ceiling

- Use one instance, the release build, host Vulkan, 3072 MiB guest memory,
  ALR_FRAME_SIZE=1920x1080 and Torch renderScalePhysical=100. Verify the
  scene line in latest.log. Record driver, clocks, present mode, vsync,
  frame limit, render distance, GUI scale, window size and build revision.
- Warm shaders and chunks for 60 seconds. Replay the same 60-second camera
  route three times from a copy of a saved world. Include standing still,
  turning and traversal. Report loading and cold starts separately. Repeat
  a menu sample for regression checks. Never benchmark a paused world as play.
- Compare against the same native Linux build and scene if available. Otherwise
  use a matched native Vulkan workload for bridge overhead alone. Leave the
  native gameplay gap unknown until a comparable game baseline exists.
- Give each present a sequence number. Track CPU monotonic timestamps at
  guest release, bridge send/receive, fence completion, hardware buffer unlock,
  Java publish, host read, Wayland commit and presentation feedback. Verify
  clock domains before subtracting. Count skips, repeats and discarded frames.
  Sample GPU timestamps around rendering and transfer without blocking for
  query results. Collect per-thread CPU time, IPC waits and GPU busy alongside.
  Check profiling overhead against an uninstrumented run.
- Report median run FPS, p50/p95/p99 frame intervals, worst hitch, input to
  presentation latency and peak memory. Use Wayland presentation feedback
  where available. Label commit-only measurements when feedback is unavailable.
  The current scripts/alr-frame-rate.py measures only the file stage.

### Controlled experiments in order

| Run | Change from baseline | Readout |
|---|---|---|
| A | Full floating 1600×900 window | Actual user experience |
| B | Display 1:1 at 1920×1080 on the same monitor | Scaling and compositor sensitivity, record fullscreen differences |
| C | Headless with existing file publication | Cost and contention from Wayland consumer |
| D | Benchmark-only offscreen sink with real rendering, synchronization and image recycling, no pixel export | Upper bound without readback and publication |
| E | Repeat A and D at 50% scene scale with 1080p output | Effect of scene resolution alone |
| F | Repeat D with a smaller output and matched scene size where supported | Output-dependent work remaining in the guest |

Count completed GPU frames for all runs, including D. Preserve acquisition
limits, semaphore consumption, image layouts and pacing. Verify simulation
continues while headless. Never return success early for unfinished work.
Compare capped and uncapped runs separately after checking Android refresh,
app vsync and driver throttles. Investigate a flat 60 FPS ceiling before
attempting 120. Compare stage timings as well as FPS because stages overlap.

## 2. Choose the first implementation from those results

Prioritize presentation if D reduces median frame time versus A by at least
3 ms or materially improves p95 beyond run-to-run variation. Otherwise start
with section 3. These thresholds are engineering targets, not forecasts.

- If C already wins most of the time, fix the consumer first. Replace polling
  and per-frame round trips with Wayland event dispatch plus frame-ready
  notifications. Reuse input storage, avoid allocation per frame, use compositor
  scaling via viewporter where supported and verify pointer mapping.
- For a large readback cost, prototype a host Vulkan Wayland swapchain owned
  by the process that owns the surface, or export compatible GPU buffers to
  the window process via DMA-BUF. Check device, format, modifier and explicit
  synchronization support on this actual NVIDIA setup before choosing.
  Host memfd import alone does not establish display interoperability.
- Start with one ALR-owned opaque window. Keep Android surface lifecycle,
  input, resize, orientation and backpressure. Use two or three bounded slots
  with independent completion tracking. Wait only before reusing a busy slot.
  Preserve guest acquire and release synchronization. Never overwrite a
  compositor-owned buffer. Keep ImageReader for Android consumers and capture.
- If GPU sharing is unavailable, use a bounded shared buffer ring with event
  notification from the host helper to the presenter. Avoid the Java array,
  file and reread for eligible windows. Retain the existing path for unsupported
  formats and devices. Compare screenshots, color channels, stride and latency.

## 3. Reduce CPU and bridge overhead where measured

- Profile guest render, simulation, QEMU translation, helper and window threads.
  Count blocking replies, bytes and calls per frame by opcode. Compare elapsed
  guest calls with time in host handlers. Check mapped-memory fallback scans.
- If RPC dominates, batch independent command recording operations. Preserve
  ordering, copy pointed-to data before return and flush on result dependencies,
  synchronization and submit. Validate object lifetime and error propagation.
- If guest compute dominates D, isolate game simulation from Vulkan encoding
  with matched ARM64 and native microbenchmarks. Evaluate translation changes
  only on measured hotspots. Keep ABI compatibility and Android behavior.
- If GPU timestamps dominate active gameplay, inspect render passes, barriers
  and transfers. Keep visual quality fixed for the main benchmark.

## 4. Acceptance and rollout

First target 60 displayed FPS at true 1080p with p95 intervals under 20 ms
and p99 under 33 ms. Then test 90 and 120 FPS (11.11 and 8.33 ms budgets).
Define near-native as at least 90% of comparable native throughput with p95
frame time within 15% and no more than one extra refresh of input latency
at matched settings. Do not infer a native baseline from the monitor rating.

Keep changes behind independent switches until repeated gains exceed noise.
Run a 30-minute world soak, at least 100,000 submissions, resize, minimize,
focus changes, disconnect, quit and relaunch. Verify bounded handles and RAM,
no stale frames, no hangs and intact saves. Track the prior disconnect panic
and destroyed-mutex warning separately. Recheck a second Vulkan app and
the software fallback before enabling any fast path by default.
