# ALR pacing, refresh and timer trace

Scope: ALR's own pacing only (`MiniRuntime.java`, `alr/manager/src/window.rs`).
No guest CPU profiling, DBT, RPC, presentation statistics or paired benchmark
work is repeated here. All statements are from these two files.

## 1. What sets display timing today

### Guest-visible refresh (MiniRuntime.java)

- `DISPLAY_REFRESH` is a `static final float` read once from `ALR_DISPLAY_REFRESH`
  (clamped 1–1000, default **60.0**). It never changes while the process lives.
- `makeDisplayInfo()` publishes exactly one `Display.Mode`
  `(id=1, FRAME_W, FRAME_H, DISPLAY_REFRESH)` as `supportedModes`, with
  `modeId = defaultModeId = 1`. No mode list, no 240 Hz option unless set.
- `makeSurfaceComposer()` (`ISurfaceComposer`) answers:
  - code 8 `getSupportedFrameTimestamps` → **0 entries**. The guest cannot ask
    for host present/surface timestamps.
  - code 10 `getDisplayStats` → one `nextVsync = now - now % period + period`
    and `period = round(1e9 / DISPLAY_REFRESH)`. This is a **synthetic
    60 Hz-domain clock phase-locked to `System.nanoTime`**, unrelated to when the
    compositor actually refreshes.
  - code 65 `getMaxAcquiredBufferCount` → 4 (matches `ImageReader` `maxImages=4`).
- The panel period and the reported Display mode come from the same constant, so
  they are internally consistent, but neither follows the host monitor.

### Frame production and delivery (MiniRuntime.java)

- `startNativeSurface()` creates `ImageReader` `FRAME_W×FRAME_H`, RGBA_8888,
  `maxImages=4`, and delivers `surfaceCreated`/`surfaceChanged` once.
- The `OnImageAvailableListener` runs on its own `HandlerThread`
  (`alr-native-frames`). There is **no throttle, Choreographer wait or vsync
  sleep** in ALR: every callback runs immediately. Pacing comes from whatever
  the guest app does before queueing a buffer.
- `acquireLatestImage()` silently **drops** older queued images; there is no
  counter of skipped images.
- Publication: copy the plane to `frame.rgba.tmp` (direct `FileChannel` write
  when rowStride == W*4 and pixelStride == 4, else row loop/resample) then
  `Os.rename` to `frame.rgba`. One file path, no bounded ring.
- Optional `ALR_FRAME_TRACE` writes an 8-byte big-endian `System.nanoTime()`
  **after** the file rename. `ALR_FRAME_STATS` writes a count/time pair every
  10 frames. Neither records a unique frame sequence number.

### Host consumer (window.rs)

- Binds `wl_compositor`, `wl_shm`, `xdg_wm_base`, optional `wp_viewporter`; binds
  `wp_presentation` only when `ALR_PRESENT_STATS` is set. It **never calls
  `wl_surface.frame`**, so host commits are not refresh-synchronized.
- Loop is event-driven, not timer-paced: `poll()` on the Wayland fd and an
  inotify fd watching `/dev/alr-frames` for `IN_MOVED_TO` of `frame.rgba`.
- Idle wait is `remaining.clamp(1, max_wait)` with `max_wait = 20 ms` when an
  inotify watch exists and **4 ms** plus metadata polling when it does not.
  The wake itself is immediate on `IN_MOVED_TO`; the timeout only bounds idle exit.
- Direct path (`ALR_WINDOW_DIRECT`, Xbgr8888/Abgr8888 + viewporter): each guest
  file inode becomes a fresh `wl_shm` pool/buffer, attached and committed with
  `vp.set_destination(w,h)`. No host copy or scale. Backpressure is implicit:
  no new slot while `file_slots.len() >= 6`; slots are destroyed only on
  `wl_buffer.release`. So a slow compositor stalls ALR by dropping nothing but
  delaying the next commit.
- Non-direct path re-reads `frame.rgba` into a buffer, renders/scales into a
  reused `wl_shm` slot (up to `MAX_FREE_BUFFERS = 4`), and commits when dirty.
  Only one pending image is held; there is no coalescing count.
