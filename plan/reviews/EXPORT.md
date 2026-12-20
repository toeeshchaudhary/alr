# ImageReader file-export prototype (Java publication only)

## Change

Feature switch: `ALR_FRAME_EXPORT_POOL=1` (default off, existing path
unchanged). Only `MiniRuntime.java` was edited; no input, Vulkan or
`window.rs` changes.

- Adds a small bounded pool (4 slots) of pre-created temporary frame files
  `/dev/alr-frames/frame.rgba.pool0..3`, each with an already open
  `FileOutputStream`, in a dedicated daemon thread.
- For the contiguous RGBA plane path (width/height match, `pixelStride == 4`,
  `rowStride == FRAME_W * 4`), the publication thread takes a ready slot,
  writes the direct plane buffer at offset 0 with `FileChannel.write`, closes
  the stream, then performs the same atomic `Os.rename(slot, frame.rgba)`.
  The refill thread creates and `ftruncate`s the next slot after the rename,
  moving open/create/ftruncate off the publication thread.
- Slot names are reused only after the previous file was renamed away, so
  `O_CREAT` always creates a fresh inode; previously published inodes are
  never written again (stable compositor-owned bytes).
- On any failure (no ready slot, short/exception write) this frame falls back
  to the original inline `frame.rgba.tmp` write + rename path. The non-contiguous/stride
  and scaling branches are unchanged. Atomic rename still publishes each frame.
- `frame.trace` reuses one 8-byte array instead of allocating per frame.
- Shutdown hook deletes any unused pool names; handles are bounded to 4
  open streams plus one in creation.

## Expected gain (unmeasured)

Only the per-frame `open`/`ftruncate`/Java stream allocation leaves the critical
path. The 8,294,400-byte plane-to-tmpfs copy and one fresh inode per published
frame remain. Relative to the ~1-4 FPS A/D export gap in PERFORMANCE.md this is
expected to be small (sub-millisecond), not a fix for the ~60 FPS ceiling. No
benchmark was run here; do not claim a gain until measured.

## Blockers to larger Java-only gains

- `window.rs` signals nothing back to Java when a `wl_buffer`/`FileSlot` is
  released (and a bound of 6 does not guarantee FIFO release), so reusing a
  published inode in place is not provably safe. Fresh inode per publication is
  the only safe invariant under the current protocol.
- The 8.3 MB copy is inherent while the host consumes `frame.rgba`; removing it
  needs the shared buffer/DMA-BUF ring (outside this task).
- `ftruncate` on tmpfs does not prefault pages, so the write still allocates
  page-cache pages on the publication thread. Pre-touching would add a second
  8.3 MB write per frame and was not attempted.

## Test instructions

1. Build as usual (no new imports). Run the normal 1080p workload with
   `ALR_FRAME_EXPORT_POOL` unset, then `=1`; confirm identical screenshots
   (color channels, stride, dimensions) and `frame.trace` interval/latency
   distributions. Count frames skipped/discarded via the existing trace and
   host presentation feedback.
2. Confirm `/dev/alr-frames/frame.rgba` stays a complete 8,294,400-byte file
   at all times, no `frame.rgba.tmp` residue, and pool names are removed on exit.
3. Exercise the stride fallback (row padding) and confirm it takes the original
   path. Exercise repeated startup/exit, resize, focus change, and a long soak
   for bounded fds/RAM and no stale frames.
4. Test failure/fallback by starting with a missing/unwritable `/dev/alr-frames`;
   publication should behave as before. Repeat with `ALR_WINDOW_DIRECT=0` and
   the software fallback.

## Untested assumptions / risks

- Not compiled or executed in this task (lead runs builds).
- Assumes the guest runtime exposes `android.system.Os.ftruncate`,
  `Os.rename` and `FileOutputStream.getFD()` as in the existing code.
- Assumes host consumers tolerate up to 4 extra files in `/dev/alr-frames`
  named `frame.rgba.pool*` and ignore them (current `window.rs` watches only
  `frame.rgba`).
- A refill lag temporarily drops to the inline path; cost then matches today.
- File writes rely on rename atomicity in the same directory (already used).
