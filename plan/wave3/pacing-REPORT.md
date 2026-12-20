# PACING2 — synthetic display timing verification and experiment plan

Scope/method: source inspection only of the provided copies `MiniRuntime.java`,
`window.rs`, `PACING.md`, `PERFORMANCE.md`. No build or run was performed here;
the lead builds and measures. Line references for `MiniRuntime.java` are to the
pre-patch copy unless marked patched (+17 lines after L360 in the patched file).

## (a) Verification against PACING.md

| PACING.md claim | Verdict | Evidence (pre-patch lines) |
|---|---|---|
| `DISPLAY_REFRESH` static, read once from `ALR_DISPLAY_REFRESH`, clamp 1–1000, default 60 | Verified | `MiniRuntime.java:32-42`. Invalid/out-of-range/`NaN` falls back to 60.0; fractional values allowed; never re-read. |
| Single `Display.Mode(1, FRAME_W, FRAME_H, DISPLAY_REFRESH)`, `modeId=defaultModeId=1` | Verified (pre-patch) | `:337-347`. Now opt-in extras, §(d). |
| Composer code 8 → 0 timestamps; code 10 → synthetic period/nextVsync from `System.nanoTime`; code 65 → 4 | Verified | `:384-395`. PACING omits that code 10 first writes ints `1, 20` (`:389-390` pre-patch), then nextVsync, period. Phase/value formula exact. |
| Actual presentation at host refresh while guest told `DISPLAY_REFRESH` | Partly inferential | No `wl_surface.frame` and no `wl_output` binding in `window.rs` (grep: none); commits are immediate (`:1224-1230`, `:1258-1264`), so the compositor decides presentation. Host 240 Hz is in `PERFORMANCE.md:13,158`; the copies contain no host-refresh discovery. |
| Dec 20 runs used 240 Hz reported refresh | Consistent, env site not in copies | `PERFORMANCE.md:228-232` (“Android display refresh 240 Hz”, stats period derives from same setting). Code matches (`:387`). Whether the env reached *both* the app process (`makeDisplayInfo`, `:577`) and the separate `--graphics-service` process (`makeSurfaceComposer`, `:402-410`) cannot be verified from these copies. |
| `ImageReader` 4 images, own thread, no throttle/Choreographer/sleep, `acquireLatestImage` drops silently | Verified, with drift below | `:1227`, `:1246-1248`, `:1261-1264`, `:1343`. No sleep/wait in the listener; the synchronous copy+rename on that single thread is implicit serialization. |
| Publish via `frame.rgba.tmp` → rename; trace after rename; stats every 10 | Verified, with drift below | `:1271-1315`, trace `:1317-1325`, stats `:1326-1332`. Stats overwrite `frame.stats` (not append). |
| Host binds compositor/shm/xdg (+viewporter), presentation only if `ALR_PRESENT_STATS`, never `wl_surface.frame` | Verified | `window.rs:1013-1028`. Feedback requested before commit `:1226-1230`, `:1260-1264`. |
| Inotify `IN_MOVED_TO` loop; idle 20 ms with watch, 4 ms + metadata poll without | Verified | `window.rs:920-934`, `:1149-1157`, `:1276-1277`, `:1293-1305`. Nuance: 20 ms also when there is no stream at all. |
| Direct path: fresh pool/buffer per inode, no host copy, cap 6 slots, freed on `wl_buffer.release` | Verified | `:1110-1111` (default on unless `ALR_WINDOW_DIRECT=0`), `:1188-1233`, reaping `:1138-1148`. |
| Non-direct: single read buffer, reuses slots up to `MAX_FREE_BUFFERS=4`, `recycle()` may evict busy index 0 | Verified | `:991`, `:1091-1101`, `:1158-1171`, `:1246-1268`. Nuance: `acquire_frame` creates a new slot when all are busy (`:1075-1081`), so 4 is a recycle-pool cap, not a hard live cap. |
| Timers: exit 6 s, closed-poll 250 ms, input 8 ms, poll 20/4 ms | Verified | `MiniRuntime.java:421-434`, `:1078`; `window.rs:1276`, deadline `:1131`. |

