//! Compiled app code: Android's own dex2oat runs once per installed app, in the background, so that Java and
//! Kotlin code starts as machine code instead of being interpreted until the JIT gets to it.
//!
//! The result belongs to one app, its files and one boot image (`key`). It lives in the app's registry
//! directory, which no app can reach, and is copied beside the staged APK at launch, where ART looks for it.
//! ART checks it against the APK and the boot image itself and falls back to the JIT when anything differs.

use crate::{app_dir, bootstrap_cache_dir, is_arm64_sysroot, load_record, sys};
use sha2::{Digest, Sha256};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Part of the key: raise it when the options below change.
const VERSION: u32 = 1;
const GUEST: &str = "/data/alr-framework";
/// MiniRuntime puts this library before every app (sharedLibraryFiles), so it is in every class path.
const LEGACY_HTTP: &str = "org.apache.http.legacy.apk";

pub fn enabled(sysroot: &Path) -> bool {
    std::env::var("ALR_COMPILE").as_deref() != Ok("0") && !is_arm64_sysroot(sysroot)
        && sysroot.join("apex/com.android.art/bin/dex2oat64").is_file()
        && sysroot.join("system/framework/x86_64/boot.art").is_file()
        && sysroot.join("data/classpath.env").is_file()
}

/// The names an app's files are staged under. Splits are called what the installer calls them on a phone
/// (split_config.x86_64.apk): apps look for their libraries by that name.
pub fn staged_names(set: &alr_apk::model::PackageSet) -> Vec<String> {
    std::iter::once("app.apk".into())
        .chain(set.splits.iter().map(|s| format!("split_{}.apk", s.split.as_deref().unwrap_or_default()))).collect()
}

/// Names what was compiled and for what: the files and the boot image, by size and time, and the names of splits.
fn key(sysroot: &Path, files: &[PathBuf], names: &[String]) -> Result<String, String> {
    let mut h = Sha256::new();
    h.update(VERSION.to_le_bytes());
    let boot = ["system/framework/x86_64/boot.art", "system/framework/x86_64/boot.oat", "data/classpath.env"].map(|p| sysroot.join(p));
    for p in boot.iter().chain(files) {
        let m = fs::metadata(p).map_err(|e| format!("{}: {e}", p.display()))?;
        for v in [m.size() as i64, m.mtime(), m.mtime_nsec()] { h.update(v.to_le_bytes()); }
    }
    for name in names.iter().skip(1) { h.update(name.as_bytes()); h.update([0]); }
    Ok(h.finalize()[..8].iter().map(|b| format!("{b:02x}")).collect())
}

/// Copy the compiled code for `files` beside the staged APKs. False: there is none yet.
pub fn stage(sysroot: &Path, cache: &Path, files: &[PathBuf], names: &[String], fwdir: &Path) -> bool {
    let Ok(key) = key(sysroot, files, names) else { return false };
    let from = cache.join("oat").join(key);
    let to = fwdir.join("oat/x86_64");
    let Ok(entries) = fs::read_dir(&from) else { return false };
    if fs::create_dir_all(&to).is_err() { return false; }
    entries.flatten().all(|e| fs::copy(e.path(), to.join(e.file_name())).is_ok())
}

/// Compile `files`, staged under `names`, into `cache`/oat/<key>. Nothing to do when that is there.
fn build(sysroot: &Path, cache: &Path, files: &[PathBuf], names: &[String], legacy_http: bool, background: bool) -> Result<(), String> {
    let key = key(sysroot, files, names)?;
    let done = cache.join("oat").join(&key);
    if done.is_dir() { return Ok(()); }
    let lock = fs::File::create(cache.join("oat.lock")).map_err(|e| format!("lock {}: {e}", cache.display()))?;
    lock.lock().map_err(|e| format!("lock {}: {e}", cache.display()))?; // another run is compiling the same
    if done.is_dir() { return Ok(()); }
    // Not create_dir_all: an app uninstalled meanwhile stays uninstalled.
    let work = cache.join("oat.tmp");
    let _ = fs::remove_dir_all(&work);
    fs::create_dir(&work).map_err(|e| format!("create {}: {e}", work.display()))?;
    let result = (|| {
        let out = work.join("oat/x86_64");
        fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        let mut before = Vec::new();
        if legacy_http {
            let jar = sysroot.join("system/framework/org.apache.http.legacy.jar");
            if jar.is_file() {
                fs::copy(jar, work.join(LEGACY_HTTP)).map_err(|e| e.to_string())?;
                before.push(format!("{GUEST}/{LEGACY_HTTP}"));
            }
        }
        for (file, name) in files.iter().zip(names) {
            fs::copy(file, work.join(name)).map_err(|e| format!("copy {}: {e}", file.display()))?;
        }
        for name in names {
            // A split without code has nothing to compile; the base APK of a resource-only app neither.
            if has_code(&work.join(name)) { dex2oat(sysroot, &work, name, &before.join(":"), background)?; }
            before.push(format!("{GUEST}/{name}"));
        }
        let parent = cache.join("oat");
        let _ = fs::remove_dir_all(&parent); // for older files or another boot image
        fs::create_dir(&parent).map_err(|e| e.to_string())?;
        fs::rename(&out, &done).map_err(|e| format!("keep compiled code: {e}"))
    })();
    let _ = fs::remove_dir_all(&work);
    result
}

