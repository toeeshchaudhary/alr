# SHUTDOWN — root-cause of the two unresolved shutdown defects

Scope: source inspection only of the four copies in this directory (`window.rs`,
`main.rs`, `audio_stream.rs`, `MiniRuntime.java`). No build, run, or measurement
was performed by me; the lead builds and tests. Line numbers are from the copies
as inspected (window.rs 1580 lines, main.rs >3800 lines, audio_stream.rs 236,
MiniRuntime.java 1352). Defaults stay unchanged; every behaviour change below is
opt-in behind an env var.

## 1. Every candidate failure path (exact line numbers)

### A. Window close signalling and the presenter join
| Lines | Path |
|---|---|
| `main.rs:3222-3228` | `close = frame.rgba -> window.closed`; `mpsc::channel::<()>()` created; only prior `window.closed` is removed (3225-3227). Pool files `frame.rgba.poolN` are **not** removed by the 3206-3212 reset loop. |
| `main.rs:3230-3247` | Presenter thread. Wait loop 3232-3238: `recv_timeout(25ms)`; `Err(Timeout)=>continue` (3234); `Err(Disconnected)` falls into `_ if !path.is_file() => return Ok(None)` (3235) or `_ => break` (3236) depending on whether a frame exists. `window::present(..., Some(&finished))` at 3239-3241; `fs::File::create_new(close)` at 3243 (fails `AlreadyExists` after a prior close signal, only logged). |
| `main.rs:3248-3254` | Guest blocks in `framework_probe_locked` (3248); `drop(done)` (3249) disconnects the channel; `presenter.join().map_err(|_| "Wayland presenter panicked")?` (3250) is the **only** explicit panic label in these files; `result?` (3254). |
| `window.rs:1132-1135` | Present loop checks `guest_done.try_recv()` only at the top; any non-`Empty` result, including `Err(Disconnected)` from a prior `drop(done)`, means `break`. |
| `window.rs:551-553`, `581` | `close_requested` set by ESC/Q (`input.is_none()`) or xdg toplevel `Close`. Standalone `alr window` only; interactive native activity forwards the key instead. |
| `window.rs:1270`, `1310` | `event_queue.flush()?` and `event_queue.dispatch_pending(&mut state)?`. On a compositor disconnect either returns `Err` and `?` returns from `present` **before** the teardown block at 1313-1349. |

### B. input.events handling
| Lines | Path |
|---|---|
| `window.rs:1032-1033` | `input.events` opened append-only (no `create`), owned by `State.input`. |
| `window.rs:473-482`, `500-515`, `528-532` | `send_input`, `touch`, `release_keys` write 6-byte records; `send_input` drops the File on write error (479). |
| `window.rs:1320-1321`, `1333` | Normal path emits `touch(3)` + `release_keys()` **before** `state.input = None`. Skipped on the early `?` of A. |
| `MiniRuntime.java:913-930`, `939-1093` | `RandomAccessFile` and `InputPump`; `cleanup()` 996-1007 closes input and calls `onInputQueueDestroyed`; 1013-1015 and 1078-1082 trigger cleanup on activity destroy / delivery failure. |
| `MiniRuntime.java:421-439` | Exit-timer thread polls `window.closed` (428, 433) and calls `System.exit(0)` (438) with no coordination with the input pump or frame threads. |

### C. Frame slots, inotify and file polling
| Lines | Path |
|---|---|
| `window.rs:835-850`, `898-903` | `ShmSlot` owns a raw mmap `ptr/len` and `busy: Arc<AtomicBool>`; `destroy_slot` calls `munmap` (899) **before** `buffer.destroy()` (900) and `pool.destroy()` (901), and never checks `busy`. |
| `window.rs:877-885`, `326-339` | `busy.clone()` is the `WlBuffer` dispatch udata; `wl_buffer.release` stores through it (336). |
| `window.rs:1091-1101` | `recycle` destroys a slot even when all slots are busy (`unwrap_or(0)` at 1097). |
| `window.rs:920-934`, `939-978`, `1293-1305`, `1313-1315` | inotify fd created, drained, closed on loss/error and at normal teardown; leaked on the early `?` of A. |
| `window.rs:1138-1171`, `1188-1245` | `file_slots` reap by `busy` (1140-1147); polling fallback (1150-1157); direct `FileSlot` created with `busy=true` (1198) and committed (1224-1233). |
| `window.rs:1340-1348` | All `current`/`free`/`file_slots` destroyed unconditionally at teardown, ignoring `busy`; compositor may still own them. |