### Drift / omissions in PACING.md

1. **Presentation percentiles now exist.** PACING.md:63-67 says “one aggregate
   `presented_fps` (no per-interval percentiles)”. The copy has
   `PresentationTiming` intervals (`window.rs:141-241`), hitch counters at
   20/33 ms, and report fields `presented_p50/p95/p99/max/hitches/pending`
   (`:70-85`, `:1366-1374`, tests `:1406-1494`). `Presented.refresh` is still
   ignored (`:252`, `..`) and `frames_committed` still counts commits (`:1362`),
   but `frames_presented/discarded` are now reported separately.
2. **Frame-export pool + discard sink.** PACING.md:39 “no bounded ring” omits the
   opt-in `FrameFilePool` (`MiniRuntime.java:1099-1210`: 4 pre-opened tmp inodes,
   `ALR_FRAME_EXPORT_POOL=1`, still one published `frame.rgba` path) and
   `ALR_FRAME_SINK=discard|no-readback` (`:1249-1250`, `:1266`).
3. **Input inotify exists but is additive.** `ALR_INPUT_INOTIFY=1` enables a
   `FileObserver(MODIFY)` wake (`:952-962`); the pump still rearms
   `postDelayed(this, 8)` every run (`:1078`).
4. **PERFORMANCE.md already contains a negative env result:** the flat ~60 FPS
   ceiling persisted with `vsync=false`, smaller output, and reported refresh
   forced to 240 Hz (`PERFORMANCE.md:203-206`), and Dec 20 gameplay ran at
   reported 240 Hz (`:228-232`) — but those Dec 19 figures are publication/menu
   only (`:151-154`, `:210`), not displayed gameplay. Do not treat either as a
   clean presented-frame A/B.

## (b) Where guest-visible timing can throttle, add latency, or distort pacing

1. **`getDisplayStats` period/phase (code 10).** Period and the single Mode use
   the same static `DISPLAY_REFRESH`. At the 60 default on a 240 Hz host, an app
   sleeping to `nextVsync` is capped at ~16.67 ms cadence regardless of host
   capacity; its submissions sit at an arbitrary phase offset to real scanout
   (anchored to `System.nanoTime` origin, `:388-392`), so commits can be
   presented/discarded by the compositor even when the guest hits its target.
   At 240 reported, the synthetic grid is 4.167 ms but still unsynchronized:
   commit-to-present wait is 0–4.2 ms, plus discards when >1 commit lands in a
   host interval. Signature: guest publish intervals follow the *reported* value.
   Not in these copies: any Choreographer/`AChoreographer` vsync source — the
   lead cannot confirm that path from `MiniRuntime.java`/`window.rs` alone.
2. **Supported modes + cached DisplayInfo.** One `DisplayInfo` object is built
   once (`:577`) and returned for every `getDisplayInfo` (`:584-588`); no
   `wl_output` in `window.rs`, so monitor changes are invisible. Apps that cache
   `Display.Mode`/refresh at startup, or pick the maximum-refresh mode, see only
   the env value. Note the copy never sets a `refreshRate` field explicitly
   (grep: none) — the lead should log guest-visible `Display` values in each run
   to prove env/patch effect in both processes.
3. **Buffer-count chain.** Code 65 returns 4 (`:394`), `ImageReader` is 4
   (`:1227`), export pool is 4 when enabled (`:1255`), host direct cap is 6
   (`window.rs:1188`), non-direct pool cap is 4. Four buffers span 66 ms of
   production at 60 FPS but only 16.7 ms at 240 FPS, while export cost is fixed;
   the queue then blocks the producer or `acquireLatestImage` drops frames —
   with **no drop/queue counters anywhere** (also none for direct-path
   overwrite-before-commit or non-direct single `read_buf`). Raising code 65
   alone would be inconsistent with the reader; not recommended.
