# Audio path audit (20 Dec 2026)

Scope: `opensl_alr.c` guest OpenSL producer and `audio_stream.rs` host consumer.
Evidence is source inspection only; no audio runtime measurement was run.

## Findings

- Guest `pump` wakes every 2 ms while idle or not playing (up to 500 wakeups/s),
  and every 10 ms while sending a 1920-byte chunk (~100 wakeups/s). Pacing is
  wall-clock sleeps with no prefill, so scheduling jitter can underrun the
  host. `send` uses `MSG_DONTWAIT`; EAGAIN also retries on a 2 ms timer.
- Guest `enqueue` allocates each queued block with `calloc`/`memcpy` and the
  pump frees it after consumption. Capacity is bounded at 32 blocks/player.
- Host `play` allocated a `Vec` per datagram, locks a mutex to check the error
  slot, and queued at most 8 chunks (~80 ms at 1920 bytes/10 ms). `feed`
  blocks the receive loop and polls every 20 ms when the queue is full.
- Host `recv` used a 20 ms read timeout only to notice shutdown, waking the
  idle consumer 50 times/s.

## Narrow fix

Removed the host idle read timeout. The worker now blocks in `recv`; `Drop`
signals stop and sends an empty datagram through a pre-connected, nonblocking
waker socket to unblock it. The path is removed after `join`. Active packet
handling and ordering are unchanged.

## Remaining risks / untested

No prefill was added, so guest pacing jitter can still underrun. Guest idle
polling, per-buffer allocation and host per-datagram allocation remain.
`Drop` can join while the socket receive queue is full until the worker reads;
not observed. Bionic `pthread_mutex` layout and `pw-cat` latency were not
executed here.

## Tests

`sh test_audio.sh` compiles `audio_stream.rs` with `rustc --test` (no app
build) and checks idle drop wakeup and zero-length datagram handling. These
are host-side only; guest C behavior is unchanged.
