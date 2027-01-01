//! `alr` — Android Linux Runtime control plane (Phase 1).
//!
//! Commands: doctor, inspect, install, list, run, logs, permissions, uninstall, version.
//! The CLI is the canonical v0 interface from PRD §5.

mod audio_stream;
mod bench;
mod binder_ipc;
mod compile;
mod config;
mod configurator;
mod google;
mod gpu;
mod gpu_bridge;
mod gpu_present;
mod handoff;
mod icon;
mod loader;
mod picture;
mod microg;
mod microphone;
mod play;
mod packages;
mod phones;
mod dns;
mod fdroid;
mod scene;
mod sys;
mod tui;
mod controls;
mod window;

use alr_apk::model::{analyze_package, PackageSet};
use alr_runtime::Host;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::raw::{c_int, c_long};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const PHASE: &str = "Phases 0–5 slices (desktop alpha) + framework boot (real Activity + Wayland window)";
const AOSP_BASELINE: &str = "android-16.0.0 (API 36) — pinning in Phase 0 backlog";

extern "C" {
    fn sysconf(name: c_int) -> c_long;
}
const SC_PAGESIZE: c_int = 30;

// ---------------------------------------------------------------------------
// Host detection
// ---------------------------------------------------------------------------

fn host_arch() -> String {
    match std::env::consts::ARCH {
        "x86_64" => "x86_64".into(),
        "aarch64" => "aarch64".into(),
        other => other.into(),
    }
}

fn page_size() -> i64 {
    unsafe { sysconf(SC_PAGESIZE) as i64 }
}

fn kernel_release() -> String {
    fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "unknown".into())
}

fn os_pretty_name() -> String {
    if let Ok(text) = fs::read_to_string("/etc/os-release") {
        for line in text.lines() {
            if let Some(v) = line.strip_prefix("PRETTY_NAME=") {
                return v.trim_matches('"').to_string();
            }
        }
    }
    "unknown".into()
}

