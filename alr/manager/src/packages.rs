//! The package desk: what a running app may ask of the package registry (java/alr/Packages.java).
//!
//! It also takes what an app hands to the desktop (handoff.rs).
//!
//! App stores install through Android's PackageInstaller. The app only delivers files and requests
//! into a directory it can write; everything that counts happens on this side: the signature check
//! and install of `alr install`, and the question to the user, drawn over the window where the app
//! can neither see nor answer it.
//!
//! The directory belongs to the app, so nothing in it is trusted: it is held open from the start,
//! entries are opened relative to it, links are never followed, and APKs are copied before they are
//! looked at.

use crate::{alr_root, google, handoff, save_record, cmd_uninstall, install_set, load_record, AppRecord};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;

// ---------------------------------------------------------------------- the question to the user

pub struct Prompt { pub title: String, pub lines: Vec<String>, pub yes: &'static str }

static ASKED: Mutex<Option<(u64, Arc<Prompt>)>> = Mutex::new(None);
static ANSWER: Mutex<Option<(u64, bool)>> = Mutex::new(None);
/// A window is there to ask in.
static WINDOW: AtomicBool = AtomicBool::new(false);
/// The app to start once this one has closed.
static NEXT: Mutex<Option<String>> = Mutex::new(None);

pub fn window_open(open: bool) { WINDOW.store(open, SeqCst); }
pub fn asked() -> Option<(u64, Arc<Prompt>)> { ASKED.lock().unwrap().clone() }
pub fn answer(id: u64, yes: bool) { *ANSWER.lock().unwrap() = Some((id, yes)); }
pub fn next_app() -> Option<String> { NEXT.lock().unwrap().take() }

/// For unattended runs. Only the person starting ALR can set this.
fn confirmed() -> bool { std::env::var("ALR_INSTALL_CONFIRM").as_deref() == Ok("yes") }

fn ask(prompt: Prompt, stop: &AtomicBool) -> Result<bool, String> {
    static COUNT: Mutex<u64> = Mutex::new(0);
    if confirmed() { return Ok(true); }
    if !WINDOW.load(SeqCst) { return Err("no window to ask the user in".into()); }
    let id = { let mut n = COUNT.lock().unwrap(); *n += 1; *n };
    *ASKED.lock().unwrap() = Some((id, Arc::new(prompt)));
    let yes = loop {
        std::thread::sleep(Duration::from_millis(40));
        if stop.load(SeqCst) || !WINDOW.load(SeqCst) { break false; }
        if let Some((n, yes)) = ANSWER.lock().unwrap().take() { if n == id { break yes; } }
    };
    *ASKED.lock().unwrap() = None;
    Ok(yes)
}

// ---------------------------------------------------------------------- the app's directory

fn open_at(dir: &File, name: &str, flags: i32) -> std::io::Result<File> {
    if name.is_empty() || name == "." || name == ".." || name.contains('/') {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let name = std::ffi::CString::new(name)?;
    // SAFETY: a valid descriptor and string; the result is checked before it is owned.
    let fd = unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o600) };
    if fd < 0 { return Err(std::io::Error::last_os_error()); }
    Ok(unsafe { File::from_raw_fd(fd) })
}

fn open_file(dir: &File, name: &str) -> std::io::Result<File> {
    let f = open_at(dir, name, libc::O_RDONLY | libc::O_NONBLOCK)?; // a FIFO must not hold us up
    if f.metadata()?.is_file() { Ok(f) } else { Err(std::io::ErrorKind::InvalidInput.into()) }
}

fn open_dir(dir: &File, name: &str) -> std::io::Result<File> { open_at(dir, name, libc::O_RDONLY | libc::O_DIRECTORY) }

fn names(dir: &File) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(format!("/proc/self/fd/{}", dir.as_raw_fd())).into_iter().flatten().flatten()
        .filter_map(|e| e.file_name().into_string().ok()).collect();
    v.sort();
    v
}

fn write_new(dir: &File, name: &str, text: &[u8]) -> std::io::Result<()> {
    open_at(dir, name, libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL)?.write_all(text)
}

fn unlink(dir: &File, name: &str) {
    if let Ok(name) = std::ffi::CString::new(name) {
        // SAFETY: as in open_at. Removes the entry itself, never what it points to.
        unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), 0); }
    }
}

