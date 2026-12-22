//! Per-launch guest PCM socket. The first datagram starts PipeWire playback.
use std::collections::VecDeque;
use std::io::{ErrorKind, Write};
use std::os::fd::AsRawFd;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(20);
const DRAIN_TIMEOUT: Duration = Duration::from_secs(2);

/// How long pw-cat may take to play what is left when the app quits.
fn drain_timeout() -> Duration {
    std::env::var("ALR_AUDIO_DRAIN_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map(Duration::from_millis)
        .unwrap_or(DRAIN_TIMEOUT)
}

pub struct Output {
    path: PathBuf,
    waker: UnixDatagram,
    stop: mpsc::Sender<()>,
    cancel: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Output {
    pub fn start(dir: &Path) -> Result<Self, String> {
        let path = dir.join("alr-audio");
        let _ = std::fs::remove_file(&path);
        let socket = UnixDatagram::bind(&path).map_err(|e| format!("bind audio: {e}"))?;
        // Block in recv when idle; Drop wakes the worker with an empty datagram.
        let waker = UnixDatagram::unbound().map_err(|e| format!("waker audio: {e}"))?;
        waker.connect(&path).map_err(|e| format!("connect audio: {e}"))?;
        waker.set_nonblocking(true).map_err(|e| e.to_string())?;
        let (stop, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let worker = thread::spawn(move || {
            if let Err(e) = play(socket, rx, flag) { eprintln!("alr: audio: {e}"); }
        });
        Ok(Self { path, waker, stop, cancel, worker: Some(worker) })
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        let _ = self.stop.send(());
        let _ = self.waker.send(&[]);
        if let Some(worker) = self.worker.take() { let _ = worker.join(); }
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Frames are 48 kHz stereo s16.
type Frame = [i16; 2];
const FRAMES_PER_MS: usize = 48;
/// Mixed at a time.
const CHUNK: usize = 5 * FRAMES_PER_MS;
/// Sound kept waiting for the player. More than one PipeWire cycle (at most 2048 frames).
const AHEAD: usize = 60 * FRAMES_PER_MS;
/// What a stream collects before it is heard, so that a late packet leaves no hole.
const PRIME: usize = 25 * FRAMES_PER_MS;
const LONG: usize = 100 * FRAMES_PER_MS;
const MOST: usize = 250 * FRAMES_PER_MS;
const TICK: Duration = Duration::from_millis(4);

/// One stream of the app. Streams play at the same time, so they have to be added up, not queued
/// one after the other; each sends from a socket with its own address.
struct Source {
    name: Vec<u8>,
    queue: VecDeque<Frame>,
    playing: bool,
    heard: Instant,
}

#[derive(Default)]
struct Mixer {
    sources: Vec<Source>,
}

impl Mixer {
    fn push(&mut self, name: &[u8], bytes: &[u8], now: Instant) {
        let i = self.sources.iter().position(|s| s.name == name).unwrap_or_else(|| {
            self.sources.push(Source { name: name.to_vec(), queue: VecDeque::new(), playing: false, heard: now });
            self.sources.len() - 1
        });
        let s = &mut self.sources[i];
        s.heard = now;
        s.queue.extend(bytes.chunks_exact(4).map(|b|
            [i16::from_le_bytes([b[0], b[1]]), i16::from_le_bytes([b[2], b[3]])]));
        if s.queue.len() > MOST {
            s.queue.drain(..s.queue.len() - LONG);
        }
    }

    /// The next CHUNK frames of everything together; silence where there is nothing.
    fn mix(&mut self, now: Instant) -> Vec<u8> {
        let mut sum = [[0i32; 2]; CHUNK];
        for s in &mut self.sources {
            // A sound shorter than PRIME still plays once no more of it is coming.
            s.playing |= s.queue.len() >= PRIME || now.duration_since(s.heard) > Duration::from_millis(30);
            if !s.playing { continue; }
            // The app's clock and the sound card's differ a little: shorten a growing queue by a
            // frame at a time, which cannot be heard.
            if s.queue.len() > LONG { s.queue.pop_front(); }
            let n = s.queue.len().min(CHUNK);
            for (to, from) in sum.iter_mut().zip(s.queue.drain(..n)) {
                to[0] += from[0] as i32;
                to[1] += from[1] as i32;
            }
            s.playing = n == CHUNK;
        }
        self.sources.retain(|s| !s.queue.is_empty() || now.duration_since(s.heard) < Duration::from_secs(2));
        sum.iter().flatten().flat_map(|v| (*v).clamp(i16::MIN as i32, i16::MAX as i32).to_le_bytes()[..2].to_vec()).collect()
    }
}

fn play(socket: UnixDatagram, stop: mpsc::Receiver<()>, cancel: Arc<AtomicBool>) -> Result<(), String> {
    let mut player: Option<Player> = None;
    let mut mixer = Mixer::default();
    let mut buf = [0u8; 65536];
    // ALR_AUDIO_DUMP=<file>, for debugging: every packet as (u64 arrival ns, u32 length, samples),
    // and what is played as raw samples in <file>.mix.
    let mut dump = std::env::var_os("ALR_AUDIO_DUMP").and_then(|p| std::fs::File::create(p).ok());
    let mut mixed = std::env::var("ALR_AUDIO_DUMP").ok().and_then(|p| std::fs::File::create(p + ".mix").ok());
    let born = Instant::now();
    while matches!(stop.try_recv(), Err(mpsc::TryRecvError::Empty)) && !cancel.load(Ordering::Relaxed) {
        match socket.recv_from(&mut buf) {
            Ok((n, from)) if n > 0 && n % 4 == 0 => {
                if let Some(f) = dump.as_mut() {
                    let mut rec = (born.elapsed().as_nanos() as u64).to_le_bytes().to_vec();
                    rec.extend_from_slice(&(n as u32).to_le_bytes());
                    rec.extend_from_slice(&buf[..n]);
                    let _ = f.write_all(&rec);
                }
                mixer.push(from.as_abstract_name().unwrap_or_default(), &buf[..n], Instant::now());
                if player.is_none() {
                    player = Some(Player::spawn()?);
                    // From here on the player has to be fed even when no packet comes.
                    socket.set_read_timeout(Some(TICK)).map_err(|e| e.to_string())?;
                }
            }
            Ok(_) => (),
            Err(e) if matches!(e.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock | ErrorKind::TimedOut) => (),
            Err(e) => return Err(e.to_string()),
        }
        if let Some(player) = player.as_mut() {
            let mut waiting = player.waiting()?;
            while waiting < AHEAD {
                let sound = mixer.mix(Instant::now());
                if let Some(f) = mixed.as_mut() { let _ = f.write_all(&sound); }
                player.write(&sound)?;
                waiting += CHUNK;
            }
        }
    }
    if let Some(player) = player { player.finish()?; }
    Ok(())
}

struct Player {
    child: Child,
    stdin: Option<ChildStdin>,
}

impl Player {
    fn spawn() -> Result<Self, String> {
        // Newer PipeWire reads stdin as a sound file unless told otherwise; older versions have no --raw.
        let raw = Command::new("pw-cat").arg("--help").output().is_ok_and(|o|
            [o.stdout, o.stderr].iter().any(|t| String::from_utf8_lossy(t).contains("--raw")));
        let mut child = Command::new("pw-cat")
            .args(raw.then_some("--raw"))
            .args(["--playback", "--latency", "20ms", "--format", "s16", "--rate", "48000", "--channels", "2", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("spawn pw-cat: {e}"))?;
        let stdin = child.stdin.take();
        Ok(Player { child, stdin })
    }

    /// Frames written that the player has not taken yet.
    fn waiting(&self) -> Result<usize, String> {
        let stdin = self.stdin.as_ref().ok_or("pw-cat has no stdin")?;
        let mut bytes: libc::c_int = 0;
        if unsafe { libc::ioctl(stdin.as_raw_fd(), libc::FIONREAD, &mut bytes) } != 0 {
            return Err(format!("pw-cat pipe: {}", std::io::Error::last_os_error()));
        }
        Ok(bytes as usize / 4)
    }

    /// Never blocks: the caller keeps far less waiting than the pipe holds.
    fn write(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.stdin.as_mut().ok_or("pw-cat has no stdin")?.write_all(bytes).map_err(|e| format!("pw-cat: {e}"))
    }

    /// Closes stdin so the child sees EOF, then waits (bounded) for exit.
    fn finish(mut self) -> Result<(), String> {
        drop(self.stdin.take());
        let deadline = Instant::now() + drain_timeout();
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(status)) => return Err(format!("pw-cat exited with {status}")),
                Ok(None) if Instant::now() >= deadline => return Err("timed out waiting for pw-cat to drain".into()),
                Ok(None) => thread::sleep(POLL),
                Err(e) => return Err(format!("wait for pw-cat: {e}")),
            }
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // Idempotent: after `try_wait` reported exit this is a no-op.
        drop(self.stdin.take());
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_dir(tag: &str) -> PathBuf {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("alr-audio-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn left(bytes: &[u8]) -> Vec<i16> {
        bytes.chunks_exact(4).map(|b| i16::from_le_bytes([b[0], b[1]])).collect()
    }

    /// 10 ms of a ramp that continues from packet to packet.
    fn ramp(from: usize) -> Vec<u8> {
        (from..from + 480).flat_map(|i| [(i % 8000) as i16 + 1; 2]).flat_map(i16::to_le_bytes).collect()
    }

    #[test]
    fn simultaneous_streams_are_added_not_interleaved() {
        let (mut m, now) = (Mixer::default(), Instant::now());
        let mut out = vec![];
        for i in 0..100 {
            m.push(b"music", &ramp(i * 480), now);
            m.push(b"silent", &[0; 1920], now);
            m.push(b"constant", &[100i16; 960].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>(), now);
            if i >= 3 { for _ in 0..2 { out.extend(left(&m.mix(now))); } }
        }
        assert_eq!(out.len(), 97 * 480);
        for (i, v) in out.iter().enumerate() {
            assert_eq!(*v as usize, i % 8000 + 1 + 100, "frame {i}");
        }
    }

    #[test]
    fn loud_streams_clip_and_short_sounds_end_in_silence() {
        let (mut m, now) = (Mixer::default(), Instant::now());
        let loud: Vec<u8> = [30000i16; 200].iter().flat_map(|v| v.to_le_bytes()).collect();
        m.push(b"a", &loud, now);
        m.push(b"b", &loud, now);
        assert!(left(&m.mix(now)).iter().all(|v| *v == 0), "still collecting");
        let out = left(&m.mix(now + Duration::from_millis(40)));
        assert!(out[..100].iter().all(|v| *v == i16::MAX) && out[100..].iter().all(|v| *v == 0));
        m.mix(now + Duration::from_secs(3));
        assert!(m.sources.is_empty());
    }

    #[test]
    fn a_backlog_shrinks_and_is_bounded() {
        let (mut m, now) = (Mixer::default(), Instant::now());
        for i in 0..200 { m.push(b"", &ramp(i * 480), now); }
        assert!(m.sources[0].queue.len() <= MOST);
        for i in 0..20000 {
            if i % 2 == 0 { m.push(b"", &ramp(i * 240), now); }
            m.mix(now);
        }
        assert!(m.sources[0].queue.len() <= LONG + 480);
    }

    #[test]
    fn drop_wakes_idle_blocking_consumer() {
        let dir = test_dir("idle");
        let out = Output::start(&dir).unwrap();
        thread::sleep(Duration::from_millis(30));
        let started = Instant::now();
        drop(out);
        assert!(started.elapsed() < Duration::from_millis(500));
        assert!(!dir.join("alr-audio").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn zero_length_wake_is_ignored() {
        let dir = test_dir("wake");
        let out = Output::start(&dir).unwrap();
        let sender = UnixDatagram::unbound().unwrap();
        sender.connect(dir.join("alr-audio")).unwrap();
        sender.send(&[]).unwrap();
        thread::sleep(Duration::from_millis(30));
        let started = Instant::now();
        drop(out);
        assert!(started.elapsed() < Duration::from_millis(500));
        let _ = std::fs::remove_dir_all(dir);
    }
}
