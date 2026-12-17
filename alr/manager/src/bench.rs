//! Benchmark harness skeleton (`alr bench`) — PRD §11 measurement discipline: every
//! benchmark records host/kernel/distro/GPU/AOSP pin/runtime, runs N iterations and reports
//! p50/p95 + raw samples instead of a single average. It currently measures our own runtime
//! paths (absent the matched-AOSP/Waydroid reference baseline, which is a Phase 0 open item).

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Samples {
    pub iterations: usize,
    pub samples_ms: Vec<f64>,
    pub min_ms: f64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() as f64 - 1.0) * p).ceil() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

pub fn stats(mut samples: Vec<f64>) -> Samples {
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = samples.len();
    Samples {
        iterations: n,
        min_ms: samples.first().copied().unwrap_or(0.0),
        p50_ms: percentile(&samples, 0.50),
        p95_ms: percentile(&samples, 0.95),
        max_ms: samples.last().copied().unwrap_or(0.0),
        samples_ms: samples,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchEntry {
    pub name: String,
    pub workload: String,
    pub unit: String,
    pub result: Samples,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HostInfo {
    pub arch: String,
    pub kernel: String,
    pub distro: String,
    pub page_size: i64,
    pub cpu_model: String,
    pub gpu_vendor: Option<String>,
    pub gpu_device: Option<String>,
    pub wayland_display: Option<String>,
    pub desktop: Option<String>,
    pub hostname: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchReport {
    pub schema: String,
    pub generated_unix: u64,
    pub alr_version: String,
    pub aosp_baseline: String,
    pub host: HostInfo,
    pub sysroot: Option<String>,
    pub benchmarks: Vec<BenchEntry>,
    pub notes: Vec<String>,
}

pub struct BenchOpts {
    pub iterations: usize,
    pub dex: Option<String>,
    pub apk: Option<String>,
    pub sysroot: Option<String>,
}

fn read_trim(path: &str) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

pub fn host_info() -> HostInfo {
    let cpu = fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|t| {
            t.lines()
                .find(|l| l.starts_with("model name"))
                .and_then(|l| l.split(':').nth(1).map(|s| s.trim().to_string()))
        })
        .unwrap_or_else(|| "unknown".into());
    let mut gpu_vendor = None;
    let mut gpu_device = None;
    if let Ok(rd) = fs::read_dir("/sys/class/drm") {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("card") && !name.contains('-') {
                gpu_vendor = read_trim(&format!("{}/device/vendor", e.path().display()));
                gpu_device = read_trim(&format!("{}/device/device", e.path().display()));
                if gpu_vendor.is_some() {
                    break;
                }
            }
        }
    }
    let page = unsafe { sysconf_pagesize() };
    HostInfo {
        arch: std::env::consts::ARCH.into(),
        kernel: read_trim("/proc/sys/kernel/osrelease").unwrap_or_default(),
        distro: fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|t| {
                t.lines()
                    .find(|l| l.starts_with("PRETTY_NAME="))
                    .map(|l| l.trim_start_matches("PRETTY_NAME=").trim_matches('"').to_string())
            })
            .unwrap_or_else(|| "unknown".into()),
        page_size: page,
        cpu_model: cpu,
        gpu_vendor,
        gpu_device,
        wayland_display: std::env::var("WAYLAND_DISPLAY").ok(),
        desktop: std::env::var("XDG_CURRENT_DESKTOP").ok(),
        hostname: read_trim("/proc/sys/kernel/hostname"),
    }
}

extern "C" {
    fn sysconf(name: std::os::raw::c_int) -> std::os::raw::c_long;
}
unsafe fn sysconf_pagesize() -> i64 {
    sysconf(30) as i64
}

fn find_first(cands: &[PathBuf]) -> Option<PathBuf> {
    cands.iter().find(|p| p.exists()).cloned()
}

pub fn run(opts: &BenchOpts) -> Result<BenchReport, String> {
    let mut benches = Vec::new();
    let mut notes = Vec::new();
    let sysroot = opts
        .sysroot
        .clone()
        .or_else(crate::default_sysroot)
        .map(PathBuf::from);
    let iterations = opts.iterations.max(1).min(100);

    // 1. APK analysis (our own package/signature/ABI parser, in-process).
    let apk_path = opts
        .apk
        .clone()
        .map(PathBuf::from)
        .or_else(|| find_first(&[PathBuf::from("../demo/fixtures/hello-dex.apk"), PathBuf::from("demo/fixtures/hello-dex.apk"), PathBuf::from("../../demo/fixtures/hello-dex.apk")]));
    if let Some(apk) = apk_path {
        if apk.exists() {
            let mut samples = Vec::new();
            for _ in 0..iterations {
                let t = Instant::now();
                alr_apk::model::analyze_apk(&apk)?;
                samples.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            benches.push(BenchEntry {
                name: "apk-analyze".into(),
                workload: format!("analyze {} (ZIP+AXML+ARSC+DEX+ELF+v2 signature)", apk.display()),
                unit: "ms/op".into(),
                result: stats(samples),
                notes: "in-process, includes full v2 RSA verification".into(),
            });
        }
    } else {
        notes.push("apk-analyze skipped: no APK fixture found (use --apk)".into());
    }

    // 2/3. Sysroot-backed measurements (Bionic process start, real ART VF/exec + JNI).
    if let Some(sr) = &sysroot {
        if sr.join("system/bin").is_dir() {
            // bionic process start
            let cmd = vec![
                "/system/bin/linker64".to_string(),
                "/system/bin/toybox".to_string(),
                "true".to_string(),
            ];
            let mut samples = Vec::new();
            let mut err = None;
            for _ in 0..iterations {
                let t = Instant::now();
                match crate::run_in_sysroot_output(sr, &cmd) {
                    Ok(_) => samples.push(t.elapsed().as_secs_f64() * 1000.0),
                    Err(e) => {
                        err = Some(e);
                        break;
                    }
                }
            }
            if err.is_none() && !samples.is_empty() {
                benches.push(BenchEntry {
                    name: "bionic-startup".into(),
                    workload: "/system/bin/linker64 /system/bin/toybox true (Android 16 Bionic on host kernel)".into(),
                    unit: "ms/process".into(),
                    result: stats(samples),
                    notes: "includes userns/chroot setup of the sysroot runner; no translation".into(),
                });
            } else if let Some(e) = err {
                notes.push(format!("bionic-startup skipped: {e}"));
            }

            // DBT entries: ARM64 Android 16 under qemu-aarch64 (Phase 4 backend).
            if let Some(armsr) = crate::arm64_sysroot() {
                if armsr.join("system/bin").is_dir() && crate::qemu_for_sysroot(&armsr).is_some() {
                    let bold = vec![
                        "/system/bin/linker64".to_string(),
                        "/system/bin/toybox".to_string(),
                        "true".to_string(),
                    ];
                    let mut samples = Vec::new();
                    for _ in 0..iterations {
                        let t = Instant::now();
                        if crate::run_in_sysroot_output(&armsr, &bold).is_ok() {
                            samples.push(t.elapsed().as_secs_f64() * 1000.0);
                        }
                    }
                    if !samples.is_empty() {
                        benches.push(BenchEntry {
                            name: "bionic-arm64-dbt".into(),
                            workload: "ARM64 toybox under qemu-aarch64-static (Phase 4 DBT backend)".into(),
                            unit: "ms/process".into(),
                            result: stats(samples),
                            notes: "includes sysroot runner + qemu startup".into(),
                        });
                    }
                    let ddir = armsr.join("data/alr-run-bench");
                    if fs::create_dir_all(&ddir).is_ok() {
                        let hdex = find_first(&[
                            PathBuf::from("../demo/fixtures/HelloMain.dex"),
                            PathBuf::from("demo/fixtures/HelloMain.dex"),
                            PathBuf::from("../../demo/fixtures/HelloMain.dex"),
                        ]);
                        if let Some(hd) = hdex {
                            if fs::copy(&hd, ddir.join("HelloMain.dex")).is_ok() {
                                let cmd = vec![
                                    "/apex/com.android.art/bin/dalvikvm64".to_string(),
                                    "-cp".to_string(),
                                    "/data/alr-run-bench/HelloMain.dex".to_string(),
                                    "Hello".to_string(),
                                ];
                                let mut samples = Vec::new();
                                for _ in 0..iterations {
                                    let t = Instant::now();
                                    if crate::run_dalvik(&armsr, "bench-arm64", &cmd, &[], &[], None).is_ok() {
                                        samples.push(t.elapsed().as_secs_f64() * 1000.0);
                                    }
                                }
                                if !samples.is_empty() {
                                    benches.push(BenchEntry {
                                        name: "art-startup-arm64-dbt".into(),
                                        workload: "ARM64 dalvikvm64 + HelloMain.dex under qemu-aarch64-static".into(),
                                        unit: "ms/process".into(),
                                        result: stats(samples),
                                        notes: "whole-process DBT (ARM64 ART translated, sandboxed); compare with x86_64 art-startup".into(),
                                    });
                                }
                            }
                        }
                    }
                }
            }

            // ART process start + DEX execute (+ optional JNI)
            let dex = opts
                .dex
                .clone()
                .map(PathBuf::from)
                .or_else(|| find_first(&[PathBuf::from("../demo/fixtures/HelloMain.dex"), PathBuf::from("demo/fixtures/HelloMain.dex"), PathBuf::from("../../demo/fixtures/HelloMain.dex")]));
            if let Some(dex) = dex {
                if dex.exists() {
                    let run_dir = sr.join("data/alr-run-bench");
                    fs::create_dir_all(&run_dir).map_err(|e| e.to_string())?;
                    let name = dex.file_name().unwrap().to_string_lossy().to_string();
                    fs::copy(&dex, run_dir.join(&name)).map_err(|e| e.to_string())?;
                    let cmd = vec![
                        "/apex/com.android.art/bin/dalvikvm64".to_string(),
                        "-cp".to_string(),
                        format!("/data/alr-run-bench/{name}"),
                        "Hello".to_string(),
                    ];
                    let mut samples = Vec::new();
                    let mut err = None;
                    for _ in 0..iterations {
                        let t = Instant::now();
                        match crate::run_dalvik(sr, "bench-art", &cmd, &[], &[], None) {
                            Ok(_) => samples.push(t.elapsed().as_secs_f64() * 1000.0),
                            Err(e) => {
                                err = Some(e);
                                break;
                            }
                        }
                    }
                    if err.is_none() && !samples.is_empty() {
                        benches.push(BenchEntry {
                            name: "art-startup".into(),
                            workload: "dalvikvm64 -cp HelloMain.dex Hello (Android 16 ART boot + DEX verify + execute + exit, sandboxed)".into(),
                            unit: "ms/process".into(),
                            result: stats(samples),
                            notes: "no boot image in emulator sysroot -> interpreter/JIT startup; includes sandbox namespaces/chroot/seccomp setup".into(),
                        });
                    } else if let Some(e) = err {
                        notes.push(format!("art-startup skipped: {e}"));
                    }
                    // JNI variant: per-app library dir (never shared system/lib64)
                    let jni_dex = find_first(&[PathBuf::from("../demo/fixtures/HelloJni.dex"), PathBuf::from("demo/fixtures/HelloJni.dex"), PathBuf::from("../../demo/fixtures/HelloJni.dex")]);
                    let jni_lib = find_first(&[PathBuf::from("../demo/fixtures/jni/libhello.so"), PathBuf::from("demo/fixtures/jni/libhello.so"), PathBuf::from("../../demo/fixtures/jni/libhello.so")]);
                    if let (Some(jd), Some(jl)) = (jni_dex, jni_lib) {
                        let jn = jd.file_name().unwrap().to_string_lossy().to_string();
                        fs::copy(&jd, run_dir.join(&jn)).map_err(|e| e.to_string())?;
                        let lib_bytes = fs::read(&jl).map_err(|e| e.to_string())?;
                        let libs = vec![("libhello.so".to_string(), lib_bytes)];
                        let cmd = vec![
                            "/apex/com.android.art/bin/dalvikvm64".to_string(),
                            "-cp".to_string(),
                            format!("/data/alr-run-bench/{jn}"),
                            "Hello".to_string(),
                        ];
                        let mut samples = Vec::new();
                        let mut err = None;
                        for _ in 0..iterations {
                            let t = Instant::now();
                            match crate::run_dalvik(sr, "bench-art-jni", &cmd, &libs, &[], None) {
                                Ok(_) => samples.push(t.elapsed().as_secs_f64() * 1000.0),
                                Err(e) => {
                                    err = Some(e);
                                    break;
                                }
                            }
                        }
                        if err.is_none() && !samples.is_empty() {
                            benches.push(BenchEntry {
                                name: "art-jni-startup".into(),
                                workload: "dalvikvm64 + System.loadLibrary (Bionic linker) + JNI native method (sandboxed, per-app lib dir)".into(),
                                unit: "ms/process".into(),
                                result: stats(samples),
                                notes: "real ART + real Bionic linker loading a freestanding JNI .so from /data/alr-run/<key>/lib".into(),
                            });
                        } else if let Some(e) = err {
                            notes.push(format!("art-jni-startup skipped: {e}"));
                        }
                    } else {
                        notes.push("art-jni-startup skipped: HelloJni.dex / jni/libhello.so fixture not found".into());
                    }
                }
            } else {
                notes.push("art-startup skipped: HelloMain.dex fixture not found (use --dex)".into());
            }
        } else {
            notes.push(format!("sysroot-backed benchmarks skipped: {} has no system/bin", sr.display()));
        }
    } else {
        notes.push("sysroot-backed benchmarks skipped: no Android sysroot (run scripts/fetch-android16-sysroot.sh)".into());
    }

    if let (Some(native), Some(dbt)) = (
        benches.iter().find(|b| b.name == "art-startup"),
        benches.iter().find(|b| b.name == "art-startup-arm64-dbt"),
    ) {
        let ratio = if dbt.result.p50_ms > 0.0 { native.result.p50_ms / dbt.result.p50_ms * 100.0 } else { 0.0 };
        notes.push(format!(
            "translated / native art-startup p50: {:.1}% ({} ms native vs {} ms ARM64 DBT); PRD §11 translated-compute gate (>=50%) is for portable compute workloads, not process startup — suite TBD",
            ratio, native.result.p50_ms, dbt.result.p50_ms
        ));
    }
    notes.push("PRD §11 targets are proposed gates; these are absolute measurements of our own paths. The matched-AOSP/Waydroid reference baseline (Phase 0 open item) is not yet run.".into());

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Ok(BenchReport {
        schema: "alr-bench-v0".into(),
        generated_unix: now,
        alr_version: env!("CARGO_PKG_VERSION").into(),
        aosp_baseline: "android-16.0.0_r1".into(),
        host: host_info(),
        sysroot: sysroot.map(|p| p.display().to_string()),
        benchmarks: benches,
        notes,
    })
}

pub fn render_human(r: &BenchReport) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "alr bench {} | {} | kernel {} | {} | AOSP {} | pagesize {}\n",
        r.alr_version, r.host.distro, r.host.kernel, r.host.arch, r.aosp_baseline, r.host.page_size
    ));
    s.push_str(&format!(
        "cpu: {} | gpu: {:?}/{:?} | compositor: {:?}\n",
        r.host.cpu_model, r.host.gpu_vendor, r.host.gpu_device, r.host.desktop
    ));
    s.push_str(&format!("{:<18} {:>4} {:>10} {:>10} {:>10} {:>10}\n", "benchmark", "n", "p50 ms", "p95 ms", "min ms", "max ms"));
    for b in &r.benchmarks {
        s.push_str(&format!(
            "{:<18} {:>4} {:>10.2} {:>10.2} {:>10.2} {:>10.2}\n",
            b.name,
            b.result.iterations,
            b.result.p50_ms,
            b.result.p95_ms,
            b.result.min_ms,
            b.result.max_ms
        ));
    }
    for n in &r.notes {
        s.push_str(&format!("note: {n}\n"));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentile_and_stats_are_stable() {
        let s = stats(vec![5.0, 1.0, 3.0, 2.0, 4.0]);
        assert_eq!(s.iterations, 5);
        assert_eq!(s.min_ms, 1.0);
        assert_eq!(s.max_ms, 5.0);
        assert_eq!(s.p50_ms, 3.0);
        assert_eq!(s.p95_ms, 5.0);
        assert_eq!(s.samples_ms, vec![1.0, 2.0, 3.0, 4.0, 5.0]);
    }
}