fn alr_root() -> PathBuf {
    if let Ok(r) = std::env::var("ALR_ROOT") {
        if !r.is_empty() {
            return PathBuf::from(r);
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".local/share/alr")
}

fn applications_dir() -> PathBuf {
    if let Ok(d) = std::env::var("XDG_DATA_HOME") {
        if !d.is_empty() {
            return PathBuf::from(d).join("applications");
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".local/share/applications")
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Registry record
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AppRecord {
    package: String,
    version_code: i64,
    version_name: Option<String>,
    label: String,
    activity: Option<String>,
    abi: Option<String>,
    route: Option<String>,
    signer_cert_sha256: Vec<String>,
    signature_verified: bool,
    apk_files: Vec<String>,
    splits: Vec<String>,
    permissions: Vec<String>,
    #[serde(default)]
    granted_permissions: Vec<String>,
    /// The app store that installed it, if one running in ALR did.
    #[serde(default)]
    installer: Option<String>,
    min_sdk: Option<i32>,
    target_sdk: Option<i32>,
    installed_at: u64,
    updated_at: u64,
}

static LAUNCH_ENV: std::sync::OnceLock<Vec<std::ffi::OsString>> = std::sync::OnceLock::new();

/// Another `alr`, with the variables the user set but not those this run has set since.
fn fresh(c: &mut std::process::Command) {
    let set = LAUNCH_ENV.get();
    std::env::vars_os().filter(|(k, _)| k.to_string_lossy().starts_with("ALR_") && !set.is_some_and(|s| s.contains(k)))
        .for_each(|(k, _)| { c.env_remove(k); });
}

fn app_dir(root: &Path, package: &str) -> PathBuf {
    root.join("apps").join(package)
}

fn package_lock(root: &Path, package: &str) -> Result<fs::File, String> {
    if !alr_apk::model::is_valid_package_name(package) {
        return Err(format!("invalid package name: {package}"));
    }
    let locks = root.join("locks");
    fs::create_dir_all(&locks).map_err(|e| e.to_string())?;
    sys::lock_file(&locks.join(format!("{package}.lock")))
}

fn load_record(root: &Path, package: &str) -> Result<AppRecord, String> {
    let p = app_dir(root, package).join("app.json");
    let data = fs::read(&p).map_err(|_| format!("package {package} is not installed"))?;
    serde_json::from_slice(&data).map_err(|e| format!("corrupt app.json for {package}: {e}"))
}

fn installed_packages(root: &Path) -> Vec<AppRecord> {
    let mut out = Vec::new();
    let apps = root.join("apps");
    if let Ok(rd) = fs::read_dir(&apps) {
        for e in rd.flatten() {
            let p = e.path().join("app.json");
            if p.exists() {
                if let Ok(data) = fs::read(&p) {
                    if let Ok(rec) = serde_json::from_slice::<AppRecord>(&data) {
                        out.push(rec);
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| a.package.cmp(&b.package));
    out
}

// ---------------------------------------------------------------------------
// Output helpers
// ---------------------------------------------------------------------------

fn print_json<T: Serialize>(v: &T) -> Result<(), String> {
    println!(
        "{}",
        serde_json::to_string_pretty(v).map_err(|e| format!("json: {e}"))?
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// doctor
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct DoctorCheck {
    name: String,
    status: String, // pass | warn | fail
    detail: String,
    hint: Option<String>,
}

#[derive(Serialize)]
struct DoctorReport {
    alr_version: String,
    phase: String,
    host_arch: String,
    kernel: String,
    page_size: i64,
    distro: String,
    aosp_baseline: String,
    checks: Vec<DoctorCheck>,
    capabilities: BTreeMap<String, String>,
}

fn cmd_doctor(json: bool) -> Result<(), String> {
    let arch = host_arch();
    let pagesize = page_size();
    let kernel = kernel_release();
    let mut checks = Vec::new();
    let mut push = |name: &str, status: &str, detail: String, hint: Option<&str>| {
        checks.push(DoctorCheck {
            name: name.to_string(),
            status: status.to_string(),
            detail,
            hint: hint.map(|s| s.to_string()),
        });
    };

    if arch == "x86_64" || arch == "aarch64" {
        push("host-arch", "pass", format!("{arch} (supported Phase 1 host)"), None);
    } else {
        push(
            "host-arch",
            "fail",
            format!("{arch} is outside the supported host scope"),
            Some("PRD §6: support x86-64 and ARM64 Linux hosts"),
        );
    }

    if pagesize == 4096 {
        push("page-size", "pass", format!("{pagesize} bytes (4 KiB page)"), None);
    } else if pagesize == 16384 {
        push(
            "page-size",
            "warn",
            format!("{pagesize} bytes: 16 KiB support requires validation (PRD §8.7)"),
            Some("run the 16 KiB page-size fixture suite once Phase 1 native loader handles it"),
        );
    } else {
        push(
            "page-size",
            "warn",
            format!("{pagesize} bytes (unvalidated page size)"),
            Some("PRD §8.7: 64 KiB/incompatible legacy binaries need specific validation"),
        );
    }

    // Binder
    let binder_found = ["/dev/binderfs", "/dev/binder", "/sys/fs/binder"]
        .iter()
        .any(|p| Path::new(p).exists());
    let kernel_binderfs = sys::kernel_supports_binderfs();
    if binder_found {
        push("binder", "pass", "Binder device or binderfs present".into(), None);
    } else if kernel_binderfs {
        push(
            "binder",
            "pass",
            "kernel registers the binder filesystem; mountable per-session in a user namespace (see `alr binder probe`)".into(),
            None,
        );
    } else {
        push(
            "binder",
            "warn",
            "no binder device / binderfs found and kernel has no binder filesystem".into(),
            Some("enable CONFIG_ANDROID_BINDER_IPC + CONFIG_ANDROID_BINDERFS (PRD §8.7); required for the Binder service plane"),
        );
    }

    // Unprivileged user namespaces (sandbox + binderfs mounting)
    let max_userns: i64 = fs::read_to_string("/proc/sys/user/max_user_namespaces")
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    let userns_clone = fs::read_to_string("/proc/sys/kernel/unprivileged_userns_clone")
        .map(|s| s.trim() != "0")
        .unwrap_or(true);
    if max_userns > 0 && userns_clone {
        push(
            "user-namespaces",
            "pass",
            format!("unprivileged user namespaces enabled (max_user_namespaces={max_userns})"),
            None,
        );
    } else {
        push(
            "user-namespaces",
            "fail",
            "unprivileged user namespaces unavailable".into(),
            Some("`alr run --isolate` and per-session binderfs mounting need unprivileged userns; enable kernel.unprivileged_userns_clone / user.max_user_namespaces"),
        );
    }

    // Wayland
    let wayland = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
    if !wayland.is_empty() {
        push("wayland", "pass", format!("WAYLAND_DISPLAY={wayland}"), None);
    } else {
        push(
            "wayland",
            "warn",
            "WAYLAND_DISPLAY is not set".into(),
            Some("Phase 2 presents app windows on Wayland (PRD §8.4)"),
        );
    }

    // PipeWire
    let pw_socket = std::env::var("XDG_RUNTIME_DIR")
        .map(|d| PathBuf::from(d).join("pipewire-0"))
        .unwrap_or_default();
    if !pw_socket.as_os_str().is_empty() && pw_socket.exists() {
        push("pipewire", "pass", format!("socket {}", pw_socket.display()), None);
    } else {
        push(
            "pipewire",
            "warn",
            "no PipeWire socket found".into(),
            Some("Phase 3 audio backend (PRD §8.5)"),
        );
    }

    // GPU
    if Path::new("/dev/dri").exists() {
        push("gpu-dri", "pass", "/dev/dri present".into(), None);
    } else {
        push(
            "gpu-dri",
            "warn",
            "/dev/dri not present".into(),
            Some("hardware GLES/Vulkan arrives in Phase 3 (PRD §8.4)"),
        );
    }

    // cgroup v2
    if Path::new("/sys/fs/cgroup/cgroup.controllers").exists() {
        push("cgroup-v2", "pass", "unified hierarchy available".into(), None);
    } else {
        push(
            "cgroup-v2",
            "warn",
            "cgroup v2 controllers not found".into(),
            Some("PRD §8.7: kernel baseline expects cgroup v2"),
        );
    }

    // registry root writable
    let root = alr_root();
    match fs::create_dir_all(&root) {
        Ok(_) => push("registry-root", "pass", root.display().to_string(), None),
        Err(e) => push(
            "registry-root",
            "fail",
            format!("cannot create {}: {e}", root.display()),
            Some("check permissions or set ALR_ROOT"),
        ),
    }

    // Android 16 sysroot (Bionic/ART spike input)
    match default_sysroot() {
        Some(sr) => {
            let p = PathBuf::from(&sr);
            let has_linker = p.join("system/bin/linker64").exists() || p.join("apex/com.android.runtime/bin/linker64").exists();
            let has_art = p.join("apex/com.android.art/bin/dalvikvm64").exists();
            push(
                "android-sysroot",
                if has_linker && has_art { "pass" } else { "warn" },
                format!("{} (linker64={has_linker}, art={has_art})", p.display()),
                if has_linker && has_art { None } else { Some("rebuild with scripts/fetch-android16-sysroot.sh") },
            );
        }
        None => push(
            "android-sysroot",
            "warn",
            "no extracted Android 16 sysroot found".into(),
            Some("run scripts/fetch-android16-sysroot.sh to enable the real Bionic/ART spikes (`alr bionic`, `alr art`) and the Phase 0 audit of a real product filesystem"),
        ),
    }

    let mut capabilities = BTreeMap::new();
    capabilities.insert("package-parsing".into(), "yes (AXML, ARSC, ZIP, DEX, ELF)".into());
    capabilities.insert("signature-v2-v3".into(), "yes — RSA PKCS#1 v1.5, RSA-PSS, ECDSA P-256/P-384 (v1 PKCS#7 pending)".into());
    capabilities.insert("dex-execution".into(), "yes — Phase 1 interpreter (subset, see docs/phase1-report.md)".into());
    capabilities.insert("native-same-isa".into(), "yes — host dlopen + minimal JNIEnv + JNI_OnLoad".into());
    capabilities.insert("native-cross-isa-dbt".into(), "yes — qemu-aarch64 DBT when the qemu/arm64-sysroot cache is present (ALR_DISABLE_DBT=1 disables)".into());
    capabilities.insert("bionic-spike".into(), "yes — `alr bionic` runs Android 16 linker64/libc binaries from the extracted sysroot on the host kernel (no translation)".into());
    capabilities.insert("art-spike".into(), "yes — `alr art` runs a standalone DEX on the real Android 16 ART (dalvikvm64) from the sysroot".into());
    capabilities.insert("art-integration".into(), "yes — `alr run --engine art` executes APK Activities on real Android 16 ART, sandboxed".into());
    capabilities.insert(
        "process-sandbox".into(),
        "yes — interpreter `--isolate` and ART engine (always sandboxed): user/mount/net/ipc/uts/pid namespaces, per-app UID, seccomp deny-list, rlimits, cgroup v2 caps when delegated, per-app native lib dirs".into(),
    );
    capabilities.insert(
        "binder-device".into(),
        "kernel binderfs mountable in a user namespace; probe with `alr binder probe`".into(),
    );
    capabilities.insert("framework-boot".into(), "partial — `alr framework setup` bootstraps Bionic /dev/__properties__ + canonical Android 16 BOOTCLASSPATH (derive_classpath); `alr framework probe` boots app_process64 RuntimeInit + real framework.jar android.util.Log.i via libandroid_runtime JNI and completes a real servicemanager binder round-trip; `alr framework activity <apk>` boots ActivityThread with minimal AMS/PMS/display/user/settings services (MiniRuntime.java), reaches real Activity performCreate, software-renders the DecorView into an 800x600 PNG/raw RGBA frame, and with `--window` presents that real rendered frame in a Wayland xdg-shell wl_shm toplevel (real ViewRootImpl/Surface + input still pending)".into());
    capabilities.insert("binder-service-plane".into(), "partial — binderfs devices (/dev/binder,/dev/hwbinder,/dev/vndbinder) mounted per session + transaction/FD/death verified (`alr binder test`); servicemanager/system_server not yet".into());
    capabilities.insert("wayland-presentation".into(), "yes — `alr window` / `alr run --window` xdg-shell toplevel with keyboard input and Canvas draw bridge".into());

    let report = DoctorReport {
        alr_version: env!("CARGO_PKG_VERSION").into(),
        phase: PHASE.into(),
        host_arch: arch.clone(),
        kernel: kernel.clone(),
        page_size: pagesize,
        distro: os_pretty_name(),
        aosp_baseline: AOSP_BASELINE.into(),
        checks,
        capabilities,
    };
    if json {
        return print_json(&report);
    }
    println!("alr {} — {}", report.alr_version, report.phase);
    println!("host: {} / {} / kernel {}", report.distro, report.host_arch, report.kernel);
    println!("AOSP baseline: {}", report.aosp_baseline);
    println!();
    for c in &report.checks {
        println!("[{}] {:<16} {}", c.status.to_uppercase(), c.name, c.detail);
        if let Some(h) = &c.hint {
            println!("       hint: {h}");
        }
    }
    println!();
    println!("capabilities:");
    for (k, v) in &report.capabilities {
        println!("  {:<22} {}", k, v);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// inspect
// ---------------------------------------------------------------------------

fn describe_package(set: &PackageSet, json: bool) -> Result<(), String> {
    if json {
        return print_json(set);
    }
    let b = &set.base;
    println!("package:      {} ({})", set.package, set.version_name.clone().unwrap_or_default());
    println!("versionCode:  {}", set.version_code);
    println!("label:        {}", set.label.clone().unwrap_or_else(|| "—".into()));
    println!(
        "sdk:          min {:?}, target {:?}",
        b.min_sdk, b.target_sdk
    );
    println!("base apk:     {}", b.path);
    for s in &set.splits {
        println!(
            "split:        {} ({})",
            s.split.clone().unwrap_or_default(),
            Path::new(&s.path).file_name().and_then(|n| n.to_str()).unwrap_or("")
        );
    }
    if let Some(a) = b.launcher_activity() {
        println!("activity:     {} (launcher, exported={})", a.name, a.exported);
    } else {
        println!("activity:     none found");
    }
    if set.merged_permissions().is_empty() {
        println!("permissions:  (none)");
    } else {
        println!("permissions:  {}", set.merged_permissions().join(", "));
    }

    // signature
    println!();
    println!("signature:");
    let sig = &b.signature;
    println!(
        "  verified: {} (v1={}, v2={}, v3={})",
        sig.verified,
        sig.v1_present,
        sig.v2.is_some(),
        sig.v3.is_some()
    );
    for scheme in [("v2", &sig.v2), ("v3", &sig.v3)] {
        if let Some(s) = scheme.1 {
            for signer in &s.signers {
                println!(
                    "  {}: alg={} ({}) signature_ok={} digest_ok={} pubkey_matches_cert={}",
                    scheme.0,
                    signer.algorithm_name,
                    signer.algorithm,
                    signer.signature_ok,
                    signer.digest_ok,
                    signer.pubkey_matches_cert
                );
                println!(
                    "     cert sha256={} ({} bytes DER)",
                    signer.cert_sha256, signer.cert_der_len
                );
            }
        }
    }
    for n in &sig.notes {
        println!("  note: {n}");
    }

    // DEX
    println!();
    println!("dex:");
    for apk in set.all_apks() {
        if apk.dex_files.is_empty() {
            continue;
        }
        println!(
            "  {}: {:?} v={:?} classes={} files={}",
            Path::new(&apk.path).file_name().and_then(|n| n.to_str()).unwrap_or(""),
            apk.dex_files,
            apk.dex_version,
            apk.dex_class_count,
            apk.file_count
        );
        for c in apk.dex_classes.iter().take(8) {
            println!("    class {c}");
        }
    }

    // native ABIs
    println!();
    println!("native ABIs (host {}):", set.host_arch);
    if set.abis.is_empty() {
        println!("  (none — architecture independent)");
    }
    for c in &set.candidates {
        println!(
            "  {:<12} route={:<13} complete={} translation_available={} libs=[{}]",
            c.abi,
            c.route,
            c.complete,
            c.translation_available,
            c.libs.join(", ")
        );
    }
    for apk in set.all_apks() {
        for l in &apk.libs {
            match &l.elf {
                Some(e) => println!(
                    "  lib/{}/{} -> ELF {} (class={} machine={}) needed={:?} soname={:?}",
                    l.abi, l.name, e.abi, e.class, e.machine, e.needed, e.soname
                ),
                None => println!("  lib/{}/{} -> ELF unreadable", l.abi, l.name),
            }
        }
    }
    println!();
    match (&set.selected_abi, &set.selected_route) {
        (Some(abi), Some(route)) => println!("selected profile: {abi} via {route}"),
        _ => {
            if set.abis.is_empty() {
                println!("selected profile: dex-only (no native code)");
            } else {
                println!(
                    "selected profile: NONE — no shipped ABI is executable on {} with available backends",
                    set.host_arch
                );
            }
        }
    }
    for w in set.warnings.iter().chain(set.base.warnings.iter()) {
        println!("warning: {w}");
    }
    Ok(())
}

fn cmd_inspect(paths: &[String], json: bool) -> Result<(), String> {
    if paths.is_empty() {
        return Err("usage: alr inspect <apk> [more.apk ...] [--json]".into());
    }
    let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    let set = analyze_package(&paths, &host_arch())?;
    describe_package(&set, json)
}

// ---------------------------------------------------------------------------
// install
// ---------------------------------------------------------------------------

fn desktop_entry(record: &AppRecord) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName={}\nComment=Android app ({}) run by ALR {}\nExec=alr run {}\nTerminal=false\nCategories=Application;\nX-ALR-Package={}\nX-ALR-VersionCode={}\n",
        record.label, record.package, env!("CARGO_PKG_VERSION"), record.package, record.package, record.version_code
    )
}

fn cmd_install(paths: &[String], json: bool) -> Result<(), String> {
    if paths.is_empty() {
        return Err("usage: alr install <name of an app on F-Droid | file.apk [split.apk ...]> [--json]".into());
    }
    if !paths.iter().any(|p| fdroid::is_file(p)) { return fdroid::install(paths, json); }
    let path_bufs: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    let record = install_set(&path_bufs, None)?;
    if json {
        return print_json(&record);
    }
    println!(
        "installed {} {} (versionCode {}) as {}",
        record.package,
        record.version_name.clone().unwrap_or_default(),
        record.version_code,
        record.label
    );
    match (&record.abi, &record.route) {
        (Some(a), Some(r)) => println!("execution profile: {a} via {r}"),
        _ => println!("execution profile: dex-only"),
    }
    println!("desktop entry: {}", applications_dir().join(format!("{}.desktop", record.package)).display());
    println!("launch with: alr run {}", record.package);
    Ok(())
}

/// Verify an APK set and put it in the registry. `installer` is the app store that brought it.
fn install_set(path_bufs: &[PathBuf], installer: Option<&str>) -> Result<AppRecord, String> {
    let set = analyze_package(path_bufs, &host_arch())?;

    // PKG-01: signature must verify (v2/v3).
    if !set.base.signature.verified {
        let notes = set.base.signature.notes.join("; ");
        return Err(format!(
            "signature verification failed for {}{}{}",
            set.base.path,
            if notes.is_empty() { "" } else { ": " },
            notes
        ));
    }
    for s in &set.splits {
        if !s.signature.verified {
            return Err(format!("signature verification failed for split {}", s.path));
        }
    }

    // PKG-03: ABI selection
    if !set.abis.is_empty() && set.selected_abi.is_none() {
        let detail: Vec<String> = set
            .candidates
            .iter()
            .map(|c| {
                format!(
                    "{} ({}, translation_available={})",
                    c.abi, c.route, c.translation_available
                )
            })
            .collect();
        return Err(format!(
            "no executable native ABI on host {}: {}. A translator backend (DBT) is a Phase 4 deliverable; this package is not installable yet (no silent fallback).",
            set.host_arch,
            detail.join(", ")
        ));
    }

    let root = alr_root();
    let apps = root.join("apps");
    fs::create_dir_all(&apps).map_err(|e| format!("cannot create {}: {e}", apps.display()))?;
    let _package_lock = package_lock(&root, &set.package)?;
    let final_dir = app_dir(&root, &set.package);
    let existing = if final_dir.join("app.json").try_exists().map_err(|e| e.to_string())? {
        Some(load_record(&root, &set.package)?)
    } else {
        None
    };

    // Signature mismatch must prevent an ordinary update (PRD §5).
    let new_signers = set.base.signature.signer_cert_sha256();
    let retained = final_dir.join("retained-signers.json");
    if retained.try_exists().map_err(|e| e.to_string())? {
        let previous: Vec<String> = serde_json::from_slice(&fs::read(retained).map_err(|e| e.to_string())?)
            .map_err(|e| format!("read retained signers: {e}"))?;
        if previous != new_signers {
            return Err(format!("{} has retained data from a different signer; use uninstall --purge to discard it", set.package));
        }
    } else if existing.is_none() && final_dir.join("data").is_dir()
        && fs::read_dir(final_dir.join("data")).map_err(|e| e.to_string())?.next().is_some()
    {
        return Err(format!("cannot verify the signer of retained data in {}", final_dir.display()));
    }
    if let Some(old) = &existing {
        if old.signer_cert_sha256 != new_signers {
            return Err(format!(
                "signature mismatch for {}: installed signer {} vs new signer {}; uninstall first (data preservation across a signer change is not automatic)",
                set.package,
                old.signer_cert_sha256.join(","),
                new_signers.join(",")
            ));
        }
        if set.version_code < old.version_code {
            return Err(format!(
                "downgrade rejected: installed versionCode {} > new versionCode {}",
                old.version_code, set.version_code
            ));
        }
        if set.version_code == old.version_code && old.updated_at != 0 && old.apk_files == file_names(path_bufs) {
            return Err(format!(
                "{} versionCode {} is already installed (same APK set)",
                set.package, set.version_code
            ));
        }
    }

    // Atomic staging directory
    let tmp_dir = apps.join(format!(".tmp-{}-{}", set.package, std::process::id()));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(tmp_dir.join("apks")).map_err(|e| e.to_string())?;
    fs::create_dir_all(tmp_dir.join("cache")).map_err(|e| e.to_string())?;
    fs::create_dir_all(tmp_dir.join("logs")).map_err(|e| e.to_string())?;

    let mut apk_files = Vec::new();
    for p in path_bufs {
        let name = p
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("bad apk file name")?
            .to_string();
        if apk_files.contains(&name) {
            return Err(format!("duplicate APK file name in set: {name}"));
        }
        fs::copy(p, tmp_dir.join("apks").join(&name))
            .map_err(|e| format!("copy {}: {e}", p.display()))?;
        apk_files.push(name);
    }

    // Preserve application data across updates / reinstall
    let old_data = final_dir.join("data");
    if old_data.exists() {
        let status = std::process::Command::new("cp")
            .arg("-a")
            .arg(&old_data)
            .arg(tmp_dir.join("data"))
            .status()
            .map_err(|e| format!("preserve data: {e}"))?;
        if !status.success() {
            return Err("failed to preserve application data".into());
        }
    } else {
        fs::create_dir_all(tmp_dir.join("data")).map_err(|e| e.to_string())?;
    }
    // Preserve logs too
    let old_logs = final_dir.join("logs");
    if old_logs.exists() {
        let _ = std::process::Command::new("cp")
            .arg("-a")
            .arg(&old_logs)
            .arg(tmp_dir.join("logs").join("prev"))
            .status();
    }

    let now = now_secs();
    let record = AppRecord {
        package: set.package.clone(),
        version_code: set.version_code,
        version_name: set.version_name.clone(),
        label: set.label.clone().unwrap_or_else(|| set.package.clone()),
        activity: set.launcher_activity().map(|c| c.name),
        abi: set.selected_abi.clone(),
        route: set.selected_route.clone(),
        signer_cert_sha256: new_signers.clone(),
        signature_verified: set.base.signature.verified,
        apk_files,
        splits: set.splits.iter().filter_map(|s| s.split.clone()).collect(),
        permissions: set.merged_permissions(),
        granted_permissions: existing
            .as_ref()
            .map(|o| o.granted_permissions.clone())
            .unwrap_or_default(),
        installer: installer.map(Into::into),
        min_sdk: set.base.min_sdk,
        target_sdk: set.base.target_sdk,
        installed_at: existing.as_ref().map(|o| o.installed_at).unwrap_or(now),
        updated_at: now,
    };
    let record_json = serde_json::to_vec_pretty(&record).map_err(|e| e.to_string())?;
    fs::write(tmp_dir.join("app.json"), record_json).map_err(|e| e.to_string())?;

    // Swap into place
    let old_dir = apps.join(format!(".old-{}-{}", set.package, std::process::id()));
    if old_dir.exists() {
        let _ = fs::remove_dir_all(&old_dir);
    }
    if final_dir.exists() {
        fs::rename(&final_dir, &old_dir).map_err(|e| format!("move old install: {e}"))?;
    }
    if let Err(e) = fs::rename(&tmp_dir, &final_dir) {
        if old_dir.exists() {
            fs::rename(&old_dir, &final_dir)
                .map_err(|restore| format!("commit failed ({e}); restore {} failed: {restore}", old_dir.display()))?;
        }
        return Err(format!("commit install: {e}"));
    }
    if old_dir.exists() {
        let _ = fs::remove_dir_all(&old_dir);
    }

    // Desktop entry (PRD §5 desktop integration, INT-01)
    let apps_dir = applications_dir();
    let _ = fs::create_dir_all(&apps_dir);
    let desktop_path = apps_dir.join(format!("{}.desktop", set.package));
    fs::write(&desktop_path, desktop_entry(&record)).map_err(|e| e.to_string())?;
    compile::in_background(&record.package);
    Ok(record)
}

fn file_names(paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(|s| s.to_string()))
        .collect()
}

// ---------------------------------------------------------------------------
// list / permissions / uninstall
// ---------------------------------------------------------------------------

fn cmd_list(json: bool) -> Result<(), String> {
    let root = alr_root();
    let records = installed_packages(&root);
    if json {
        return print_json(&records);
    }
    if records.is_empty() {
        println!("no packages installed");
        return Ok(());
    }
    for r in &records {
        println!(
            "{:<28} {:<10} {:<20} {:<10} {}",
            r.package,
            r.version_name.clone().unwrap_or_default(),
            r.label,
            r.route.clone().unwrap_or_else(|| "dex".into()),
            r.activity.clone().unwrap_or_else(|| "—".into())
        );
    }
    Ok(())
}

/// Every setting on one screen, for all apps or one.
fn cmd_settings(package: Option<&str>) -> Result<(), String> {
    if let Some(p) = package.filter(|p| !alr_apk::model::is_valid_package_name(p)) { return Err(format!("{p:?} is not a package")); }
    let root = alr_root();
    let apps = installed_packages(&root);
    let icons = apps.iter().map(|r| tui::Source {
        package: r.package.clone(), stamp: format!("{} {}", r.version_code, r.updated_at), dir: app_dir(&root, &r.package),
        apks: r.apk_files.iter().map(|f| app_dir(&root, &r.package).join("apks").join(f)).collect(),
    }).collect();
    // Some older installs kept the number of a name that could not be read then.
    let names = apps.into_iter().map(|r| { let l = if r.label.starts_with('@') { r.package.clone() } else { r.label }; (r.package, l) }).collect();
    tui::run(configurator::Configurator::new(config::path(), names, package)?, icons)
}

/// Permission names whose grant matters to the host (camera/mic/location/storage/etc).
fn is_sensitive_permission(perm: &str) -> bool {
    let short = perm.rsplit('.').next().unwrap_or(perm);
    matches!(
        short,
        "CAMERA"
            | "RECORD_AUDIO"
            | "ACCESS_FINE_LOCATION"
            | "ACCESS_COARSE_LOCATION"
            | "ACCESS_BACKGROUND_LOCATION"
            | "READ_EXTERNAL_STORAGE"
            | "WRITE_EXTERNAL_STORAGE"
            | "READ_MEDIA_IMAGES"
            | "READ_MEDIA_VIDEO"
            | "READ_MEDIA_AUDIO"
            | "READ_CONTACTS"
            | "READ_CALENDAR"
            | "READ_SMS"
            | "CALL_PHONE"
            | "BODY_SENSORS"
            | "POST_NOTIFICATIONS"
    )
}

fn save_record(root: &Path, rec: &AppRecord) -> Result<(), String> {
    let p = app_dir(root, &rec.package).join("app.json");
    let tmp = app_dir(root, &rec.package).join("app.json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(rec).map_err(|e| e.to_string())?)
        .map_err(|e| format!("write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, &p).map_err(|e| format!("commit {}: {e}", p.display()))
}

fn cmd_permissions(package: &str) -> Result<(), String> {
    let root = alr_root();
    let rec = load_record(&root, package)?;
    println!("{} declared permissions:", rec.package);
    if rec.permissions.is_empty() {
        println!("  (none)");
    }
    for p in &rec.permissions {
        let granted = rec.granted_permissions.contains(p);
        let tag = if granted { "granted" } else { "not granted" };
        let sensitive = if is_sensitive_permission(p) { " *" } else { "" };
        println!("  [{tag:>11}] {p}{sensitive}");
    }
    println!();
    println!("(*) sensitive permissions are gated when running with --enforce-permissions.");
    println!("    manage: alr grant <package> <permission> | alr revoke <package> <permission>");
    Ok(())
}

fn cmd_grant(package: &str, perm: &str, grant: bool) -> Result<(), String> {
    let root = alr_root();
    let mut rec = load_record(&root, package)?;
    let declared = rec.permissions.iter().any(|p| p == perm)
        || rec.permissions.iter().any(|p| p.rsplit('.').next() == Some(perm));
    if !declared {
        return Err(format!(
            "{package} does not declare permission {perm} (declared: {})",
            rec.permissions.join(", ")
        ));
    }
    let full = if rec.permissions.iter().any(|p| p == perm) {
        perm.to_string()
    } else {
        rec.permissions.iter().find(|p| p.rsplit('.').next() == Some(perm)).unwrap().clone()
    };
    if grant {
        if !rec.granted_permissions.contains(&full) {
            rec.granted_permissions.push(full.clone());
        }
    } else {
        rec.granted_permissions.retain(|p| p != &full);
    }
    save_record(&root, &rec)?;
    println!("{} permission {} for {}", if grant { "granted" } else { "revoked" }, full, package);
    Ok(())
}

fn check_permissions_enforced(rec: &AppRecord) -> Result<(), String> {
    let missing: Vec<String> = rec
        .permissions
        .iter()
        .filter(|p| is_sensitive_permission(p) && !rec.granted_permissions.contains(p))
        .cloned()
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "permission denied for {}: missing grant(s): {} — run `alr grant {} <permission>` (or omit --enforce-permissions)",
            rec.package,
            missing.join(", "),
            rec.package
        ))
    }
}

fn cmd_uninstall(package: &str, purge: bool) -> Result<(), String> {
    let root = alr_root();
    let _package_lock = package_lock(&root, package)?;
    let dir = app_dir(&root, package);
    if purge && !dir.join("app.json").exists() && dir.join("retained-signers.json").is_file() {
        fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        println!("purged retained data for {package}");
        return Ok(());
    }
    let rec = load_record(&root, package)?;
    let desktop = applications_dir().join(format!("{package}.desktop"));
    let _ = fs::remove_file(&desktop);
    if purge {
        fs::remove_dir_all(&dir).map_err(|e| format!("remove {}: {e}", dir.display()))?;
    } else {
        // PRD §5: uninstall removes launch entries and package code; data stays until --purge.
        fs::write(dir.join("retained-signers.json"), serde_json::to_vec(&rec.signer_cert_sha256)
            .map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let _ = fs::remove_dir_all(dir.join("apks"));
        let _ = fs::remove_file(dir.join("app.json"));
        let _ = fs::remove_dir_all(dir.join("cache"));
    }
    if purge {
        println!("uninstalled {} (purged data)", rec.package);
    } else {
        println!(
            "uninstalled {} (package code removed; data kept in {}/data — use --purge to remove)",
            rec.package,
            dir.display()
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// run / logs
// ---------------------------------------------------------------------------

struct PrintHost {
    file: fs::File,
    pid: u32,
    lines: usize,
    quiet_stdout: bool,
}

impl Host for PrintHost {
    fn log(&mut self, level: char, tag: &str, msg: &str) {
        let line = format!("{level}/{tag:<20}({:>5}): {msg}", self.pid);
        if !self.quiet_stdout {
            println!("{line}");
        }
        let _ = writeln!(self.file, "{line}");
        self.lines += 1;
    }
}

struct PidFile {
    path: PathBuf,
}

impl PidFile {
    fn create(dir: &Path, pid: u32) -> Result<PidFile, String> {
        let path = dir.join("run.pid");
        fs::write(&path, format!("{pid}\n")).map_err(|e| format!("run.pid: {e}"))?;
        Ok(PidFile { path })
    }
}

impl Drop for PidFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn tool_exists(name: &str) -> bool {
    std::env::var("PATH")
        .map(|p| p.split(':').any(|d| Path::new(d).join(name).exists()))
        .unwrap_or(false)
}

/// Per-run bridge token: stub draw/notification/clipboard lines carry it (read from
/// ALR_BRIDGE_TOKEN via System.getenv), so arbitrary app stdout lines are rejected.
fn bridge_token() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static CTR: AtomicU64 = AtomicU64::new(0);
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let c = CTR.fetch_add(1, Ordering::SeqCst) as u128;
    let v = n ^ ((std::process::id() as u128) << 64) ^ (c << 32);
    format!("{v:x}")
}

/// Parse `ALRCANVAS <token> ...` lines emitted by the alr.Canvas stub. Returns (ops, rejected).
fn parse_canvas_ops(lines: &[String], token: &str) -> (Vec<window::DrawOp>, usize) {
    let mut ops = Vec::new();
    let mut rejected = 0usize;
    for l in lines {
        let Some(rest) = l.strip_prefix("ALRCANVAS ") else { continue };
        let Some((tok, rest)) = rest.split_once(' ') else {
            rejected += 1;
            continue;
        };
        if tok != token {
            rejected += 1;
            continue;
        }
        let mut parts = rest.splitn(6, ' ');
        let kind = parts.next().unwrap_or("");
        match kind {
            "fill" => {
                if let Some(hex) = parts.next() {
                    if let Ok(c) = u32::from_str_radix(hex.trim_start_matches("0x"), 16) {
                        ops.push(window::DrawOp::Fill(c));
                    }
                }
            }
            "rect" => {
                let nums: Vec<i32> = (0..4)
                    .filter_map(|_| parts.next().and_then(|s| s.parse().ok()))
                    .collect();
                let hex = parts.next().unwrap_or("");
                if nums.len() == 4 {
                    if let Ok(c) = u32::from_str_radix(hex.trim_start_matches("0x"), 16) {
                        ops.push(window::DrawOp::Rect(nums[0], nums[1], nums[2], nums[3], c));
                    }
                }
            }
            "text" => {
                let x: i32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                let y: i32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                let hex = parts.next().unwrap_or("");
                let msg = parts.next().unwrap_or("").to_string();
                if let Ok(c) = u32::from_str_radix(hex.trim_start_matches("0x"), 16) {
                    ops.push(window::DrawOp::Text(msg, x, y, c));
                }
            }
            _ => {}
        }
    }
    (ops, rejected)
}

fn open_app_window(rec: &AppRecord, seconds: f32, json: bool, draw_ops: Vec<window::DrawOp>) -> Result<(), String> {
    let title = format!("{} — {}", rec.label, rec.package);
    let rep = window::show_window(&window::WindowOptions {
        title,
        width: 480,
        height: 280,
        seconds,
        draw_ops,
    })?;
    let line = format!(
        "I/alr: window presented {} ({}x{}, configured={}, frames={}, keyboard={}, canvas_ops={})",
        rec.package, rep.width, rep.height, rep.configured, rep.frames_committed, rep.keyboard_bound, rep.draw_ops
    );
    if json {
        eprintln!("{line}");
    } else {
        println!("{line}");
    }
    Ok(())
}

extern "C" {
    fn kill(pid: c_int, sig: c_int) -> c_int;
}

fn cmd_stop(package: &str) -> Result<(), String> {
    let root = alr_root();
    let _ = load_record(&root, package)?;
    let pidfile = app_dir(&root, package).join("run.pid");
    let txt = fs::read_to_string(&pidfile)
        .map_err(|_| format!("{package} is not running (no run.pid)"))?;
    let pid: i32 = txt.trim().parse().map_err(|_| "corrupt run.pid")?;
    // Verify the pid still belongs to an alr process (guards against stale pid reuse).
    let cmdline = fs::read(format!("/proc/{pid}/cmdline"))
        .map(|b| String::from_utf8_lossy(&b).replace('\0', " "))
        .unwrap_or_default();
    if !cmdline.contains("alr") {
        let _ = fs::remove_file(&pidfile);
        return Err(format!(
            "{package} is not running (stale pid {pid} removed; cmdline: {})",
            cmdline.trim()
        ));
    }
    // Sandboxed ART runs are process-group leaders: signal the whole tree first.
    let mut rc = unsafe { kill(-pid, 15) };
    if rc != 0 {
        rc = unsafe { kill(pid, 15) };
    }
    let _ = fs::remove_file(&pidfile);
    if rc != 0 {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(3) {
            return Err(format!("{package} is not running (stale pid {pid} removed)"));
        }
        return Err(format!("kill({pid}): {err}"));
    }
    println!("stopped {package} (pid {pid})");
    Ok(())
}

/// mediaextractor's own syscall filter lacks what the stand-in for /dev/ashmem uses. Android reads a
/// device's additions from this file.
fn allow_extractor_memory(sysroot: &Path) -> Result<(), String> {
    let policy = sysroot.join("vendor/etc/seccomp_policy/mediaextractor.policy");
    let additions = "memfd_create: 1\nftruncate: 1\nfcntl: 1\n";
    if fs::read_to_string(&policy).ok().as_deref() != Some(additions) {
        if let Some(dir) = policy.parent() { let _ = fs::create_dir_all(dir); }
        fs::write(&policy, additions).map_err(|e| format!("{}: {e}", policy.display()))?;
    }
    Ok(())
}

fn run_installed_framework(package: &str, options: &[String], json: bool, enforce: bool) -> Result<(), String> {
    let root = alr_root();
    let _package_lock = package_lock(&root, package)?;
    let rec = load_record(&root, package)?;
    if enforce {
        check_permissions_enforced(&rec)?;
    }
    let sysroot = if let Some(i) = options.iter().position(|a| a == "--sysroot") {
        PathBuf::from(options.get(i + 1).ok_or("--sysroot requires a directory")?)
    } else if rec.abi.as_deref() == Some("arm64-v8a") {
        match default_sysroot().map(PathBuf::from).filter(|s| config::on("ALR_TRANSLATE") && translator_ready(s)) {
            Some(s) => s,
            None => arm64_sysroot().ok_or("this app is ARM64 only: run scripts/build-tachyon.sh for the translator, or set ALR_ANDROID_SYSROOT_ARM64")?,
        }
    } else {
        default_sysroot().map(PathBuf::from).or_else(arm64_sysroot)
            .ok_or("no Android sysroot found; pass --sysroot")?
    };
    let sysroot = fs::canonicalize(&sysroot).map_err(|e| format!("open {}: {e}", sysroot.display()))?;
    if !sysroot.join("system/bin/app_process64").is_file() {
        return Err(format!("missing Android app_process64 in {}", sysroot.display()));
    }
    allow_extractor_memory(&sysroot)?;
    let abi = if is_arm64_sysroot(&sysroot) { "arm64-v8a" } else { "x86_64" };
    if let Some(required) = rec.abi.as_deref() {
        if required == "arm64-v8a" && abi == "x86_64" && config::on("ALR_TRANSLATE") && translator_ready(&sysroot) {
            fs::copy(bootstrap_cache_dir().join("libtachyon.so"), sysroot.join("system/lib64/libtachyon.so"))
                .map_err(|e| format!("stage translator: {e}"))?;
            std::env::set_var("ALR_NATIVE_ABI", "arm64-v8a");
            std::env::set_var("ALR_APP_PROCESS_FLAGS", "-XX:NativeBridge=libtachyon.so -Xforce-nb-testing");
        } else if required != abi {
            return Err(format!("{package} requires {required}, selected sysroot is {abi}"));
        }
    }
    let apks = app_dir(&root, package).join("apks");
    let mut args = Vec::new();
    for name in &rec.apk_files {
        let path = apks.join(name);
        if !path.is_file() {
            return Err(format!("installed APK not found: {}", path.display()));
        }
        args.push(path.display().to_string());
    }
    let data = app_dir(&root, package).join("data");
    for name in ["internal", "external"] {
        fs::create_dir_all(data.join(name)).map_err(|e| format!("prepare app storage: {e}"))?;
    }
    std::env::set_var("ALR_REGISTRY_DATA", fs::canonicalize(data).map_err(|e| e.to_string())?);
    microg::attach_accounts(&root, &rec)?;
    let internet = rec.permissions.iter().any(|p| p == "android.permission.INTERNET");
    if options.iter().any(|v| v == "--host-network") && !internet {
        return Err(format!("{package} does not declare android.permission.INTERNET"));
    }
    args.extend_from_slice(options);
    if internet && config::on("ALR_NETWORK") { args.push("--host-network".into()); }
    if config::on("ALR_AUDIO") { args.push("--audio".into()); }
    if config::on("ALR_HOST_VULKAN") && !(bootstrap_arch_dir(&sysroot).join("alr-vk-host").is_file()
        && sysroot.join("vendor/lib64/hw/vulkan.alrhost.so").is_file()) {
        eprintln!("alr: the Vulkan bridge is not built, drawing without the GPU (scripts/bootstrap-framework.sh)");
        std::env::set_var("ALR_HOST_VULKAN", "0");
    }
    if translator_ready(&sysroot) { std::env::set_var("ALR_TRANSLATOR", "1"); }
    let logs = app_dir(&root, package).join("logs");
    fs::create_dir_all(&logs).map_err(|e| format!("create {}: {e}", logs.display()))?;
    std::env::set_var("ALR_REGISTRY_LOG", logs.join("latest.log"));
    let _pid = PidFile::create(&app_dir(&root, package), std::process::id())?;
    std::env::set_var("ALR_GRANTED", rec.granted_permissions.join(","));
    if let Some(i) = &rec.installer { std::env::set_var("ALR_INSTALLER_PACKAGE", i); }
    cmd_framework_activity(&sysroot, &args, json, Some(&rec))
}

/// Can ARM64 code run in this sysroot through Tachyon?
fn translator_ready(sysroot: &Path) -> bool {
    !is_arm64_sysroot(sysroot) && bootstrap_cache_dir().join("libtachyon.so").is_file()
}

/// Is Android set up, so that apps run for real?
fn framework_ready() -> bool {
    default_sysroot().map(PathBuf::from).is_some_and(|s| s.join("system/bin/app_process64").is_file()
        && s.join("data/classpath.env").is_file())
}

fn cmd_run(package: &str, json: bool, isolate: bool, engine: &str, run_window: bool, window_seconds: f32, enforce_perms: bool) -> Result<(), String> {
    let is_worker = std::env::var("ALR_SANDBOX_WORKER").is_ok();
    let root = alr_root();
    let rec = load_record(&root, package)?;
    if enforce_perms {
        check_permissions_enforced(&rec)?;
    }
    let dir = app_dir(&root, package);

    // Engine ART: always executed through the sandboxed sysroot runner (namespaces, per-app
    // UID, seccomp, rlimits, cgroup, per-app library dir). `--isolate` is therefore satisfied
    // for ART runs; there is no separate unsandboxed ART path.
    if engine == "art" && !is_worker {
        let logs_dir = dir.join("logs");
        let ops = run_engine_art(package, &rec, &dir, &logs_dir, json)?;
        if run_window {
            open_app_window(&rec, window_seconds, json, ops)?;
        }
        return Ok(());
    }
    if engine != "interpreter" && engine != "art" {
        return Err(format!("unknown engine {engine} (supported: interpreter, art, framework)"));
    }
    if isolate && !is_worker {
        if run_window {
            return Err("--window cannot be combined with --isolate for the interpreter engine (use --engine art or run without --window)".into());
        }
        return spawn_isolated_worker(package, json, engine);
    }
    // interpreter engine: non-worker (or isolated worker) execution. ART workers are
    // unreachable because the art branch above handles them.
    let activity = rec
        .activity
        .clone()
        .ok_or_else(|| format!("{} has no launchable activity (declares no activity with MAIN/LAUNCHER intent filter)", package))?;
    let _pid_guard = PidFile::create(&dir, std::process::id())?;

    // Collect DEX files from base + splits
    let mut dex_files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut native_libs: Vec<(String, Vec<u8>)> = Vec::new();
    for name in &rec.apk_files {
        let p = dir.join("apks").join(name);
        let zip = alr_apk::zip::Zip::open(&p)?;
        for e in &zip.entries {
            if e.name.ends_with(".dex") && !e.name.contains('/') {
                dex_files.push((e.name.clone(), zip.read(&e.name)?));
            }
            if let Some(abi) = &rec.abi {
                if let Some(rest) = e.name.strip_prefix(&format!("lib/{abi}/")) {
                    if !rest.contains('/') && rest.ends_with(".so") {
                        if let Some(existing) = native_libs.iter().position(|(n, _)| n == rest) {
                            let _ = existing;
                        } else {
                            native_libs.push((rest.to_string(), zip.read(&e.name)?));
                        }
                    }
                }
            }
        }
    }

    let cache_dir = dir.join("cache").join("native");
    let logs_dir = dir.join("logs");
    fs::create_dir_all(&logs_dir).map_err(|e| e.to_string())?;
    let log_path = logs_dir.join("latest.log");
    let file = fs::File::create(&log_path).map_err(|e| format!("log file: {e}"))?;

    let pid = std::process::id();
    let mut host = PrintHost { file, pid, lines: 0, quiet_stdout: json };
    if std::env::var("ALR_SANDBOX_WORKER").is_ok() {
        if let Err(e) = unsafe { sys::mount_new_proc() } {
            host.log('W', "Sandbox", &format!("mount /proc failed: {e}"));
        }
        if let Err(e) = unsafe { sys::mask_tmp_and_home(&dir) } {
            host.log('W', "Sandbox", &format!("path masking failed: {e}"));
        }
        let ev = sys::sandbox_evidence();
        let get = |k: &str| {
            ev.iter()
                .find(|(ek, _)| ek == k)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        };
        host.log(
            'I',
            "Sandbox",
            &format!(
                "isolated run: uid_inside={} pid_inside={} hostname={} home_masked={} net_interfaces={} seccomp_pending=true cgroup={}",
                get("uid_inside"),
                get("pid_inside"),
                get("hostname"),
                get("home_masked"),
                get("net_interfaces"),
                get("cgroup"),
            ),
        );
        let host_ns_raw = std::env::var("ALR_HOST_NS").unwrap_or_default();
        let mut host_ns: Vec<(String, String)> = host_ns_raw
            .split(';')
            .filter_map(|kv| kv.split_once('='))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        host_ns.sort();
        let hget = |k: &str| {
            host_ns
                .iter()
                .find(|(hk, _)| hk == k)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        };
        host.log(
            'I',
            "Sandbox",
            &format!(
                "namespaces (host -> sandbox): user {} -> {}, mnt {} -> {}, net {} -> {}, uts {} -> {}, ipc {} -> {}",
                hget("ns_user"),
                get("ns_user"),
                hget("ns_mnt"),
                get("ns_mnt"),
                hget("ns_net"),
                get("ns_net"),
                hget("ns_uts"),
                get("ns_uts"),
                hget("ns_ipc"),
                get("ns_ipc"),
            ),
        );
        let limits = sys::apply_limits_and_seccomp();
        host.log(
            'I',
            "Sandbox",
            &format!(
                "hardening: {} [blocked: mount, unshare, setns, ptrace, chroot, bpf, keyctl, module load, ...]",
                limits.summary()
            ),
        );
        if let Ok(lim) = std::env::var("ALR_CGROUP_LIMITS") {
            host.log('I', "Sandbox", &format!("cgroup v2: {} ({})", get("cgroup"), lim));
        } else {
            host.log('I', "Sandbox", "cgroup v2: no delegated writable subtree (limits skipped)");
        }
        let mut map = std::collections::BTreeMap::new();
        for (k, v) in &host_ns {
            map.insert(format!("host_{k}"), v.clone());
        }
        for (k, v) in &ev {
            map.insert(k.clone(), v.clone());
        }
        if let Ok(u) = std::env::var("ALR_APP_UID") {
            map.insert("uid_expected".into(), u);
        }
        map.insert("pid_inside".into(), get("pid_inside"));
        map.insert("cgroup".into(), get("cgroup"));
        if let Ok(lim) = std::env::var("ALR_CGROUP_LIMITS") {
            map.insert("cgroup_limits".into(), lim);
        }
        map.insert("seccomp_filter".into(), limits.seccomp_filter.to_string());
        map.insert("seccomp_denied_syscalls".into(), limits.denied_syscalls.to_string());
        map.insert("rlimit_nofile".into(), limits.rlimit_nofile.to_string());
        map.insert("rlimit_nproc".into(), limits.rlimit_nproc.to_string());
        map.insert("blocked_syscalls".into(), sys::blocked_syscall_names().join(","));
        if let Some(e) = &limits.error {
            map.insert("hardening_error".into(), e.clone());
        }
        let iso_path = logs_dir.join("isolation.json");
        let _ = fs::write(
            &iso_path,
            serde_json::to_vec_pretty(&map).map_err(|e| e.to_string())?,
        );
        let _ = host.lines;
    }
    host.log(
        'I',
        "alr",
        &format!(
            "starting {} v{} ({}) | profile={} route={} | {}",
            rec.package,
            rec.version_name.clone().unwrap_or_default(),
            rec.label,
            rec.abi.clone().unwrap_or_else(|| "dex-only".into()),
            rec.route.clone().unwrap_or_else(|| "dex".into()),
            PHASE
        ),
    );
    let input = alr_runtime::RunInput {
        package: rec.package.clone(),
        activity: activity.clone(),
        dex_files,
        native_libs,
        cache_dir,
    };
    let report = alr_runtime::run(input, &mut host)?;
    host.log(
        'I',
        "alr",
        &format!(
            "session finished: {} dex method(s) executed, {} DEX step(s), {} log line(s)",
            report.classes_executed.len(),
            report.steps,
            host.lines
        ),
    );
    if let Some(n) = report.native.first() {
        host.log(
            'I',
            "alr",
            &format!(
                "native library {} loaded, JNI_OnLoad={:?}",
                n.name, n.jni_on_load_version
            ),
        );
    }
    let report_path = logs_dir.join("last-run.json");
    fs::write(
        &report_path,
        serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    if run_window && !is_worker {
        open_app_window(&rec, window_seconds, json, Vec::new())?;
    }
    if json {
        return print_json(&report);
    }
    if !report.unresolved.is_empty() {
        println!("unresolved (stubbed) calls: {}", report.unresolved.join(", "));
    }
    println!("log saved to {}", log_path.display());
    Ok(())
}

fn cmd_logs(package: &str, lines: usize) -> Result<(), String> {
    let root = alr_root();
    let _ = load_record(&root, package)?;
    let path = app_dir(&root, package).join("logs").join("latest.log");
    let text = fs::read_to_string(&path).map_err(|_| format!("no logs for {package} yet (run it first)"))?;
    let all: Vec<&str> = text.lines().collect();
    let start = all.len().saturating_sub(lines);
    for l in &all[start..] {
        println!("{l}");
    }
    Ok(())
}


// ---------------------------------------------------------------------------
// `alr run --engine art`: Activity lifecycle on the real Android 16 ART
// ---------------------------------------------------------------------------

fn run_engine_art(package: &str, rec: &AppRecord, dir: &Path, logs_dir: &Path, json: bool) -> Result<Vec<window::DrawOp>, String> {
    // Cross-ISA (DBT): an arm64-v8a package on an x86-64 host runs ARM64 ART under qemu.
    let cross_isa = rec.abi.as_deref() == Some("arm64-v8a") && host_arch() == "x86_64";
    let sysroot = if cross_isa {
        arm64_sysroot()
            .map(|p| p.display().to_string())
            .ok_or("engine art (arm64-v8a on x86_64) needs the ARM64 sysroot: run scripts/fetch-android16-sysroot.sh ~/.cache/alr/android16-arm64 arm64-v8a and scripts/fetch-qemu-aarch64.sh")?
    } else {
        default_sysroot().ok_or(
            "engine art needs the extracted Android 16 sysroot; run scripts/fetch-android16-sysroot.sh or set ALR_ANDROID_SYSROOT (no silent fallback to the interpreter)",
        )?
    };
    let sysroot_path = PathBuf::from(&sysroot);
    if cross_isa && qemu_for_sysroot(&sysroot_path).is_none() {
        return Err("engine art (arm64-v8a on x86_64) needs qemu-aarch64-static: run scripts/fetch-qemu-aarch64.sh".into());
    }
    ensure_linker_config(&sysroot_path)?;
    let activity = rec
        .activity
        .clone()
        .ok_or_else(|| format!("{} has no launchable activity", package))?;

    // Collect DEX files and native libraries from the installed APKs.
    let mut dex_files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut native_libs: Vec<(String, Vec<u8>)> = Vec::new();
    for name in &rec.apk_files {
        let p = dir.join("apks").join(name);
        let zip = alr_apk::zip::Zip::open(&p)?;
        for e in &zip.entries {
            if e.name.ends_with(".dex") && !e.name.contains('/') {
                dex_files.push((e.name.clone(), zip.read(&e.name)?));
            }
            if let Some(abi) = &rec.abi {
                if let Some(rest) = e.name.strip_prefix(&format!("lib/{abi}/")) {
                    if !rest.contains('/') && rest.ends_with(".so") && !native_libs.iter().any(|(n, _)| n == rest) {
                        native_libs.push((rest.to_string(), zip.read(&e.name)?));
                    }
                }
            }
        }
    }
    if dex_files.is_empty() {
        return Err("engine art: package has no DEX code".into());
    }

    // Stage DEX + launcher inside the sysroot (/data is not masked for sysroot runs).
    let run_dir = sysroot_path.join("data/alr-run").join(package);
    let _ = fs::remove_dir_all(&run_dir);
    fs::create_dir_all(&run_dir).map_err(|e| format!("create {}: {e}", run_dir.display()))?;
    let mut cp_parts: Vec<String> = Vec::new();
    let launcher = alr_runtime::build_activity_launcher(&activity);
    let launcher_path = run_dir.join("launcher.dex");
    fs::write(&launcher_path, &launcher).map_err(|e| e.to_string())?;
    cp_parts.push(format!("/data/alr-run/{package}/launcher.dex"));
    for (i, (name, bytes)) in dex_files.iter().enumerate() {
        let i = i;
        let file = run_dir.join(format!("app-{i}.dex"));
        fs::write(&file, bytes).map_err(|e| format!("write {name}: {e}"))?;
        cp_parts.push(format!("/data/alr-run/{package}/app-{i}.dex"));
    }

    // Native libraries are staged per-app by run_dalvik into /data/alr-run/<pkg>/lib and
    // exposed through a per-run linker search path (never the shared system/lib64).

    fs::create_dir_all(logs_dir).map_err(|e| e.to_string())?;
    let log_path = logs_dir.join("latest.log");
    let mut host = PrintHost {
        file: fs::File::create(&log_path).map_err(|e| format!("log file: {e}"))?,
        pid: std::process::id(),
        lines: 0,
        quiet_stdout: json,
    };
    host.log(
        'I',
        "alr",
        &format!(
            "starting {} v{} ({}) | engine=art (Android 16 ART dalvikvm64 + Bionic linker) | profile={} route={}",
            rec.package,
            rec.version_name.clone().unwrap_or_default(),
            rec.label,
            rec.abi.clone().unwrap_or_else(|| "dex-only".into()),
            rec.route.clone().unwrap_or_else(|| "dex".into()),
        ),
    );
    let cmd = vec![
        "/apex/com.android.art/bin/dalvikvm64".to_string(),
        "-cp".to_string(),
        cp_parts.join(":"),
        "AlrLauncher".to_string(),
    ];
    let pid_path = dir.join("run.pid");
    let token = bridge_token();
    let bridge_env = [("ALR_BRIDGE_TOKEN", token.as_str())];
    let (stdout, stderr, isolation) = run_dalvik(
        &sysroot_path,
        package,
        &cmd,
        &native_libs,
        &bridge_env,
        Some(&pid_path),
    )?;
    let iso_get = |k: &str| isolation.get(k).map(|v| v.to_string()).unwrap_or_default();
    host.log(
        'I',
        "Sandbox",
        &format!(
            "art isolation: sandboxed={} uid={} pid={} hostname={} net={} seccomp={} ({}) rlimit_nofile={} cgroup={}",
            iso_get("sandboxed"),
            iso_get("uid_inside"),
            iso_get("pid_inside"),
            iso_get("hostname").trim_matches('"'),
            iso_get("net_interfaces").trim_matches('"'),
            iso_get("seccomp_filter"),
            iso_get("seccomp_denied_syscalls"),
            iso_get("rlimit_nofile"),
            iso_get("cgroup").trim_matches('"'),
        ),
    );
    let mut output_lines: Vec<String> = Vec::new();
    for line in stdout.lines() {
        let l = line.trim_end();
        if l.is_empty() {
            continue;
        }
        if !l.starts_with("ALRCANVAS ") && !l.starts_with("ALRNOTIFY ") && !l.starts_with("ALRCLIP ") {
            host.log('I', "ART", l);
        }
        output_lines.push(l.to_string());
    }
    let (draw_ops, mut rejected_bridge) = parse_canvas_ops(&output_lines, &token);
    // Desktop notification + clipboard bridges (alr.Notify / alr.Clip stubs, token-checked).
    let mut notices: Vec<(String, String)> = Vec::new();
    let mut clipboard: Option<String> = None;
    for l in &output_lines {
        if let Some(rest) = l.strip_prefix("ALRNOTIFY ") {
            match rest.split_once(' ') {
                Some((tok, payload)) if tok == token => {
                    if let Some((t, b)) = payload.split_once('|') {
                        notices.push((t.to_string(), b.to_string()));
                    } else {
                        rejected_bridge += 1;
                    }
                }
                _ => rejected_bridge += 1,
            }
        } else if let Some(rest) = l.strip_prefix("ALRCLIP ") {
            match rest.split_once(' ') {
                Some((tok, text)) if tok == token => clipboard = Some(text.to_string()),
                _ => rejected_bridge += 1,
            }
        }
    }
    // Notification permission gate (POST_NOTIFICATIONS when declared by the package).
    let declares_post_notifications = rec
        .permissions
        .iter()
        .any(|p| p.rsplit('.').next() == Some("POST_NOTIFICATIONS"));
    let has_post_notifications = rec
        .granted_permissions
        .iter()
        .any(|p| p.rsplit('.').next() == Some("POST_NOTIFICATIONS"));
    let notify_permitted = !declares_post_notifications || has_post_notifications;
    let mut delivered_notices = Vec::new();
    for (title, body) in &notices {
        let ok = if !notify_permitted {
            false
        } else if tool_exists("notify-send") {
            std::process::Command::new("notify-send")
                .args(["--app-name=ALR", "--expire-time=3000", title, body])
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        } else {
            false
        };
        let reason = if !notify_permitted {
            Some("POST_NOTIFICATIONS not granted")
        } else if !tool_exists("notify-send") {
            Some("notify-send not found")
        } else if !ok {
            Some("notify-send failed")
        } else {
            None
        };
        host.log('I', "Bridge", &format!("notification \"{title}\": {body} (delivered={ok}{})", reason.map(|r| format!(", reason={r}")).unwrap_or_default()));
        delivered_notices.push(serde_json::json!({"title": title, "body": body, "delivered": ok, "reason": reason}));
    }
    if rejected_bridge > 0 {
        host.log('W', "Bridge", &format!("rejected {rejected_bridge} forged/malformed bridge line(s) (token mismatch)"));
    }
    let mut clipboard_delivered = false;
    if let Some(text) = &clipboard {
        if tool_exists("wl-copy") {
            use std::process::Stdio;
            if let Ok(mut child) = std::process::Command::new("wl-copy")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    use std::io::Write;
                    let _ = stdin.write_all(text.as_bytes());
                }
                clipboard_delivered = child.wait().map(|s| s.success()).unwrap_or(false);
            }
        }
        host.log('I', "Bridge", &format!("clipboard copy: {} bytes (delivered={clipboard_delivered})", text.len()));
    }
    let stderr_lines: Vec<String> = stderr
        .lines()
        .map(|l| l.trim_end().to_string())
        .filter(|l| !l.is_empty() && !l.contains("linker: readlink") && !l.starts_with("WARNING: linker"))
        .collect();
    host.log(
        'I',
        "alr",
        &format!(
            "session finished: engine=art, {} output line(s), {} DEX file(s), {} native lib(s)",
            output_lines.len(),
            dex_files.len(),
            native_libs.len()
        ),
    );
    let report = serde_json::json!({
        "engine": "art",
        "dbt": if cross_isa { serde_json::Value::String("qemu-aarch64".into()) } else { serde_json::Value::Null },
        "runtime": "/apex/com.android.art/bin/dalvikvm64",
        "sysroot": sysroot,
        "package": rec.package,
        "activity": activity,
        "classpath": cp_parts,
        "native_libs": native_libs.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>(),
        "output": output_lines,
        "stderr": stderr_lines,
        "canvas_ops": draw_ops.len(),
        "notifications": delivered_notices,
        "clipboard": clipboard.as_ref().map(|t| serde_json::json!({"text": t, "delivered": clipboard_delivered})),
        "isolation": isolation,
        "bridge": {"token_checked": true, "rejected_lines": rejected_bridge},
        "status": "ok",
    });
    fs::write(
        logs_dir.join("last-run.json"),
        serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    if json {
        print_json(&report)?;
    }
    Ok(draw_ops)
}

// ---------------------------------------------------------------------------
// Sandboxed execution and Binder probe
// ---------------------------------------------------------------------------

fn spawn_isolated_worker(package: &str, json: bool, engine: &str) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let app_uid = sys::app_uid_for(package);

    // Best-effort cgroup v2 caps (memory 1 GiB, pids 512) when the user has a delegated
    // cgroup subtree.
    let cgroup = sys::cgroup_prepare(package, 1024);

    // The worker must be PID 1 of its own PID namespace. unshare(CLONE_NEWPID) only
    // affects the *next* forked child, so the unshared process is a small `/bin/sh`
    // wrapper whose first child (forked because `exit` follows) is the worker.
    let mut cmd = std::process::Command::new("/bin/sh");
    cmd.arg("-c")
        .arg("\"$@\"; exit $?")
        .arg("alr-sandbox")
        .arg(&exe)
        .arg("__worker")
        .arg(package);
    if json {
        cmd.arg("--json");
    }
    if engine != "interpreter" {
        cmd.arg("--engine").arg(engine);
    }
    cmd.env("ALR_SANDBOX_WORKER", "1");
    cmd.env("ALR_APP_UID", app_uid.to_string());
    if let Some(cg) = &cgroup {
        cmd.env("ALR_CGROUP", cg.path.display().to_string());
        cmd.env(
            "ALR_CGROUP_LIMITS",
            format!("memory.max={},pids.max={}", cg.memory_max, cg.pids_max),
        );
    }
    let host_ns: Vec<String> = sys::host_ns_inodes()
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    cmd.env("ALR_HOST_NS", host_ns.join(";"));
    unsafe {
        cmd.pre_exec(move || {
            sys::sandbox_setup_uid(app_uid)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))
        });
    }
    let mut child = cmd.spawn().map_err(|e| format!("spawn sandboxed worker: {e}"))?;
    if let Some(cg) = &cgroup {
        sys::cgroup_add_pid(cg, child.id());
    }
    let status = child.wait().map_err(|e| format!("wait sandboxed worker: {e}"))?;
    if let Some(cg) = &cgroup {
        sys::cgroup_cleanup(cg);
    }
    if !status.success() {
        return Err(format!("sandboxed run failed ({status})"));
    }
    Ok(())
}

fn cmd_compat_run(out: Option<&str>, json: bool) -> Result<(), String> {
    let root = alr_root();
    let recs = installed_packages(&root);
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut entries = Vec::new();
    for rec in &recs {
        let mut engines = serde_json::Map::new();
        for engine in ["interpreter", "art"] {
            let outcmd = std::process::Command::new(&exe)
                .args(["run", &rec.package, "--engine", engine, "--json"])
                .output()
                .map_err(|e| format!("spawn compat run: {e}"))?;
            let exit_ok = outcmd.status.success();
            let stderr_s = String::from_utf8_lossy(&outcmd.stderr).trim().to_string();
            let permission_denied = stderr_s.contains("permission denied");
            let parsed: Option<serde_json::Value> = serde_json::from_slice(&outcmd.stdout).ok();
            let mut unresolved_n: u64 = 0;
            let mut displayed = false;
            let status: &str;
            let mut detail = serde_json::Value::Null;
            if !exit_ok {
                status = if permission_denied { "blocked" } else { "failed" };
                let line = stderr_s.lines().last().unwrap_or("").chars().take(200).collect::<String>();
                detail = serde_json::Value::String(if line.is_empty() { "non-zero exit".into() } else { line });
            } else if let Some(v) = &parsed {
                if engine == "interpreter" {
                    unresolved_n = v["unresolved"].as_array().map(|a| a.len() as u64).unwrap_or(0);
                    if unresolved_n == 0 {
                        status = "working";
                    } else {
                        status = "partial";
                        detail = serde_json::Value::String(format!("{unresolved_n} unresolved stub call(s)"));
                    }
                } else {
                    displayed = v["output"]
                        .as_array()
                        .map(|a| a.iter().any(|s| s.as_str().unwrap_or("").contains("alr: displayed ")))
                        .unwrap_or(false);
                    if displayed && v["status"].as_str() == Some("ok") {
                        status = "working";
                    } else {
                        status = "partial";
                        detail = serde_json::Value::String("activity not reported displayed".into());
                    }
                }
            } else {
                status = "partial";
                detail = serde_json::Value::String("run report not parseable".into());
            }
            engines.insert(
                engine.to_string(),
                serde_json::json!({
                    "status": status,
                    "detail": detail,
                    "evidence": {
                        "exit_ok": exit_ok,
                        "report_parsed": parsed.is_some(),
                        "unresolved": unresolved_n,
                        "displayed": displayed,
                        "permission_denied": permission_denied,
                    }
                }),
            );
        }
        entries.push(serde_json::json!({
            "package": rec.package,
            "label": rec.label,
            "version_code": rec.version_code,
            "abi": rec.abi,
            "route": rec.route,
            "engines": engines,
        }));
    }
    let report = serde_json::json!({
        "schema": "alr-compat-v0",
        "generated_unix": now_secs(),
        "host_arch": host_arch(),
        "aosp_baseline": AOSP_BASELINE,
        "entries": entries,
    });
    if let Some(p) = out {
        let path = PathBuf::from(p);
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(&path, serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?)
            .map_err(|e| format!("write {}: {e}", path.display()))?;
        eprintln!("compatibility matrix written to {}", path.display());
    }
    if json {
        return print_json(&report);
    }
    println!("{:<26} {:<10} {:<18} {:<12} {:<12}", "package", "abi", "route", "interpreter", "art");
    for e in report["entries"].as_array().unwrap() {
        println!(
            "{:<26} {:<10} {:<18} {:<12} {:<12}",
            e["package"].as_str().unwrap_or(""),
            e["abi"].as_str().unwrap_or("dex-only"),
            e["route"].as_str().unwrap_or("dex"),
            e["engines"]["interpreter"]["status"].as_str().unwrap_or("?"),
            e["engines"]["art"]["status"].as_str().unwrap_or("?"),
        );
    }
    Ok(())
}

fn cmd_gpu_probe(json: bool) -> Result<(), String> {
    let rep = gpu::gpu_probe();
    if json {
        return print_json(&rep);
    }
    println!("GPU probe (host EGL + GLES2 via dlopen, surfaceless pbuffer):");
    println!("  EGL: {:?} / {:?}", rep.egl_vendor, rep.egl_version);
    println!("  GL vendor   : {:?}", rep.gl_vendor);
    println!("  GL renderer : {:?}", rep.gl_renderer);
    println!("  GL version  : {:?} (GLSL {:?})", rep.gl_version, rep.glsl_version);
    println!(
        "  clear/read  : pixel={:?} expected~{:?} ok={} gl_error={}",
        rep.clear_pixel, rep.clear_expected, rep.clear_ok, rep.gl_error
    );
    if let Some(e) = &rep.error {
        println!("  error: {e}");
    }
    if !rep.ok {
        return Err("GPU probe failed".into());
    }
    Ok(())
}

fn cmd_audio_probe(json: bool) -> Result<(), String> {
    let rep = gpu::audio_probe();
    if json {
        return print_json(&rep);
    }
    println!("Audio probe (host PipeWire):");
    println!("  socket      : {:?} (running={})", rep.pipewire_socket, rep.pipewire_running);
    println!("  tools       : pw-cli={} pw-cat={} wpctl={}", rep.pw_cli, rep.pw_cat, rep.wpctl);
    if let Some(i) = &rep.server_info {
        println!("  server info : {i}");
    }
    if let Some(u) = &rep.default_sink {
        println!("  default sink: {u}");
    }
    if let Some(e) = &rep.error {
        println!("  error: {e}");
    }
    if !rep.ok {
        return Err("audio probe failed (PipeWire not reachable)".into());
    }
    Ok(())
}

fn cmd_bench(args: &[String], json: bool) -> Result<(), String> {
    let mut opts = bench::BenchOpts { iterations: 7, dex: None, apk: None, sysroot: None };
    let mut out: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--iterations" => {
                i += 1;
                if let Some(v) = args.get(i).and_then(|s| s.parse().ok()) {
                    opts.iterations = v;
                }
            }
            "--dex" => {
                i += 1;
                opts.dex = args.get(i).cloned();
            }
            "--apk" => {
                i += 1;
                opts.apk = args.get(i).cloned();
            }
            "--sysroot" => {
                i += 1;
                opts.sysroot = args.get(i).cloned();
            }
            "--out" => {
                i += 1;
                out = args.get(i).cloned();
            }
            other => return Err(format!("bench: unknown option {other}")),
        }
        i += 1;
    }
    let report = bench::run(&opts)?;
    if let Some(path) = &out {
        let p = PathBuf::from(path);
        if let Some(parent) = p.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(&p, serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?)
            .map_err(|e| format!("write {}: {e}", p.display()))?;
        eprintln!("benchmark written to {}", p.display());
    }
    if json {
        print_json(&report)?;
    } else {
        print!("{}", bench::render_human(&report));
    }
    Ok(())
}

fn cmd_window(args: &[String], json: bool) -> Result<(), String> {
    let mut opts = window::WindowOptions {
        title: "ALR — Android on Linux".into(),
        width: 480,
        height: 280,
        seconds: 2.0,
        draw_ops: Vec::new(),
    };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--title" => {
                i += 1;
                if let Some(t) = args.get(i) {
                    opts.title = t.clone();
                }
            }
            "--width" => {
                i += 1;
                if let Some(v) = args.get(i).and_then(|s| s.parse().ok()) {
                    opts.width = v;
                }
            }
            "--height" => {
                i += 1;
                if let Some(v) = args.get(i).and_then(|s| s.parse().ok()) {
                    opts.height = v;
                }
            }
            "--seconds" => {
                i += 1;
                if let Some(v) = args.get(i).and_then(|s| s.parse().ok()) {
                    opts.seconds = v;
                }
            }
            other => return Err(format!("window: unknown option {other}")),
        }
        i += 1;
    }
    let rep = window::show_window(&opts)?;
    if json {
        return print_json(&rep);
    }
    println!("wayland window: {} ({}x{} stride {}) on {}", rep.title, rep.width, rep.height, rep.stride, rep.display);
    println!("  xdg-shell toplevel configured={} frames_committed={} in {} ms", rep.configured, rep.frames_committed, rep.duration_ms);
    println!("  mode: {}", rep.mode);
    if !rep.ok {
        return Err("window was not configured/presented".into());
    }
    Ok(())
}

fn cmd_binder_test(json: bool) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("__binder-root");
    unsafe {
        cmd.pre_exec(|| {
            sys::probe_mount_ns_setup()
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))
        });
    }
    let out = cmd.output().map_err(|e| format!("spawn binder test: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "binder test failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let rep: binder_ipc::BinderTestReport = serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("binder test output: {e}: {}", String::from_utf8_lossy(&out.stdout)))?;
    if json {
        return print_json(&rep);
    }
    println!("binder IPC self-test (two processes on a binderfs device in a user namespace):");
    println!("  binders device       : {} (mounted={})", rep.device, rep.binderfs_mounted);
    println!("  context manager      : {}", rep.server.context_manager);
    println!(
        "  client->server txn   : handle={:?} reply_received={} code={:?}",
        rep.server.client_handle, rep.client.reply_received, rep.client.reply_code
    );
    println!(
        "  fd passing           : client fd -> server = {:?}; server fd -> client = {:?}",
        rep.server.client_fd_content, rep.client.reply_fd_content
    );
    println!(
        "  death notification   : received={} cookie={:?}",
        rep.server.death_received, rep.server.death_cookie
    );
    if let Some(e) = rep.server.error.as_ref().or(rep.error.as_ref()) {
        println!("  error: {e}");
    }
    if rep.ok {
        println!("=> Binder IPC domain verified: real transaction, FD passing and death notification.");
    } else {
        return Err("binder IPC self-test did not pass all checks".into());
    }
    Ok(())
}