fn has_code(apk: &Path) -> bool {
    alr_apk::zip::Zip::open(apk).is_ok_and(|z| z.entries.iter().any(|e| e.name == "classes.dex"))
}

/// One dex2oat run in the app sandbox, without network, with `work` in place of the staging directory.
fn dex2oat(sysroot: &Path, work: &Path, name: &str, before: &str, background: bool) -> Result<(), String> {
    let env = fs::read_to_string(sysroot.join("data/classpath.env")).map_err(|e| e.to_string())?;
    let boot = env.lines().find_map(|l| l.strip_prefix("export BOOTCLASSPATH ")).ok_or("no BOOTCLASSPATH")?;
    // The compiled code has to match the collector the app will run with, like the boot image.
    let collector = fs::read_to_string(sysroot.join("product/etc/build.prop"))
        .is_ok_and(|p| p.lines().any(|l| l.trim() == "ro.dalvik.vm.enable_uffd_gc=true"));
    let cpus = std::thread::available_parallelism().map_or(2, |n| n.get());
    let threads = if background { (cpus / 2).max(1) } else { cpus };
    let stem = name.rsplit_once('.').map_or(name, |n| n.0);
    let mut c = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
    c.arg("__sysroot-init").arg(sysroot).arg("0")
        .args(["/system/bin/linker64", "/apex/com.android.art/bin/dex2oat64"])
        .arg(format!("--dex-file={GUEST}/{name}"))
        .arg(format!("--oat-file={GUEST}/oat/x86_64/{stem}.odex"))
        .arg(format!("--class-loader-context=PCL[{before}]"))
        .args(["--instruction-set=x86_64", "--instruction-set-variant=x86_64", "--compiler-filter=speed",
            "--boot-image=/system/framework/boot.art", "--android-root=/system"])
        .arg(format!("-j{threads}"))
        .args(["--runtime-arg", &format!("-Xbootclasspath:{boot}")])
        .args(["--runtime-arg", &format!("-Xbootclasspath-locations:{boot}")])
        .args(["--runtime-arg", if collector { "-Xgc:CMC" } else { "-Xgc:CC" }, "--runtime-arg", "-Xmx1024m"]);
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().starts_with("ALR_") { c.env_remove(k); }
    }
    c.env("ALR_COMPILE_DIR", work).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    // SAFETY: only system calls between fork and exec, as in run_dalvik_uid.
    unsafe {
        c.pre_exec(move || {
            if background { sys::lowest_priority(); }
            sys::sandbox_setup_uid_with_network(0, false).map_err(std::io::Error::other)
        });
    }
    let out = c.output().map_err(|e| format!("start dex2oat: {e}"))?;
    if out.status.success() && work.join(format!("oat/x86_64/{stem}.odex")).is_file() { return Ok(()); }
    Err(format!("dex2oat on {name}: {}: {}", out.status, String::from_utf8_lossy(&out.stderr).trim()))
}

/// The files of an installed app and the names they are staged under, as cmd_framework_activity does it.
pub fn app_files(root: &Path, package: &str) -> Result<(Vec<PathBuf>, Vec<String>), String> {
    let rec = load_record(root, package)?;
    let apks: Vec<PathBuf> = rec.apk_files.iter().map(|n| app_dir(root, package).join("apks").join(n)).collect();
    let set = alr_apk::model::analyze_package(&apks, &crate::host_arch())?;
    let files: Vec<PathBuf> = set.all_apks().map(|a| PathBuf::from(&a.path)).collect();
    Ok((files, staged_names(&set)))
}

/// `alr __compile PACKAGE`
pub fn command(root: &Path, sysroot: &Path, package: &str) -> Result<(), String> {
    if !enabled(sysroot) { return Ok(()); }
    let (files, names) = app_files(root, package)?;
    build(sysroot, &app_dir(root, package), &files, &names, true, true)
}

/// Start compiling an installed app without waiting for it.
pub fn in_background(package: &str) {
    let Some(sysroot) = crate::default_sysroot().map(PathBuf::from).filter(|s| enabled(s)) else { return };
    let Ok(exe) = std::env::current_exe() else { return };
    let mut c = Command::new(exe);
    c.args(["__compile", package]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c.env("ALR_ANDROID_SYSROOT", sysroot).process_group(0);
    let _ = c.spawn();
}

/// ALR's own runtime, which every launch runs first. Quick enough to wait for, once per version of it.
pub fn runtime(sysroot: &Path, jar: &Path, fwdir: &Path) {
    if !enabled(sysroot) { return; }
    let cache = bootstrap_cache_dir();
    let (files, names) = ([jar.to_path_buf()], ["mini.jar".to_string()]);
    if let Err(e) = build(sysroot, &cache, &files, &names, false, false) {
        eprintln!("alr: the runtime starts uncompiled: {e}");
        return;
    }
    stage(sysroot, &cache, &files, &names, fwdir);
}