// ---------------------------------------------------------------------- the desk

pub struct Desk { stop: Arc<AtomicBool>, thread: Option<std::thread::JoinHandle<()>> }

impl Drop for Desk {
    fn drop(&mut self) {
        self.stop.store(true, SeqCst);
        if let Some(t) = self.thread.take() { let _ = t.join(); }
    }
}

struct State {
    app: AppRecord,
    dir: File,
    /// The sysroot it runs in.
    sysroot: PathBuf,
    /// Its last sign-in window, and whether that has answered.
    google: Option<(std::thread::JoinHandle<()>, Arc<AtomicBool>)>,
    /// Copies of the APKs of the packages the app may see.
    shown: PathBuf,
    close: PathBuf,
    stop: Arc<AtomicBool>,
    /// Sessions whose install the user already agreed to, with the package they agreed to.
    agreed: Vec<(String, String)>,
    notifications: handoff::Notifications,
    picked: handoff::Picked,
    /// What the user said no to.
    refused: Vec<&'static str>,
}

/// What ALR can allow: what it is called, what that means, and Android's permissions for it.
const PERMITS: [(&str, &str, &[&str]); 3] = [
    ("notifications", "It can show messages on your desktop.", &["POST_NOTIFICATIONS"]),
    ("the microphone", "It can listen whenever it runs.", &["RECORD_AUDIO"]),
    ("media and files", "In its own folder. It never sees your files.", &["READ_EXTERNAL_STORAGE", "WRITE_EXTERNAL_STORAGE",
        "MANAGE_EXTERNAL_STORAGE", "READ_MEDIA_AUDIO", "READ_MEDIA_VIDEO", "READ_MEDIA_IMAGES",
        "READ_MEDIA_VISUAL_USER_SELECTED", "ACCESS_MEDIA_LOCATION"]),
];

/// What became of a request.
enum Outcome {
    /// It was done; the package concerned, or what else there is to say.
    Done(String),
    Refused,
    /// The answer follows by itself.
    Later,
}

/// Open the desk for `app`. `data` is ALR's directory in the sysroot, `close` the file that ends the app.
pub fn start(data: &Path, close: PathBuf, app: &AppRecord) -> Result<Desk, String> {
    let fail = |what: &str, e: std::io::Error| format!("package desk: {what}: {e}");
    let (path, shown) = (data.join("packages"), data.join("packages-shown"));
    if path.symlink_metadata().is_ok() {
        if path.is_symlink() { fs::remove_file(&path) } else { fs::remove_dir_all(&path) }.map_err(|e| fail("reset", e))?;
    }
    if shown.is_symlink() { fs::remove_file(&shown).map_err(|e| fail("reset", e))?; }
    let dir = |p: &Path| fs::DirBuilder::new().mode(0o700).create(p);
    for p in [path.clone(), path.join("in"), path.join("out"), path.join("sessions"), path.join("files"), path.join("given")] { dir(&p).map_err(|e| fail("create", e))?; }
    if !shown.is_dir() { dir(&shown).map_err(|e| fail("create", e))?; }
    let stop = Arc::new(AtomicBool::new(false));
    let mut state = State {
        sysroot: data.ancestors().nth(2).unwrap_or(data).to_path_buf(), google: None,
        app: app.clone(), dir: File::open(&path).map_err(|e| fail("open", e))?, shown, close, stop: stop.clone(), agreed: vec![], notifications: Default::default(), picked: Default::default(), refused: vec![],
    };
    state.publish()?;
    if google::client(&app.package).is_some() { state.google_request()?; }
    let thread = std::thread::spawn(move || while !state.stop.load(SeqCst) {
        state.serve();
        std::thread::sleep(Duration::from_millis(80));
    });
    Ok(Desk { stop, thread: Some(thread) })
}

fn mib(bytes: u64) -> String { format!("{:.1} MB", bytes as f64 / 1e6) }

/// One line of plain text, whatever the app or its APK put there.
pub fn plain(s: &str) -> String { line(s, 60) }

