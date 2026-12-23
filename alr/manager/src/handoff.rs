//! What an app hands to the desktop: links to open, things to share, notifications. The other half is
//! java/alr/Desktop.java; the package desk (packages.rs) carries the requests and asks the user.
//!
//! Everything here comes from the app and is not trusted. It chooses neither programs nor paths: a link
//! must be a web or mail address, a file gets a new name in the downloads folder and is never opened.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A link in the form that is safe to hand to `xdg-open`, and where it leads in a few words.
pub fn link(uri: &str) -> Result<(String, String), String> {
    if uri.len() > 4000 || !uri.bytes().all(|c| c.is_ascii_graphic()) { return Err("not a plain link".into()); }
    let (scheme, rest) = uri.split_once(':').ok_or("not a link")?;
    match scheme.to_ascii_lowercase().as_str() {
        s @ ("http" | "https") => {
            let rest = rest.strip_prefix("//").ok_or("not a web address")?;
            let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or("");
            // What follows the last @ is where it goes, whatever stands before.
            let host = authority.rsplit('@').next().unwrap_or("");
            if host.is_empty() { return Err("a web address without a site".into()); }
            Ok((format!("{s}://{rest}"), host.to_string()))
        }
        "mailto" => {
            let to = rest.split('?').next().unwrap_or("");
            // Some mail programs attach local files a link names.
            if rest.to_ascii_lowercase().contains("attach") { return Err("a mail link with an attachment".into()); }
            Ok((format!("mailto:{rest}"), if to.is_empty() { "a new mail".into() } else { format!("a mail to {to}") }))
        }
        _ => Err("only web and mail links open on the desktop".into()),
    }
}

/// Start a desktop program and forget about it.
fn detach(program: &str, arg: &str) -> Result<(), String> {
    let mut child = Command::new(program).arg(arg).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .spawn().map_err(|e| format!("{program}: {e}"))?;
    std::thread::spawn(move || { let _ = child.wait(); });
    Ok(())
}

pub fn open(link: &str) -> Result<(), String> { detach("xdg-open", link) }

/// Put text on the desktop's clipboard.
pub fn copy(text: &[u8]) -> Result<(), String> {
    let mut child = Command::new("wl-copy").args(["--type", "text/plain;charset=utf-8"])
        .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| format!("wl-copy: {e}"))?;
    child.stdin.take().unwrap().write_all(text).map_err(|e| format!("wl-copy: {e}"))?;
    child.wait().map_err(|e| format!("wl-copy: {e}")).and_then(|s| if s.success() { Ok(()) } else { Err("wl-copy failed".into()) })
}

/// A file name of the app's as one that is harmless here: no path, not hidden, not a launcher.
pub fn file_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = last.chars().filter(|c| !c.is_control() && !matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|')
        && !matches!(*c as u32, 0x200b..=0x200f | 0x2028..=0x202e | 0x2060..=0x2069 | 0xfeff)).collect();
    let clean = clean.trim().trim_start_matches(['.', '-']).trim();
    let mut short: String = clean.chars().rev().take(80).collect::<Vec<_>>().into_iter().rev().collect();
    if short.is_empty() { short = "file".into(); }
    if short.to_ascii_lowercase().ends_with(".desktop") { short.push_str(".txt"); }
    short
}

fn downloads() -> Result<PathBuf, String> {
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("no home folder")?);
    let named = Command::new("xdg-user-dir").arg("DOWNLOAD").output().ok().and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| PathBuf::from(s.trim())).filter(|p| p.is_absolute() && *p != home);
    let dir = named.unwrap_or_else(|| home.join("Downloads"));
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

/// Save under a name nothing has yet.
pub fn save(from: &mut File, name: &str) -> Result<PathBuf, String> {
    save_in(downloads()?, from, name)
}