- If `ALR_PRESENT_STATS` is set, `wp_presentation` gets feedback per commit;
  `Presented` timestamps feed `shown`/`discarded` and one aggregate
  `presented_fps` (no per-interval percentiles in the file). The `refresh` field
  of `Presented` is ignored (`..`). Reports count `frames_committed` (commits),
  which is not displayed frames.
- `destroy_slot`/`recycle`: `recycle()` caps at 4 but can evict index 0 of the
  free list even if it is still marked busy, if all four are busy.

### Timers in ALR

| Timer | Where | Effect |
|---|---|---|
| Exit deadline (`ALR_EXIT_SECONDS`, default 6 s) | MiniRuntime | process lifetime |
| `window.closed` polling every 250 ms when interactive | MiniRuntime | close latency |
| Input pump `handler.postDelayed(this, 8)` | MiniRuntime | up to ~8 ms input quantization |
| `poll` idle timeout 20 ms / 4 ms | window.rs | idle exit only; not frame pacing |
| `opts.seconds` deadline | window.rs | window lifetime |

## 2. App limits vs runtime pacing

**App-limited** (ALR adds no wait): number of buffers the guest queues, and
therefore frame rate. `ImageReader` accepts up to 4 outstanding images and
`acquireLatestImage` drops stale ones; there is no ALR frame limiter at all.
A game that submits slower than refresh is app/simulation/GPU limited.

**Runtime-paced or runtime-shaped:**

- **Reported vsync and refresh** come from `ALR_DISPLAY_REFRESH` (default 60),
  not from the monitor. Apps that pace against `getDisplayStats` nextVsync are
  following a synthetic clock that is phase-arbitrary relative to the real
  panel, so guest cadence can beat against actual scanout and produce
  compositor discards even when the app hits its target.
- **No host frame callback**: commits free-run and the compositor decides
  coalescing; a commit produced mid-refresh is only shown on a later refresh.
  At 240 Hz this adds up to ~4.2 ms; at 60 Hz up to ~16.7 ms of phase jitter,
  independent of app speed.
- **Wayland presentation feedback** is off unless `ALR_PRESENT_STATS`, and
  `getSupportedFrameTimestamps` is empty, so ALR currently gives the guest no
  host presentation time. Any pacing loop closing on host output must come
  from ALR.
- **Poll fallback**: without an inotify watch, frames are discovered by
  metadata polling with a 4 ms timeout, adding up to ~4 ms before commit and
  changing the tail compared with the inotify path.
- **Direct-path slot cap 6**: if the compositor retains buffers, ALR delays
  the next commit. This is real runtime backpressure, not app pacing.
- **Input pump 8 ms**: input polling is a fixed timer not tied to refresh,
  adding up to one tick before a touch/key reaches the app.

Known ALR-side gap: on a 240 Hz panel with `ALR_DISPLAY_REFRESH` unset, the guest
is told 60 Hz and 16.67 ms vsync while commits are unthrottled; with it set to
240, the guest's vsync is still synthetic and unsynchronized. That is enough to
explain a ceiling only when guest pacing reacts to the reported value — it must
be measured, not assumed.

## 3. Measurable pacing test (no code changes)

Use existing switches only; keep one instance and real 1080p gameplay scene as
in PERFORMANCE.md. Run the same route with `ALR_FRAME_TRACE=1`,
`ALR_PRESENT_STATS=1`, `ALR_WINDOW_DEBUG=1` and record:
guest publish timestamps (`frame.trace`), Wayland commit count
(`frames_committed`), `Presented`/`Discarded` counts and `presented_fps`.
Instrumentation must include a per-frame `wp_presentation` series, but leave
the assigned statistics work untouched — treat the series as a raw log.

Distinguish causes by varying one knob per run and comparing *intervals*, not
FPS:

1. `ALR_DISPLAY_REFRESH=60` vs `240` (and panel's true mode), app vsync on/off.
   - If guest publish intervals move with the reported value, guest pacing
     follows ALR's synthetic clock.
   - If guest publish intervals stay fixed (~16.7 ms) while the panel is
     240 Hz, the limit is inside guest/app pacing, not ALR transport.
   - If guest publishes faster but `Presented` intervals stay at one real
     refresh (or a multiple) with rising `Discarded`, the limit is host
     compositor/refresh alignment, not the guest.
2. `ALR_WINDOW_DIRECT=1` vs `0` at the same scene: compares copies and the
   slot-cap path against direct attach. Also compare with inotify unavailable
   (e.g. monitor path) to expose the 4 ms poll penalty.
3. Latency: one-way delay = `Presented` tv_nsec (CLOCK_MONOTONIC per Wayland)
   minus `frame.trace` `System.nanoTime` (also CLOCK_MONOTONIC on Linux). Verify
   clock domains before subtracting. Report p50/p95/p99 of that delay and of
   guest publish intervals, plus `Discarded/committed`. A high, jittery delay
   with short guest intervals points at runtime presentation; short delay with
   long guest intervals points at the app.
4. Confirm idle cost: window idle wait (20 ms) and input pump (8 ms) only
   matter when no frame/input is pending; measure touch-to-present under a
   touched frame to see whether the 8 ms timer shows up in the tail.

Pass criterion for "runtime pacing is not the limit": at matched settings,
guest publish p95 and host presented p95 are within run-to-run noise of each
other, `Discarded` is ~0, and `Presented` intervals track the panel's real
period without extra multiples.

## 4. Safe dynamic refresh discovery for multi-monitor Wayland

Goal: make ALR report the refresh of the output the window is actually on,
without guessing from frame rate or monitor marketing specs.

1. **Source of truth per output**: bind `wl_output` (version ≥ 2 for `done`,
   ≥ 4 for `name`/`description`); record `wl_output.mode` entries with
   `current`/`preferred` flags and the `refresh` field in mHz. The current mode
   is the `current` one (else preferred). Per-output `scale`/geometry are
   tracked separately. Wayland gives refresh only through mode events, one set
   per monitor.
2. **Which output**: listen to `wl_surface.enter`/`leave` (and
   `wl_surface.preferred_buffer_scale`). The window's output is the entered
   output for the active surface; on `leave`, drop it. When the surface is on
   several outputs, keep the last-entered one, and record that as an assumption
   — Wayland v4 does not expose overlap area. Never silently switch to an
   unrelated output when the current one disappears; recompute from remaining
   `enter` set or keep the last known value.
3. **Validation from presentation feedback**: when `ALR_PRESENT_STATS` is on,
   `wp_presentation.feedback.Presented` carries `refresh` (ns period, 0 if
   unknown). Use it only to confirm a mode-derived value; if feedback refresh
   is consistently nonzero and differs by more than ~1%, prefer it only after
   N consecutive samples and only for the same output. Never treat 0 as a
   change. Do not use `Presented` *intervals* for refresh: those reflect app
   rate and VRR, not panel capacity.
4. **Debounce and publish**: require a new mode refresh to persist across two
   consecutive `wl_output.done` events or a short (e.g. 300 ms) window before
   acting. Publish the accepted Hz to a small ALR-owned file (e.g. next to the
   frame exchange) or read it from the graphics-service process; `MiniRuntime`
   and the graphics-service currently compute `DISPLAY_REFRESH` and the
   `getDisplayStats` period once at startup, so the consumer must be moved to
   read the current value per `getDisplayInfo`/`getDisplayStats` call and the
   display rate must be derived from one shared value. Keep `ALR_DISPLAY_REFRESH`
   as an explicit override that disables discovery.
5. **Limits**: ALR has no display-change notification path to the guest
   (DisplayManager stub is static, `getSupportedFrameTimestamps` returns none).
   Apps that cache `Display.getRefreshRate()` or `getDisplayStats` before a
   monitor change will not be re-notified; that is an explicit limitation to
   state, not a silent resample. On VRR the reported refresh may oscillate;
   debouncing and preferring the mode value keep it stable. Unknown/zero mode
   refresh falls back to the last known value or the override, never a guess
   from frame timings.

## 5. Untested assumptions

- That `System.nanoTime()` in the guest and Wayland `Presented` timestamps use
  the same CLOCK_MONOTONIC domain and can be subtracted directly.
- That the guest reads `getDisplayStats`/Display mode on every pacing decision
  rather than caching it at startup (code here suggests the values are static).
- That `wl_output` v4 mode events are sufficient for the compositor in use.
- That `last entered output` matches the displayed output when spanning
  monitors.
- That removing the 4 ms poll fallback penalty is achievable in deployments
  where inotify is unavailable; not measured here.