fn line(s: &str, most: usize) -> String {
    let s: String = s.chars().filter(|c| !c.is_control() && !matches!(*c as u32, 0x200b..=0x200f | 0x2028..=0x202e | 0x2060..=0x2069 | 0xfeff)).collect();
    let mut short: String = s.trim().chars().take(most).collect();
    if s.trim().chars().count() > most { short.push('…'); }
    short
}

impl State {
    fn has(&self, permission: &str) -> bool {
        self.app.permissions.iter().any(|p| p.strip_prefix("android.permission.") == Some(permission))
    }

    /// Tell the app which other packages exist: all with QUERY_ALL_PACKAGES, otherwise those it installed.
    fn publish(&self) -> Result<(), String> {
        let mut list = String::new();
        let mut keep = vec![];
        for entry in fs::read_dir(alr_root().join("apps")).into_iter().flatten().flatten() {
            let Ok(package) = entry.file_name().into_string() else { continue };
            if package.starts_with('.') || package == self.app.package { continue; }
            // Google's sign-in window knows the app it is for, and no other.
            let client = google::client(&self.app.package);
            if client.as_ref().is_some_and(|c| *c != package) { continue; }
            let Ok(rec) = load_record(&alr_root(), &package) else { continue };
            if client.is_none() && !self.has("QUERY_ALL_PACKAGES") && rec.installer.as_deref() != Some(&self.app.package) { continue; }
            // Reading an APK checks its signature, which adds up over many: only look when there is a choice.
            let is_base = |f: &&String| rec.apk_files.len() == 1
                || alr_apk::analyze_apk(&entry.path().join("apks").join(f)).is_ok_and(|i| i.split.is_none());
            let Some(base) = rec.apk_files.iter().find(is_base) else { continue };
            let (from, name) = (entry.path().join("apks").join(base), format!("{package}-{}.apk", rec.updated_at));
            let to = self.shown.join(&name);
            let size = fs::metadata(&from).map(|m| m.len()).unwrap_or(0);
            if !to.symlink_metadata().is_ok_and(|m| m.is_file() && m.len() == size) {
                let _ = fs::remove_file(&to);
                let copied = File::open(&from).and_then(|mut f| std::io::copy(&mut f, &mut File::create_new(&to)?));
                if let Err(e) = copied { eprintln!("alr: {package} is not shown to the app: {e}"); continue; }
            }
            list += &format!("{package}\t{name}\t{}\t{}\t{}\t{}\n", rec.version_code, rec.activity.as_deref().unwrap_or(""),
                rec.installer.as_deref().unwrap_or(""), rec.updated_at);
            keep.push(name);
        }
        for e in fs::read_dir(&self.shown).into_iter().flatten().flatten() {
            if !keep.iter().any(|k| e.file_name() == k.as_str()) { let _ = fs::remove_file(e.path()); }
        }
        unlink(&self.dir, "list");
        write_new(&self.dir, "list", list.as_bytes()).map_err(|e| format!("package desk: list: {e}"))
    }

    fn serve(&mut self) {
        let Ok(requests) = open_dir(&self.dir, "in") else { return };
        for name in names(&requests) {
            if name.is_empty() || !name.bytes().all(|c| c.is_ascii_digit()) { continue; } // still being written
            let mut text = String::new();
            let read = open_file(&requests, &name).and_then(|f| f.take(4096).read_to_string(&mut text));
            unlink(&requests, &name);
            let result = if read.is_err() { Err("unreadable request".into()) } else { self.request(&name, text.trim_end_matches('\n')) };
            let line = match result {
                Ok(Outcome::Done(what)) => format!("ok\t{what}\n"),
                Ok(Outcome::Refused) => "aborted\tthe user said no\n".into(),
                Ok(Outcome::Later) => continue,
                Err(e) => { eprintln!("alr: package request: {e}"); format!("failed\t{}\n", e.replace(['\n', '\t'], " ")) }
            };
            if let Ok(out) = open_dir(&self.dir, "out") {
                if let Err(e) = write_new(&out, &name, line.as_bytes()) { eprintln!("alr: package desk: answer: {e}"); }
            }
        }
    }

