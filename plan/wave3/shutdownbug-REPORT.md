# Full report — ALR shutdown-defect root cause (source inspection, 20 Dec 2026)

## Scope and constraints
Worked only on the four copies in this directory. Did not read or edit parent
paths, sessions, secrets, APKs, app source, or `/home/toeesh/documents/droidcompat`.
No game-specific runtime code was considered. `PERFORMANCE.md` (including the
19–20 Dec correction) was read; its acceptance section (lines 134-147) names the
two defects and requires tracking them separately through disconnect / quit /
relaunch. All findings below are from **source inspection only** — no build,
test, benchmark, or native-baseline claim is made. The lead builds and measures.
No resolution reduction, settings change, sync bypass, or fabricated result is
proposed; the visual path and pacing are untouched.

## Deliverables
- `report/SHUTDOWN.md` — detailed findings: every candidate path with exact line
  numbers, ranked plausible causes, distinguishing tests, the unified diff, and
  the deterministic drop/join/signal ordering statement.
- `report/audio_stream.rs.diff`, `report/main.rs.diff`, `report/window.rs.diff` —
  the same three patches as standalone files (each verified with `patch --dry-run`).
- `report/answer.txt` — short answer (<200 words).

## Why these two symptoms map to these files
`main.rs:3222-3254` is the only place a presenter thread is spawned and joined.
It owns the guest-done channel (`done`/`finished`), writes `window.closed`, and
is the sole source of the literal panic label `"Wayland presenter panicked"`
(`main.rs:3250`). `window.rs:999-1388` is the presented frame loop: it is the
only consumer of that channel (`1133-1135`) and the only owner of the inotify
fd, the mmap'd `ShmSlot`s, the `input.events` File, and the Wayland object
destruction sequence (`1313-1349`). `audio_stream.rs` contains the only
`Arc<Mutex<...>>` in the copies (`Player::error`, created at 104, cloned to the
writer at 105-106) and the audio worker that is joined on Quit (`Output::drop`,
42-49). `MiniRuntime.java` contains the Quit/exit path (`System.exit(0)` at 438)
and the frame-pool shutdown hook (1137-1143) that races with it.

## Root cause conclusions (ranked; full table in SHUTDOWN.md)

**Prior disconnect panic**
1. `window.rs:1270` and `1310`: `event_queue.flush()?` / `dispatch_pending()?`
   return early on a compositor disconnect and skip the entire teardown block
   at `1313-1349` — inotify fd left open, mmap'd slots leaked, held keys/touch
   never released, no final roundtrip, stale Wayland objects. The next relaunch
   meets a compositor that still owns those buffers; a late `wl_buffer.release`
   can dispatch through the `busy` Arc (`326-339`, `884`) after destruction at
   `900`. This is the only disconnect-to-error return before close/signal/drop,
   so it best matches "prior disconnect". A thread abort surfaces at
   `main.rs:3250`.
2. `window.rs:1340-1348` / `1094-1099` destroy busy buffers; `899` munmaps before
   `900` destroys the proxy — compositor may read unmapped shm.
3. `main.rs:3243` `create_new` fails `AlreadyExists` after a prior close signal;
   only logged, so the guest may not be signalled (hang, not panic).

**Destroyed-mutex warning after Quit**
1. `audio_stream.rs:12-13,54,103,136-146`: queue capacity is `8 x 65536 =
   524288 B`; pw-cat at `s16/48000/2ch` consumes `192000 B/s`, i.e. **2.73 s**,
   but `DRAIN_TIMEOUT` is 2 s. On Quit, `cancel` stops `feed` (115), `finish`
   drops tx (136) and force-kills pw-cat at 143 before EOF drain — the classic
   trigger for a PipeWire client-library "destroyed mutex" warning. Strongest,
   quantified cause.
2. `audio_stream.rs:189-193`: `Player::drop` kills the child before `join_writer`
   (193) while the writer can write the shared `error` Arc<Mutex> (178), read at
   116/162. The Arc is still joined before drop, so this is a poisoning/race
   risk, not a proven use-after-free.
3. `MiniRuntime.java:438` `System.exit(0)` races the pool shutdown hook
   (1137-1143), the non-daemon frames thread (1246-1247) and ImageReader
   (1227/1264/1340); native BufferQueue/ART teardown can warn.
4. `MiniRuntime.java:996-1007` input cleanup during exit (lowest).

Distinguishing tests: with `RUST_BACKTRACE=1`, force a disconnect mid-present —
backtrace at `window.rs:1270/1310` + missing `wl_buffer.release` in compositor
logs confirms cause 1; a protocol error naming a destroyed buffer confirms 2;
unchanged `window.closed` mtime confirms 3. For the warning, compare
`ALR_AUDIO_DRAIN_MS=8000` vs unset with audio on and a full queue (warning
vanishes => audio drain); repeat with audio off and
`ALR_FRAME_EXPORT_POOL=0` vs `1` (guest-side-only warning => Java exit race);
tag guest stderr `art`/`BufferQueue` vs host `pw-cat` text to separate them.

## Fix summary
Three independent, opt-in patches (full diffs in SHUTDOWN.md and the .diff files):
- `ALR_WINDOW_STRICT_SHUTDOWN=1`: route post-connect flush/dispatch errors
  through the existing teardown block; return the error only after cleanup.
- `ALR_SHUTDOWN_STRICT=1`: explicit `done.send(())` before `drop(done)`; treat
  an existing `window.closed` as an idempotent success after a prior disconnect.
- `ALR_AUDIO_DRAIN_MS=8000`: extend the bounded pw-cat drain so Quit delivers
  EOF instead of SIGKILL.
Defaults are unchanged on all three paths. No visual quality, resolution,
frame pacing, synchronization, or result accounting is altered.

## Deterministic ordering (fixed path)
Signal (`done` + `window.closed`) -> guest `System.exit(0)` -> audio `Output::drop`
(cancel, stop, waker, join play worker; play worker drains, joins writer, then
drops the shared `error` Arc) -> main joins presenter -> files reclaimed. In
`present`: close inotify fd -> emit touch/key release into `input.events` ->
release input devices and drop input File -> destroy viewport/toplevel/xdg_surface/
surface -> roundtrip/flush (settle `wl_buffer.release`) -> destroy frame slots ->
return captured error, if any. No Arc is dropped while a thread holding a clone
is still running.

## Risk and how to test
Risk is low for default runs (no semantic change) and confined to opt-in paths;
the main risk is a longer Quit drain when `ALR_AUDIO_DRAIN_MS` is set, which is
bounded by the chosen value. Build release manager, then run the acceptance
sequence from `PERFORMANCE.md:143-147`: 30-minute world soak (>100k submissions),
resize, minimize, focus, disconnect, quit, relaunch; capture host and guest
stderr separately; repeat with each switch off then on, with `RUST_BACKTRACE=1`,
audio enabled/disabled, and `ALR_FRAME_EXPORT_POOL` 0/1. Confirm no stale frames,
no hangs, bounded handles/RAM, intact saves, and unchanged frame stats before
enabling anything by default.

## Remaining work
- Decide whether to reorder `Player::drop` join before kill (189-193) and/or
  lengthen the default drain; both change default behaviour and need lead review.
- Stop destroying busy Wayland buffers (899, 1097, 1340-1348); needs a lifetime
  change beyond a minimal opt-in patch.
- Coordinate `MiniRuntime.java:438` `System.exit` with the frame-pool hook and
  the non-daemon frames thread / ImageReader.
- Native parity still requires a matched native baseline; no 60 FPS displayed,
  p95<20 ms / p99<33 ms claim is made here.