fn cmd_binder_probe(json: bool) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("__binder-probe");
    unsafe {
        cmd.pre_exec(|| {
            sys::probe_mount_ns_setup()
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))
        });
    }
    let out = cmd.output().map_err(|e| format!("spawn binder probe: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "binder probe failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let probe: sys::BinderProbe = serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("binder probe output: {e}: {}", String::from_utf8_lossy(&out.stdout)))?;
    if json {
        return print_json(&probe);
    }
    println!("binder probe (inside an unprivileged user+mount namespace):");
    println!("  kernel binderfs registered : {}", probe.kernel_binderfs);
    println!("  binderfs mounted           : {}", probe.binderfs_mounted);
    println!("  device added (BINDER_CTL_ADD): {} ({})", probe.device_added, probe.device_path);
    println!(
        "  BINDER_VERSION ioctl       : {}",
        probe
            .ioctl_protocol_version
            .map(|v| format!("protocol version {v}"))
            .unwrap_or_else(|| "failed".into())
    );
    println!("  BINDER_WRITE_READ BC_ENTER_LOOPER: {}", probe.write_read_enter_looper_ok);
    if let Some(e) = &probe.error {
        println!("  error: {e}");
    }
    if probe.binderfs_mounted && probe.ioctl_protocol_version.is_some() && probe.write_read_enter_looper_ok {
        println!("=> Linux kernel Binder device is operational on this host.");
    }
    Ok(())
}