    fn request(&mut self, id: &str, request: &str) -> Result<Outcome, String> {
        let words: Vec<&str> = request.split('\t').collect();
        let yes = match words[..] {
            ["open", uri] => {
                let (uri, to) = handoff::link(uri)?;
                let title = if uri.starts_with("mailto:") { "Write a mail?" } else { "Open in your browser?" };
                self.ask(title.into(), vec![plain(&to)], "Open")? && handoff::open(&uri).map(|_| true)?
            }
            ["save", file, name] => {
                let mut from = self.file(file)?;
                let name = handoff::file_name(name);
                let size = from.metadata().map_err(|e| e.to_string())?.len();
                self.ask("Save to your downloads?".into(), vec![plain(&name), mib(size)], "Save")? && {
                    let to = handoff::save(&mut from, &name)?;
                    eprintln!("alr: {} saved {}", self.app.package, to.display());
                    true
                }
            }
            ["copy", file, _] => {
                let mut text = String::new();
                self.file(file)?.take(1 << 20).read_to_string(&mut text).map_err(|e| format!("shared text: {e}"))?;
                self.ask("Copy to your clipboard?".into(), vec![plain(&text)], "Copy")? && handoff::copy(text.as_bytes()).map(|_| true)?
            }
            ["notify", key, title, text] => {
                let (out, id) = (open_dir(&self.dir, "out").map_err(|e| format!("answers: {e}"))?, id.to_string());
                self.notifications.show(&plain(&self.app.label), key, &plain(title), &line(text, 300), move |what| {
                    if let Err(e) = write_new(&out, &id, format!("ok\t{what}\n").as_bytes()) { eprintln!("alr: package desk: answer: {e}"); }
                })?;
                return Ok(Outcome::Later);
            }
            ["pick", kind, types, many] => {
                let title = format!("{}: choose {}", plain(&self.app.label), if many == "many" { "files" } else { "a file" });
                return self.dialog(id, handoff::open_dialog(&title, types, many == "many"), kind == "open");
            }
            ["create", name] => {
                let title = format!("{}: save as", plain(&self.app.label));
                return self.dialog(id, handoff::save_dialog(&title, &handoff::file_name(name)), true);
            }
            ["written", name] => {
                let mut from = open_dir(&self.dir, "given").and_then(|d| open_file(&d, name)).map_err(|e| format!("written file: {e}"))?;
                let to = self.picked.write_back(name, &mut from)?;
                eprintln!("alr: {} wrote {}", self.app.package, to.display());
                true
            }
            ["google", window, file] => return self.google(id, window, file),
            ["answered", file] if google::client(&self.app.package).is_some() => {
                let mut to = File::create_new(google_dir()?.join("answer.new")).map_err(|e| format!("sign-in answer: {e}"))?;
                std::io::copy(&mut self.file(file)?.take(google::MOST), &mut to).map_err(|e| format!("sign-in answer: {e}"))?;
                fs::rename(google_dir()?.join("answer.new"), google_dir()?.join("answer")).map_err(|e| format!("sign-in answer: {e}"))?;
                true
            }
            ["permit", names] => return Ok(self.permit(names)?.map_or(Outcome::Refused, Outcome::Done)),
            ["unnotify", key] => { self.notifications.close(key); true }
            _ => return Ok(self.handle(&words)?.map_or(Outcome::Refused, Outcome::Done)),
        };
        Ok(if yes { Outcome::Done("done".into()) } else { Outcome::Refused })
    }

    /// Ask about the permissions behind which there is something here. What the user allows is kept, as with
    /// `alr grant`; a no counts until the app ends.
    fn permit(&mut self, names: &str) -> Result<Option<String>, String> {
        let mut given = vec![];
        for (what, about, perms) in PERMITS {
            let asked: Vec<&str> = names.split(',').filter(|n| perms.iter().any(|p| n.strip_prefix("android.permission.") == Some(p))
                && self.app.permissions.iter().any(|d| d == n)).collect();
            if perms.contains(&"RECORD_AUDIO") && !crate::microphone::on() { continue; }
            if asked.is_empty() || self.refused.contains(&what) { continue; }
            if !self.ask(format!("Allow {what}?"), vec![about.to_string()], "Allow")? { self.refused.push(what); continue; }
            given.extend(asked.iter().map(|s| s.to_string()));
        }
        if given.is_empty() { return Ok(None); }
        let root = alr_root();
        let mut rec = load_record(&root, &self.app.package)?;
        for p in &given { if !rec.granted_permissions.contains(p) { rec.granted_permissions.push(p.clone()); } }
        save_record(&root, &rec)?;
        Ok(Some(given.join(",")))
    }

