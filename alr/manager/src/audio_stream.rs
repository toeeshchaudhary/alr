//! Per-launch guest PCM socket. The first datagram starts PipeWire playback.
use std::io::{ErrorKind, Write};
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(20);
const DRAIN_TIMEOUT: Duration = Duration::from_secs(2);
const QUEUE: usize = 8;

/// Opt-in graceful drain budget. The bounded queue holds up to
/// QUEUE * 64 KiB = 512 KiB, which at 48 kHz / s16 / 2 ch (192 KiB/s) needs
/// ~2.7 s to drain. The 2 s default can force-kill pw-cat on Quit.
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

fn play(socket: UnixDatagram, stop: mpsc::Receiver<()>, cancel: Arc<AtomicBool>) -> Result<(), String> {
    let mut player = None;
    let mut buf = [0u8; 65536];
    while matches!(stop.try_recv(), Err(mpsc::TryRecvError::Empty)) && !cancel.load(Ordering::Relaxed) {
        match socket.recv(&mut buf) {
            Ok(n) if n > 0 && n % 4 == 0 => {
                if player.is_none() { player = Some(Player::spawn()?); }
                if !player.as_mut().unwrap().feed(&buf[..n], &cancel)? { break; }
            }
            Ok(_) => (),
            Err(e) if matches!(e.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock | ErrorKind::TimedOut) => (),
            Err(e) => return Err(e.to_string()),
        }
    }
    if let Some(player) = player { player.finish()?; }
    Ok(())
}

struct Player {
    child: Child,
    tx: Option<mpsc::SyncSender<Vec<u8>>>,
    writer: Option<thread::JoinHandle<()>>,
    error: Arc<Mutex<Option<String>>>,
}

impl Player {
    fn spawn() -> Result<Self, String> {
        let mut child = Command::new("pw-cat")
            .args([
                "--playback",
                "--format",
                "s16",
                "--rate",
                "48000",
                "--channels",
                "2",
                "-",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("spawn pw-cat: {e}"))?;
        let stdin = match child.stdin.take() {
            Some(stdin) => stdin,
            None => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("spawn pw-cat: no stdin pipe".to_string());
            }
        };
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(QUEUE);
        let error = Arc::new(Mutex::new(None));
        let err = Arc::clone(&error);
        let writer = thread::spawn(move || write_loop(stdin, rx, err));
        Ok(Player { child, tx: Some(tx), writer: Some(writer), error })
    }

    /// Queues bytes without ever blocking on the pipe; bounded by cancel/timeout.
    fn feed(&mut self, bytes: &[u8], cancel: &AtomicBool) -> Result<bool, String> {
        let mut pending = bytes.to_vec();
        let deadline = Instant::now() + drain_timeout();
        loop {
            if cancel.load(Ordering::Relaxed) { return Ok(false); }
            if let Some(msg) = self.error.lock().unwrap().clone() { return Err(msg); }
            let tx = self.tx.as_ref().ok_or("pw-cat stdin closed")?;
            match tx.try_send(pending) {
                Ok(()) => return Ok(true),
                Err(mpsc::TrySendError::Full(v)) => {
                    pending = v;
                    if Instant::now() >= deadline {
                        return Err("timed out writing to pw-cat".to_string());
                    }
                    thread::sleep(POLL);
                }
                Err(mpsc::TrySendError::Disconnected(_)) => {
                    return Err("pw-cat closed stdin".to_string());
                }
            }
        }
    }

    /// Closes stdin so the child sees EOF, then waits (bounded) for exit.
    fn finish(mut self) -> Result<(), String> {
        drop(self.tx.take());
        let deadline = Instant::now() + drain_timeout();
        let status = loop {
            match self.child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = self.child.kill();
                        let _ = self.child.wait();
                        self.join_writer();
                        return Err("timed out waiting for pw-cat to drain".to_string());
                    }
                    thread::sleep(POLL);
                }
                Err(e) => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    self.join_writer();
                    return Err(format!("wait for pw-cat: {e}"));
                }
            }
        };
        self.join_writer();
        if !status.success() {
            return Err(format!("pw-cat exited with {status}"));
        }
        if let Some(msg) = self.error.lock().unwrap().clone() {
            return Err(msg);
        }
        Ok(())
    }

    fn join_writer(&mut self) {
        if let Some(handle) = self.writer.take() {
            let _ = handle.join();
        }
    }
}

fn write_loop(mut stdin: ChildStdin, rx: mpsc::Receiver<Vec<u8>>, error: Arc<Mutex<Option<String>>>) {
    for chunk in rx {
        if let Err(e) = stdin.write_all(&chunk) {
            *error.lock().unwrap() = Some(format!("pw-cat: {e}"));
            return;
        }
    }
    // Dropping `stdin` here closes the pipe, giving pw-cat EOF.
}

impl Drop for Player {
    fn drop(&mut self) {
        // Idempotent: after `wait`/`try_wait` reported exit this is a no-op.
        drop(self.tx.take());
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
        self.join_writer();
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
