//! The microphone. An app's recordings connect to a socket in its /dev/socket; each connection that asks for sound
//! gets a PipeWire recorder of its own, for as long as it stays open. Whether the app may is decided here, not in the
//! app's process: only with android.permission.RECORD_AUDIO, which the user gives (`alr grant`, or when it asks).
//!
//! The app sends one line: `?` to learn whether it may, or `r RATE` to record. The answer is `y`, followed by mono s16
//! at that rate, or nothing.

use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

pub const PERMISSION: &str = "android.permission.RECORD_AUDIO";
/// Recordings at the same time.
const MOST: usize = 8;

/// The `microphone` setting: nothing for the desktop's own choice, `off`, or the name of a PipeWire source.
fn chosen() -> String { std::env::var("ALR_MICROPHONE").unwrap_or_default() }

/// Whether the user lets apps have one at all.
pub fn on() -> bool { !matches!(chosen().as_str(), "off" | "false" | "0") }

/// Whether there is one to report to apps.
pub fn present() -> bool {
    on() && Command::new("pw-cat").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
        && (!chosen().is_empty() || std::fs::read_to_string("/proc/asound/pcm").is_ok_and(|t| t.contains("capture")))
}

fn recorder(rate: u32, app: &str) -> Command {
    // As for playing: newer versions need --raw, older ones do not know it.
    let raw = Command::new("pw-cat").arg("--help").output().is_ok_and(|o|
        [o.stdout, o.stderr].iter().any(|t| String::from_utf8_lossy(t).contains("--raw")));
    // pw-cat hands out 4096 bytes at a time, which is a quarter of a second at 8 kHz; coreutils can tell it not to wait.
    let mut c = if Command::new("stdbuf").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success()) {
        let mut c = Command::new("stdbuf");
        c.args(["-o0", "pw-cat"]);
        c
    } else { Command::new("pw-cat") };
    c.args(raw.then_some("--raw"));
    c.args(["--record", "--media-category", "Capture", "--media-role", "Communication", "--latency", "20ms", "--format", "s16", "--channels", "1", "--rate", &rate.to_string()]);
    // So that the desktop says who is listening.
    let mut name = serde_json::json!({"application.name": app, "node.name": format!("ALR: {app}"), "node.description": app, "media.name": "microphone"});
    // What a loudspeaker plays has PulseAudio's name for it, as `pactl` lists it. PipeWire has a property for that.
    let chosen = chosen();
    let source = chosen.strip_suffix(".monitor").unwrap_or(&chosen);
    if source != chosen { name["stream.capture.sink"] = true.into(); }
    c.args(["--properties", &name.to_string()]);
    if !source.is_empty() { c.args(["--target", source]); }
    c.arg("-");
    c
}

type Allowed = dyn Fn() -> bool + Send + Sync;
type Recorder = dyn Fn(u32) -> Command + Send + Sync;

struct Shared { stop: AtomicBool, allowed: Box<Allowed>, recorder: Box<Recorder>, app: String }

pub struct Input { path: PathBuf, shared: Arc<Shared>, worker: Option<thread::JoinHandle<()>> }

impl Input {
    /// Serve the app called `app` in `dir`. `allowed` is asked again and again, so a permission taken back counts.
    pub fn start(dir: &Path, app: &str, allowed: Box<Allowed>) -> Result<Self, String> {
        let name = app.to_string();
        Self::with(dir, app, allowed, Box::new(move |rate| recorder(rate, &name)))
    }

    fn with(dir: &Path, app: &str, allowed: Box<Allowed>, recorder: Box<Recorder>) -> Result<Self, String> {
        let path = dir.join("alr-microphone");
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).map_err(|e| format!("bind microphone: {e}"))?;
        let shared = Arc::new(Shared { stop: AtomicBool::new(false), allowed, recorder, app: app.into() });
        let ours = shared.clone();
        let worker = thread::spawn(move || {
            let mut busy: Vec<thread::JoinHandle<()>> = vec![];
            for stream in listener.incoming() {
                if ours.stop.load(Ordering::Relaxed) { break; }
                busy.retain(|t| !t.is_finished());
                let Ok(stream) = stream else { thread::sleep(Duration::from_millis(50)); continue };
                if busy.len() >= MOST { continue; }
                let shared = ours.clone();
                busy.push(thread::spawn(move || if let Err(e) = serve(stream, &shared) { eprintln!("alr: microphone: {e}"); }));
            }
            for t in busy { let _ = t.join(); }
        });
        Ok(Self { path, shared, worker: Some(worker) })
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        let _ = UnixStream::connect(&self.path);
        if let Some(t) = self.worker.take() { let _ = t.join(); }
        let _ = std::fs::remove_file(&self.path);
    }
}

fn line(stream: &mut UnixStream) -> Option<String> {
    let mut out = vec![];
    let mut byte = [0];
    while out.len() < 32 {
        if stream.read(&mut byte).ok()? == 0 { return None; }
        if byte[0] == b'\n' { return String::from_utf8(out).ok(); }
        out.push(byte[0]);
    }
    None
}

/// Ends the recorder with everything that ends the recording.
struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); }
}