fn run_binder_probe_child() -> Result<(), String> {
    let probe = sys::binder_probe();
    println!("{}", serde_json::to_string(&probe).map_err(|e| e.to_string())?);
    Ok(())
}

// ---------------------------------------------------------------------------
// Bionic / ART spike (real Android 16 userspace on the Linux host)
// ---------------------------------------------------------------------------

pub(crate) fn default_sysroot() -> Option<String> {
    if let Ok(s) = std::env::var("ALR_ANDROID_SYSROOT") {
        if !s.is_empty() {
            return Some(s);
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    let p = PathBuf::from(home).join(".cache/alr/android16/sysroot");
    if p.join("system/bin").is_dir() {
        return Some(p.display().to_string());
    }
    None
}

fn sysroot_default(args: &[String]) -> (Option<String>, Vec<String>) {
    let mut sysroot: Option<String> = default_sysroot();
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--sysroot" {
            i += 1;
            sysroot = args.get(i).cloned();
        } else {
            rest.push(args[i].clone());
        }
        i += 1;
    }
    (sysroot, rest)
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn lib_search_path(sysroot: &Path) -> String {
    let mut dirs: Vec<String> = vec![
        "/system/lib64".into(),
        "/system/lib64/hw".into(),
        "/system_ext/lib64".into(),
        "/product/lib64".into(),
        "/vendor/lib64".into(),
        "/vendor/lib64/hw".into(),
        "/vendor/lib64/egl".into(),
        "/odm/lib64".into(),
        "/odm/lib64/hw".into(),
    ];
    if let Ok(rd) = fs::read_dir(sysroot.join("apex")) {
        let mut names: Vec<String> = rd
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().to_str().map(|s| s.to_string()))
            .collect();
        names.sort();
        for a in names {
            let l = format!("/apex/{a}/lib64");
            if sysroot.join(l.trim_start_matches('/')).is_dir() {
                dirs.push(l);
            }
            let b = format!("/apex/{a}/lib64/bionic");
            if sysroot.join(b.trim_start_matches('/')).is_dir() {
                dirs.push(b);
            }
        }
    }
    dirs.join(":")
}

/// Write a linker configuration for the extracted Android sysroot if it is missing.
/// Bionic's libnativeloader requires per-APEX exported namespaces during ART startup;
/// this reproduces the relevant subset of what linkerconfig generates on-device.
fn render_linker_config(sysroot: &Path, extra_search: Option<&str>) -> String {
    let mut apexes: Vec<String> = Vec::new();
    if let Ok(rd) = fs::read_dir(sysroot.join("apex")) {
        for e in rd.flatten() {
            if e.path().is_dir() {
                if let Some(n) = e.file_name().to_str() {
                    apexes.push(n.to_string());
                }
            }
        }
    }
    apexes.sort();
    let libdirs: Vec<String> = lib_search_path(sysroot).split(':').map(|s| s.to_string()).collect();
    let permitted = ["/system", "/system_ext", "/product", "/vendor", "/apex", "/data"];
    let names: Vec<String> = apexes.iter().map(|a| a.replace('.', "_")).collect();
    let mut out = String::new();
    out.push_str("dir.default = /apex\ndir.system = /system\ndir.system_ext = /system_ext\ndir.product = /product\ndir.vendor = /vendor\ndir.legacy = /system\ndir.legacy = /system_ext\ndir.legacy = /product\ndir.legacy = /vendor\ndir.legacy = /data\n\n");
    for sec in ["default", "system", "system_ext", "product", "vendor", "legacy"] {
        out.push_str(&format!("[{sec}]\n"));
        out.push_str(&format!("additional.namespaces = {}\n", names.join(",")));
        out.push_str("namespace.default.isolated = false\nnamespace.default.visible = true\n");
        for (i, d) in libdirs.iter().enumerate() {
            out.push_str(&format!(
                "namespace.default.search.paths {} {d}\n",
                if i == 0 { "=" } else { "+=" }
            ));
        }
        if let Some(extra) = extra_search {
            out.push_str(&format!("namespace.default.search.paths += {extra}\n"));
        }
        for (i, d) in permitted.iter().enumerate() {
            out.push_str(&format!(
                "namespace.default.permitted.paths {} {d}\n",
                if i == 0 { "=" } else { "+=" }
            ));
        }
        for (a, n) in apexes.iter().zip(names.iter()) {
            out.push_str(&format!("namespace.{n}.isolated = true\nnamespace.{n}.visible = true\n"));
            out.push_str(&format!("namespace.{n}.search.paths = /apex/{a}/${{LIB}}\n"));
            out.push_str(&format!("namespace.{n}.permitted.paths = /apex/{a}/${{LIB}}\n"));
            out.push_str(&format!("namespace.{n}.permitted.paths += /apex/{a}\n"));
            out.push_str(&format!("namespace.{n}.permitted.paths += /system/${{LIB}}\n"));
            out.push_str(&format!("namespace.{n}.permitted.paths += /system/framework\n"));
            out.push_str(&format!("namespace.{n}.permitted.paths += /data\n"));
        }
        out.push_str(&format!("namespace.default.links = {}\n", names.join(",")));
        for n in &names {
            out.push_str(&format!("namespace.default.link.{n}.allow_all_shared_libs = true\n"));
        }
        for n in &names {
            out.push_str(&format!("namespace.{n}.links = default\n"));
            out.push_str(&format!("namespace.{n}.link.default.allow_all_shared_libs = true\n"));
        }
        out.push('\n');
    }
    out
}

fn write_linker_config(sysroot: &Path, extra_search: Option<&str>) -> Result<(), String> {
    let dir = sysroot.join("linkerconfig");
    fs::create_dir_all(&dir).map_err(|e| format!("linkerconfig: {e}"))?;
    let cfg = dir.join("ld.config.txt");
    let tmp = dir.join("ld.config.txt.tmp");
    fs::write(&tmp, render_linker_config(sysroot, extra_search))
        .map_err(|e| format!("write ld.config: {e}"))?;
    fs::rename(&tmp, &cfg).map_err(|e| format!("install ld.config: {e}"))?;
    Ok(())
}

fn ensure_linker_config(sysroot: &Path) -> Result<(), String> {
    let cfg = sysroot.join("linkerconfig/ld.config.txt");
    if cfg.exists() {
        return Ok(());
    }
    write_linker_config(sysroot, None)
}

/// Run a Bionic ELF binary (or ART) from the extracted Android sysroot inside a
/// user-namespace chroot. Bionic's linker, libc and the ART runtime execute natively on
/// the host Linux kernel; no instruction translation is involved.
fn run_in_sysroot(sysroot: &Path, cmd: &[String]) -> Result<(), String> {
    if let Some(q) = qemu_for_sysroot(sysroot) {
        let extra = qemu_extra_args();
        let mut wrapped = Vec::with_capacity(cmd.len() + 1 + extra.len());
        wrapped.push(q);
        wrapped.extend(extra);
        wrapped.extend(cmd.iter().cloned());
        return run_in_sysroot_inner(sysroot, &wrapped);
    }
    run_in_sysroot_inner(sysroot, cmd)
}

fn run_in_sysroot_inner(sysroot: &Path, cmd: &[String]) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    if !sysroot.join("system/bin/linker64").exists() && !sysroot.join("system/bin").is_dir() {
        return Err(format!(
            "sysroot {} does not look like an extracted Android system image (missing system/bin).\nFetch one with scripts/fetch-android16-sysroot.sh and pass --sysroot or set ALR_ANDROID_SYSROOT.",
            sysroot.display()
        ));
    }
    ensure_linker_config(sysroot)?;
    for d in ["proc", "dev", "tmp"] {
        let _ = fs::create_dir_all(sysroot.join(d));
    }
    for f in ["null", "zero", "urandom", "random"] {
        let p = sysroot.join("dev").join(f);
        if !p.exists() {
            let _ = fs::write(&p, b"");
        }
    }
    let libpath = lib_search_path(sysroot);
    let art = "/apex/com.android.art";
    let boot = format!(
        "{art}/javalib/core-oj.jar:{art}/javalib/core-libart.jar:{art}/javalib/okhttp.jar:{art}/javalib/bouncycastle.jar:{art}/javalib/apache-xml.jar"
    );
    // New PID namespace semantics: the first *forked* child of the unshared process becomes
    // PID 1 and owns the namespace. The outer sh therefore does nothing but hand off to an
    // inner sh (with `; exit $?` so it really forks) which does all mounts and the chroot.
    let script = format!(
        r#"S="$1"; shift
export LD_LIBRARY_PATH={libpath}
export DEX2OATBOOTCLASSPATH={boot}
export BOOTCLASSPATH={boot}:/apex/com.android.i18n/javalib/core-icu4j.jar:/apex/com.android.conscrypt/javalib/conscrypt.jar
export ANDROID_ROOT=/system ANDROID_DATA=/data ANDROID_ART_ROOT=/apex/com.android.art
export ANDROID_I18N_ROOT=/apex/com.android.i18n ANDROID_TZDATA_ROOT=/apex/com.android.tzdata
export ANDROID_CONSCRYPT_ROOT=/apex/com.android.conscrypt
/bin/sh -c 'S="$1"; shift; mount --make-rprivate / 2>/dev/null || true; for d in null zero urandom random; do mount --bind "/dev/$d" "$S/dev/$d" 2>/dev/null || true; done; mount -t tmpfs tmpfs "$S/tmp" 2>/dev/null || true; mount -t proc proc "$S/proc" 2>/dev/null || true; export PATH=/system/bin:/system/xbin; exec /usr/bin/chroot "$S" "$@"' alr-child "$S" "$@"
exit $?
"#,
        libpath = shell_quote(&libpath),
        boot = shell_quote(&boot)
    );
    let mut c = std::process::Command::new("/bin/sh");
    c.arg("-c").arg(&script).arg("alr-sysroot").arg(sysroot);
    for a in cmd {
        c.arg(a);
    }
    unsafe {
        c.pre_exec(|| {
            sys::probe_mount_ns_setup()
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))
        });
    }
    let status = c.status().map_err(|e| format!("spawn sysroot helper: {e}"))?;
    if !status.success() {
        return Err(format!("command exited with {status}"));
    }
    Ok(())
}

/// Locate the qemu-aarch64-static translator for a sysroot (ARM64 sysroot on an x86-64
/// host = Phase 4 DBT route). Copies it into the sysroot root if found in the cache.
fn qemu_for_sysroot(sysroot: &Path) -> Option<String> {
    if sysroot.join("qemu-aarch64-static").exists() {
        return Some("/qemu-aarch64-static".to_string());
    }
    if cfg!(target_arch = "x86_64") && (sysroot.join("apex").is_dir() || sysroot.join("system/bin").is_dir()) {
        // ARM64 sysroot heuristic: presence of an arm64 ELF linker64, or no x86 qemu marker
        let linker = sysroot.join("apex/com.android.runtime/bin/linker64");
        let is_arm = fs::read(&linker)
            .ok()
            .map(|b| alr_apk::elf::parse(&b).map(|e| e.abi == "arm64-v8a").unwrap_or(false))
            .unwrap_or(false);
        if is_arm {
            let cands = [
                std::env::var("ALR_QEMU_AARCH64").unwrap_or_default(),
                format!("{}/.cache/alr/qemu/qemu-aarch64-static", std::env::var("HOME").unwrap_or_default()),
                format!("{}/.cache/alr/qemu/usr/bin/qemu-aarch64-static", std::env::var("HOME").unwrap_or_default()),
            ];
            for c in cands {
                if !c.is_empty() && Path::new(&c).exists() {
                    let dest = sysroot.join("qemu-aarch64-static");
                    if fs::copy(&c, &dest).is_ok() {
                        return Some("/qemu-aarch64-static".to_string());
                    }
                }
            }
        }
    }
    None
}

/// Split `ALR_QEMU_ARGS` into extra translator arguments. The value is
/// whitespace-separated with no shell quoting; empty tokens are dropped.
/// Unset or empty means no extra arguments, so the default command is unchanged.
fn split_qemu_args(raw: &str) -> Vec<String> {
    raw.split_whitespace().map(str::to_string).collect()
}

/// Default guest CPU model for the QEMU DBT backend. QEMU's `max` model turns on
/// BTI/PAC, which makes every indirect branch in ART's interpreter a helper call;
/// measured 2-3x slower on integer/ART loops than Cortex-A76 (plan/runs/arm-models-dec20,
/// plan/runs/qemu-fences). A76 is ARMv8.2 with LSE, dotprod, fp16 and crypto, which covers
/// what Android apps probe for. `ALR_QEMU_CPU=max` (or any model name) overrides it, and a
/// `-cpu` inside `ALR_QEMU_ARGS` wins over both.
const DEFAULT_QEMU_CPU: &str = "cortex-a76";

fn qemu_args_with_cpu(raw: &str, cpu_env: Option<&str>) -> Vec<String> {
    let mut args = split_qemu_args(raw);
    let has_cpu = args.iter().any(|a| a == "-cpu" || a.starts_with("-cpu="));
    if !has_cpu {
        let cpu = cpu_env.map(str::trim).filter(|c| !c.is_empty()).unwrap_or(DEFAULT_QEMU_CPU);
        args.splice(0..0, ["-cpu".to_string(), cpu.to_string()]);
    }
    args
}

fn qemu_extra_args() -> Vec<String> {
    qemu_args_with_cpu(
        &std::env::var("ALR_QEMU_ARGS").unwrap_or_default(),
        std::env::var("ALR_QEMU_CPU").ok().as_deref(),
    )
}

/// ARM64 sysroot path for cross-ISA (DBT) runs on an x86-64 host.
fn arm64_sysroot() -> Option<PathBuf> {
    if let Ok(s) = std::env::var("ALR_ANDROID_SYSROOT_ARM64") {
        if !s.is_empty() && Path::new(&s).is_dir() {
            return Some(PathBuf::from(s));
        }
    }
    let p = PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into()))
        .join(".cache/alr/android16-arm64/sysroot");
    if p.join("system/bin").is_dir() {
        return Some(p);
    }
    None
}

/// Like run_in_sysroot but captures the target's stdout/stderr.
pub(crate) fn run_in_sysroot_output(sysroot: &Path, cmd: &[String]) -> Result<(String, String), String> {
    if let Some(q) = qemu_for_sysroot(sysroot) {
        let extra = qemu_extra_args();
        let mut wrapped = Vec::with_capacity(cmd.len() + 1 + extra.len());
        wrapped.push(q);
        wrapped.extend(extra);
        wrapped.extend(cmd.iter().cloned());
        return run_in_sysroot_output_inner(sysroot, &wrapped);
    }
    run_in_sysroot_output_inner(sysroot, cmd)
}

fn run_in_sysroot_output_inner(sysroot: &Path, cmd: &[String]) -> Result<(String, String), String> {
    use std::os::unix::process::CommandExt;
    if !sysroot.join("system/bin").is_dir() {
        return Err(format!(
            "sysroot {} does not look like an extracted Android system image (missing system/bin)",
            sysroot.display()
        ));
    }
    ensure_linker_config(sysroot)?;
    for d in ["proc", "dev", "tmp"] {
        let _ = fs::create_dir_all(sysroot.join(d));
    }
    for f in ["null", "zero", "urandom", "random"] {
        let p = sysroot.join("dev").join(f);
        if !p.exists() {
            let _ = fs::write(&p, b"");
        }
    }
    let libpath = lib_search_path(sysroot);
    let art = "/apex/com.android.art";
    let boot = format!(
        "{art}/javalib/core-oj.jar:{art}/javalib/core-libart.jar:{art}/javalib/okhttp.jar:{art}/javalib/bouncycastle.jar:{art}/javalib/apache-xml.jar"
    );
    let script = format!(
        r#"S="$1"; shift
export LD_LIBRARY_PATH={libpath}
export DEX2OATBOOTCLASSPATH={boot}
export BOOTCLASSPATH={boot}:/apex/com.android.i18n/javalib/core-icu4j.jar:/apex/com.android.conscrypt/javalib/conscrypt.jar
export ANDROID_ROOT=/system ANDROID_DATA=/data ANDROID_ART_ROOT=/apex/com.android.art
export ANDROID_I18N_ROOT=/apex/com.android.i18n ANDROID_TZDATA_ROOT=/apex/com.android.tzdata
export ANDROID_CONSCRYPT_ROOT=/apex/com.android.conscrypt
/bin/sh -c 'S="$1"; shift; mount --make-rprivate / 2>/dev/null || true; for d in null zero urandom random; do mount --bind "/dev/$d" "$S/dev/$d" 2>/dev/null || true; done; mount -t tmpfs tmpfs "$S/tmp" 2>/dev/null || true; mount -t proc proc "$S/proc" 2>/dev/null || true; export PATH=/system/bin:/system/xbin; exec /usr/bin/chroot "$S" "$@"' alr-child "$S" "$@"
exit $?
"#,
        libpath = shell_quote(&libpath),
        boot = shell_quote(&boot)
    );
    let mut c = std::process::Command::new("/bin/sh");
    c.arg("-c").arg(&script).arg("alr-sysroot").arg(sysroot);
    for a in cmd {
        c.arg(a);
    }
    unsafe {
        c.pre_exec(|| {
            sys::probe_mount_ns_setup()
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))
        });
    }
    let out = c.output().map_err(|e| format!("spawn sysroot helper: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    if !out.status.success() {
        return Err(format!(
            "command exited with {}{}",
            out.status,
            if stderr.trim().is_empty() { String::new() } else { format!(": {}", stderr.trim()) }
        ));
    }
    Ok((stdout, stderr))
}


// ---------------------------------------------------------------------------
// Sandboxed ART / sysroot runner: per-app native library dir + isolated execution
// ---------------------------------------------------------------------------

/// Spawned with pre_exec `sandbox_setup_uid(app_uid)`; it is in the new user/mount/net/
/// ipc/uts namespaces but still the parent PID namespace. It forks the `__sysroot-exec`
/// child (which becomes PID 1 of the sandbox PID namespace) and waits for it.
fn cmd_sysroot_init(raw: &[String]) -> Result<(), String> {
    if raw.len() < 3 {
        return Err("__sysroot-init: expected <sysroot> <uid> <program> [args...]".into());
    }
    sys::die_with_parent();
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut c = std::process::Command::new(exe);
    c.arg("__sysroot-exec").arg(&raw[0]).arg("--");
    for a in &raw[2..] {
        c.arg(a);
    }
    let st = c.status().map_err(|e| format!("spawn __sysroot-exec: {e}"))?;
    std::process::exit(st.code().unwrap_or(1));
}