4. **Frame export serialization.** The listener runs synchronously on the single
   `alr-native-frames` HandlerThread: acquire, copy (direct `FileChannel` fast
   path, or per-pixel row/resample loop `:1292-1310`), rename, then `img.close()`
   releases the buffer. The producer’s buffer is held for the whole copy; at
   1080p that is 8.29 MB/frame (`PERFORMANCE.md:48-50`). The pool only moves
   open/ftruncate off-thread; write+close+rename stay in the callback
   (`:1182-1209`). No explicit throttle, but this is a hard serial stage at 240.
5. **Wayland callback ordering.** No `wl_surface.frame` gating: attach/commit
   immediately (above), `flush` at `:1270`. Feedback ordering is correct
   (requested pre-commit) but only collected when `ALR_PRESENT_STATS` is set,
   and code 8 gives the guest **no** host timestamps, so no guest loop can close
   on real presentation. Loop order polls → drains inotify → `dispatch_pending`
   (`:1310`) → next iteration reaps/releases and commits; configure/release
   effects therefore land one loop iteration later, and a frame arriving before
   `configured` or at the direct cap=6 stays pending while the file may already
   have been overwritten by the next rename.
6. **Frame inotify fallback.** Watch is `IN_MOVED_TO` only (`:928`); overflow
   marks ready (`:965-967`); `IN_IGNORED`/read errors drop the watch
   (`:1299-1303`) to `(ino, mtime)` metadata polling (`:980-988`, checked at loop
   top `:1150-1157`) with a 4 ms poll timeout (`:1276`). Four ms is ~a full frame
   at the 240 target and up to ~4 ms added tail vs the inotify path at 60.
7. **Input inotify fallback / 8 ms pump.** Default (env unset) the `FileObserver`
   is never installed (`:953`); records are read on the main looper every 8 ms
   (`:1078`) and timestamped with `uptimeMillis()` at read time (`:1031`), while
   host pointer/key events discard their Wayland timestamps (`window.rs:430-447`,
   `:547`). Up to ~8 ms quantization (more under main-thread load) plus stepped
   `eventTime`s distort app velocity/pacing; at most 64 records/run (`:1026`),
   a burst remainder waits for the next tick since no new `MODIFY` may occur.
   With `ALR_INPUT_INOTIFY=1`, wake can run immediately (`:946-951`) but the
   8 ms rearm remains.

## (c) Cheapest experiments for the lead today (ranked)

Use one warmed scene/route, alternate order (host load varies,
`PERFORMANCE.md:161-162`), and record per run: guest publish intervals
(`ALR_FRAME_TRACE=1`), host presented p50/p95/p99 + discarded/pending
(`ALR_PRESENT_STATS=1`, now in `window.rs` report), commits, and a guest-side
dump of mode/refresh + `getDisplayStats` period to prove the env reached both
processes. Verify nanoTime vs Presented clock domains before subtracting
(PACING.md §5). No native baseline exists in the docs (`PERFORMANCE.md:62-64,140`)
— no parity claim from these alone.

1. **Env-only refresh sweep (no rebuild).** `ALR_DISPLAY_REFRESH=60` vs `240`
   (unset duplicates 60 as sanity), direct path default, stats+trace on.
   Publish intervals move with reported value → guest paces on ALR synthetic
   clock; unchanged ~16.7 ms → limit inside guest; publish fast but presented
   quantized/discards rise → host alignment. Priors are negative
   (`PERFORMANCE.md:203-206`) but were not presented-frame gameplay A/Bs.
2. **Sink/pool isolation (env-only).** Same scene: file publish vs
   `ALR_FRAME_EXPORT_POOL=1` vs `ALR_FRAME_SINK=discard` (trace intervals only
   for discard). Isolates serial export/rename/pool from guest production.
3. **Presentation path A/B (env-only).** `ALR_WINDOW_DIRECT=1` vs `0` at the
   better refresh from (1): direct cap-6/fresh-pool-per-frame vs copy+scale/
   pool-4 (`window.rs:1188-1268`). Read presented percentiles + discarded.
4. **Patched mode-list decoupling (one rebuild, §d).**
   `ALR_DISPLAY_REFRESH=60` alone vs `=60` + `ALR_EXTRA_DISPLAY_MODES=240` vs
   `=240` alone. Separates Mode-enumeration/preferred-mode effects from
   stats-period/default-refresh effects, which env (1) conflates.