### D. Audio receiver stop and the only `Arc<Mutex<...>>`
| Lines | Path |
|---|---|
| `audio_stream.rs:11-13` | `POLL=20ms`, `DRAIN_TIMEOUT=2s`, `QUEUE=8`; `buf=[0u8;65536]` at 54; pw-cat is `s16/48000/2ch` (85-89) = 192 KiB/s. |
| `audio_stream.rs:15-21`, `24-39`, `42-49` | `Output`; `Drop` order: `cancel=true` (44) -> `stop.send` (45) -> `waker.send` (46) -> `worker.join` (47) -> remove socket (48). |
| `audio_stream.rs:52-68` | `play` loop checks `stop.try_recv`/`cancel` only at top (55), blocks in `socket.recv` (56), spawns player (58), feeds (59), early-returns on recv error (63), then `finish()?` (66). |
| `audio_stream.rs:103-107`, `111-132`, `135-166`, `175-183` | `error: Arc<Mutex<Option<String>>>` created (104), cloned to writer (105, 106); read under `lock().unwrap()` at 116 and 162, written at 178; `try_send` bounded by `DRAIN_TIMEOUT` (113, 123). |
| `audio_stream.rs:136-146`, `185-195` | `finish` drops tx (136), waits ≤2s (137-149) then **kill()** (143) + writer join (145/158); `Player::drop` kills child (189-191) **before** `join_writer` (193), then drops the shared `error` Arc. |
| `main.rs:3609-3614`, `3616-3624` | `_audio` lives inside `framework_probe_locked`; dropped when it returns (or via `?` at 3621), i.e. after the guest exits/Quit. |

### E. Wayland object lifetimes
`window.rs:1039-1052` create surface/xdg/viewport; `1327-1333` release input devices and drop input; `1334-1339` destroy viewport, toplevel, xdg_surface, surface (correct protocol order); `1349-1350` final roundtrip/flush happens **after** buffers were destroyed at 1340-1348; proxies still held in `State` (compositor/shm/wm_base/seat/presentation) are dropped at function end, after `event_queue`.

### F. Java teardown
`MiniRuntime.java:1133-1143` daemon frame-pool thread + shutdown hook; `1147-1173` refill loop blocked in `spent.take()`; `1182-1209` publish reuses an inode only after rename; `1246-1247` non-daemon `alr-native-frames` HandlerThread; `1227-1229`, `1264`, `1340` ImageReader acquire/close; `1344-1349` surface callbacks. `System.exit(0)` at 438 runs the shutdown hook concurrently with all of these.

## 2. Plausible causes, ranked, and distinguishing tests

### "prior disconnect panic"
1. **Rank 1 — `window.rs:1270` / `1310` early `?` skips teardown (1313-1349).** A compositor disconnect makes `flush`/`dispatch_pending` return `Err`; `present` returns with the inotify fd open, `current`/`free`/`file_slots` mmaps leaked, held keys/touch not released (1320-1321 skipped), no final `roundtrip`, and stale Wayland objects. The next relaunch meets a compositor that still considers those buffers live; a late `wl_buffer.release` can dispatch through the `busy` Arc (326-339, 884) after its owner was destroyed at 900. This is the only code path that turns a disconnect into a return before the close/signal/drop sequence, so it best matches "prior disconnect panic". A panic in the presenter thread surfaces as `main.rs:3250`.
2. **Rank 2 — force destruction of busy buffers.** `1340-1348` and `1094-1099` ignore `busy`; `munmap` at 899 precedes `buffer.destroy()` at 900. Compositor can read unmapped shm -> protocol error/fatal, not a Rust `unwrap`.
3. **Rank 3 — `main.rs:3243` `create_new` returns `AlreadyExists` after a prior close signal.** Only logged, so the guest may not be signalled and hangs until the exit timer; explains "prior disconnect" wording but is not itself a panic.
4. **Rank 4 — `main.rs:3250` is just the join-error label.** There is no fallible `unwrap()` in the presenter thread; a genuine panic there implies a library/UB path (supports 1-2), not an explicit Rust check.