/// Runs as PID 1 inside the sandbox PID namespace: mounts fresh /proc + tmpfs /tmp +
/// /dev binds inside the sysroot, chroots, applies rlimits + seccomp deny-list, reports
/// `ALRISOLATION {...}` on stdout, then execs the ART target (dalvikvm64 or qemu).
fn cmd_sysroot_exec(raw: &[String]) -> Result<(), String> {
    if raw.len() < 3 || raw[1] != "--" {
        return Err("__sysroot-exec: expected <sysroot> -- <program> [args...]".into());
    }
    let sysroot = fs::canonicalize(PathBuf::from(&raw[0])).unwrap_or_else(|_| PathBuf::from(&raw[0]));
    let prog = raw[2].clone();
    let rest: Vec<String> = raw[3..].to_vec();
    let framework_boot = std::env::var("ALR_FRAMEWORK").map(|v| v == "1").unwrap_or(false);
    let mut libpath = lib_search_path(&sysroot);
    if let Ok(extra) = std::env::var("ALR_EXTRA_LIB_DIR") {
        if !extra.is_empty() {
            libpath = format!("{extra}:{libpath}");
        }
    }
    let art = "/apex/com.android.art";
    let boot = format!(
        "{art}/javalib/core-oj.jar:{art}/javalib/core-libart.jar:{art}/javalib/okhttp.jar:{art}/javalib/bouncycastle.jar:{art}/javalib/apache-xml.jar"
    );
    let sysroot = google::enter(sysroot)?;
    sys::mount_sysroot_runtime(&sysroot)?;
    if let Some(dir) = std::env::var_os("ALR_COMPILE_DIR") {
        sys::mount_system_read_only(&sysroot);
        sys::bind_into(&sysroot, Path::new(&dir), "data/alr-framework")?;
        std::env::remove_var("ALR_COMPILE_DIR");
    }
    if framework_boot {
        sys::mount_system_read_only(&sysroot);
        if let Some(data) = std::env::var_os("ALR_REGISTRY_DATA") {
            let package = std::env::var("ALR_APP_PKG").map_err(|_| "ALR_APP_PKG is not set")?;
            sys::mount_app_storage(&sysroot, Path::new(&data), &package)?;
            std::env::remove_var("ALR_REGISTRY_DATA");
            std::env::set_var("ALR_PRIVATE_DATA", "/data/alr-private");
            if package == microg::PACKAGE {
                std::env::set_var("ALR_ACCOUNTS", "/data/alr-private");
            } else if let Some(accounts) = std::env::var_os("ALR_ACCOUNT_DATA") {
                sys::bind_into(&sysroot, Path::new(&accounts), "data/alr-google")?;
                std::env::set_var("ALR_ACCOUNTS", microg::ACCOUNT_DATA);
            }
            std::env::remove_var("ALR_ACCOUNT_DATA");
        }
    }
    if std::env::var("ALR_FRAMEWORK_BINDER").map(|v| v == "1").unwrap_or(false) {
        sys::mount_binder_roles(&sysroot)?;
    }
    sys::chroot_into(&sysroot)?;
    let limits = sys::apply_limits_and_seccomp();
    sys::die_with_parent();
    let ev = sys::sandbox_evidence();
    let get = |k: &str| {
        ev.iter()
            .find(|(ek, _)| ek == k)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    };
    let iso = serde_json::json!({
        "sandboxed": true,
        "uid_inside": get("uid_inside"),
        "pid_inside": get("pid_inside"),
        "hostname": get("hostname"),
        "net_interfaces": get("net_interfaces"),
        "home_masked": get("home_masked"),
        "seccomp_filter": limits.seccomp_filter,
        "seccomp_denied_syscalls": limits.denied_syscalls,
        "rlimit_nofile": limits.rlimit_nofile,
        "rlimit_nproc": limits.rlimit_nproc,
        "cgroup": std::env::var("ALR_CGROUP").unwrap_or_else(|_| "none".into()),
    });
    println!("ALRISOLATION {}", iso);
    use std::io::Write;
    let _ = std::io::stdout().flush();

    // All children (framework daemons + target) inherit this process environment.
    std::env::set_var("LD_LIBRARY_PATH", &libpath);
    std::env::set_var("ANDROID_ROOT", "/system");
    std::env::set_var("ANDROID_DATA", "/data");
    std::env::set_var("ANDROID_ART_ROOT", "/apex/com.android.art");
    std::env::set_var("ANDROID_I18N_ROOT", "/apex/com.android.i18n");
    std::env::set_var("ANDROID_TZDATA_ROOT", "/apex/com.android.tzdata");
    std::env::set_var("ANDROID_CONSCRYPT_ROOT", "/apex/com.android.conscrypt");
    std::env::set_var("PATH", "/system/bin:/system/xbin");
    if framework_boot {
        // Use the canonical Android 16 classpath exports produced by derive_classpath.
        let envfile = fs::read_to_string("/data/classpath.env")
            .map_err(|e| format!("read /data/classpath.env (run `alr framework setup`): {e}"))?;
        for line in envfile.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("export ") {
                if let Some((k, v)) = rest.split_once(' ') {
                    if !k.is_empty() && !v.is_empty() {
                        std::env::set_var(k, v);
                    }
                }
            }
        }
        // Keep runtime and probe JARs private to app_process. APKs supply their own libraries.
    } else {
        std::env::set_var("DEX2OATBOOTCLASSPATH", &boot);
        std::env::set_var(
            "BOOTCLASSPATH",
            format!("{boot}:/apex/com.android.i18n/javalib/core-icu4j.jar:/apex/com.android.conscrypt/javalib/conscrypt.jar"),
        );
    }

    let daemons_flag = std::env::var("ALR_FRAMEWORK_DAEMONS").map(|v| v == "1").unwrap_or(false);
    let qemu = if fs::metadata("/qemu-aarch64-static").is_ok() {
        Some("/qemu-aarch64-static")
    } else {
        None
    };
    let qemu_extra = qemu_extra_args();
    let mut daemons: Vec<std::process::Child> = Vec::new();
    let mut run_result: Result<(), String> = Ok(());
    if daemons_flag {
        run_result = (|| -> Result<(), String> {
            // 1) Property service daemon: real ART + libpropserv.so initialises a fresh
            //    /dev/__properties__ and serves /dev/socket/property_service.
            let mut ps = if let Some(q) = qemu {
                let mut c = std::process::Command::new(q);
                c.args(&qemu_extra);
                c.arg("/apex/com.android.art/bin/dalvikvm64");
                c
            } else {
                std::process::Command::new("/apex/com.android.art/bin/dalvikvm64")
            };
            ps.args(["-cp", "/data/alr-framework/PropServ.dex", "PropServ"]);
            let ps_err = fs::File::create("/data/propserv.err").ok();
            ps.stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(ps_err.map(std::process::Stdio::from).unwrap_or_else(std::process::Stdio::null));
            // The socket tells us the service is up. One left by a killed run would say so too early.
            let _ = fs::remove_file("/dev/socket/property_service");
            let ps_child = ps.spawn().map_err(|e| format!("spawn propserv: {e}"))?;
            daemons.push(ps_child);
            let mut saw_ps_sock = false;
            for _ in 0..200 {
                if fs::metadata("/dev/socket/property_service").is_ok() {
                    saw_ps_sock = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            if !saw_ps_sock {
                return Err("propserv did not create /dev/socket/property_service (check /data/propserv.log)".into());
            }
            // 2) servicemanager with the SELinux statfs/getcon shim (non-SELinux kernels).
            let preload = std::env::var("ALR_SELINUX_PRELOAD")
                .ok()
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "/data/alr-framework/libselinux_shim.so".into());
            let mut sm = if let Some(q) = qemu {
                let mut c = std::process::Command::new(q);
                c.args(&qemu_extra);
                c.arg("/system/bin/linker64");
                c
            } else {
                std::process::Command::new("/system/bin/linker64")
            };
            sm.arg("/system/bin/servicemanager");
            sm.env("LD_PRELOAD", preload);
            let sm_err = fs::File::create("/data/servicemanager.err").ok();
            sm.stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(sm_err.map(std::process::Stdio::from).unwrap_or_else(std::process::Stdio::null));
            let sm_child = sm.spawn().map_err(|e| format!("spawn servicemanager: {e}"))?;
            daemons.push(sm_child);
            // Wait until servicemanager advertises readiness via the property service.
            let mut ready = false;
            for _ in 0..100 {
                let mut gp = if let Some(q) = qemu {
                    let mut c = std::process::Command::new(q);
                    c.args(&qemu_extra);
                    c.arg("/system/bin/linker64");
                    c
                } else {
                    std::process::Command::new("/system/bin/linker64")
                };
                if let Ok(out) = gp
                    .args(["/system/bin/getprop", "servicemanager.ready"])
                    .stderr(std::process::Stdio::null())
                    .output()
                {
                    if String::from_utf8_lossy(&out.stdout).trim() == "true" {
                        ready = true;
                        break;
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            if !ready {
                return Err("servicemanager did not become ready (servicemanager.ready != true)".into());
            }
            // Android's software codecs, which MediaCodec finds as android.hardware.media.c2 "software", and
            // the service that takes media files apart for MediaExtractor. Optional: without them an app has
            // no audio or video decoders, or cannot read files.
            for service in ["/apex/com.android.media.swcodec/bin/mediaswcodec", "/system/bin/mediaextractor"] {
                if fs::metadata(service).is_err() { continue; }
                let name = service.rsplit('/').next().unwrap_or(service);
                let mut mc = if let Some(q) = qemu {
                    let mut c = std::process::Command::new(q);
                    c.args(&qemu_extra);
                    c.arg(service);
                    c
                } else {
                    std::process::Command::new(service)
                };
                let err = fs::File::create(format!("/data/{name}.err")).ok();
                mc.stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(err.map(std::process::Stdio::from).unwrap_or_else(std::process::Stdio::null));
                // Its buffers need the memfd stand-in for /dev/dma_heap.
                let shim = "/data/alr-framework/libalr_priority.so";
                if fs::metadata(shim).is_ok() { mc.env("LD_PRELOAD", shim); }
                match mc.spawn() {
                    Ok(child) => daemons.push(child),
                    Err(e) => eprintln!("alr: no {name}: {e}"),
                }
            }
            // Keep Java Binder callbacks on ART's Binder pool. Native app threads
            // can call a local Java Binder without having a JNIEnv.
            if rest.last().map(String::as_str) == Some("alr.MiniRuntime") {
                let mut gs = std::process::Command::new(&prog);
                if qemu == Some(prog.as_str()) {
                    gs.args(&qemu_extra);
                }
                let child = gs
                    .args(&rest)
                    .arg("--graphics-service")
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .spawn()
                    .map_err(|e| format!("spawn graphics service: {e}"))?;
                daemons.push(child);
                if std::env::var_os("ALR_MICROG_DIR").is_some() {
                    let mut provider = std::process::Command::new(&prog);
                    if qemu == Some(prog.as_str()) { provider.args(&qemu_extra); }
                    // Same best-effort priority / ashmem shim the app process gets: microG's worker
                    // threads raise priorities too, and an uncaught SecurityException kills the process.
                    if let Ok(p) = std::env::var("ALR_TARGET_PRELOAD") {
                        if !p.is_empty() { provider.env("LD_PRELOAD", p); }
                    }
                    let child = provider.args(&rest).arg("--microg-service")
                        .env_remove("ALR_PRIVATE_DATA").env_remove("ALR_SPLIT_NAMES")
                        .stdin(std::process::Stdio::null())
                        .spawn().map_err(|e| format!("spawn microG: {e}"))?;
                    std::env::set_var("ALR_MICROG_PID", child.id().to_string());
                    daemons.push(child);
                }
            }
            // 3) Target process.
            let mut c = std::process::Command::new(&prog);
            if qemu == Some(prog.as_str()) {
                c.args(&qemu_extra);
            }
            c.args(&rest);
            if let Ok(p) = std::env::var("ALR_TARGET_PRELOAD") {
                if !p.is_empty() {
                    c.env("LD_PRELOAD", p);
                    // The preload reports an app-range uid (10001..10003: Play Services, WebView).
                    if let Ok(pkg) = std::env::var("ALR_APP_PKG") {
                        c.env("ALR_PROCESS_UID", sys::app_uid_for(&pkg).max(10100).to_string());
                    }
                }
            }
            // As installed on a device: code is read-only and the app has no capabilities. ART refuses
            // to load dex files an app-uid process could write.
            set_code_writable(Path::new("/data/alr-framework"), false);
            unsafe {
                use std::os::unix::process::CommandExt;
                c.pre_exec(|| { sys::drop_all_capabilities(); Ok(()) });
            }
            let st = c.status().map_err(|e| format!("exec {prog}: {e}"))?;
            if !st.success() {
                return Err(format!("target exited with {st}"));
            }
            Ok(())
        })();
    } else {
        let mut c = std::process::Command::new(&prog);
        if qemu == Some(prog.as_str()) {
            c.args(&qemu_extra);
        }
        c.args(&rest);
        run_result = c
            .status()
            .map_err(|e| format!("exec {prog}: {e}"))
            .and_then(|st| if st.success() { Ok(()) } else { Err(format!("target exited with {st}")) });
    }
    for ch in &mut daemons {
        let _ = ch.kill();
    }
    for ch in &mut daemons {
        let _ = ch.wait();
    }
    if daemons_flag {
        let _ = fs::remove_file("/dev/socket/property_service");
    }
    run_result?;
    Ok(())
}

/// Mark the staged code (jar/apk/dex directly in `dir` or one level down) read-only for a run, or
/// writable again so that the next run can replace it.
fn set_code_writable(dir: &Path, writable: bool) {
    use std::os::unix::fs::PermissionsExt;
    let subdirs = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path())
        .filter(|p| p.is_dir() && !p.is_symlink());
    for d in std::iter::once(dir.to_path_buf()).chain(subdirs) {
        for p in fs::read_dir(&d).into_iter().flatten().flatten().map(|e| e.path()) {
            let code = matches!(p.extension().and_then(|e| e.to_str()), Some("jar" | "apk" | "dex"));
            if code && p.is_file() && !p.is_symlink() {
                let _ = fs::set_permissions(&p, fs::Permissions::from_mode(if writable { 0o644 } else { 0o444 }));
            }
        }
    }
}

/// Run an ART (dalvikvm64) command in the sandbox:
///   - per-app native libraries staged in `/data/alr-run/<key>/lib` (never the shared
///     `system/lib64`), exposed to the ART linker namespace through a per-run
///     `ld.config.txt` search-path entry written under an exclusive lock on the sysroot;
///   - user/mount/net/ipc/uts/PID namespaces with per-app UID, fresh /proc + /tmp,
///     chroot into the sysroot, rlimits + seccomp deny-list, cgroup caps when delegated,
///     process-group leader (so `alr stop` kills the whole translated ART tree).
/// Returns (stdout without the isolation line, stderr, isolation json).
pub(crate) fn run_dalvik(
    sysroot: &Path,
    key: &str,
    cmd: &[String],
    libs: &[(String, Vec<u8>)],
    extra_env: &[(&str, &str)],
    pid_file: Option<&Path>,
) -> Result<(String, String, serde_json::Value), String> {
    run_dalvik_uid(sysroot, key, Some(sys::app_uid_for(key)), cmd, libs, extra_env, pid_file)
}

/// As `run_dalvik` but with an explicit in-namespace UID (used for the property-area
/// bootstrap, which needs files to appear owned by uid 0 inside the namespace).
pub(crate) fn run_dalvik_uid(
    sysroot: &Path,
    key: &str,
    uid_override: Option<u32>,
    cmd: &[String],
    libs: &[(String, Vec<u8>)],
    extra_env: &[(&str, &str)],
    pid_file: Option<&Path>,
) -> Result<(String, String, serde_json::Value), String> {
    use std::os::unix::process::CommandExt;
    if !sysroot.join("system/bin").is_dir() {
        return Err(format!(
            "sysroot {} does not look like an extracted Android system image (missing system/bin)",
            sysroot.display()
        ));
    }
    let qemu = qemu_for_sysroot(sysroot);
    ensure_linker_config(sysroot)?;
    let lock = sys::lock_file(&sysroot.join(".alr-art.lock"))?;
    let extra = format!("/data/alr-run/{key}/lib");
    let libdir = sysroot.join(format!("data/alr-run/{key}/lib"));
    if libdir.exists() {
        let _ = fs::remove_dir_all(&libdir);
    }
    fs::create_dir_all(&libdir).map_err(|e| format!("create {}: {e}", libdir.display()))?;
    for (name, bytes) in libs {
        fs::write(libdir.join(name), bytes).map_err(|e| format!("stage lib {name}: {e}"))?;
    }
    write_linker_config(sysroot, Some(&extra))?;

    let mut full_cmd: Vec<String> = Vec::with_capacity(cmd.len() + 1);
    if let Some(q) = &qemu {
        full_cmd.push(q.clone());
    }
    full_cmd.extend(cmd.iter().cloned());
    if full_cmd.is_empty() {
        return Err("empty ART command".into());
    }
    let uid = uid_override.unwrap_or_else(|| sys::app_uid_for(key));
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let memory_mib = if key == "framework-probe" {
        std::env::var("ALR_MEMORY_MIB").unwrap_or_else(|_| "1024".into())
            .parse::<u64>().ok().filter(|m| (256..=8192).contains(m))
            .ok_or("ALR_MEMORY_MIB must be between 256 and 8192")?
    } else { 1024 };
    let cgroup = sys::cgroup_prepare(key, memory_mib);
    let mut c = std::process::Command::new(&exe);
    c.arg("__sysroot-init")
        .arg(sysroot)
        .arg(uid.to_string());
    for a in &full_cmd {
        c.arg(a);
    }
    c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    c.env("ALR_EXTRA_LIB_DIR", &extra);
    for (k, v) in extra_env {
        c.env(k, v);
    }
    if let Some(cg) = &cgroup {
        c.env("ALR_CGROUP", cg.path.display().to_string());
        c.env(
            "ALR_CGROUP_LIMITS",
            format!("memory.max={},pids.max={}", cg.memory_max, cg.pids_max),
        );
    }
    // Join before __sysroot-init can fork PID 1. Moving its parent after
    // spawn races that fork and can leave the whole guest outside the cap.
    let mut membership = cgroup.as_ref().map(|cg| {
        fs::OpenOptions::new().write(true).open(cg.path.join("cgroup.procs"))
    }).transpose().map_err(|e| format!("open guest cgroup: {e}"))?;
    let host_network = key == "framework-probe" && extra_env.contains(&("ALR_HOST_NETWORK", "1"));
    unsafe {
        c.pre_exec(move || {
            if let Some(file) = membership.as_mut() {
                file.write_all(b"0\n")?;
            }
            sys::sandbox_setup_uid_with_network(uid, host_network)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
            sys::become_process_group_leader();
            Ok(())
        });
    }
    let child = c.spawn().map_err(|e| format!("spawn __sysroot-init: {e}"))?;
    let child_pid = child.id();
    if let Some(pf) = pid_file {
        let _ = fs::write(pf, format!("{child_pid}\n"));
    }
    let out = child.wait_with_output().map_err(|e| format!("wait __sysroot-init: {e}"))?;
    if let Some(pf) = pid_file {
        let _ = fs::remove_file(pf);
    }
    if let Some(cg) = &cgroup {
        if let Ok(events) = fs::read_to_string(cg.path.join("memory.events")) {
            if events.lines().any(|line| line.strip_prefix("oom_kill ").is_some_and(|n| n != "0")) {
                eprintln!("alr: guest killed by OOM killer (memory cap {memory_mib} MiB)");
            }
        }
        sys::cgroup_cleanup(cg);
    }
    // restore the shared base config and drop the per-run library directory
    if std::env::var("ALR_KEEP_ART_DEBUG").is_err() {
        let _ = write_linker_config(sysroot, None);
        let _ = fs::remove_dir_all(&libdir);
    }
    drop(lock);

    let stdout_raw = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let mut isolation = serde_json::Value::Null;
    let mut stdout = String::new();
    for line in stdout_raw.lines() {
        if let Some(rest) = line.strip_prefix("ALRISOLATION ") {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(rest) {
                isolation = v;
            }
        } else {
            stdout.push_str(line);
            stdout.push('\n');
        }
    }
    if !out.status.success() {
        return Err(format!(
            "command exited with {}{}",
            out.status,
            if stderr.trim().is_empty() { String::new() } else { format!(": {}", stderr.trim()) }
        ));
    }
    Ok((stdout, stderr, isolation))
}

/// `alr bionic --sysroot DIR <program> [args...]`
fn cmd_bionic(args: &[String], json: bool) -> Result<(), String> {
    let (sysroot, rest) = sysroot_default(args);
    let sysroot = sysroot.ok_or("usage: alr bionic --sysroot <android-sysroot> <program> [args...]")?;
    if rest.is_empty() {
        return Err("alr bionic: no program given".into());
    }
    let started = std::time::Instant::now();
    let mut cmd = rest.clone();
    // If the program is an executable (has an ELF interpreter), invoke it through linker64.
    let prog_host = PathBuf::from(&sysroot).join(cmd[0].trim_start_matches('/'));
    let needs_linker = fs::read(&prog_host)
        .ok()
        .map(|b| alr_apk::elf::parse(&b).is_ok())
        .unwrap_or(false)
        && !cmd[0].ends_with("linker64");
    if needs_linker {
        cmd.insert(0, "/system/bin/linker64".into());
    }
    let result = run_in_sysroot(Path::new(&sysroot), &cmd);
    let elapsed = started.elapsed();
    match &result {
        Ok(()) => {
            if json {
                print_json(&serde_json::json!({
                    "mode": "bionic",
                    "sysroot": sysroot,
                    "argv": cmd,
                    "exit": "ok",
                    "elapsed_ms": elapsed.as_millis() as u64,
                }))?;
            } else {
                eprintln!("alr bionic: exited ok in {} ms (no translation; Android 16 Bionic on host kernel)", elapsed.as_millis());
            }
        }
        Err(e) => return Err(format!("{e}")),
    }
    if json { Ok(()) } else { result }
}

// ---------------------------------------------------------------------------
// Framework boot (ADR docs/adr-framework-boot.md): property area + classpath + app_process
// ---------------------------------------------------------------------------

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// Build a stored-method ZIP (APK/JAR) around `classes.dex`. ART's class loader requires
/// CLASSPATH entries to be ZIP archives; `app_process64` tools parse `-cp` jars.
fn stored_jar(name: &str, data: &[u8]) -> Vec<u8> {
    let nb = name.as_bytes();
    let crc = crc32(data);
    let mut out: Vec<u8> = Vec::new();
    let mut u16le = |v: u16, o: &mut Vec<u8>| o.extend_from_slice(&v.to_le_bytes());
    let mut u32le = |v: u32, o: &mut Vec<u8>| o.extend_from_slice(&v.to_le_bytes());
    // local file header
    u32le(0x0403_4b50, &mut out);
    u16le(20, &mut out);
    u16le(0, &mut out);
    u16le(0, &mut out); // stored
    u16le(0, &mut out);
    u16le(0, &mut out);
    u32le(crc, &mut out);
    u32le(data.len() as u32, &mut out);
    u32le(data.len() as u32, &mut out);
    u16le(nb.len() as u16, &mut out);
    u16le(0, &mut out);
    out.extend_from_slice(nb);
    out.extend_from_slice(data);
    let cd_offset = out.len() as u32;
    // central directory entry
    u32le(0x0201_4b50, &mut out);
    u16le(20, &mut out);
    u16le(20, &mut out);
    u16le(0, &mut out);
    u16le(0, &mut out);
    u16le(0, &mut out);
    u16le(0, &mut out);
    u32le(crc, &mut out);
    u32le(data.len() as u32, &mut out);
    u32le(data.len() as u32, &mut out);
    u16le(nb.len() as u16, &mut out);
    u16le(0, &mut out);
    u16le(0, &mut out);
    u16le(0, &mut out);
    u16le(0, &mut out);
    u32le(0, &mut out);
    u32le(0, &mut out);
    out.extend_from_slice(nb);
    let cd_size = out.len() as u32 - cd_offset;
    // end of central directory
    u32le(0x0605_4b50, &mut out);
    u16le(0, &mut out);
    u16le(0, &mut out);
    u16le(1, &mut out);
    u16le(1, &mut out);
    u32le(cd_size, &mut out);
    u32le(cd_offset, &mut out);
    u16le(0, &mut out);
    out
}

fn find_repo_script(name: &str) -> Option<PathBuf> {
    let rel = PathBuf::from("scripts").join(name);
    if rel.is_file() {
        return Some(rel);
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut cur = exe.parent().map(|p| p.to_path_buf());
        for _ in 0..8 {
            if let Some(dir) = cur {
                let cand = dir.join("scripts").join(name);
                if cand.is_file() {
                    return Some(cand);
                }
                cur = dir.parent().map(|p| p.to_path_buf());
            }
        }
    }
    None
}

fn find_bootstrap_script() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("ALR_BOOTSTRAP_SCRIPT") {
        if !p.is_empty() {
            let pb = PathBuf::from(p);
            if pb.is_file() {
                return Some(pb);
            }
        }
    }
    find_repo_script("bootstrap-framework.sh")
}

fn bootstrap_cache_dir() -> PathBuf {
    if let Ok(b) = std::env::var("ALR_BOOTSTRAP_CACHE") {
        if !b.is_empty() {
            return PathBuf::from(b);
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".cache/alr/bootstrap")
}

/// True when the sysroot's bionic linker is an ARM64 ELF.
fn is_arm64_sysroot(sysroot: &Path) -> bool {
    fs::read(sysroot.join("apex/com.android.runtime/bin/linker64"))
        .ok()
        .and_then(|b| alr_apk::elf::parse(&b).ok())
        .map(|e| e.abi == "arm64-v8a")
        .unwrap_or(false)
}

/// Per-arch bootstrap helper directory (arm64 helpers live in `.../bootstrap/arm64`).
fn bootstrap_arch_dir(sysroot: &Path) -> PathBuf {
    let base = bootstrap_cache_dir();
    if is_arm64_sysroot(sysroot) { base.join("arm64") } else { base }
}

fn cmd_framework(args: &[String], json: bool) -> Result<(), String> {
    let mut sub: Option<String> = None;
    let mut rest: Vec<String> = Vec::new();
    for a in args {
        if a == "--json" {
            continue;
        }
        if sub.is_none() && !a.starts_with("--") {
            sub = Some(a.clone());
        } else {
            rest.push(a.clone());
        }
    }
    let sub = sub.ok_or("usage: alr framework setup|probe [--sysroot <dir>] [--json]")?;
    let (sysroot_s, _) = sysroot_default(&rest);
    let sysroot_s = sysroot_s.ok_or("alr framework: pass --sysroot <android-sysroot> (or fetch one with scripts/fetch-android16-sysroot.sh)")?;
    let sysroot = fs::canonicalize(&sysroot_s).unwrap_or_else(|_| PathBuf::from(&sysroot_s));
    match sub.as_str() {
        "setup" => cmd_framework_setup(&sysroot, json),
        "probe" => cmd_framework_probe(&sysroot, json),
        "activity" => cmd_framework_activity(&sysroot, &rest, json, None),
        other => Err(format!("alr framework: unknown subcommand {other} (expected setup|probe|activity)")),
    }
}

// The framework lock serializes a sysroot. Key by its identity so aliases
// share the lock and independent sysroots never exchange pixels or input.
fn frame_directory(root: &Path, sysroot: &Path) -> Result<PathBuf, String> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    let id = sysroot.metadata().map_err(|e| format!("sysroot identity: {e}"))?;
    let uid = unsafe { libc::geteuid() };
    let dir = root.join(format!("alr-frames-{uid}-{}-{}", id.dev(), id.ino()));
    match fs::DirBuilder::new().mode(0o700).create(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(format!("create frame directory: {e}")),
    }
    let meta = dir.symlink_metadata().map_err(|e| format!("frame directory: {e}"))?;
    if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
        return Err(format!("unsafe frame directory {}", dir.display()));
    }
    Ok(dir)
}