5. **Input inotify (env-only, latency only).** `ALR_INPUT_INOTIFY=1` vs unset
   with `ALR_INPUT_TRACE=1` and scripted touch/move; measure input-to-next-
   publish/presented tail. Expect partial effect (8 ms rearm remains).
6. **Frame-inotify-loss A/B — defer.** No env kill-switch for the frame watch
   exists in the copy; forcing watch failure is host-manipulation, not a clean
   toggle. Needs a future opt-in (e.g. `ALR_FRAME_NO_INOTIFY`) — not this patch.

## (d) One minimal opt-in patch (applied to `MiniRuntime.java` copy)

Adds extra `Display.Mode`s only when `ALR_EXTRA_DISPLAY_MODES` is set (e.g.
`90,120,240`): ids 2.., same `FRAME_W×FRAME_H`, primary mode/default unchanged,
invalid/duplicate/out-of-range tokens skipped, capped at 17 modes. Unset/empty
yields exactly the old single-mode array. No change to `DISPLAY_REFRESH`,
`getDisplayStats`, `ImageReader`, or `window.rs`. Risk: an app selecting the
highest extra mode will pace faster than the (primary) stats period — that is
the intended experiment; it is opt-in only and must not be enabled by default
in any launcher. A reflection failure on a parsed token fails fast at display
creation (same as the primary mode), not in steady-state framing.

```diff
--- a/MiniRuntime.java
+++ b/MiniRuntime.java
@@ -338,9 +338,26 @@
         Constructor<?> mc = modeCls.getDeclaredConstructor(int.class, int.class, int.class, float.class);
         mc.setAccessible(true);
         Object mode = mc.newInstance(1, FRAME_W, FRAME_H, DISPLAY_REFRESH);
-        Class<?> modeArrCls = java.lang.reflect.Array.newInstance(modeCls, 1).getClass();
-        Object arr = java.lang.reflect.Array.newInstance(modeCls, 1);
-        java.lang.reflect.Array.set(arr, 0, mode);
+        java.util.List<Object> modes = new java.util.ArrayList<>();
+        modes.add(mode);
+        // Opt-in experiment only: ALR_EXTRA_DISPLAY_MODES=90,120,240 appends
+        // modes (ids 2..) at the same size; unset/invalid/dup keeps one mode.
+        String extra = System.getenv("ALR_EXTRA_DISPLAY_MODES");
+        if (extra != null && !extra.isEmpty()) {
+            java.util.List<Float> seen = new java.util.ArrayList<>();
+            seen.add(DISPLAY_REFRESH);
+            for (String part : extra.split(",")) {
+                if (modes.size() > 16) break;
+                try {
+                    float hz = Float.parseFloat(part.trim());
+                    if (!(hz >= 1 && hz <= 1000) || seen.contains(hz)) continue;
+                    seen.add(hz);
+                    modes.add(mc.newInstance(modes.size() + 1, FRAME_W, FRAME_H, hz));
+                } catch (NumberFormatException ignored) {}
+            }
+        }
+        Object arr = java.lang.reflect.Array.newInstance(modeCls, modes.size());
+        for (int i = 0; i < modes.size(); i++) java.lang.reflect.Array.set(arr, i, modes.get(i));
         setField(info, "supportedModes", arr);
         setField(info, "modeId", 1);
         setField(info, "defaultModeId", 1);
```

Lead test: build; unset → guest sees one 60 Hz mode (smoke); `60`+extra `240`
→ modes {60,240}, stats period still 16.667 ms; `240`+extra `60,240` → {240,60}
(dup dropped). Compare publish vs presented intervals/discards per §(c)(4).

## Remaining work

Dynamic host-refresh discovery (`wl_output` + debounce, PACING.md §4), guest
presentation timestamps (code 8 is empty), optional `wl_surface.frame` gating,
drop/queue/sequence counters, host input timestamps, a frame-watch kill-switch
env for experiment (6), and a matched native baseline — none attempted here.