fn serve(mut stream: UnixStream, shared: &Shared) -> Result<(), String> {
    stream.set_read_timeout(Some(Duration::from_secs(1))).map_err(|e| e.to_string())?;
    let Some(request) = line(&mut stream) else { return Ok(()) };
    if !(shared.allowed)() { return Ok(()); }
    let rate = match request.strip_prefix("r ").map(|r| r.parse::<u32>()) {
        Some(Ok(rate)) if (4000..=192_000).contains(&rate) => rate,
        None if request == "?" => { let _ = stream.write_all(b"y"); return Ok(()); }
        _ => return Ok(()),
    };
    let mut child = Running((shared.recorder)(rate).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
        .map_err(|e| format!("start pw-cat: {e}"))?);
    let mut sound = child.0.stdout.take().ok_or("pw-cat has no output")?;
    if stream.write_all(b"y").is_err() { return Ok(()); }
    eprintln!("alr: {} is using the microphone", shared.app);
    stream.set_nonblocking(true).map_err(|e| e.to_string())?;
    // An app that does not read must find the present when it does, not a long past.
    let size: libc::c_int = (rate / 5) as libc::c_int;
    // SAFETY: a valid socket and an int, as the option takes.
    unsafe { libc::setsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_SNDBUF, (&size as *const libc::c_int).cast(), 4); }
    let most = rate as usize * 3 / 10 * 2; // 0.3 seconds, more than what pw-cat may hand out at once
    let (mut waiting, mut buf, mut checked) = (Vec::<u8>::new(), [0u8; 8192], Instant::now());
    let result = loop {
        let mut fds = [libc::pollfd { fd: sound.as_raw_fd(), events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: stream.as_raw_fd(), events: libc::POLLRDHUP | if waiting.is_empty() { 0 } else { libc::POLLOUT }, revents: 0 }];
        // SAFETY: two valid entries.
        unsafe { libc::poll(fds.as_mut_ptr(), 2, 200); }
        if shared.stop.load(Ordering::Relaxed) || fds[1].revents & !libc::POLLOUT != 0 { break Ok(()); }
        if checked.elapsed() > Duration::from_secs(1) {
            if !(shared.allowed)() { break Ok(()); }
            checked = Instant::now();
        }
        if fds[0].revents != 0 { match sound.read(&mut buf) {
            Ok(0) => break Err("the recorder ended; is there a microphone?".into()),
            Ok(n) => waiting.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => break Err(e.to_string()),
        } }
        if waiting.is_empty() { continue; }
        // Whole samples only, or everything after would be noise.
        if waiting.len() > most { let extra = (waiting.len() - most).div_ceil(2) * 2; waiting.drain(..extra); }
        // SAFETY: a valid socket and buffer. No signal when the app is gone.
        match unsafe { libc::send(stream.as_raw_fd(), waiting.as_ptr().cast(), waiting.len(), libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL) } {
            n @ 0.. => { waiting.drain(..n as usize); }
            _ if std::io::Error::last_os_error().kind() == ErrorKind::WouldBlock => {}
            _ => break Ok(()),
        }
    };
    eprintln!("alr: {} stopped using the microphone", shared.app);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(tag: &str, allowed: Arc<AtomicBool>, script: &'static str) -> (Input, PathBuf) {
        let dir = std::env::temp_dir().join(format!("alr-mic-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let with = Input::with(&dir, "test", Box::new(move || allowed.load(Ordering::Relaxed)), Box::new(move |rate| {
            let mut c = Command::new("sh");
            c.args(["-c", script]).env("RATE", rate.to_string());
            c
        })).unwrap();
        (with, dir)
    }
    fn ask(dir: &Path, text: &str) -> UnixStream {
        let mut s = UnixStream::connect(dir.join("alr-microphone")).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        s.write_all(text.as_bytes()).unwrap();
        s
    }
    fn answer(dir: &Path, text: &str) -> Vec<u8> {
        let mut out = vec![];
        ask(dir, text).read_to_end(&mut out).unwrap();
        out
    }

    #[test]
    fn only_with_permission() {
        let may = Arc::new(AtomicBool::new(false));
        let (input, dir) = input("may", may.clone(), "printf $RATE; sleep 9");
        assert_eq!(answer(&dir, "?\n"), b"");
        assert_eq!(answer(&dir, "r 16000\n"), b"");
        may.store(true, Ordering::Relaxed);
        assert_eq!(answer(&dir, "?\n"), b"y");
        for bad in ["r 1\n", "r 16000; id\n", "x\n", "r 999999999999\n"] { assert_eq!(answer(&dir, bad), b"", "{bad}"); }
        let mut s = ask(&dir, "r 16000\n");
        let mut got = [0; 6];
        s.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"y16000");
        // Taken back while it records: it ends.
        may.store(false, Ordering::Relaxed);
        let started = Instant::now();
        assert_eq!(s.read(&mut got).unwrap(), 0);
        assert!(started.elapsed() < Duration::from_millis(2500));
        drop(input);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_slow_reader_gets_whole_samples_of_the_present() {
        // Samples count up, about 100 times faster than real time.
        let (input, dir) = input("slow", Arc::new(AtomicBool::new(true)),
            "exec python3 -Ic 'import sys,time,struct\nfor i in range(120):\n sys.stdout.buffer.write(struct.pack(\"<250H\",*range(i*250,i*250+250)));sys.stdout.flush();time.sleep(.004)\ntime.sleep(9)'");
        let mut s = ask(&dir, "r 8000\n");
        thread::sleep(Duration::from_millis(1200));
        let mut all = vec![0; 1 << 17];
        let mut n = 0;
        s.set_read_timeout(Some(Duration::from_millis(400))).unwrap();
        while let Ok(k) = s.read(&mut all[n..]) { if k == 0 { break; } n += k; }
        assert_eq!((all[0], (n - 1) % 2), (b'y', 0));
        let v: Vec<u16> = all[1..n].chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
        assert!(v.windows(2).all(|w| w[1] > w[0]), "samples in order and never torn");
        let started = Instant::now();
        drop(input);
        assert!(started.elapsed() < Duration::from_secs(1), "ends with the app");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