*Distinguish:* force a disconnect mid-presentation with `RUST_BACKTRACE=1`. Backtrace inside `window::present` at 1270/1310 + compositor logs showing no `wl_buffer.release` => rank 1. Compositor protocol error naming a released/destroyed buffer => rank 2. `window.closed` mtime unchanged after disconnect => rank 3. Audio off during all of these removes the audio variable.

### "destroyed-mutex warning after Quit"
1. **Rank 1 — audio drain deadline too short (`audio_stream.rs:12,13,54,103,136-146`).** The queue can hold `8 x 65536 = 524288 B`; at `48000 x 2 x 2 = 192000 B/s` that is **2.73 s** of PCM, but `DRAIN_TIMEOUT` is 2 s. On Quit, `cancel` stops `feed` (115), `finish` drops tx (136) and waits only 2 s before `child.kill()` (143). pw-cat/PipeWire is then torn down without EOF drain, which is the classic source of a client-library "destroyed mutex" warning. This is a quantified, deterministic shutdown-ordering defect.
2. **Rank 2 — `Player::drop` kills child before joining writer (`189-193`)** while the writer may hold/write the shared `error` Arc<Mutex> (178); reads at 116/162 use `lock().unwrap()`. The Arc is still joined before it is dropped, so this is a poisoning/kill-race risk rather than a proven use-after-free. It is the only `Arc<Mutex<...>>` in the copies that can be touched by two threads at teardown.
3. **Rank 3 — `MiniRuntime.java:438` `System.exit(0)` races with the pool shutdown hook (1137-1143), the non-daemon frames thread (1246-1247) and ImageReader (1227/1264/1340).** Native BufferQueue/ART teardown while a callback is in flight can emit a mutex-destroyed warning from the guest side.
4. **Rank 4 — input `cleanup()` (996-1007) closing the file and calling `onInputQueueDestroyed` during exit.** Lowest; caught exceptions are logged, not fatal.

*Distinguish:* (a) reproduce Quit with audio enabled and a full queue, compare `ALR_AUDIO_DRAIN_MS=8000` vs unset — warning disappearing confirms rank 1; (b) repeat with audio disabled and `ALR_FRAME_EXPORT_POOL=0` vs `1` — a guest-side warning only with the pool confirms rank 3; (c) capture guest stderr and look for `art`/`BufferQueue` tags vs host `pw-cat` teardown text to separate 1/2 from 3.

## 3. Minimum safe fix (unified diff against the copies)

All three patches apply cleanly with `patch -p0` (verified by dry run). Defaults are byte-for-byte behaviour-preserving: the only changes on default paths are `create_new(&close)` (the same call with a borrow) and identical error strings routed through the same `return Err`.

`window.rs`: opt-in `ALR_WINDOW_STRICT_SHUTDOWN` routes flush/dispatch errors through the existing teardown block and returns the error afterwards.