/// Remove the native buffers an app left in the frame directory (FrameFile.java). The last frame keeps its own name.
fn drop_native_buffers(dir: &Path) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with("buffer-") { let _ = fs::remove_file(entry.path()); }
    }
}

#[cfg(test)]
#[test]
fn qemu_args_split_on_whitespace_without_shell_quoting() {
    assert_eq!(split_qemu_args(""), Vec::<String>::new());
    assert_eq!(split_qemu_args(" \t\n  "), Vec::<String>::new());
    assert_eq!(split_qemu_args("-cpu max"), vec!["-cpu".to_string(), "max".to_string()]);
    assert_eq!(
        split_qemu_args("  -tb-size\t512M \n -d  in_asm "),
        vec!["-tb-size", "512M", "-d", "in_asm"]
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>()
    );
    // No shell quoting: quote characters are literal and stay attached.
    assert_eq!(
        split_qemu_args("-cpu 'max'"),
        vec!["-cpu".to_string(), "'max'".to_string()]
    );
}

#[test]
fn frame_directories_are_private_and_follow_sysroot_identity() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let root = std::env::temp_dir().join(format!("alr-frame-test-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let other = root.join("other");
    fs::create_dir(&other).unwrap();
    let a = frame_directory(&root, &root).unwrap();
    let b = frame_directory(&root, &other).unwrap();
    assert_ne!(a, b);
    assert_eq!(frame_directory(&root, &root.join(".")).unwrap(), a);
    fs::set_permissions(&a, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(frame_directory(&root, &root).is_err());
    fs::remove_dir(&a).unwrap();
    symlink(&b, &a).unwrap();
    assert!(frame_directory(&root, &root).is_err());
    fs::remove_dir_all(root).unwrap();
}

/// `alr framework activity <apk> [--activity <class>]`: boot real ActivityThread via
/// MiniRuntime and launch the APK's launcher Activity with real framework.jar.
/// Why an app died, from its log: the innermost cause of the last crash in it, else its last errors.
fn crash_reason(logs: &[String]) -> String {
    let cut = |s: &str| s.chars().take(400).collect::<String>();
    let crash = logs.iter().rev().find(|l| ["FATAL EXCEPTION", "MiniRuntime failed", "Fatal signal"].iter().any(|k| l.contains(k)));
    if let Some(line) = crash {
        let cause = line.rfind("Caused by: ").map_or(line.as_str(), |i| &line[i + "Caused by: ".len()..]);
        // The exception and the first place it came from.
        return cut(&cause.splitn(3, " at ").take(2).map(str::trim).collect::<Vec<_>>().join(" at "));
    }
    let errors: Vec<_> = logs.iter().rev().filter(|l| l.split_whitespace().nth(1) == Some("E")
        && !l.contains("fsetxattr failed") && !l.contains("cutils-trace")).take(3).map(|l| cut(l)).collect();
    if errors.is_empty() { "nothing in its log says why".into() } else { errors.into_iter().rev().collect::<Vec<_>>().join("\n  ") }
}

/// The window of an app, on a thread of its own: a loader, then the app's frames.
struct AppWindow {
    stage: std::sync::Arc<loader::Stage>,
    /// The app ended when this is dropped.
    done: std::sync::mpsc::Sender<()>,
    presenter: std::thread::JoinHandle<Result<Option<window::WindowReport>, String>>,
}

impl AppWindow {
    fn open(pkg: &str, installed: Option<&AppRecord>, apks: &[PathBuf], frames: &Path, (width, height): (i32, i32), seconds: f32) -> Result<AppWindow, String> {
        let path = frames.join("frame.rgba");
        let close = frames.join("window.closed");
        let (done, finished) = std::sync::mpsc::channel::<()>();
        let (up, is_up) = std::sync::mpsc::channel::<()>();
        let strict_close = std::env::var_os("ALR_SHUTDOWN_STRICT").is_some();
        let title = format!("ALR — {pkg}");
        let pkg = pkg.to_string();
        let mangohud = gpu_present::prepare_mangohud();
        let stage = std::sync::Arc::new(loader::Stage::default());
        let app = installed.map(|r| loader::App { dir: app_dir(&alr_root(), &r.package), stamp: format!("{} {}", r.version_code, r.updated_at) });
        let loading = loader::Loading { stage: stage.clone(), app, apks: apks.to_vec(), up };
        let told = stage.clone();
        let presenter = std::thread::spawn(move || {
            let result = window::present(&window::WindowOptions { title, width, height, seconds, draw_ops: vec![] },
                Some(&path), Some(&finished), mangohud, Some(&pkg), Some(loading)).map(|r| (r.frames_committed > 0).then_some(r));
            // Before the file: whoever deletes old files looks at this afterwards.
            told.leave();
            // Also stop the guest if Wayland fails before the first presentation.
            if let Err(e) = fs::File::create_new(&close) {
                if !strict_close || e.kind() != std::io::ErrorKind::AlreadyExists {
                    eprintln!("alr: signaling window close: {e}");
                }
            }
            result
        });
        // Connecting reads the environment, which the launch changes from here on. An error shows when it joins.
        let _ = is_up.recv();
        Ok(AppWindow { stage, done, presenter })
    }
}

fn closed_early(json: bool, pkg: &str) -> Result<(), String> {
    if json { return print_json(&serde_json::json!({ "mode": "framework-activity", "package": pkg, "exit": "closed while loading" })); }
    println!("{pkg}: closed while loading");
    Ok(())
}

fn cmd_framework_activity(sysroot: &Path, rest: &[String], json: bool, installed: Option<&AppRecord>) -> Result<(), String> {
    let mut audio = false;
    let mut host_network = false;
    let mut apk_paths = Vec::new();
    let mut activity_override: Option<String> = None;
    let mut window_flag: Option<bool> = None;
    let mut window_seconds: f32 = 4.0;
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--activity" => {
                i += 1;
                activity_override = rest.get(i).cloned();
            }
            "--audio" => audio = true,
            // Explicit opt-in: share the host network namespace (DNS goes through the dnsproxyd shim).
            "--host-network" => host_network = true,
            "--window" => window_flag = Some(true),
            "--no-window" => window_flag = Some(false),
            // --size WxH (frame pixels). Default is a portrait phone-sized screen.
            "--size" => {
                i += 1;
                let v = rest.get(i).ok_or("--size requires WIDTHxHEIGHT")?;
                std::env::set_var("ALR_FRAME_SIZE", v);
            }
            "--seconds" => {
                i += 1;
                window_seconds = rest.get(i).and_then(|s| s.parse::<f32>().ok())
                    .filter(|n| n.is_finite() && *n > 0.0 && *n < u32::MAX as f32)
                    .ok_or("--seconds requires a positive duration")?;
            }
            "--sysroot" => {
                i += 1;
            }
            other if other.starts_with("--") => {}
            other => apk_paths.push(PathBuf::from(other)),
        }
        i += 1;
    }
    let wayland_available = std::env::var("WAYLAND_DISPLAY").map(|v| !v.is_empty()).unwrap_or(false);
    // Default: present a window whenever a Wayland compositor is available; --no-window opts out.
    let open_window = window_flag.unwrap_or(wayland_available);
    let phone = match std::env::var("ALR_PHONE").ok().filter(|v| !v.is_empty()) {
        Some(v) => Some(phones::identity(&v).map_err(|e| format!("phone = {v}: expected {e}"))?),
        None => None,
    };
    if let Some(p) = phone.as_ref().filter(|p| !p.props.is_empty()) {
        let own = std::env::var("ALR_PROPS").map(|v| v + ";").unwrap_or_default(); // the first one counts
        std::env::set_var("ALR_PROPS", own + &p.props);
    }
    if open_window && std::env::var("ALR_DISPLAY_REFRESH").map_or(true, |v| v.is_empty()) {
        if let Some(hz) = window::monitor_refresh() { std::env::set_var("ALR_DISPLAY_REFRESH", phones::refresh(hz, phone.as_ref(), !config::on("ALR_PHONE_BUILT_IN")).to_string()); }
    }
    if microphone::present() { std::env::set_var("ALR_HAS_MICROPHONE", "1"); } else { std::env::remove_var("ALR_HAS_MICROPHONE"); }
    let chosen = std::env::var("ALR_FRAME_SIZE").ok();
    // Without a chosen size the app's manifest decides which way up it starts (java/alr/Rotation.java).
    if chosen.is_some() { std::env::set_var("ALR_FRAME_CHOSEN", "1"); } else { std::env::remove_var("ALR_FRAME_CHOSEN"); }
    let size = chosen.unwrap_or_else(|| "720x1600".into());
    let (fw, fh) = size.split_once('x')
        .and_then(|(w,h)| Some((w.parse::<i32>().ok()?, h.parse::<i32>().ok()?)))
        .filter(|(w,h)| (320..=2048).contains(w) && (240..=2048).contains(h))
        .ok_or("ALR_FRAME_SIZE must be WIDTHxHEIGHT between 320x240 and 2048x2048")?;
    std::env::set_var("ALR_FRAME_WIDTH", fw.to_string());
    std::env::set_var("ALR_FRAME_HEIGHT", fh.to_string());
    // Installed interactive apps need time for first-run downloads and setup: until the window is closed.
    if installed.is_some() && open_window && !rest.iter().any(|arg| arg == "--seconds") { window_seconds = 30.0 * 86400.0; }
    let frame_host_dir = frame_directory(Path::new("/dev/shm"), sysroot)?;
    let window = |pkg: &str| AppWindow::open(pkg, installed, &apk_paths, &frame_host_dir, (fw, fh), window_seconds);
    // The window comes first, with a loader: all the rest takes a while.
    let mut app_window = installed.filter(|_| open_window).map(|rec| window(&rec.package)).transpose()?;
    let set = analyze_package(&apk_paths, &host_arch())?;
    if open_window && app_window.is_none() { app_window = Some(window(&set.package)?); }
    if !set.splits.is_empty() && (set.base.signature.signer_cert_sha256().is_empty()
        || set.all_apks().any(|part| !part.signature.verified)) {
        return Err("framework split launch requires verified APKs with a common signer".into());
    }
    if let Some(rec) = installed {
        if set.package != rec.package || set.version_code != rec.version_code
            || !set.base.signature.verified
            || set.base.signature.signer_cert_sha256() != rec.signer_cert_sha256
            || set.splits.len() != rec.splits.len()
            || set.splits.iter().any(|s| !rec.splits.contains(s.split.as_ref().unwrap()))
        {
            return Err("installed APK set no longer matches its registry record".into());
        }
    }
    let apk = &set.base.path;
    let pkg = set.package.clone();
    let activity = match activity_override {
        Some(a) => a,
        None => set
            .launcher_activity()
            .map(|c| c.name.clone())
            .ok_or("no MAIN/LAUNCHER activity in manifest; pass --activity <class>")?,
    };
    let sink = std::env::var("ALR_FRAME_SINK").unwrap_or_else(|_| "file".into());
    let benchmark = matches!(sink.as_str(), "discard" | "no-readback");
    if benchmark && (open_window || activity != "android.app.NativeActivity") {
        return Err(format!("ALR_FRAME_SINK={sink} requires a headless NativeActivity (--no-window)"));
    }
    if sink == "no-readback" && std::env::var("ALR_HOST_VULKAN").as_deref() != Ok("1") {
        return Err("no-readback requires ALR_HOST_VULKAN=1".into());
    }
    let activity_meta = set.all_apks().flat_map(|apk| &apk.components)
        .find(|c| c.kind == "activity" && c.name == activity)
        .map(|c| c.meta_data.clone())
        .unwrap_or_default();
    if let Some((_, v)) = activity_meta.iter().find(|(k, _)| k == "android.app.lib_name") {
        std::env::set_var("ALR_APP_LIB_NAME", v);
    }
    if let Some((_, v)) = activity_meta.iter().find(|(k, _)| k == "android.app.func_name") {
        std::env::set_var("ALR_APP_FUNC_NAME", v);
    }
    let script = find_repo_script("build-java-helpers.sh")
        .ok_or("scripts/build-java-helpers.sh not found")?;
    let out = std::process::Command::new("bash")
        .arg(&script)
        .output()
        .map_err(|e| format!("build java helpers: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "build-java-helpers failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let jar = bootstrap_cache_dir().join("miniruntime.jar");
    if !jar.is_file() {
        return Err(format!("missing {}", jar.display()));
    }
    let fwdir = sysroot.join("data/alr-framework");
    fs::create_dir_all(&fwdir).map_err(|e| format!("mkdir {}: {e}", fwdir.display()))?;
    // The APK, frame and input stream are shared by all launches in this sysroot.
    // Serialize staging through presentation, including the initial frame cleanup.
    let stage = app_window.as_ref().map(|w| w.stage.clone()).unwrap_or_default();
    stage.queued();
    let Some(_fw_lock) = sys::lock_file_unless(&sysroot.join(".alr-framework.lock"), &|| stage.left())? else { return closed_early(json, &pkg) };
    stage.ours();
    // Not before the lock: ART refuses writable code, and another app may be starting right now.
    set_code_writable(&fwdir, true);
    let names: Vec<_> = set.splits.iter().map(|s| s.split.as_deref().unwrap()).collect();
    std::env::set_var("ALR_SPLIT_NAMES", names.join(","));
    for entry in fs::read_dir(&fwdir).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.file_name().and_then(|n| n.to_str()).is_some_and(|n|
            (n.starts_with("split_") || n.starts_with("split-")) && n.ends_with(".apk")) {
            fs::remove_file(path).map_err(|e| e.to_string())?;
        }
    }
    let staged = compile::staged_names(&set);
    for (split, name) in set.splits.iter().zip(&staged[1..]) {
        fs::copy(&split.path, fwdir.join(name))
            .map_err(|e| format!("stage split {}: {e}", split.path))?;
    }
    fs::copy(apk, fwdir.join("app.apk")).map_err(|e| format!("copy apk: {e}"))?;
    // Compiled code of the app before this one must not stay.
    match fs::remove_dir_all(fwdir.join("oat")) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("remove old compiled code: {e}")),
        _ => {}
    }
    compile::runtime(sysroot, &jar, &fwdir);
    if installed.is_some() && compile::enabled(sysroot) {
        let files: Vec<PathBuf> = set.all_apks().map(|a| PathBuf::from(&a.path)).collect();
        // Installed before there was a compiler, or the framework changed: ready for the next launch.
        if !compile::stage(sysroot, &app_dir(&alr_root(), &pkg), &files, &staged, &fwdir) { compile::in_background(&pkg); }
    }
    // Extract the APK's native libs for the sysroot's ABI so LoadedApk.findLibrary finds them.
    // ALR_NATIVE_ABI=arm64-v8a on an x86-64 sysroot extracts the app's ARM64 libraries for the
    // Tachyon native bridge (see alr/tachyon).
    let abi_owned = std::env::var("ALR_NATIVE_ABI").ok().filter(|v| !v.is_empty());
    let abi = abi_owned.as_deref().unwrap_or(if is_arm64_sysroot(sysroot) { "arm64-v8a" } else { "x86_64" });
    std::env::remove_var("ALR_MICROG_DIR");
    std::env::remove_var("ALR_MICROG_PID");
    // Apps raise thread priorities (HandlerThread, WorkManager, audio) and the unprivileged sandbox
    // gets EACCES -> SecurityException; the helper makes those best-effort. Default on when built;
    // ALR_BEST_EFFORT_PRIORITY=0 opts out.
    if std::env::var("ALR_BEST_EFFORT_PRIORITY").as_deref() != Ok("0")
        && std::env::var_os("ALR_TARGET_PRELOAD").is_none()
        && bootstrap_arch_dir(sysroot).join("libalr_priority.so").exists()
    {
        fs::copy(bootstrap_arch_dir(sysroot).join("libalr_priority.so"), fwdir.join("libalr_priority.so"))
            .map_err(|e| format!("stage priority helper: {e}"))?;
        std::env::set_var("ALR_TARGET_PRELOAD", "/data/alr-framework/libalr_priority.so");
    }
    // Native halves of java/alr/SurfaceFeed.java and SoftBitmaps.java.
    for name in ["libalr_surface.so", "libalr_bitmaps.so"] {
        if let Ok(lib) = fs::read(bootstrap_arch_dir(sysroot).join(name)) {
            fs::write(fwdir.join(name), lib).map_err(|e| format!("stage {name}: {e}"))?;
        }
    }
    fs::write(fwdir.join("components.tsv"), microg::component_table(&set.base)).map_err(|e| format!("stage components: {e}"))?;
    // microG runs untranslated in processes of its own, whatever the app is built for.
    let provider = microg::stage(&fwdir, &pkg, Path::new(apk), if is_arm64_sysroot(sysroot) { "arm64-v8a" } else { "x86_64" })?;
    if let Some(stage) = &provider {
        std::env::set_var("ALR_MICROG_DIR", stage.guest_path());
    }
    std::env::remove_var("ALR_MICROG_APK");
    std::env::remove_var("ALR_MICROG_SHA256");
    let libdir = sysroot.join("data/alr-app").join(&pkg).join("lib");
    let _ = fs::remove_dir_all(&libdir);
    fs::create_dir_all(&libdir).map_err(|e| format!("mkdir {}: {e}", libdir.display()))?;
    let prefix = format!("lib/{abi}/");
    for part in set.all_apks() {
        let zip = alr_apk::zip::Zip::open(Path::new(&part.path))?;
        if part.path == *apk {
            let manifest = alr_apk::axml::parse(&zip.read("AndroidManifest.xml")?)?;
            for (attr, key) in [("name", "ALR_APPLICATION_CLASS"), ("appComponentFactory", "ALR_COMPONENT_FACTORY")] {
                std::env::remove_var(key);
                if let Some(name) = manifest.find_child("application").and_then(|a| a.attr_str(attr))
                    .filter(|v| !v.is_empty() && !v.contains('\0') && !v.starts_with('@')) {
                    std::env::set_var(key, alr_apk::model::normalize_component_name(&pkg, &name));
                }
            }
        }
        for e in &zip.entries {
            if let Some(name) = e.name.strip_prefix(&prefix) {
                if !name.ends_with(".so") || name.contains('/') { continue; }
                let dest = libdir.join(name);
                let bytes = zip.read(&e.name)?;
                if dest.exists() && fs::read(&dest).map_err(|e| e.to_string())? != bytes {
                    return Err(format!("conflicting native library {name} in {}", part.path));
                }
                fs::write(dest, bytes).map_err(|e| format!("extract {name}: {e}"))?;
            }
        }
    }
    // Debug aid: ALR_EXTRA_NATIVE_LIBS=a.so:b.so copies host files into the app's lib dir
    // (e.g. an ARM64 probe library that must go through the native bridge).
    if let Ok(extra) = std::env::var("ALR_EXTRA_NATIVE_LIBS") {
        for path in extra.split(':').filter(|p| !p.is_empty()) {
            let name = Path::new(path).file_name().ok_or_else(|| format!("bad ALR_EXTRA_NATIVE_LIBS entry {path}"))?;
            fs::copy(path, libdir.join(name)).map_err(|e| format!("stage extra lib {path}: {e}"))?;
        }
    }
    std::env::set_var("ALR_FRAMEWORK_JAR", &jar);
    std::env::set_var("ALR_FRAMEWORK_MAIN", "alr.MiniRuntime");
    std::env::set_var("ALR_APP_PKG", &pkg);
    // Without a uses-sdk target, the target is the minimum, and that is 1 by default.
    std::env::set_var("ALR_APP_TARGET_SDK", set.base.target_sdk.or(set.base.min_sdk).unwrap_or(1).to_string());
    std::env::set_var("ALR_APP_ACTIVITY", &activity);
    std::env::set_var("ALR_APP_APK", "/data/alr-framework/app.apk");
    if activity == "android.app.NativeActivity" || open_window || rest.iter().any(|arg| arg == "--seconds") {
        // Native Activity loads its .so and then needs time to create its renderer/surface.
        std::env::set_var("ALR_EXIT_SECONDS", format!("{}", (window_seconds as u64 + 14).max(18)));
    }
    // Drop any frame left over from a previous run so a native activity is not misreported.
    std::env::set_var("ALR_INTERNAL_FRAME_DIR", &frame_host_dir);
    eprintln!("alr: frame directory {}", frame_host_dir.display());
    let _ = fs::remove_file(sysroot.join("data/alr-framework/frame.png"));
    drop_native_buffers(&frame_host_dir);
    for name in ["frame.rgba", "frame.rgba.tmp", "frame.rgba.link", "frame.size", "frame.stats", "frame.trace", "window.closed", "window.home", "window.edges", "input.events"] {
        if let Err(e) = fs::remove_file(frame_host_dir.join(name)) {
            if e.kind() != std::io::ErrorKind::NotFound {
                return Err(format!("reset {name}: {e}"));
            }
        }
    }
    let native_activity = activity == "android.app.NativeActivity";
    // Native activities call onInputQueueCreated only when the runtime exposes an input stream, so
    // keep it present headlessly too. Java activities consume it when a window is open (live
    // presentation + input forwarding); ALR_FORCE_INTERACTIVE=1 enables it headlessly (tests).
    let force_interactive = std::env::var("ALR_FORCE_INTERACTIVE").as_deref() == Ok("1");
    if native_activity || open_window || force_interactive {
        fs::write(frame_host_dir.join("input.events"), b"")
            .map_err(|e| format!("initialize input stream: {e}"))?;
    }
    stage.staged();
    // App stores and launchers get to see and change the registry through a desk of ours.
    let _desk = match installed {
        Some(rec) => {
            std::env::set_var("ALR_PACKAGES", "1");
            Some(packages::start(&fwdir, frame_host_dir.join("window.closed"), rec)?)
        }
        None => { std::env::remove_var("ALR_PACKAGES"); None }
    };
    let _microphone = if microphone::on() {
        let package = installed.map(|r| r.package.clone());
        let may = move || match &package {
            Some(p) => load_record(&alr_root(), p).is_ok_and(|r| r.granted_permissions.iter().any(|g| g == microphone::PERMISSION)),
            None => std::env::var("ALR_GRANT_PERMISSIONS").as_deref() == Ok("1")
                || std::env::var("ALR_GRANTED").is_ok_and(|g| g.split(',').any(|g| g == microphone::PERMISSION)),
        };
        let sockets = sysroot.join("dev/socket");
        fs::create_dir_all(&sockets).map_err(|e| format!("mkdir {}: {e}", sockets.display()))?;
        Some(microphone::Input::start(&sockets, &packages::plain(installed.map_or(&pkg, |r| &r.label)), Box::new(may))?)
    } else { None };
    let mut window_report = None;
    if let Some(AppWindow { stage, done, presenter }) = app_window {
        // Closed while this got everything ready. A later close is a file the app looks for.
        if stage.left() {
            drop(done);
            presenter.join().map_err(|_| "Wayland presenter panicked")?.map_err(|e| format!("Wayland presentation failed: {e}"))?;
            return closed_early(json, &pkg);
        }
        let result = framework_probe_locked(sysroot, false, host_network, audio);
        // Opt-in: an explicit stop makes the presenter's wait loop and present()
        // take the same ordered exit path as a window close, even after a prior
        // disconnect has already left the channel in the Disconnected state.
        if std::env::var_os("ALR_SHUTDOWN_STRICT").is_some() { let _ = done.send(()); }
        drop(done);
        match presenter.join().map_err(|_| "Wayland presenter panicked")? {
            Ok(report) => window_report = report,
            Err(e) => return Err(format!("Wayland presentation failed: {e}")),
        }
        // Closed before the app had a picture: that it has none is no mistake.
        if window_report.is_none() && stage.left() && result.is_ok() { return closed_early(json, &pkg); }
        result?;
    } else {
        framework_probe_locked(sysroot, false, host_network, audio)?;
    }
    let logs = fs::read_to_string(sysroot.join("data/fw-logs.txt")).unwrap_or_default();
    let launched = logs
        .lines()
        .any(|l| l.contains(&activity) && l.contains("performCreate"));
    let failed = logs
        .lines()
        .find(|l| l.contains("MiniRuntime failed") || l.contains("bindAndLaunch failed"));
    if !launched || failed.is_some() {
        return Err(format!(
            "activity {} did not reach performCreate (launched={}, failure={:?})",
            activity, launched, failed
        ));
    }
    let frame_png = sysroot.join("data/alr-framework/frame.png");
    drop_native_buffers(&frame_host_dir);
    let frame_rgba = frame_host_dir.join("frame.rgba");
    let frame_png_len = fs::metadata(&frame_png).map(|m| m.len()).unwrap_or(0);
    let rgba_len = fs::metadata(&frame_rgba).map(|m| m.len()).unwrap_or(0);
    // The app may have turned the screen.
    let rendered = logs.lines().any(|l| [(fw, fh), (fh, fw)].iter().any(|(w, h)| l.contains(&format!("rendered frame {w}x{h}"))));
    let frame_ok = rendered && rgba_len == (fw * fh * 4) as u64;
    let frame_display = if frame_png_len > 0 { frame_png.display().to_string() } else { frame_rgba.display().to_string() };
    // Java activities must render an offscreen DecorView frame; NativeActivity may hand off
    // to its native loop without drawing a Java view tree.
    if !frame_ok && activity != "android.app.NativeActivity" {
        return Err(format!(
            "activity {} reached performCreate but no frame was rendered (rendered={}, rgba={} bytes, png={} bytes)",
            activity, rendered, rgba_len, frame_png_len
        ));
    }
    if json {
        let mut v = serde_json::json!({
            "mode": "framework-activity",
            "sysroot": sysroot.display().to_string(),
            "package": pkg,
            "activity": activity,
            "apk": apk,
            "splits": names,
            "host_network": host_network,
            "audio_requested": audio,
            "perform_create": true,
            "frame_rendered": frame_ok || (benchmark && rendered),
            "frame_sink": sink,
            "frame_directory": frame_host_dir,
            "log_tail": logs.lines().rev().take(40).collect::<Vec<_>>(),
            "exit": "ok",
        });
        if frame_ok {
            if frame_png_len > 0 {
                v["frame_png"] = serde_json::json!(frame_png.display().to_string());
            }
            v["frame_rgba"] = serde_json::json!(frame_rgba.display().to_string());
            v["frame_bytes"] = serde_json::json!(rgba_len);
            v["frame_width"] = serde_json::json!(fw);
            v["frame_height"] = serde_json::json!(fh);
        }
        if let Some(rep) = &window_report {
            v["window"] = serde_json::to_value(rep).unwrap_or(serde_json::Value::Null);
        }
        print_json(&v)
    } else {
        println!("activity launched: {pkg}/{activity} (real ActivityThread + framework.jar, performCreate reached)");
        if frame_ok {
            println!("rendered frame: {} ({fw}x{fh} ARGB -> {} bytes)", frame_display, rgba_len);
        } else {
            if benchmark && rendered {
                println!("headless frames received ({sink}, no pixel export)");
            } else {
                println!("no frame rendered (native/game activity starting)");
            }
        }
        if let Some(rep) = &window_report {
            println!("wayland window: {} ({}x{} stride {}) configured={} frames_committed={} in {} ms",
                rep.title, rep.width, rep.height, rep.stride, rep.configured, rep.frames_committed, rep.duration_ms);
            if let Some(shown) = rep.frames_presented {
                println!("Wayland presented={shown} discarded={} fps={}",
                    rep.frames_discarded.unwrap_or(0),
                    rep.presented_fps.map(|v| format!("{v:.2}")).unwrap_or_else(|| "unavailable".into()));
                if let (Some(p50), Some(p95), Some(p99)) =
                    (rep.presented_p50_ms, rep.presented_p95_ms, rep.presented_p99_ms) {
                    println!("Wayland intervals p50={p50:.2}ms p95={p95:.2}ms p99={p99:.2}ms samples={} over20ms={} over33ms={} pending={}",
                        rep.presented_interval_samples.unwrap_or(0),
                        rep.presented_hitches_over_20ms.unwrap_or(0),
                        rep.presented_hitches_over_33ms.unwrap_or(0),
                        rep.presented_pending_feedback.unwrap_or(0));
                }
            }
        }
        Ok(())
    }
}

