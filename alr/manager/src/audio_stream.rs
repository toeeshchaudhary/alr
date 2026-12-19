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

pub struct Output {
    path: PathBuf,
    stop: mpsc::Sender<()>,
    cancel: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Output {
    pub fn start(dir: &Path) -> Result<Self, String> {
        let path = dir.join("alr-audio");
        let _ = std::fs::remove_file(&path);
        let socket = UnixDatagram::bind(&path).map_err(|e| format!("bind audio: {e}"))?;
        socket.set_read_timeout(Some(POLL)).map_err(|e| e.to_string())?;
        let (stop, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let worker = thread::spawn(move || {
            if let Err(e) = play(socket, rx, flag) { eprintln!("alr: audio: {e}"); }
        });
        Ok(Self { path, stop, cancel, worker: Some(worker) })
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        let _ = self.stop.send(());
        let _ = std::fs::remove_file(&self.path);
        if let Some(worker) = self.worker.take() { let _ = worker.join(); }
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
        let deadline = Instant::now() + DRAIN_TIMEOUT;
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
        let deadline = Instant::now() + DRAIN_TIMEOUT;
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