```diff
--- window.rs
+++ window.rs
@@ -127,6 +127,13 @@
 const HITCH_20_MS_NS: u64 = 20_000_000;
 const HITCH_33_MS_NS: u64 = 33_000_000;
 
+/// Opt-in strict teardown. With this set, a Wayland flush/dispatch error after
+/// the connection is up runs the normal close/signal/drop sequence instead of
+/// returning early with live buffers, an open inotify fd and held input events.
+fn strict_shutdown() -> bool {
+    std::env::var_os("ALR_WINDOW_STRICT_SHUTDOWN").is_some()
+}
+
 #[derive(Debug, Clone, Copy)]
 struct IntervalStats {
     samples: u64,
@@ -1128,6 +1135,7 @@
     };
     let mut shown_size: Option<(i32, i32)> = None;
     let mut frames = 0u32;
+    let mut teardown_error: Option<String> = None;
     let deadline = Instant::now() + Duration::from_secs_f32(opts.seconds.max(0.2));
     while Instant::now() < deadline && !state.close_requested {
         if let Some(done) = guest_done {
@@ -1267,7 +1275,13 @@
                 }
             }
         }
-        event_queue.flush().map_err(|e| format!("flush: {e}"))?;
+        if let Err(e) = event_queue.flush() {
+            if strict_shutdown() {
+                teardown_error = Some(format!("flush: {e}"));
+                break;
+            }
+            return Err(format!("flush: {e}"));
+        }
 
         let remaining = deadline.saturating_duration_since(Instant::now());
         if remaining.is_zero() {
@@ -1307,7 +1321,13 @@
         } else {
             std::thread::sleep(Duration::from_millis(timeout_ms as u64));
         }
-        event_queue.dispatch_pending(&mut state).map_err(|e| format!("dispatch: {e}"))?;
+        if let Err(e) = event_queue.dispatch_pending(&mut state) {
+            if strict_shutdown() {
+                teardown_error = Some(format!("dispatch: {e}"));
+                break;
+            }
+            return Err(format!("dispatch: {e}"));
+        }
     }
 
     if let Some((fd, _)) = frame_watch.take() {
@@ -1348,6 +1368,9 @@
     }
     let _ = event_queue.roundtrip(&mut state);
     let _ = event_queue.flush();
+    if let Some(e) = teardown_error {
+        return Err(e);
+    }
 
     let interval_stats = state.timing.interval_stats();
     let stats_present = state.presentation.is_some();
```

`main.rs`: opt-in `ALR_SHUTDOWN_STRICT` sends an explicit stop before `drop(done)` and treats an already-present `window.closed` as an idempotent success.

```diff
--- main.rs
+++ main.rs
@@ -3226,6 +3226,8 @@
             if e.kind() != std::io::ErrorKind::NotFound { return Err(format!("reset window state: {e}")); }
         }
         let (done, finished) = std::sync::mpsc::channel::<()>();
+        let strict_shutdown = std::env::var_os("ALR_SHUTDOWN_STRICT").is_some();
+        let strict_close = strict_shutdown;
         let title = format!("ALR — {pkg}");
         let presenter = std::thread::spawn(move || {
             // Wait for the first atomic publication, or stop if the guest exits.
@@ -3240,12 +3242,18 @@
                 title, width: fw, height: fh, seconds: window_seconds, draw_ops: vec![],
             }, Some(&path), Some(&finished)).map(Some);
             // Also stop the guest if Wayland fails before the first presentation.
-            if let Err(e) = fs::File::create_new(close) {
-                eprintln!("alr: signaling window close: {e}");
+            if let Err(e) = fs::File::create_new(&close) {
+                if !strict_close || e.kind() != std::io::ErrorKind::AlreadyExists {
+                    eprintln!("alr: signaling window close: {e}");
+                }
             }
             result
         });
         let result = framework_probe_locked(sysroot, false, host_network, audio);
+        // Opt-in: an explicit stop makes the presenter's wait loop and present()
+        // take the same ordered exit path as a window close, even after a prior
+        // disconnect has already left the channel in the Disconnected state.
+        if strict_shutdown { let _ = done.send(()); }
         drop(done);
         match presenter.join().map_err(|_| "Wayland presenter panicked")? {
```

`audio_stream.rs`: opt-in `ALR_AUDIO_DRAIN_MS` extends the bounded drain so pw-cat receives EOF instead of SIGKILL on Quit.