    /// Let the user choose files, without holding up other requests. The dialog is the user's yes.
    fn dialog(&mut self, id: &str, programs: Vec<Command>, keep: bool) -> Result<Outcome, String> {
        let new = programs.first().is_some_and(|c| c.get_args().any(|a| a == "--save"));
        if !WINDOW.load(SeqCst) && !confirmed() { return Err("no window to ask the user in".into()); }
        let (out, given) = (open_dir(&self.dir, "out"), open_dir(&self.dir, "given"));
        let (out, given) = (out.map_err(|e| format!("answers: {e}"))?, given.map_err(|e| format!("picked files: {e}"))?);
        let (id, stop) = (id.to_string(), self.stop.clone());
        self.picked.choose(programs, stop, keep.then(|| id.clone()), move |chosen| {
            let mut line = format!("ok\t{id}");
            let result = chosen.and_then(|paths| {
                for (n, path) in paths.iter().enumerate() {
                    let mut to = open_at(&given, &format!("{id}-{n}"), libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL).map_err(|e| e.to_string())?;
                    if !new {
                        File::open(path).and_then(|mut f| std::io::copy(&mut f, &mut to)).map_err(|e| format!("{}: {e}", path.display()))?;
                    }
                    line.push('\t');
                    line.push_str(&handoff::file_name(&path.file_name().unwrap_or_default().to_string_lossy()));
                }
                Ok(!paths.is_empty())
            });
            let line = match result {
                Ok(true) => line + "\n",
                Ok(false) => "aborted\tthe user chose nothing\n".into(),
                Err(e) => { eprintln!("alr: file dialog: {e}"); format!("failed\t{}\n", e.replace(['\n', '\t'], " ")) }
            };
            if let Err(e) = write_new(&out, &id, line.as_bytes()) { eprintln!("alr: package desk: answer: {e}"); }
        })?;
        Ok(Outcome::Later)
    }