/// A file's content and time, for `keep_time`.
fn stamped(path: &Path) -> Option<(Vec<u8>, std::time::SystemTime)> {
    Some((fs::read(path).ok()?, fs::metadata(path).ok()?.modified().ok()?))
}

/// Give a file that was written again with the same content its old time back. The compiled code of every app is
/// kept by the time of the files it was made for (compile::key), and would be made again after each setup.
fn keep_time(path: &Path, before: Option<(Vec<u8>, std::time::SystemTime)>) -> std::io::Result<()> {
    match before {
        Some((content, time)) if fs::read(path)? == content => fs::File::options().write(true).open(path)?.set_modified(time),
        _ => Ok(()),
    }
}

/// `alr framework setup`: build helpers, generate property_info, create the Bionic
/// property area (via libpropinit.so JNI_OnLoad on real ART), and run Android's own
/// derive_classpath to materialise `/data/classpath.env` (BOOTCLASSPATH etc).
fn cmd_framework_setup(sysroot: &Path, json: bool) -> Result<(), String> {
    let _fw_lock = sys::lock_file(&sysroot.join(".alr-framework.lock"))?;
    let script = find_bootstrap_script().ok_or(
        "bootstrap script scripts/bootstrap-framework.sh not found (set ALR_BOOTSTRAP_SCRIPT)",
    )?;
    // Rebuild the generated property area from scratch so setup is deterministic: the
    // script writes property_info, then libpropinit's __system_property_area_init()
    // creates the per-context files and adds every build.prop entry.
    let propdir = sysroot.join("dev/__properties__");
    if propdir.is_dir() {
        let _ = fs::remove_dir_all(&propdir);
    }
    let out = std::process::Command::new("bash")
        .arg(&script)
        .arg(sysroot)
        .output()
        .map_err(|e| format!("run bootstrap script: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "bootstrap script failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let cache = bootstrap_arch_dir(sysroot);
    let libp = cache.join("libpropinit.so");
    let lib_bytes = fs::read(&libp).map_err(|e| format!("read {}: {e}", libp.display()))?;

    let fwdir = sysroot.join("data/alr-framework");
    fs::create_dir_all(&fwdir).map_err(|e| format!("mkdir {}: {e}", fwdir.display()))?;
    set_code_writable(&fwdir, true);
    let dex = alr_runtime::build_propinit();
    fs::write(fwdir.join("PropInit.dex"), &dex).map_err(|e| format!("write PropInit.dex: {e}"))?;
    let propserv_dex = alr_runtime::build_propserv();
    fs::write(fwdir.join("PropServ.dex"), &propserv_dex).map_err(|e| format!("write PropServ.dex: {e}"))?;
    // SELinux shim + fake selinuxfs files for hosts whose kernel has no selinuxfs.
    let shim_src = cache.join("libselinux_shim.so");
    let shim_bytes = fs::read(&shim_src).map_err(|e| format!("read {}: {e}", shim_src.display()))?;
    fs::write(fwdir.join("libselinux_shim.so"), &shim_bytes)
        .map_err(|e| format!("write libselinux_shim.so: {e}"))?;
    let selinux_dir = sysroot.join("sys/fs/selinux");
    fs::create_dir_all(&selinux_dir).map_err(|e| format!("mkdir {}: {e}", selinux_dir.display()))?;
    let status_path = selinux_dir.join("status");
    if !status_path.exists() {
        fs::write(&status_path, vec![0u8; 4096]).map_err(|e| format!("write selinux status: {e}"))?;
    }
    fs::write(selinux_dir.join("enforce"), b"0\n").map_err(|e| format!("write selinux enforce: {e}"))?;
    // Declare the ALR software gralloc mapper (native HAL "mapper") so libui's
    // AServiceManager_openDeclaredPassthroughHal("mapper", "alr") can open
    // /vendor/lib64/hw/mapper.alr.so.
    let vintf_dir = sysroot.join("vendor/etc/vintf/manifest");
    if sysroot.join("vendor/lib64/hw/mapper.alr.so").is_file() {
        fs::create_dir_all(&vintf_dir).map_err(|e| format!("create mapper manifest directory: {e}"))?;
        fs::write(
            vintf_dir.join("mapper.alr.xml"),
            "<manifest version=\"9.0\" type=\"device\">\n    <hal format=\"native\">\n        <name>mapper</name>\n        <fqname>@5.0/alr</fqname>\n    </hal>\n</manifest>\n",
        ).map_err(|e| format!("write mapper manifest: {e}"))?;
    }

    let started = std::time::Instant::now();
    let cmd = vec![
        "/apex/com.android.art/bin/dalvikvm64".to_string(),
        "-cp".to_string(),
        "/data/alr-framework/PropInit.dex".to_string(),
        "PropInit".to_string(),
    ];
    let (stdout, stderr, iso) = run_dalvik_uid(
        sysroot,
        "framework-setup",
        Some(0),
        &cmd,
        &[("libpropinit.so".to_string(), lib_bytes)],
        &[],
        None,
    )?;
    let _ = (stdout, stderr);

    let prop_log = fs::read_to_string(sysroot.join("data/propinit.log")).unwrap_or_default();
    let addfails: Vec<&str> = prop_log.lines().filter(|l| l.starts_with("addfail")).collect();
    if !addfails.is_empty() {
        return Err(format!("property bootstrap had {} add failures: {:?}", addfails.len(), addfails));
    }
    let prop_files = fs::read_dir(sysroot.join("dev/__properties__"))
        .map(|rd| rd.flatten().count())
        .unwrap_or(0);

    // derive_classpath writes the authoritative Android 16 BOOTCLASSPATH exports.
    let cp_file = sysroot.join("data/classpath.env");
    let cp_before = stamped(&cp_file);
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dc = std::process::Command::new(&exe)
        .arg("bionic")
        .arg("--sysroot")
        .arg(sysroot)
        .arg("/apex/com.android.sdkext/bin/derive_classpath")
        .arg("/data/classpath.env")
        .output()
        .map_err(|e| format!("run derive_classpath: {e}"))?;
    if !dc.status.success() {
        return Err(format!(
            "derive_classpath failed: {}",
            String::from_utf8_lossy(&dc.stderr).trim()
        ));
    }
    keep_time(&cp_file, cp_before).map_err(|e| format!("keep the time of classpath.env: {e}"))?;
    let cp_text = fs::read_to_string(&cp_file).map_err(|e| format!("read classpath.env: {e}"))?;
    let mut exports: Vec<String> = Vec::new();
    for line in cp_text.lines() {
        if let Some(rest) = line.trim().strip_prefix("export ") {
            if let Some((k, v)) = rest.split_once(' ') {
                exports.push(format!("{k}={} entries", v.split(':').count()));
            }
        }
    }
    if !cp_text.contains("BOOTCLASSPATH") {
        return Err("classpath.env missing BOOTCLASSPATH".into());
    }

    if json {
        print_json(&serde_json::json!({
            "mode": "framework-setup",
            "sysroot": sysroot.display().to_string(),
            "property_info": true,
            "property_files": prop_files,
            "classpath_exports": exports,
            "isolation": iso,
            "exit": "ok",
            "elapsed_ms": started.elapsed().as_millis() as u64,
        }))
    } else {
        println!("framework setup complete in {} ms:", started.elapsed().as_millis());
        println!("  property area: {} files in {}/dev/__properties__", prop_files, sysroot.display());
        println!("  classpath.env: {}", exports.join(", "));
        Ok(())
    }
}

/// `alr framework probe`: run the real `app_process64` (RuntimeInit + framework.jar on
/// the canonical BOOTCLASSPATH) with a probe class whose `main` calls real
/// `android.util.Log.i`; capture the logd socket to prove the JNI path executed.
fn cmd_framework_probe(sysroot: &Path, json: bool) -> Result<(), String> {
    let _fw_lock = sys::lock_file(&sysroot.join(".alr-framework.lock"))?;
    framework_probe_locked(sysroot, json, false, false)
}

/// One message for Android's logd as text: time, priority, tag, message. The packet is the buffer's number, the
/// thread and the time (11 bytes), then the priority and two strings.
fn log_line(packet: &[u8]) -> String {
    let text = |b: &[u8]| b.iter().map(|&b| if (32..127).contains(&b) { b as char } else { ' ' }).collect::<String>().trim().to_string();
    let (Some(head), Some(&priority)) = (packet.get(..11), packet.get(11)) else { return text(packet) };
    if head[0] == 2 || !(2..=8).contains(&priority) { return text(packet); } // binary events
    let word = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    let seconds = word(3) as libc::time_t;
    // SAFETY: both point to values that live here; an all-zero tm is valid.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&seconds, &mut tm) };
    format!("{:02}:{:02}:{:02}.{:03} {} {}", tm.tm_hour, tm.tm_min, tm.tm_sec, word(7) / 1_000_000,
        b"VDIWEFS"[usize::from(priority) - 2] as char, without_tokens(&text(&packet[12..])))
}

/// microG logs the tokens it hands out; they do not belong in a file.
fn without_tokens(line: &str) -> String {
    if !["ya29.", "aas_et/", "oauth2rt_"].iter().any(|t| line.contains(t)) { return line.to_string(); }
    line.split(' ').map(|word| match ["ya29.", "aas_et/", "oauth2rt_"].iter().filter_map(|t| word.find(t)).min() {
        Some(at) => format!("{}(token)", &word[..at]),
        None => word.to_string(),
    }).collect::<Vec<_>>().join(" ")
}

fn framework_probe_locked(sysroot: &Path, json: bool, host_network: bool, audio: bool) -> Result<(), String> {
    if !sysroot.join("dev/__properties__/property_info").is_file()
        || !sysroot.join("data/classpath.env").is_file()
    {
        return Err(format!(
            "framework bootstrap not ready for {}: run `alr framework setup --sysroot {}`",
            sysroot.display(),
            sysroot.display()
        ));
    }
    let fwdir = sysroot.join("data/alr-framework");
    fs::create_dir_all(&fwdir).map_err(|e| format!("mkdir {}: {e}", fwdir.display()))?;
    set_code_writable(&fwdir, true);
    let custom_jar = std::env::var("ALR_FRAMEWORK_JAR").ok().filter(|v| !v.is_empty());
    let custom_main = std::env::var("ALR_FRAMEWORK_MAIN").ok().filter(|v| !v.is_empty());
    let (cp_path, probe_class) = if let Some(jp) = custom_jar.as_deref() {
        let bytes = fs::read(jp).map_err(|e| format!("read {jp}: {e}"))?;
        fs::write(fwdir.join("mini.jar"), &bytes).map_err(|e| format!("write mini.jar: {e}"))?;
        ("/data/alr-framework/mini.jar".to_string(), custom_main.unwrap_or_else(|| "alr.MiniRuntime".into()))
    } else {
        let dex = alr_runtime::build_framework_probe();
        let jar = stored_jar("classes.dex", &dex);
        fs::write(fwdir.join("probe.jar"), &jar).map_err(|e| format!("write probe.jar: {e}"))?;
        ("/data/alr-framework/probe.jar".to_string(), "Probe".to_string())
    };
    let propserv_dex = alr_runtime::build_propserv();
    fs::write(fwdir.join("PropServ.dex"), &propserv_dex).map_err(|e| format!("write PropServ.dex: {e}"))?;
    let cache = bootstrap_arch_dir(sysroot);
    let propserv_so = cache.join("libpropserv.so");
    let propserv_bytes = fs::read(&propserv_so).map_err(|e| format!("read {}: {e}", propserv_so.display()))?;
    // Fresh property area: keep only property_info; propserv recreates context files
    // (libc's writable area init uses O_EXCL and requires them absent).
    let propdir = sysroot.join("dev/__properties__");
    if let Ok(rd) = fs::read_dir(&propdir) {
        for e in rd.flatten() {
            if e.file_name() != "property_info" {
                let _ = fs::remove_file(e.path());
            }
        }
    }
    let _ = fs::remove_file(sysroot.join("data/propserv.log"));

    // Capture logd writes (liblog -> /dev/socket/logdw datagram socket).
    let sockdir = sysroot.join("dev/socket");
    fs::create_dir_all(&sockdir).map_err(|e| format!("mkdir {}: {e}", sockdir.display()))?;
    let sockpath = sockdir.join("logdw");
    let _ = fs::remove_file(&sockpath);
    let sock = std::os::unix::net::UnixDatagram::bind(&sockpath)
        .map_err(|e| format!("bind {}: {e}", sockpath.display()))?;
    let _ = fs::set_permissions(&sockpath, std::os::unix::fs::PermissionsExt::from_mode(0o666));
    sock.set_read_timeout(Some(std::time::Duration::from_millis(100))).map_err(|e| e.to_string())?;
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_rx = stop.clone();
    // Written as lines arrive, so a run can be followed; rewritten whole at the end.
    let mut live_log = fs::File::create(sysroot.join("data/fw-logs.txt")).ok();
    let mut app_log = std::env::var_os("ALR_REGISTRY_LOG").and_then(|p| fs::File::create(p).ok());
    std::env::remove_var("ALR_REGISTRY_LOG");
    let reader = std::thread::spawn(move || -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        let mut buf = [0u8; 8192];
        while !stop_rx.load(std::sync::atomic::Ordering::Relaxed) {
            match sock.recv(&mut buf) {
                Ok(n) => {
                    let txt = log_line(&buf[..n]);
                    if !txt.is_empty() {
                        for f in live_log.iter_mut().chain(app_log.as_mut()) {
                            let _ = f.write_all(format!("{txt}\n").as_bytes());
                        }
                        controls::log::push(&txt);
                        lines.push(txt);
                    }
                }
                Err(e) => {
                    let kind = e.kind();
                    if kind == std::io::ErrorKind::WouldBlock || kind == std::io::ErrorKind::TimedOut {
                        continue;
                    }
                    break;
                }
            }
        }
        lines
    });

    let extra = [
        ("ALR_HOST_NETWORK", if host_network { "1" } else { "0" }),
        ("ALR_FRAMEWORK", "1"),
        ("ALR_FRAMEWORK_BINDER", "1"),
        ("ALR_FRAMEWORK_DAEMONS", "1"),
        ("CLASSPATH", cp_path.as_str()),
    ];
    let mut cmd = vec![
        "/system/bin/linker64".to_string(),
        "/system/bin/app_process64".to_string(),
    ];
    // Extra ART runtime options (e.g. `-XX:NativeBridge=libtachyon.so -Xforce-nb-testing`),
    // passed to app_process before the parent-dir argument.
    if let Ok(flags) = std::env::var("ALR_APP_PROCESS_FLAGS") {
        cmd.extend(flags.split_whitespace().map(str::to_string));
    }
    cmd.push("/system/bin".to_string());
    cmd.push(probe_class.clone());
    let started = std::time::Instant::now();
    let mut libs = vec![("libpropserv.so".to_string(), propserv_bytes)];
    let _gpu = if std::env::var("ALR_HOST_VULKAN").as_deref() == Ok("1") {
        let binary = bootstrap_arch_dir(sysroot).join("alr-vk-host");
        if !binary.is_file() || !sysroot.join("vendor/lib64/hw/vulkan.alrhost.so").is_file() {
            return Err("host Vulkan bridge missing: run ARM64 setup with ALR_BUILD_VULKAN_BRIDGE=1".into());
        }
        Some(gpu_bridge::Bridge::start(&binary, &sockdir)?)
    } else { None };
    let _audio = if audio {
        Some(audio_stream::Output::start(&sockdir)?)
    } else { None };
    // libhidlbase waits forever for hwservicemanager.ready while its binary is installed; without the
    // binary it knows there are no HIDL services (current phones ship none) and answers at once.
    // Nothing here runs it. A thread stuck there blocks whatever shares it, such as WebView's scripts.
    for bin in ["system/bin/hwservicemanager", "system_ext/bin/hwservicemanager"] {
        let path = sysroot.join(bin);
        if path.symlink_metadata().is_ok() {
            let _ = fs::rename(&path, sysroot.join(format!("{bin}.unused")));
        }
    }
    // The platform's libaaudio aborts without an audioserver, and its OpenSL ES cannot open a player; ours
    // play to the --audio socket, or silently in real time without it.
    for name in ["libaaudio.so", "libOpenSLES.so"] {
        if let Ok(lib) = fs::read(bootstrap_arch_dir(sysroot).join(name)) {
            libs.push((name.into(), lib));
        }
    }
    let _dns = if host_network { Some(dns::Proxy::start(&sockdir)?) } else { None };
    let res = run_dalvik_uid(sysroot, "framework-probe", Some(0), &cmd, &libs, &extra, None);
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = std::thread::sleep(std::time::Duration::from_millis(150));
    let logs = reader.join().unwrap_or_default();
    let _ = fs::remove_file(&sockpath);
    let _ = fs::write(sysroot.join("data/fw-logs.txt"), logs.join("\n"));
    let (stdout, stderr, iso) = res.map_err(|e| {
        let log = std::env::var("ALR_REGISTRY_LOG").unwrap_or_else(|_| sysroot.join("data/fw-logs.txt").display().to_string());
        format!("the app stopped: {}\n  {e}\n  full log: {log}", crash_reason(&logs))
    })?;
    if let Some(why) = logs.iter().rev().find_map(|l| l.split_once("ALRMini the app closed itself")) {
        eprintln!("alr: the app closed itself{}", why.1);
    }
    let custom = custom_jar.is_some();
    let probe_lines: Vec<&String> = logs
        .iter()
        .filter(|l| {
            l.contains("ALRProbe")
                || l.contains("ALRSvc")
                || l.contains("ALRMini")
                || l.contains("ActivityThread")
                || l.contains("MiniRuntime")
                || l.contains("performCreate")
                || l.contains("Displayed")
                || l.contains("torch-client")
                || l.contains("Unable to")
                || l.contains("AndroidRuntime")
                || l.contains("FATAL")
                || l.contains("Exception")
        })
        .collect();
    let saw_log = custom
        || logs
            .iter()
            .any(|l| l.contains("ALRProbe") && l.contains("real framework.jar"));
    let svc_line = logs.iter().find(|l| l.contains("ALRSvc"));
    let saw_service = custom
        || svc_line.map(|l| !l.trim_end().ends_with("null")).unwrap_or(false);
    if !saw_log {
        let pslog = fs::read_to_string(sysroot.join("data/propserv.log")).unwrap_or_default();
        return Err(format!(
            "framework probe did not observe ALRProbe Log.i on logd (stdout={:?}, stderr={:?}, logs={:?}, propserv={:?})",
            stdout.trim(),
            stderr.trim(),
            logs,
            pslog.lines().rev().take(6).collect::<Vec<_>>()
        ));
    }
    if !saw_service {
        let pslog = fs::read_to_string(sysroot.join("data/propserv.log")).unwrap_or_default();
        let interesting: Vec<&String> = logs.iter().filter(|l| l.contains("ALR") || l.contains("Abort message") || l.contains("Fatal signal") || l.contains("Exception") || l.contains("Cmdline:")).collect();
        return Err(format!(
            "framework probe did not complete a binder round-trip with servicemanager (ALRSvc={:?}, propserv={:?}, logs={:?})",
            svc_line,
            pslog.lines().rev().take(8).collect::<Vec<_>>(),
            interesting,
        ));
    }
    let elapsed = started.elapsed().as_millis() as u64;
    if json {
        print_json(&serde_json::json!({
            "mode": "framework-probe",
            "sysroot": sysroot.display().to_string(),
            "runtime": "app_process64 + framework.jar (Android 16 BOOTCLASSPATH)",
            "framework_log": probe_lines,
            "service_manager": svc_line,
            "logd_lines": logs.len(),
            "isolation": iso,
            "exit": "ok",
            "elapsed_ms": elapsed,
        }))
    } else {
        println!("framework probe OK in {elapsed} ms");
        println!("  runtime: /system/bin/app_process64 (RuntimeInit) with canonical Android 16 BOOTCLASSPATH");
        let show: Vec<&String> = if custom {
            probe_lines.iter().copied().rev().take(80).collect::<Vec<_>>().into_iter().rev().collect()
        } else {
            probe_lines.clone()
        };
        for l in &show {
            println!("  logd: {l}");
        }
        println!("  logd datagrams captured: {}", logs.len());
        Ok(())
    }
}

/// `alr art --sysroot DIR <dex> <MainClass> [args...]` — run a standalone DEX on the real
/// Android 16 ART runtime (dalvikvm64) from the extracted sysroot.
fn cmd_art(args: &[String], json: bool) -> Result<(), String> {
    // --lib <path> stages a JNI .so in the per-run library dir (never shared system/lib64).
    let (sysroot, rest_all) = sysroot_default(args);
    let mut libs: Vec<String> = Vec::new();
    let mut rest: Vec<String> = Vec::new();
    let mut it = rest_all.into_iter().peekable();
    while let Some(a) = it.next() {
        if a == "--lib" {
            if let Some(l) = it.next() {
                libs.push(l);
            }
        } else {
            rest.push(a);
        }
    }
    let sysroot = sysroot.ok_or("usage: alr art --sysroot <android-sysroot> [--lib <so>]... <dex> <MainClass> [args...]")?;
    if rest.len() < 2 {
        return Err("alr art: expected <dex> <MainClass>".into());
    }
    let dex = PathBuf::from(&rest[0]);
    if !dex.exists() {
        return Err(format!("alr art: {} not found", dex.display()));
    }
    let main_class = rest[1].clone();
    let extra = &rest[2..];
    let sysroot_path = PathBuf::from(&sysroot);
    ensure_linker_config(&sysroot_path)?;
    let run_dir = sysroot_path.join("data/alr-run/art-cli");
    let _ = fs::remove_dir_all(&run_dir);
    fs::create_dir_all(&run_dir).map_err(|e| format!("create {}: {e}", run_dir.display()))?;
    let name = dex.file_name().and_then(|n| n.to_str()).unwrap_or("app.dex").to_string();
    fs::copy(&dex, run_dir.join(&name)).map_err(|e| format!("copy dex: {e}"))?;
    let mut lib_bytes: Vec<(String, Vec<u8>)> = Vec::new();
    for l in &libs {
        let lp = PathBuf::from(l);
        let lname = lp
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("bad --lib name")?
            .to_string();
        let bytes = fs::read(&lp).map_err(|e| format!("read lib {l}: {e}"))?;
        lib_bytes.push((lname, bytes));
    }
    let mut cmd = vec![
        "/apex/com.android.art/bin/dalvikvm64".to_string(),
        "-cp".to_string(),
        format!("/data/alr-run/art-cli/{name}"),
        main_class.clone(),
    ];
    // Diagnostic: extra runtime flags (e.g. -XX:NativeBridge=libfoo.so) placed before -cp.
    if let Ok(flags) = std::env::var("ALR_ART_FLAGS") {
        let at = cmd.iter().position(|a| a == "-cp").unwrap_or(1);
        for (i, f) in flags.split_whitespace().enumerate() {
            cmd.insert(at + i, f.to_string());
        }
    }
    cmd.extend(extra.iter().cloned());
    let started = std::time::Instant::now();
    let uid0 = std::env::var("ALR_ART_UID0").map(|v| v == "1").unwrap_or(false);
    let (stdout, _stderr, isolation) = run_dalvik_uid(
        &sysroot_path,
        "art-cli",
        if uid0 { Some(0) } else { None },
        &cmd,
        &lib_bytes,
        &[],
        None,
    )?;
    if json {
        let out_lines: Vec<String> = stdout.lines().map(|s| s.to_string()).filter(|l| !l.is_empty()).collect();
        print_json(&serde_json::json!({
            "mode": "art",
            "sysroot": sysroot,
            "dex": dex.display().to_string(),
            "main_class": main_class,
            "runtime": "/apex/com.android.art/bin/dalvikvm64",
            "output": out_lines,
            "isolation": isolation,
            "exit": "ok",
            "elapsed_ms": started.elapsed().as_millis() as u64,
        }))
    } else {
        print!("{stdout}");
        eprintln!("alr art: dalvikvm64 finished ok in {} ms (real ART from Android 16 system image)", started.elapsed().as_millis());
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// audit (Phase 0 dependency auditor, PRD §12.1)
// ---------------------------------------------------------------------------

fn cmd_audit(args: &[String]) -> Result<(), String> {
    let mut root: Option<String> = None;
    let mut sources: Vec<String> = Vec::new();
    let mut out_dir: Option<String> = None;
    let mut profiles_file: Option<String> = None;
    let mut include_symbols = true;
    let mut include_java_api = true;
    let mut print_report = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--root" => {
                i += 1;
                root = args.get(i).cloned();
            }
            "--src" => {
                i += 1;
                if let Some(s) = args.get(i) {
                    sources.push(s.clone());
                }
            }
            "--out" => {
                i += 1;
                out_dir = args.get(i).cloned();
            }
            "--profiles" => {
                i += 1;
                profiles_file = args.get(i).cloned();
            }
            "--no-symbols" => include_symbols = false,
            "--no-java-api" => include_java_api = false,
            "--print" => print_report = true,
            other => return Err(format!("audit: unknown option {other}")),
        }
        i += 1;
    }
    let root = root.ok_or("usage: alr audit --root <filesystem-root> [--src <aosp-src-dir>]... [--out <dir>]")?;
    let root_path = PathBuf::from(&root);
    if !root_path.is_dir() {
        return Err(format!("audit: root {} is not a directory", root_path.display()));
    }
    let opts = alr_audit::ScanOptions {
        include_symbols,
        include_java_api,
        classify_tsv: Some(alr_audit::DEFAULT_CLASSIFY.to_string()),
    };
    let mut graph = alr_audit::scan_root(&root_path, &opts);

    if !sources.is_empty() {
        let dirs: Vec<PathBuf> = sources.iter().map(PathBuf::from).collect();
        let extra = alr_audit::scan_sources(&dirs, Some(alr_audit::DEFAULT_CLASSIFY));
        // merge: keep inventory nodes, add source nodes that do not collide
        let existing: std::collections::BTreeSet<String> =
            graph.nodes.iter().map(|n| n.id.clone()).collect();
        for n in extra {
            // public symbol maps attach to matching native library nodes when present
            if n.kind == "public_symbol_map" {
                if let Some(lib) = n.id.strip_prefix("native-symbols:") {
                    let native_id = format!("native:{lib}");
                    if let Some(target) = graph.nodes.iter_mut().find(|x| x.id == native_id) {
                        target.evidence.push(format!(
                            "public symbol map: {} ({} symbols)",
                            n.source_path.clone().unwrap_or_default(),
                            n.symbols.len()
                        ));
                        target.notes = format!(
                            "{}{}public_symbols={}",
                            target.notes,
                            if target.notes.is_empty() { "" } else { " " },
                            n.symbols.len()
                        );
                        continue;
                    }
                }
            }
            if !existing.contains(&n.id) {
                graph.nodes.push(n);
            }
        }
        graph.nodes.sort_by(|a, b| a.id.cmp(&b.id));
    }

    let profiles_json = match &profiles_file {
        Some(f) => fs::read_to_string(f).map_err(|e| format!("profiles file {f}: {e}"))?,
        None => alr_audit::DEFAULT_PROFILES.to_string(),
    };
    let closures = alr_audit::closure_all(&graph, &profiles_json)?;
    let report = alr_audit::render_report(&graph, &closures);

    if let Some(out) = &out_dir {
        let out_path = PathBuf::from(out);
        fs::create_dir_all(&out_path).map_err(|e| format!("create {}: {e}", out_path.display()))?;
        fs::write(
            out_path.join("inventory.json"),
            serde_json::to_vec_pretty(&graph).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        fs::write(
            out_path.join("closure.json"),
            serde_json::to_vec_pretty(&closures).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        fs::write(out_path.join("report.md"), &report).map_err(|e| e.to_string())?;
        println!("audit written to {}/inventory.json, closure.json, report.md", out_path.display());
    }
    if print_report || out_dir.is_none() {
        print!("{report}");
    } else {
        // concise summary
        println!(
            "inventory: {} nodes, {} edges, {} files scanned, {} skipped",
            graph.nodes.len(),
            graph.edges.len(),
            graph.scanned_files,
            graph.skipped_files
        );
        for c in &closures {
            println!(
                "profile {:<14} closure={:<4} classified={:<4} coverage={:.1}% roots_missing={} deps_missing={}",
                c.profile,
                c.total,
                c.classified,
                c.coverage * 100.0,
                c.roots_missing.len(),
                c.missing_dependencies.len()
            );
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// main
// ---------------------------------------------------------------------------

fn usage() -> &'static str {
    "usage: alr <command> [options]\n\
     \n\
     commands:\n\
       doctor [--json]                    host capability and backend diagnostics\n\
       inspect <apk>... [--json]          parse APKs, verify signature, resolve ABI\n\
       search <words> [--json]            find apps on F-Droid\n\
       show <app> [--json]                what F-Droid says about an app\n\
       install <app>...                   download an app from F-Droid and install it\n\
       install [--splits] <apk>... [--json]  verify and install a package file\n\
       update [<package>]...              update installed apps from F-Droid\n\
       list [--json]                      list installed packages\n\
       run <package> [--size WxH] [--host-network] [--audio] [--no-window] [--seconds N] [--activity CLASS]
                                          start the app on Android 16's framework, in a window
           [--engine framework|art|interpreter] [--sysroot DIR] [--enforce-permissions] [--isolate] [--json]
                                          interpreter is the default until `alr framework setup` has run;
                                          --isolate (interpreter) uses namespaces and seccomp
       play [install|signin|signout]     Google's Play Store, with your Google account; install only sets it up
       config [<package>] [NAME=VALUE]...   show or change settings, for every app or for one
       settings [<package>]                the same on one screen, to look through and change
       stop <package>                     stop a running app (SIGTERM via its run.pid)\n\
       logs <package> [-n N]              show the last run's log\n\
       compat run [--out file.json] [--json] run every installed package on both engines, write compatibility matrix
       permissions <package>              show declared permissions + grant state
       grant <package> <permission>       grant a declared permission
       revoke <package> <permission>      revoke a granted permission\n\
       uninstall [--purge] <package>      remove package code (--purge also removes data)\n\
       window [--title T] [--width W] [--height H] [--seconds N] [--json]
                                          present an ALR window as a Wayland xdg-shell toplevel
       bench [--iterations N] [--out file.json] [--json] [--dex p] [--apk p]
                                          benchmark harness (p50/p95 + host/AOSP provenance)
       binder probe [--json]              mount binderfs in a user namespace and probe the Binder driver
       binder test [--json]               two-process Binder IPC: transaction, FD passing, death notification
       gpu probe [--json]                 host EGL + GLES2 render sanity probe (Phase 3)
       audio probe [--json]               host PipeWire capability probe (Phase 3)
       bionic --sysroot <dir> <program>   run a Bionic ELF from an extracted Android sysroot (native, no translation)
       art --sysroot <dir> [--lib <so>] <dex> <Class>  run a standalone DEX on the real Android 16 ART (dalvikvm64)
       framework setup [--sysroot <dir>] [--json]   bootstrap Bionic property area + Android 16 classpath exports
       framework probe [--sysroot <dir>] [--json]   boot app_process64/RuntimeInit + real framework.jar Log.i probe
       framework activity [--sysroot <dir>] <apk> [--activity <class>] [--window|--no-window] [--seconds N] [--json]
                                          boot real ActivityThread, launch the APK's launcher Activity, render its DecorView;
                                          presents a Wayland xdg-shell toplevel by default when WAYLAND_DISPLAY is set
       audit --root <root> [--src <dir>]... [--out <dir>] [--print]
                                          Phase 0 dependency inventory, profile closure, coverage
       version                            print version and phase"
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        println!("{}", usage());
        std::process::exit(2);
    }
    let command = args[0].as_str();
    if command == "__sysroot-init" || command == "__sysroot-exec" {
        let raw: Vec<String> = args[1..].to_vec();
        let res = if command == "__sysroot-init" { cmd_sysroot_init(&raw) } else { cmd_sysroot_exec(&raw) };
        if let Err(e) = res {
            eprintln!("alr: error: {e}");
            std::process::exit(1);
        }
        return;
    }
    if command == "__compile" {
        let result = args.get(1).ok_or_else(|| "usage: alr __compile PACKAGE".to_string()).and_then(|package| {
            let sysroot = default_sysroot().ok_or("no Android sysroot found")?;
            compile::command(&alr_root(), Path::new(&sysroot), package)
        });
        if let Err(e) = result {
            eprintln!("alr: error: {e}");
            std::process::exit(1);
        }
        return;
    }
    if command == "framework" {
        let fw_args: Vec<String> = args[1..].to_vec();
        let json = fw_args.iter().any(|a| a == "--json");
        if let Err(e) = cmd_framework(&fw_args, json) {
            eprintln!("alr: error: {e}");
            std::process::exit(1);
        }
        return;
    }
    if command == "bionic" || command == "art" {
        let positional_or_flags: Vec<String> = args[1..]
            .iter()
            .filter(|a| *a != "--json")
            .cloned()
            .collect();
        let json = args[1..].iter().any(|a| a == "--json");
        let _ = &positional_or_flags;
        let result = if command == "bionic" {
            cmd_bionic(&positional_or_flags, json)
        } else {
            cmd_art(&positional_or_flags, json)
        };
        if let Err(e) = result {
            eprintln!("alr: error: {e}");
            std::process::exit(1);
        }
        return;
    }
    if command == "compat" {
        let mut out: Option<String> = None;
        let mut json = false;
        let mut i = 1;
        let mut ok = false;
        while i < args.len() {
            match args[i].as_str() {
                "run" => ok = true,
                "--json" => json = true,
                "--out" => {
                    i += 1;
                    out = args.get(i).cloned();
                }
                other => {
                    eprintln!("alr: error: compat: unknown argument {other}");
                    std::process::exit(2);
                }
            }
            i += 1;
        }
        if !ok {
            eprintln!("usage: alr compat run [--out file.json] [--json]");
            std::process::exit(2);
        }
        if let Err(e) = cmd_compat_run(out.as_deref(), json) {
            eprintln!("alr: error: {e}");
            std::process::exit(1);
        }
        return;
    }
    if command == "bench" {
        let bench_args: Vec<String> = args[1..].iter().filter(|a| *a != "--json").cloned().collect();
        let json = args[1..].iter().any(|a| a == "--json");
        if let Err(e) = cmd_bench(&bench_args, json) {
            eprintln!("alr: error: {e}");
            std::process::exit(1);
        }
        return;
    }
    if command == "window" {
        let positional_window_flags: Vec<String> = args[1..].iter().filter(|a| *a != "--json").cloned().collect();
        let json = args[1..].iter().any(|a| a == "--json");
        if let Err(e) = cmd_window(&positional_window_flags, json) {
            eprintln!("alr: error: {e}");
            std::process::exit(1);
        }
        return;
    }
    if command == "audit" {
        if let Err(e) = cmd_audit(&args[1..]) {
            eprintln!("alr: error: {e}");
            std::process::exit(1);
        }
        return;
    }
    if command == "__binder-root" {
        let rep = binder_ipc::run_root();
        println!("{}", serde_json::to_string(&rep).unwrap_or_default());
        return;
    }
    if command == "__binder-side" {
        let role = args.get(1).cloned().unwrap_or_default();
        let dev = args.get(2).cloned().unwrap_or_default();
        binder_ipc::run_side(&role, &dev);
        return;
    }
    if command == "__binder-probe" {
        if let Err(e) = run_binder_probe_child() {
            eprintln!("alr: error: {e}");
            std::process::exit(1);
        }
        return;
    }
    // What the user set, as opposed to what this run is about to.
    let _ = LAUNCH_ENV.set(std::env::vars_os().map(|(k, _)| k).collect());
    let mut json = false;
    let mut purge = false;
    let mut isolate = false;
    let mut engine = String::new();
    let mut framework_options = Vec::new();
    let mut run_window = false;
    let mut enforce_perms: Option<bool> = None;
    let mut window_seconds = 2.0f32;
    let mut log_lines = 20usize;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json = true,
            "--purge" => purge = true,
            "--isolate" | "--sandbox" => isolate = true,
            "--engine" => {
                i += 1;
                engine = args.get(i).cloned().unwrap_or_default();
            }
            "--activity" | "--sysroot" if matches!(command, "run" | "play") => {
                if i + 1 >= args.len() || args[i + 1].starts_with("--") {
                    eprintln!("alr: {} requires a value", args[i]);
                    std::process::exit(1);
                }
                framework_options.extend_from_slice(&args[i..=i + 1]);
                i += 1;
            }
            "--no-window" | "--host-network" | "--audio" if matches!(command, "run" | "play") => framework_options.push(args[i].clone()),
            "--size" if matches!(command, "run" | "play") => {
                i += 1;
                framework_options.extend(["--size".into(), args.get(i).cloned().unwrap_or_default()]);
            }
            "--window" => {
                run_window = true;
                framework_options.push(args[i].clone());
            }
            "--enforce-permissions" => enforce_perms = Some(true),
            "--no-enforce-permissions" => enforce_perms = Some(false),
            "--seconds" => {
                i += 1;
                window_seconds = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(2.0);
                framework_options.extend(["--seconds".into(), args.get(i).cloned().unwrap_or_default()]);
            }
            "--splits" => {}
            "-n" => {
                i += 1;
                log_lines = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(20);
            }
            "-h" | "--help" => {
                println!("{}", usage());
                return;
            }
            other if other.starts_with("--root=") => {
                std::env::set_var("ALR_ROOT", &other["--root=".len()..]);
            }
            other => positional.push(other.to_string()),
        }
        i += 1;
    }
    if command == "run" && engine.is_empty() && !isolate && framework_ready() { engine = "framework".into(); }
    if engine.is_empty() { engine = "interpreter".into(); }
    if command == "run" && engine == "framework" {
        if let Err(e) = config::apply(positional.first().map_or("default", |p| p)) {
            eprintln!("alr: error: {e}");
            std::process::exit(1);
        }
    }
    // In the framework an app starts without its runtime permissions and is refused what needs them,
    // as on a phone. The other engines have nobody to refuse it later.
    let enforce_perms = enforce_perms.unwrap_or(engine != "framework");
    if matches!(command, "search" | "show" | "list" | "config" | "permissions" | "logs") {
        // `alr search notes | head` ends quietly, as other commands do.
        // SAFETY: before any other thread is started.
        unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL); }
    }
    let result = match command {
        "__google" => google::command(&positional),
        "play" => play::command(&positional, &framework_options),
        "config" => config::command(&positional),
        "settings" => cmd_settings(positional.first().map(String::as_str)),
        "doctor" => cmd_doctor(json),
        "inspect" => cmd_inspect(&positional, json),
        "install" => cmd_install(&positional, json),
        "list" => cmd_list(json),
        "search" => fdroid::search(&positional, json),
        "show" => match positional.first() {
            Some(p) => fdroid::show(p, json),
            None => Err("usage: alr show <app> [--json]".into()),
        },
        "update" => fdroid::update(&positional),
        "run" | "__worker" => match positional.first() {
            Some(p) if command == "run" && engine == "framework" =>
                run_installed_framework(p, &framework_options, json, enforce_perms).and_then(|_| match packages::next_app() {
                    // An app opened another one: this window has closed, that one starts.
                    Some(next) => {
                        use std::os::unix::process::CommandExt;
                        let mut c = std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
                        fresh(&mut c);
                        if next == microg::PACKAGE { c.args(["play", "signin"]); } else { c.args(["run", &next, "--engine", "framework"]); }
                        Err(format!("start {next}: {}", c.exec()))
                    }
                    None => Ok(()),
                }),
            Some(_) if framework_options.iter().any(|v| matches!(v.as_str(), "--activity" | "--sysroot" | "--size" | "--no-window" | "--host-network" | "--audio")) =>
                Err("--activity, --sysroot, --host-network, --audio and --no-window require --engine framework".into()),
            Some(p) => cmd_run(p, json, isolate, &engine, run_window, window_seconds, enforce_perms),
            None => Err("usage: alr run <package>".into()),
        },
        "grant" | "revoke" => match (positional.first(), positional.get(1)) {
            (Some(p), Some(perm)) => cmd_grant(p, perm, command == "grant"),
            _ => Err(format!("usage: alr {command} <package> <permission>")),
        },
        "gpu" => match positional.first().map(|s| s.as_str()) {
            Some("probe") => cmd_gpu_probe(json),
            _ => Err("usage: alr gpu probe [--json]".into()),
        },
        "audio" => match positional.first().map(|s| s.as_str()) {
            Some("probe") => cmd_audio_probe(json),
            _ => Err("usage: alr audio probe [--json]".into()),
        },
        "stop" => match positional.first() {
            Some(p) => cmd_stop(p),
            None => Err("usage: alr stop <package>".into()),
        },
        "binder" => match positional.first().map(|s| s.as_str()) {
            Some("probe") => cmd_binder_probe(json),
            Some("test") => cmd_binder_test(json),
            _ => Err("usage: alr binder probe|test [--json]".into()),
        },
        "logs" => match positional.first() {
            Some(p) => cmd_logs(p, log_lines),
            None => Err("usage: alr logs <package>".into()),
        },
        "permissions" => match positional.first() {
            Some(p) => cmd_permissions(p),
            None => Err("usage: alr permissions <package>".into()),
        },
        "uninstall" => match positional.first() {
            Some(p) => cmd_uninstall(p, purge),
            None => Err("usage: alr uninstall [--purge] <package>".into()),
        },
        "version" => {
            println!("alr {} ({})", env!("CARGO_PKG_VERSION"), PHASE);
            Ok(())
        }
        "help" => {
            println!("{}", usage());
            Ok(())
        }
        other => Err(format!("unknown command: {other}\n\n{}", usage())),
    };
    if let Err(e) = result {
        eprintln!("alr: error: {e}");
        std::process::exit(1);
    }
}