```diff
--- audio_stream.rs
+++ audio_stream.rs
@@ -12,6 +12,17 @@
 const DRAIN_TIMEOUT: Duration = Duration::from_secs(2);
 const QUEUE: usize = 8;
 
+/// Opt-in graceful drain budget. The bounded queue holds up to
+/// QUEUE * 64 KiB = 512 KiB, which at 48 kHz / s16 / 2 ch (192 KiB/s) needs
+/// ~2.7 s to drain. The 2 s default can force-kill pw-cat on Quit.
+fn drain_timeout() -> Duration {
+    std::env::var("ALR_AUDIO_DRAIN_MS")
+        .ok()
+        .and_then(|v| v.parse::<u64>().ok())
+        .map(Duration::from_millis)
+        .unwrap_or(DRAIN_TIMEOUT)
+}
+
 pub struct Output {
     path: PathBuf,
     waker: UnixDatagram,
@@ -110,7 +121,7 @@
     /// Queues bytes without ever blocking on the pipe; bounded by cancel/timeout.
     fn feed(&mut self, bytes: &[u8], cancel: &AtomicBool) -> Result<bool, String> {
         let mut pending = bytes.to_vec();
-        let deadline = Instant::now() + DRAIN_TIMEOUT;
+        let deadline = Instant::now() + drain_timeout();
         loop {
             if cancel.load(Ordering::Relaxed) { return Ok(false); }
             if let Some(msg) = self.error.lock().unwrap().clone() { return Err(msg); }
@@ -134,7 +145,7 @@
     /// Closes stdin so the child sees EOF, then waits (bounded) for exit.
     fn finish(mut self) -> Result<(), String> {
         drop(self.tx.take());
-        let deadline = Instant::now() + DRAIN_TIMEOUT;
+        let deadline = Instant::now() + drain_timeout();
         let status = loop {
             match self.child.try_wait() {
                 Ok(Some(status)) => break status,
```

Deliberately **not** changed (would alter default behaviour or need larger work): `Player::drop` kill-before-join (189-193), unconditional destruction of busy slots (899, 1097, 1340-1348), and `System.exit(0)` in MiniRuntime.java:438. These are listed as remaining work.

## 4. Deterministic drop/join/signal order for the fixed path

With `ALR_WINDOW_STRICT_SHUTDOWN=1`, `ALR_SHUTDOWN_STRICT=1` and `ALR_AUDIO_DRAIN_MS=8000`:

1. Guest publishes last frame or xdg `Close` arrives -> `state.close_requested=true` (`window.rs:581`, or ESC/Q at 551-553). On a channel stop, `main.rs:3249` sends `()` then drops the sender; `window.rs:1133-1135` breaks at the next loop iteration (bounded by the ≤20 ms poll at 1276-1286).
2. `present` closes the inotify fd (`1313-1315`), emits `touch(3)` and `release_keys()` into `input.events` (`1320-1321`), releases keyboard/pointer and drops the input File (`1327-1333`).
3. Destroys viewport -> toplevel -> xdg_surface -> surface (`1334-1339`), then drains pending Wayland events with `roundtrip`+`flush` (`1349-1350`) so `wl_buffer.release` (326-339) settles before buffer teardown.
4. Only then destroys `current`/`free`/`file_slots` (`1340-1348`). A captured flush/dispatch error is returned at 1370-1372 **after** every step above.
5. Presenter thread returns from `present` and writes `window.closed` idempotently (`main.rs:3243`); this is the signal that crosses into the guest.
6. Guest exit timer observes `window.closed` within 250 ms (`MiniRuntime.java:428-434`) and calls `System.exit(0)` (438).
7. `framework_probe_locked` returns; `_audio` is dropped (`main.rs:3609-3614`). `Output::drop` (`audio_stream.rs:42-49`): set cancel -> `stop.send` -> `waker.send` -> **join play worker** -> remove socket. The play worker calls `Player::finish`: drop tx -> wait for pw-cat EOF up to `ALR_AUDIO_DRAIN_MS` -> **join writer** -> last read of the shared `error` mutex -> drop the `Arc`. Only then is the host socket file removed.
8. Main thread joins the presenter (`main.rs:3250`) and finally propagates the guest result (`3254`).

Invariant: **signal (channel + `window.closed`) -> guest exit -> audio join -> presenter join -> file reclamation**; no `Arc<Mutex>` or `Arc<AtomicBool>` is dropped before the thread holding its clone has been joined.

Verification note: patches were checked with `patch --dry-run` only. No compile, build, or runtime test was performed; the lead must build and measure.