fn save_in(dir: PathBuf, from: &mut File, name: &str) -> Result<PathBuf, String> {
    let (stem, ext) = match name.rsplit_once('.') { Some((s, e)) if !s.is_empty() => (s, format!(".{e}")), _ => (name, String::new()) };
    for n in 0..1000 {
        let to = dir.join(if n == 0 { name.to_string() } else { format!("{stem} ({n}){ext}") });
        match File::create_new(&to) {
            Ok(mut f) => {
                return match std::io::copy(from, &mut f) {
                    Ok(_) => Ok(to),
                    Err(e) => { let _ = fs::remove_file(&to); Err(format!("{}: {e}", to.display())) }
                };
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", to.display())),
        }
    }
    Err("too many files of that name".into())
}

// ---------------------------------------------------------------------- notifications

/// A notification on the desktop: its number there, once known. `unwanted`: to be taken away as soon as it is.
#[derive(Default)]
struct Shown { id: Option<u32>, gone: bool, unwanted: bool }

/// The desktop's notifications of one app.
#[derive(Default)]
pub struct Notifications { shown: HashMap<String, Arc<Mutex<Shown>>>, posted: Vec<Instant> }

const AT_ONCE: usize = 20;
const PER_MINUTE: usize = 30;

/// Notification texts may hold markup, which is not for the app to use.
fn escape(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;") }

impl Notifications {
    /// Show one. `answer` gets "clicked" or "closed", when that happens.
    pub fn show(&mut self, app: &str, key: &str, title: &str, text: &str, answer: impl FnOnce(&str) + Send + 'static) -> Result<(), String> {
        self.posted.retain(|t| t.elapsed() < Duration::from_secs(60));
        self.shown.retain(|_, s| !s.lock().unwrap().gone);
        if self.posted.len() >= PER_MINUTE || self.shown.len() >= AT_ONCE { return Err("too many notifications".into()); }
        self.posted.push(Instant::now());
        let old = self.shown.get(key).and_then(|s| s.lock().unwrap().id);
        let mut c = Command::new("notify-send");
        c.args(["--print-id", "--wait", "--action=default=Open"]).arg(format!("--app-name={app}"));
        if let Some(id) = old { c.arg(format!("--replace-id={id}")); }
        let title = if title.is_empty() { app } else { title };
        let mut child = c.arg("--").arg(title).arg(escape(text)).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null())
            .spawn().map_err(|e| format!("notify-send: {e}"))?;
        let shown = Arc::new(Mutex::new(Shown::default()));
        self.shown.insert(key.into(), shown.clone());
        std::thread::spawn(move || {
            let mut clicked = false;
            for line in BufReader::new(child.stdout.take().unwrap().take(4096)).lines().map_while(Result::ok) {
                match line.trim().parse() {
                    Ok(id) => {
                        let unwanted = { let mut s = shown.lock().unwrap(); s.id = Some(id); s.unwanted };
                        if unwanted { take_away(id); }
                    }
                    Err(_) => clicked |= line.trim() == "default",
                }
            }
            let _ = child.wait();
            shown.lock().unwrap().gone = true;
            answer(if clicked { "clicked" } else { "closed" });
        });
        Ok(())
    }

    /// Take one away.
    pub fn close(&mut self, key: &str) {
        let Some(shown) = self.shown.remove(key) else { return };
        let id = { let mut s = shown.lock().unwrap(); s.unwanted = true; if s.gone { None } else { s.id } };
        if let Some(id) = id { take_away(id); }
    }
}

/// The program that waits for it then ends by itself.
fn take_away(id: u32) {
    let ended = Command::new("gdbus").args(["call", "--session", "--dest", "org.freedesktop.Notifications", "--object-path",
        "/org/freedesktop/Notifications", "--method", "org.freedesktop.Notifications.CloseNotification", &id.to_string()])
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    if let Err(e) = ended { eprintln!("alr: notification not removed: gdbus: {e}"); }
}

impl Drop for Notifications {
    /// The app is gone: a click could no longer do anything.
    fn drop(&mut self) { for key in self.shown.keys().cloned().collect::<Vec<_>>() { self.close(&key); } }
}

// ---------------------------------------------------------------------- files the user picks

/// Name patterns for the kinds of files apps ask for; none for the ones a pattern would not catch.
fn patterns(types: &str) -> Option<String> {
    let mut all = vec![];
    for t in types.split(',') {
        all.extend_from_slice(match t {
            "image/*" => &["png", "jpg", "jpeg", "gif", "webp", "bmp", "heic", "avif", "svg"][..],
            "image/png" => &["png"],
            "image/jpeg" => &["jpg", "jpeg"],
            "video/*" => &["mp4", "mkv", "webm", "mov", "avi", "m4v", "3gp"],
            "audio/*" => &["mp3", "ogg", "opus", "flac", "wav", "m4a", "aac"],
            "application/pdf" => &["pdf"],
            "application/zip" => &["zip"],
            _ => return None,
        });
    }
    Some(all.iter().flat_map(|e| [format!("*.{e}"), format!("*.{}", e.to_uppercase())]).collect::<Vec<_>>().join(" "))
}

/// The dialogs to try, in this order.
pub fn open_dialog(title: &str, types: &str, many: bool) -> Vec<Command> {
    let (mut z, mut k) = (Command::new("zenity"), Command::new("kdialog"));
    z.arg("--file-selection").arg(format!("--title={title}"));
    k.arg("--title").arg(title);
    if many { z.args(["--multiple", "--separator=\n"]); k.args(["--multiple", "--separate-output"]); }
    k.args(["--getopenfilename", "."]);
    if let Some(p) = patterns(types) {
        z.arg(format!("--file-filter=What the app asks for | {p}")).arg("--file-filter=All files | *");
        k.arg(p);
    }
    vec![z, k]
}

pub fn save_dialog(title: &str, name: &str) -> Vec<Command> {
    let (mut z, mut k) = (Command::new("zenity"), Command::new("kdialog"));
    z.args(["--file-selection", "--save"]).arg(format!("--title={title}")).arg(format!("--filename={name}"));
    k.arg("--title").arg(title).arg("--getsavefilename").arg(name);
    vec![z, k]
}

/// The files the user picked for writing, by the names the app knows them under. It is not told the paths.
#[derive(Default)]
pub struct Picked { paths: Arc<Mutex<HashMap<String, PathBuf>>>, open: Arc<Mutex<()>> }

impl Picked {
    /// Show the first of `programs` that is installed; `done` gets the paths, none if the user cancelled. With
    /// `keep` the app may write to them later, as `keep`-0, `keep`-1, ...
    pub fn choose(&self, programs: Vec<Command>, stop: Arc<AtomicBool>, keep: Option<String>,
        done: impl FnOnce(Result<Vec<PathBuf>, String>) + Send + 'static) -> Result<(), String> {
        if self.open.try_lock().is_err() { return Err("a file dialog is already open".into()); }
        let (open, paths) = (self.open.clone(), self.paths.clone());
        std::thread::spawn(move || {
            let Ok(_open) = open.try_lock() else { return done(Err("a file dialog is already open".into())) };
            let chosen = run_dialog(programs, &stop);
            if let (Ok(chosen), Some(id)) = (&chosen, keep) {
                let mut paths = paths.lock().unwrap();
                for (n, p) in chosen.iter().enumerate() { paths.insert(format!("{id}-{n}"), p.clone()); }
            }
            done(chosen);
        });
        Ok(())
    }

    /// Put what the app wrote where the user said. The old file stays until the new one is complete.
    pub fn write_back(&self, name: &str, from: &mut File) -> Result<PathBuf, String> {
        let to = self.paths.lock().unwrap().get(name).cloned().ok_or("not a file the user picked for writing")?;
        let to = fs::canonicalize(&to).unwrap_or(to);
        let fail = |e: std::io::Error| format!("{}: {e}", to.display());
        let part = to.with_file_name(format!(".alr-{}-{name}.part", std::process::id()));
        let written = File::create_new(&part).and_then(|mut f| {
            std::io::copy(from, &mut f)?;
            if let Ok(old) = fs::metadata(&to) { f.set_permissions(old.permissions())?; }
            f.sync_all()?;
            fs::rename(&part, &to)
        });
        if written.is_err() { let _ = fs::remove_file(&part); }
        written.map_err(fail)?;
        Ok(to)
    }
}

fn run_dialog(programs: Vec<Command>, stop: &AtomicBool) -> Result<Vec<PathBuf>, String> {
    use std::os::unix::ffi::OsStringExt;
    for mut c in programs {
        let mut child = match c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() {
            Ok(child) => child,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.to_string()),
        };
        let mut from = child.stdout.take().unwrap().take(1 << 20);
        let text = std::thread::spawn(move || { let mut b = vec![]; let _ = from.read_to_end(&mut b); b });
        let ended = loop {
            if let Some(s) = child.try_wait().map_err(|e| e.to_string())? { break s; }
            if stop.load(Ordering::SeqCst) { let _ = child.kill(); } // the app has ended
            std::thread::sleep(Duration::from_millis(50));
        };
        let text = text.join().unwrap_or_default();
        if !ended.success() { return Ok(vec![]); }
        return Ok(text.split(|b| *b == b'\n').map(|p| PathBuf::from(std::ffi::OsString::from_vec(p.to_vec())))
            .filter(|p| p.is_absolute()).take(100).collect());
    }
    Err("no file dialog: install zenity or kdialog".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_and_mail_links() {
        assert_eq!(link("https://example.org/a?b=c").unwrap(), ("https://example.org/a?b=c".into(), "example.org".into()));
        assert_eq!(link("HTTP://a.b:80").unwrap().0, "http://a.b:80");
        assert_eq!(link("https://bank.example@evil.example/x").unwrap().1, "evil.example");
        assert_eq!(link("https://evil.example\\@bank.example/").unwrap().1, "evil.example");
        assert_eq!(link("mailto:a@b.c?subject=x").unwrap().1, "a mail to a@b.c");
        for bad in ["file:///etc/passwd", "--help", "javascript:1", "https:evil", "https://", "https://a b", "https://a\nb", "/etc/passwd",
            "mailto:a@b.c?attach=/etc/passwd", "smb://x/y"] {
            assert!(link(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn names_of_files_are_tamed() {
        for (from, to) in [("a.pdf", "a.pdf"), ("../../.bashrc", "bashrc"), ("/etc/passwd", "passwd"), ("", "file"), ("..", "file"),
            ("-rf", "rf"), ("x.desktop", "x.desktop.txt"), ("a\u{202e}fdp.exe", "afdp.exe"), ("c:\\x\\y.txt", "y.txt")] {
            assert_eq!(file_name(from), to, "{from}");
        }
    }

    #[test]
    fn saving_never_replaces_a_file() {
        let dir = std::env::temp_dir().join(format!("alr-handoff-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("a.txt"), b"mine").unwrap();
        std::os::unix::fs::symlink("nowhere", dir.join("a (1).txt")).unwrap();
        fs::write(dir.join("from"), b"theirs").unwrap();
        let to = save_in(dir.clone(), &mut File::open(dir.join("from")).unwrap(), "a.txt").unwrap();
        assert_eq!(to, dir.join("a (2).txt"));
        assert_eq!(fs::read(to).unwrap(), b"theirs");
        assert_eq!(fs::read(dir.join("a.txt")).unwrap(), b"mine");
        assert!(!dir.join("nowhere").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn picked_files_are_written_back_only_where_the_user_said() {
        let dir = std::env::temp_dir().join(format!("alr-picked-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("a.txt"), b"old").unwrap();
        fs::write(dir.join("new"), b"new text").unwrap();
        let picked = Picked::default();
        let pick = |keep: Option<String>, path: &str| {
            let (tx, rx) = std::sync::mpsc::channel();
            let mut missing = Command::new("alr-no-such-dialog");
            missing.arg("x");
            let mut c = Command::new("printf");
            c.arg("%s\\n").arg(path);
            picked.choose(vec![missing, c], Default::default(), keep, move |r| tx.send(r).unwrap()).unwrap();
            let r = rx.recv().unwrap();
            drop(picked.open.lock().unwrap());
            r
        };
        let to = dir.join("a.txt");
        assert_eq!(pick(None, to.to_str().unwrap()).unwrap(), [to.clone()]);
        let from = || File::open(dir.join("new")).unwrap();
        assert!(picked.write_back("7-0", &mut from()).is_err()); // picked for reading only
        pick(Some("7".into()), to.to_str().unwrap()).unwrap();
        assert!(picked.write_back("7-1", &mut from()).is_err());
        assert_eq!(picked.write_back("7-0", &mut from()).unwrap(), fs::canonicalize(&to).unwrap());
        assert_eq!(fs::read(&to).unwrap(), b"new text");
        assert!(pick(None, "relative").unwrap().is_empty());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        assert!(run_dialog(vec![Command::new("false")], &AtomicBool::new(false)).unwrap().is_empty());
        assert!(run_dialog(vec![Command::new("alr-no-such-dialog")], &AtomicBool::new(false)).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn patterns_only_when_they_catch_everything() {
        assert_eq!(patterns("application/pdf").unwrap(), "*.pdf *.PDF");
        assert!(patterns("image/*,text/plain").is_none() && patterns("*/*").is_none());
    }

    #[test]
    fn markup_is_shown_as_written() { assert_eq!(escape("<b>a & b"), "&lt;b&gt;a &amp; b"); }
}