#[test]
fn qemu_cpu_defaults_to_a76_and_respects_overrides() {
    assert_eq!(qemu_args_with_cpu("", None), vec!["-cpu", "cortex-a76"]);
    assert_eq!(qemu_args_with_cpu("", Some("max")), vec!["-cpu", "max"]);
    assert_eq!(qemu_args_with_cpu("-tb-size 512M", None), vec!["-cpu", "cortex-a76", "-tb-size", "512M"]);
    assert_eq!(qemu_args_with_cpu("-cpu cortex-a72", Some("max")), vec!["-cpu", "cortex-a72"]);
    assert_eq!(qemu_args_with_cpu("", Some("  ")), vec!["-cpu", "cortex-a76"]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crash_is_told_in_one_line() {
        let log = |l: &[&str]| crash_reason(&l.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(log(&["1 E x early", "1 E ALRMini MiniRuntime failed (pid 16) a.B  at c.d(E:1) Caused by: f.G  at h.i(J:2)  ... 4 more \
Caused by: java.lang.NullPointerException: no entry  at k.l(M:3)  at n.o(P:4)  ... 19 more", "1 I Process Sending signal"]),
            "java.lang.NullPointerException: no entry at k.l(M:3)");
        assert_eq!(log(&["1 E libc fsetxattr failed to set", "1 I a fine", "1 E b broke"]), "1 E b broke");
        assert_eq!(log(&["1 I a fine"]), "nothing in its log says why");
    }

    #[test]
    fn log_packets_become_lines() {
        let packet = |id: u8, priority: u8| [&[id, 1, 0, 0, 0, 0, 0, 0, 0x65, 0xcd, 0x1d][..], &[priority], b"Tag\0two\nwords\0"].concat();
        let line = log_line(&packet(0, 5));
        assert!(line.ends_with(".500 W Tag two words"), "{line}");
        assert!(!log_line(&packet(2, 5)).contains(" W Tag"));
        assert_eq!(log_line(b"\0x\0"), "x");
        assert_eq!(log_line(b""), "");
        assert_eq!(without_tokens("getAuthToken: ya29.a0-b_c next x=aas_et/AK"), "getAuthToken: (token) next x=(token)");
    }
}