    /// The app wants Google's sign-in window. It opens beside the app's own and the user answers there; the app
    /// gets what comes out of it, or that nothing did.
    fn google(&mut self, id: &str, window: &str, file: &str) -> Result<Outcome, String> {
        if !WINDOW.load(SeqCst) && !confirmed() { return Err("no window to ask the user in".into()); }
        if self.google.as_ref().is_some_and(|(thread, answered)| !thread.is_finished() && !answered.load(SeqCst)) {
            return Err("a sign-in window is open already".into());
        }
        let dir = Scratch::new(&alr_root())?;
        let mut to = File::create_new(dir.0.join("request")).map_err(|e| e.to_string())?;
        std::io::copy(&mut self.file(file)?.take(google::MOST), &mut to).map_err(|e| e.to_string())?;
        let (out, given) = (open_dir(&self.dir, "out"), open_dir(&self.dir, "given"));
        let (out, given) = (out.map_err(|e| format!("answers: {e}"))?, given.map_err(|e| format!("answers: {e}"))?);
        eprintln!("alr: {} asks to sign in with Google", self.app.package);
        let (id, stop, last) = (id.to_string(), self.stop.clone(), self.google.take());
        let (package, window, sysroot) = (self.app.package.clone(), window.to_string(), self.sysroot.clone());
        let answered = Arc::new(AtomicBool::new(false));
        let done = answered.clone();
        let thread = std::thread::spawn(move || {
            // Apps ask for more right after they got the first answer, while that window is still closing.
            if let Some((thread, _)) = last { let _ = thread.join(); }
            let answer = dir.0.join("answer");
            let mut child = google::open(&package, &window, &sysroot, &dir.0);
            if let Ok(child) = &mut child {
                while !answer.is_file() && !stop.load(SeqCst) && matches!(child.try_wait(), Ok(None)) { std::thread::sleep(Duration::from_millis(50)); }
            }
            let line = match (&child, fs::read(&answer)) {
                (Err(e), _) => format!("failed\t{}\n", e.replace(['\n', '\t'], " ")),
                (_, Ok(bytes)) => match write_new(&given, &format!("google-{id}"), &bytes) {
                    Ok(()) => format!("ok\tgoogle-{id}\n"),
                    Err(e) => format!("failed\t{e}\n"),
                },
                _ => "aborted\tthe sign-in window was closed\n".into(),
            };
            done.store(true, SeqCst);
            if let Err(e) = write_new(&out, &id, line.as_bytes()) { eprintln!("alr: package desk: answer: {e}"); }
            // It closes by itself after its answer, unless the app is gone before.
            let Ok(mut child) = child else { return };
            while matches!(child.try_wait(), Ok(None)) {
                if stop.load(SeqCst) { let _ = child.kill(); let _ = child.wait(); break; }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        self.google = Some((thread, answered));
        Ok(Outcome::Later)
    }

    /// In the sign-in window: hand microG the request.
    fn google_request(&self) -> Result<(), String> {
        let given = open_dir(&self.dir, "given").map_err(|e| format!("sign-in request: {e}"))?;
        let request = fs::read(google_dir()?.join("request")).map_err(|e| format!("sign-in request: {e}"))?;
        write_new(&given, "request", &request).map_err(|e| format!("sign-in request: {e}"))
    }

    /// Something the app put in the desk for us to take.
    fn file(&self, name: &str) -> Result<File, String> {
        open_dir(&self.dir, "files").and_then(|d| open_file(&d, name)).map_err(|e| format!("shared file: {e}"))
    }

    /// Packages: the one concerned, or None if the user said no.
    fn handle(&mut self, words: &[&str]) -> Result<Option<String>, String> {
        match *words {
            ["agree", session, package, label] => {
                self.may_install()?;
                let title = format!("Install {}?", plain(label));
                if !self.ask(title, vec![plain(package)], "Install")? { return Ok(None); }
                self.agreed.push((session.into(), package.into()));
                Ok(Some(package.into()))
            }
            ["install", session] => { self.may_install()?; self.install(session) }
            ["uninstall", package] => {
                if !["REQUEST_DELETE_PACKAGES", "DELETE_PACKAGES", "REQUEST_INSTALL_PACKAGES"].iter().any(|p| self.has(p)) {
                    return Err("the app does not declare REQUEST_DELETE_PACKAGES".into());
                }
                if package == self.app.package { return Err("an app cannot remove itself while it runs".into()); }
                let rec = load_record(&alr_root(), package)?;
                if !self.ask(format!("Remove {}?", plain(&rec.label)), vec![plain(package), "Its data is kept.".into()], "Remove")? { return Ok(None); }
                cmd_uninstall(package, false)?;
                self.publish()?;
                Ok(Some(package.into()))
            }
            ["launch", package] => {
                let rec = load_record(&alr_root(), package)?;
                if rec.activity.is_none() { return Err(format!("{package} has nothing to open")); }
                *NEXT.lock().unwrap() = Some(rec.package.clone());
                let _ = File::create_new(&self.close);
                Ok(Some(rec.package))
            }
            // The Play Store wants its user to sign in: microG's screen for that, then the store again.
            ["signin"] if self.app.package == crate::microg::STORE => {
                *NEXT.lock().unwrap() = Some(crate::microg::PACKAGE.into());
                let _ = File::create_new(&self.close);
                Ok(Some(crate::microg::PACKAGE.into()))
            }
            _ => Err("unknown request".into()),
        }
    }

    fn may_install(&self) -> Result<(), String> {
        // The second is what stores that come with a phone declare. Either way the user is asked.
        if self.has("REQUEST_INSTALL_PACKAGES") || self.has("INSTALL_PACKAGES") { Ok(()) } else { Err("the app does not declare REQUEST_INSTALL_PACKAGES".into()) }
    }

    fn ask(&self, title: String, mut lines: Vec<String>, yes: &'static str) -> Result<bool, String> {
        lines.push(format!("Asked by {}", plain(&self.app.label)));
        ask(Prompt { title, lines, yes }, &self.stop)
    }

    fn install(&mut self, session: &str) -> Result<Option<String>, String> {
        let agreed = self.agreed.iter().position(|a| a.0 == session).map(|i| self.agreed.remove(i).1);
        let from = open_dir(&self.dir, "sessions").and_then(|d| open_dir(&d, session)).map_err(|e| format!("session {session}: {e}"))?;
        // From here on only our own copy counts; the app can no longer change it.
        let root = alr_root();
        let copy = Scratch::new(&root)?;
        let mut paths = vec![];
        for name in names(&from).into_iter().filter(|n| !beside_apk(n)) {
            let to = copy.0.join(format!("{}.apk", paths.len()));
            open_file(&from, &name).and_then(|mut f| std::io::copy(&mut f, &mut File::create_new(&to)?))
                .map_err(|e| format!("copy {}: {e}", plain(&name)))?;
            paths.push(to);
        }
        if paths.is_empty() { return Err("the session has no APK".into()); }
        let set = alr_apk::model::analyze_package(&paths, &crate::host_arch())?;
        if set.package == self.app.package { return Err("an app cannot update itself while it runs; use alr install".into()); }
        let size = paths.iter().filter_map(|p| fs::metadata(p).ok()).map(|m| m.len()).sum();
        let label = plain(set.label.as_deref().unwrap_or(&set.package));
        let version = plain(set.version_name.as_deref().unwrap_or(""));
        if agreed.as_deref() != Some(&set.package) {
            let title = if load_record(&root, &set.package).is_ok() { format!("Update {label}?") } else { format!("Install {label}?") };
            if !self.ask(title, vec![plain(&set.package), format!("Version {version}, {}", mib(size))], "Install")? { return Ok(None); }
        }
        // Names for the registry; a plain rename within our copy.
        let mut named = vec![];
        for part in set.all_apks() {
            let to = copy.0.join(match &part.split { Some(s) => format!("split_{s}.apk"), None => format!("{}_{}.apk", set.package, set.version_code) });
            fs::rename(&part.path, &to).map_err(|e| e.to_string())?;
            named.push(to);
        }
        let rec = install_set(&named, Some(&self.app.package))?;
        eprintln!("alr: {} installed {} {version}", self.app.package, rec.package);
        self.publish()?;
        Ok(Some(rec.package))
    }
}

/// Stores deliver files that go with an APK and are not one: a profile for the compiler, signatures, checksums.
fn beside_apk(name: &str) -> bool {
    [".dm", ".idsig", ".fsv_sig", ".digests", ".digests.signature"].iter().any(|end| name.ends_with(end))
}

fn google_dir() -> Result<PathBuf, String> { std::env::var_os(google::DIR).map(PathBuf::from).ok_or("not a sign-in window".into()) }

struct Scratch(PathBuf);

impl Scratch {
    fn new(root: &Path) -> Result<Scratch, String> {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        let path = root.join(format!(".incoming-{}-{nanos}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&path).map_err(|e| format!("create {}: {e}", path.display()))?;
        Ok(Scratch(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_and_paths_are_refused() {
        let base = std::env::temp_dir().join(format!("alr-desk-{}", std::process::id()));
        fs::create_dir_all(base.join("real")).unwrap();
        fs::write(base.join("secret"), "x").unwrap();
        std::os::unix::fs::symlink(base.join("secret"), base.join("real/link")).unwrap();
        std::os::unix::fs::symlink(&base, base.join("real/up")).unwrap();
        fs::write(base.join("real/file"), "ok").unwrap();
        let dir = File::open(base.join("real")).unwrap();
        assert!(open_file(&dir, "file").is_ok());
        assert!(open_file(&dir, "link").is_err(), "a link to a file elsewhere");
        assert!(open_dir(&dir, "up").is_err(), "a link to a directory elsewhere");
        for name in ["../secret", "..", ".", "", "/etc/passwd"] { assert!(open_file(&dir, name).is_err(), "{name:?}"); }
        assert!(write_new(&dir, "link", b"y").is_err(), "never write through a link");
        assert_eq!(fs::read(base.join("secret")).unwrap(), b"x");
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn files_beside_an_apk_are_not_apks() {
        for name in ["org.videolan.vlc.dm", "base.apk.idsig", "base.digests"] { assert!(beside_apk(name), "{name}"); }
        for name in ["base.apk", "org.videolan.vlc", "config.x86_64", "admin"] { assert!(!beside_apk(name), "{name}"); }
    }

    #[test]
    fn text_from_apps_is_tamed() {
        assert_eq!(plain("  Good\u{202e}App\n "), "GoodApp");
        assert_eq!(plain(&"x".repeat(99)).chars().count(), 61);
    }
}
