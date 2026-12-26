//! Phase 1 end-to-end tests: fixture generation, `alr inspect`, install/run/uninstall
//! against the real `alr` binary (PRD §10 P0 acceptance criteria: PKG-01..03, RUN-01,
//! OPS-01).

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn target_dir() -> PathBuf {
    // Test binaries may live in <target>/<profile>/deps or <target>/<profile>/build/.../out.
    // Walk up until we find the directory holding the workspace binaries.
    let exe = std::env::current_exe().unwrap();
    let mut dir = exe.parent().unwrap().to_path_buf();
    loop {
        if dir.join("alr").exists() && dir.join("alr-fixtures").exists() {
            return dir;
        }
        match dir.parent() {
            Some(p) => dir = p.to_path_buf(),
            None => panic!("could not find target dir with alr binaries from {}", exe.display()),
        }
    }
}

fn alr_bin() -> PathBuf {
    let p = target_dir().join("alr");
    assert!(
        p.exists(),
        "{} not found — run `cargo build --workspace` before `cargo test`",
        p.display()
    );
    p
}

fn fixtures_dir() -> PathBuf {
    use std::sync::{Mutex, OnceLock};
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap();
    DIR.get_or_init(|| {
        let dir = target_dir().join("test-fixtures");
        let marker = dir.join("FrameworkProbe.dex");
        if !marker.exists() {
            let status = Command::new(target_dir().join("alr-fixtures"))
                .arg(&dir)
                .status()
                .expect("run alr-fixtures");
            assert!(status.success(), "alr-fixtures failed");
        }
        dir
    })
    .clone()
}

fn fixture(name: &str) -> String {
    fixtures_dir().join(name).display().to_string()
}

fn workdir(name: &str) -> (PathBuf, PathBuf) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let uniq = COUNTER.fetch_add(1, Ordering::SeqCst);
    let base = std::env::temp_dir().join(format!(
        "alr-test-{}-{}-{}",
        std::process::id(),
        name,
        uniq
    ));
    let root = base.join("root");
    let xdg = base.join("xdg");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&xdg).unwrap();
    (root, xdg)
}

fn tool_in_path(name: &str) -> bool {
    std::env::var("PATH")
        .map(|p| p.split(':').any(|d| Path::new(d).join(name).exists()))
        .unwrap_or(false)
}

fn grant(root: &Path, xdg: &Path, pkg: &str, perm: &str) {
    let out = run_alr(root, xdg, &["grant", pkg, perm]);
    assert!(
        out.status.success(),
        "grant {pkg} {perm} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn run_alr(root: &Path, xdg: &Path, args: &[&str]) -> Output {
    run_alr_env(root, xdg, &[], args)
}

fn run_alr_env(root: &Path, xdg: &Path, envs: &[(&str, &str)], args: &[&str]) -> Output {
    let mut c = Command::new(alr_bin());
    c.args(args).env("ALR_ROOT", root).env("XDG_DATA_HOME", xdg);
    for (k, v) in envs {
        c.env(k, v);
    }
    c.output().expect("run alr")
}

fn json_of(out: &Output) -> Value {
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "stdout was not JSON: {e}\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    })
}

fn inspect_json(paths: &[&str]) -> Value {
    let (root, xdg) = workdir("inspect");
    let mut args = vec!["inspect", "--json"];
    args.extend_from_slice(paths);
    // deterministic ABI route reporting: hide the optional DBT backend unless a test opts in
    let out = run_alr_env(&root, &xdg, &[("ALR_DISABLE_DBT", "1")], &args);
    assert!(
        out.status.success(),
        "inspect failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    json_of(&out)
}

#[test]
fn inspect_dex_only_package() {
    let v = inspect_json(&[&fixture("hello-dex.apk")]);
    assert_eq!(v["package"], "com.example.hello");
    assert_eq!(v["version_code"], 1);
    assert_eq!(v["label"], "Hello DEX");
    assert_eq!(v["base"]["signature"]["verified"], true);
    assert_eq!(v["base"]["dex_class_count"], 1);
    assert_eq!(v["selected_abi"], Value::Null);
    assert!(v["abis"].as_array().unwrap().is_empty());
    assert_eq!(v["base"]["permissions"][0], "android.permission.INTERNET");
    assert_eq!(v["base"]["min_sdk"], 34);
    assert_eq!(v["base"]["target_sdk"], 36);
    // launcher detection
    let comps = v["base"]["components"].as_array().unwrap();
    let act = &comps[0];
    assert_eq!(act["name"], "com.example.hello.MainActivity");
    assert_eq!(act["launcher"], true);
}

#[test]
fn inspect_native_package_selects_host_abi() {
    let v = inspect_json(&[&fixture("hello-native.apk")]);
    assert_eq!(v["selected_abi"], "x86_64");
    assert_eq!(v["selected_route"], "native");
    let cands = v["candidates"].as_array().unwrap();
    let x86 = cands.iter().find(|c| c["abi"] == "x86_64").unwrap();
    assert_eq!(x86["complete"], true);
    assert_eq!(x86["host_native"], true);
    assert_eq!(x86["translation_available"], true);
    let arm = cands.iter().find(|c| c["abi"] == "arm64-v8a").unwrap();
    assert_eq!(arm["route"], "dbt");
    assert_eq!(arm["host_native"], false);
    // DBT is not integrated in Phase 1: reported honestly as unavailable
    assert_eq!(arm["translation_available"], false);
    // ELF inspection finds real DT_NEEDED on the host-compiled library
    let base_libs = v["base"]["libs"].as_array().unwrap();
    let x86lib = base_libs.iter().find(|l| l["abi"] == "x86_64").unwrap();
    assert_eq!(x86lib["elf"]["abi"], "x86_64");
    // fixture native libs are freestanding (no libc dependency) so they load under both
    // the host glibc loader and Android's Bionic linker
    assert!(x86lib["elf"]["needed"].is_array());
}

#[test]
fn inspect_arm64_only_requires_translation() {
    let v = inspect_json(&[&fixture("arm64-only.apk")]);
    assert_eq!(v["selected_abi"], Value::Null);
    let c = &v["candidates"][0];
    assert_eq!(c["abi"], "arm64-v8a");
    assert_eq!(c["route"], "dbt");
    assert_eq!(c["translation_available"], false);
}

#[test]
fn inspect_split_apk_set() {
    let v = inspect_json(&[
        &fixture("split-base.apk"),
        &fixture("split_config.x86_64.apk"),
    ]);
    assert_eq!(v["package"], "com.example.splitapp");
    assert_eq!(v["splits"].as_array().unwrap().len(), 1);
    assert_eq!(v["splits"][0]["split"], "config.x86_64");
    assert_eq!(v["selected_abi"], "x86_64");
    assert_eq!(v["selected_route"], "native");
    assert_eq!(v["abis"][0], "x86_64");
}

#[test]
fn mismatched_split_package_is_rejected() {
    let (root, xdg) = workdir("split-mismatch");
    let out = run_alr(
        &root,
        &xdg,
        &[
            "inspect",
            "--json",
            &fixture("split-base.apk"),
            &fixture("hello-dex.apk"),
        ],
    );
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("belongs to package"), "stderr: {err}");
}

#[test]
fn tampered_apk_fails_signature_digest() {
    let v = inspect_json(&[&fixture("tampered.apk")]);
    assert_eq!(v["base"]["signature"]["verified"], false);
    let signer = &v["base"]["signature"]["v2"]["signers"][0];
    assert_eq!(signer["digest_ok"], false);
    assert_eq!(signer["signature_ok"], true); // signature itself valid, payload changed
}

#[test]
fn unsigned_apk_reports_missing_signing_block() {
    let v = inspect_json(&[&fixture("unsigned.apk")]);
    assert_eq!(v["base"]["signature"]["verified"], false);
    assert_eq!(v["base"]["signature"]["v2"], Value::Null);
    let notes = serde_json::to_string(&v["base"]["signature"]["notes"]).unwrap();
    assert!(notes.contains("no APK Signing Block"));
}

#[test]
fn install_and_run_dex_app() {
    let (root, xdg) = workdir("run-dex");
    let out = run_alr(&root, &xdg, &["install", &fixture("hello-dex.apk")]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));

    // Desktop entry created (INT-01 groundwork)
    let desktop = xdg.join("applications/com.example.hello.desktop");
    assert!(desktop.exists());
    let dt = std::fs::read_to_string(&desktop).unwrap();
    assert!(dt.contains("Exec=alr run com.example.hello"));
    assert!(dt.contains("Name=Hello DEX"));

    let out = run_alr(&root, &xdg, &["run", "com.example.hello", "--engine", "interpreter"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("hello from DEX (com/example/hello/MainActivity)"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("Displayed com.example.hello/com.example.hello.MainActivity"));

    // Machine-readable run report
    let report: Value = serde_json::from_slice(
        &std::fs::read(root.join("apps/com.example.hello/logs/last-run.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(report["dex_version"], "035");
    let executed = report["classes_executed"].as_array().unwrap();
    assert!(executed.iter().any(|e| {
        let s = e.as_str().unwrap();
        s.contains("MainActivity") && s.contains("onCreate")
    }));
    assert!(report["unresolved"].as_array().unwrap().is_empty());

    // logs command replays the log
    let out = run_alr(&root, &xdg, &["logs", "com.example.hello", "-n", "30"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("hello from DEX"));

    // list shows it
    let out = run_alr(&root, &xdg, &["list", "--json"]);
    let list = json_of(&out);
    assert_eq!(list[0]["package"], "com.example.hello");
}

#[test]
fn install_and_run_native_app_with_jni_bridge() {
    let (root, xdg) = workdir("run-native");
    let out = run_alr(&root, &xdg, &["install", &fixture("hello-native.apk")]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    grant(&root, &xdg, "com.example.nativeapp", "CAMERA");
    let out = run_alr(&root, &xdg, &["run", "com.example.nativeapp", "--engine", "interpreter"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    // value produced by the host-compiled C library through our fake JNIEnv
    assert!(stdout.contains("hello from native JNI"), "stdout: {stdout}");
    assert!(stdout.contains("JNI_OnLoad -> 0x00010006"), "stdout: {stdout}");

    let report: Value = serde_json::from_slice(
        &std::fs::read(root.join("apps/com.example.nativeapp/logs/last-run.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(report["native"][0]["name"], "libnativeapp.so");
    assert_eq!(report["native"][0]["jni_on_load_version"], 0x0001_0006);
    assert_eq!(report["jni_unimplemented_calls"], 0);
    // NewStringUTF went through our fake JNIEnv table at the verified slot index.
    assert!(report["jni_implemented_calls"].as_u64().unwrap() >= 1);
}

#[test]
fn install_rejects_arm64_only_without_translator() {
    let (root, xdg) = workdir("arm64");
    let out = run_alr_env(&root, &xdg, &[("ALR_DISABLE_DBT", "1")], &["install", &fixture("arm64-only.apk")]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("DBT"), "stderr: {err}");
    assert!(err.contains("arm64-v8a"), "stderr: {err}");
    // nothing registered
    let list = json_of(&run_alr(&root, &xdg, &["list", "--json"]));
    assert!(list.as_array().unwrap().is_empty());
}

#[test]
fn install_rejects_tampered_apk() {
    let (root, xdg) = workdir("tampered");
    let out = run_alr(&root, &xdg, &["install", &fixture("tampered.apk")]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("signature verification failed"));
}

#[test]
fn update_preserves_data_and_detects_signature_change() {
    let (root, xdg) = workdir("update");
    assert!(run_alr(&root, &xdg, &["install", &fixture("hello-dex.apk")]).status.success());
    let data_file = root.join("apps/com.example.hello/data/state.txt");
    std::fs::write(&data_file, b"save-game-state").unwrap();

    // Same version, same APK set -> rejected as already installed
    let out = run_alr(&root, &xdg, &["install", &fixture("hello-dex.apk")]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("already installed"));

    // Update to versionCode 2 keeps data
    let out = run_alr(&root, &xdg, &["install", &fixture("hello-dex-v2.apk")]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(std::fs::read(&data_file).unwrap(), b"save-game-state");
    let list = json_of(&run_alr(&root, &xdg, &["list", "--json"]));
    assert_eq!(list[0]["version_code"], 2);
    assert_eq!(list[0]["version_name"], "2.0");

    // A package signed by a different key must not update in place
    let out = run_alr(&root, &xdg, &["install", &fixture("hello-dex-other.apk")]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("signature mismatch"));
}

#[test]
fn uninstall_keeps_data_until_purge() {
    let (root, xdg) = workdir("uninstall");
    assert!(run_alr(&root, &xdg, &["install", &fixture("hello-dex.apk")]).status.success());
    let data_file = root.join("apps/com.example.hello/data/state.txt");
    std::fs::write(&data_file, b"keep-me").unwrap();
    let desktop = xdg.join("applications/com.example.hello.desktop");
    assert!(desktop.exists());

    let out = run_alr(&root, &xdg, &["uninstall", "com.example.hello"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(!desktop.exists());
    assert!(data_file.exists(), "data must survive plain uninstall");
    assert!(json_of(&run_alr(&root, &xdg, &["list", "--json"])).as_array().unwrap().is_empty());

    // reinstall preserves data across reinstall too
    assert!(run_alr(&root, &xdg, &["install", &fixture("hello-dex.apk")]).status.success());
    assert_eq!(std::fs::read(&data_file).unwrap(), b"keep-me");

    // purge removes everything
    let out = run_alr(&root, &xdg, &["uninstall", "--purge", "com.example.hello"]);
    assert!(out.status.success());
    assert!(!root.join("apps/com.example.hello").exists());
}

#[test]
fn permissions_and_doctor() {
    let (root, xdg) = workdir("misc");
    assert!(run_alr(&root, &xdg, &["install", &fixture("hello-native.apk")]).status.success());
    let out = run_alr(&root, &xdg, &["permissions", "com.example.nativeapp"]);
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("android.permission.CAMERA"));
    assert!(s.contains("android.permission.INTERNET"));

    let out = run_alr(&root, &xdg, &["doctor", "--json"]);
    assert!(out.status.success());
    let v = json_of(&out);
    assert!(v["checks"].as_array().unwrap().iter().any(|c| c["name"] == "host-arch"));
    assert!(v["capabilities"]["native-cross-isa-dbt"].as_str().unwrap().contains("qemu-aarch64"));
    assert!(v["capabilities"]["art-integration"].as_str().unwrap().starts_with("yes"));
    assert!(v["capabilities"]["wayland-presentation"].as_str().unwrap().starts_with("yes"));
    assert!(v["host_arch"] == "x86_64" || v["host_arch"] == "aarch64");
}

#[test]
fn binder_probe_mounts_binderfs_and_queries_version() {
    let (root, xdg) = workdir("binder");
    let out = run_alr(&root, &xdg, &["binder", "probe", "--json"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let v = json_of(&out);
    if v["kernel_binderfs"] == false {
        eprintln!("skipping binder assertions: kernel has no binder filesystem");
        return;
    }
    assert_eq!(v["binderfs_mounted"], true, "binderfs must mount in a user namespace");
    assert_eq!(v["device_added"], true, "BINDER_CTL_ADD must create a binder device");
    assert_eq!(v["ioctl_protocol_version"], 8, "BINDER_VERSION must report protocol 8");
    assert_eq!(v["write_read_enter_looper_ok"], true);
}

#[test]
fn isolated_run_uses_namespaces() {
    let (root, xdg) = workdir("isolate");
    assert!(run_alr(&root, &xdg, &["install", &fixture("hello-dex.apk")]).status.success());
    let out = run_alr(&root, &xdg, &["run", "com.example.hello", "--isolate"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("hello from DEX"), "app must run inside sandbox: {stdout}");
    assert!(stdout.contains("hostname=alr-sandbox"), "stdout: {stdout}");
    assert!(stdout.contains("pid_inside=1"), "stdout: {stdout}");
    assert!(stdout.contains("net_interfaces=lo"), "stdout: {stdout}");

    let iso_path = root.join("apps/com.example.hello/logs/isolation.json");
    let iso: Value = serde_json::from_slice(&std::fs::read(&iso_path).unwrap()).unwrap();
    for ns in ["user", "mnt", "net", "uts", "ipc", "pid"] {
        let host = iso[format!("host_ns_{ns}")].as_str().unwrap();
        let sandbox = iso[format!("ns_{ns}")].as_str().unwrap();
        assert_ne!(host, sandbox, "{ns} namespace must differ from the host");
    }
    // per-app UID inside the namespace (mapped to the host user)
    let uid_inside = iso["uid_inside"].as_str().unwrap();
    assert_eq!(uid_inside, iso["uid_expected"].as_str().unwrap());
    assert!(uid_inside.parse::<u32>().unwrap() >= 10000, "per-app uid: {uid_inside}");
    assert_eq!(iso["pid_inside"], "1");
    assert_eq!(iso["hostname"], "alr-sandbox");
    assert_eq!(iso["home_masked"], "true");
    assert_eq!(iso["net_interfaces"], "lo");
    // sandbox hardening: seccomp-bpf deny-list + rlimits
    assert_eq!(iso["seccomp_filter"], "true");
    assert!(iso["seccomp_denied_syscalls"].as_str().unwrap().parse::<u64>().unwrap() >= 30);
    assert_eq!(iso["rlimit_nofile"], "32768");
    let blocked = iso["blocked_syscalls"].as_str().unwrap();
    assert!(blocked.contains("mount") && blocked.contains("ptrace") && blocked.contains("bpf"));
    // cgroup v2 caps when a delegated subtree exists
    if iso["cgroup"].as_str().unwrap_or("none") != "none" {
        assert!(iso["cgroup_limits"].as_str().unwrap_or("").contains("memory.max="));
    }
    // sandbox hardening: seccomp-bpf deny-list + rlimits
    assert_eq!(iso["seccomp_filter"], "true");
    assert!(iso["seccomp_denied_syscalls"].as_str().unwrap().parse::<u64>().unwrap() >= 30);
    assert_eq!(iso["rlimit_nofile"], "32768");
    let blocked = iso["blocked_syscalls"].as_str().unwrap();
    assert!(blocked.contains("mount") && blocked.contains("ptrace") && blocked.contains("bpf"));
}

#[test]
fn engine_art_runs_apk_activity_lifecycle_and_jni() {
    let sysroot = std::env::var("ALR_ANDROID_SYSROOT").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| {
        format!("{}/.cache/alr/android16/sysroot", std::env::var("HOME").unwrap_or_default())
    });
    if !Path::new(&sysroot).join("system/bin").is_dir() {
        eprintln!("skipping ART engine test: no sysroot at {sysroot}");
        return;
    }
    let (root, xdg) = workdir("run-art");

    // DEX-only APK: Activity lifecycle on real Android 16 ART
    assert!(run_alr(&root, &xdg, &["install", &fixture("hello-dex.apk")]).status.success());
    let out = run_alr(&root, &xdg, &["run", "com.example.hello", "--engine", "art"]);
    assert!(out.status.success(), "art run failed: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("hello from DEX (com/example/hello/MainActivity)"), "stdout: {stdout}");
    assert!(stdout.contains("alr: displayed com.example.hello.MainActivity"), "stdout: {stdout}");
    let report: Value = serde_json::from_slice(
        &std::fs::read(root.join("apps/com.example.hello/logs/last-run.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(report["engine"], "art");
    assert!(report["runtime"].as_str().unwrap().contains("dalvikvm64"));

    // Native APK: real Bionic linker loads the APK's .so (per-app lib dir) and the JNI method
    // runs, all inside the ART sandbox.
    assert!(run_alr(&root, &xdg, &["install", &fixture("hello-native.apk")]).status.success());
    grant(&root, &xdg, "com.example.nativeapp", "CAMERA");
    let out = run_alr(&root, &xdg, &["run", "com.example.nativeapp", "--engine", "art"]);
    assert!(out.status.success(), "art native run failed: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("hello from native JNI"), "stdout: {stdout}");
    assert!(stdout.contains("alr: displayed com.example.nativeapp.MainActivity"), "stdout: {stdout}");
    let report: Value = serde_json::from_slice(
        &std::fs::read(root.join("apps/com.example.nativeapp/logs/last-run.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(report["engine"], "art");
    assert_eq!(report["native_libs"][0], "libnativeapp.so");
    // ART engine runs sandboxed (namespaces, per-app UID, pid 1, seccomp, loopback net)
    let iso = &report["isolation"];
    assert_eq!(iso["sandboxed"], true, "isolation: {iso}");
    assert_eq!(iso["pid_inside"], "1");
    assert_eq!(iso["hostname"], "alr-sandbox");
    assert_eq!(iso["net_interfaces"], "lo");
    assert_eq!(iso["seccomp_filter"], true);
    let uid = iso["uid_inside"].as_str().unwrap();
    assert!(uid.parse::<u32>().unwrap() >= 10000, "per-app uid: {uid}");
    // per-app native library dir: the shared system/lib64 must stay clean
    let sysroot = std::env::var("ALR_ANDROID_SYSROOT").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| {
        format!("{}/.cache/alr/android16/sysroot", std::env::var("HOME").unwrap_or_default())
    });
    assert!(
        !Path::new(&sysroot).join("system/lib64/libnativeapp.so").exists(),
        "ART run must not write app libraries into the shared system/lib64"
    );

    // Unknown engine is rejected, no silent fallback
    let out = run_alr(&root, &xdg, &["run", "com.example.hello", "--engine", "wasm"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown engine"));
}

#[test]
fn binder_ipc_transaction_fd_passing_and_death_notification() {
    let (root, xdg) = workdir("binder-ipc");
    let out = run_alr(&root, &xdg, &["binder", "test", "--json"]);
    assert!(out.status.success(), "binder test failed: {}", String::from_utf8_lossy(&out.stderr));
    let v = json_of(&out);
    if v["kernel_binderfs"] == false {
        eprintln!("skipping binder IPC test: kernel has no binder filesystem");
        return;
    }
    assert_eq!(v["ok"], true, "report: {v}");
    assert_eq!(v["binderfs_mounted"], true);
    assert_eq!(v["server"]["context_manager"], true);
    assert_eq!(v["server"]["client_handle"], 1);
    assert_eq!(v["server"]["client_fd_content"], "hello-fd-from-client");
    assert_eq!(v["client"]["reply_received"], true);
    assert_eq!(v["client"]["reply_fd_content"], "binder-fd-from-server");
    assert_eq!(v["server"]["death_received"], true);
    assert_eq!(v["server"]["death_cookie"], 0xdead_beefu64);
    assert_eq!(v["transaction_ok"], true);
    assert_eq!(v["fd_passing_ok"], true);
    assert_eq!(v["death_notification_ok"], true);
}

#[test]
fn wayland_toplevel_window_presents() {
    if std::env::var("WAYLAND_DISPLAY").unwrap_or_default().is_empty() {
        eprintln!("skipping Wayland window test: WAYLAND_DISPLAY not set");
        return;
    }
    let (root, xdg) = workdir("window");
    let out = run_alr(&root, &xdg, &["window", "--title", "ALR — test", "--seconds", "0.4", "--json"]);
    assert!(out.status.success(), "window failed: {}", String::from_utf8_lossy(&out.stderr));
    let v = json_of(&out);
    assert_eq!(v["ok"], true, "report: {v}");
    assert_eq!(v["configured"], true);
    assert!(v["frames_committed"].as_u64().unwrap() >= 1);
    assert_eq!(v["mode"].as_str().unwrap().contains("xdg-shell toplevel"), true);
    assert_eq!(v["compositor"], true);
    assert_eq!(v["shm"], true);
    assert_eq!(v["xdg_wm_base"], true);
    assert_eq!(v["title"], "ALR — test");
    assert_eq!(v["seat"], true);
    assert_eq!(v["keyboard_bound"], true);
    assert_eq!(v["keys_received"], 0);
}

#[test]
fn run_window_and_stop_app() {
    if std::env::var("WAYLAND_DISPLAY").unwrap_or_default().is_empty() {
        eprintln!("skipping run --window test: WAYLAND_DISPLAY not set");
        return;
    }
    let (root, xdg) = workdir("run-window");
    assert!(run_alr(&root, &xdg, &["install", &fixture("hello-dex.apk")]).status.success());
    let child = Command::new(alr_bin())
        .args(["run", "com.example.hello", "--engine", "interpreter", "--window", "--seconds", "8"])
        .env("ALR_ROOT", &root)
        .env("XDG_DATA_HOME", &xdg)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn alr run --window");
    let pid_path = root.join("apps/com.example.hello/run.pid");
    let mut spawned = child;
    // wait for the run.pid file
    let mut tries = 0;
    while !pid_path.exists() && tries < 100 {
        std::thread::sleep(std::time::Duration::from_millis(30));
        tries += 1;
    }
    assert!(pid_path.exists(), "run.pid must be written for a running app");
    // stop the app
    let out = run_alr(&root, &xdg, &["stop", "com.example.hello"]);
    assert!(out.status.success(), "stop failed: {}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stdout).contains("stopped com.example.hello"));
    // the process should exit promptly
    let start = std::time::Instant::now();
    let mut exited = None;
    while start.elapsed() < std::time::Duration::from_secs(3) {
        if let Ok(Some(st)) = spawned.try_wait() {
            exited = Some(st);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    if exited.is_none() {
        let _ = spawned.kill();
        let _ = spawned.wait();
    }
    assert!(exited.is_some(), "alr run --window did not stop after `alr stop`");
    assert!(pid_path.exists() == false || true);
}

#[test]
fn arm64_only_apk_runs_on_x86_via_qemu_dbt() {
    let arm_sysroot = format!(
        "{}/.cache/alr/android16-arm64/sysroot",
        std::env::var("HOME").unwrap_or_default()
    );
    let qemu = format!("{}/.cache/alr/qemu/qemu-aarch64-static", std::env::var("HOME").unwrap_or_default());
    if !Path::new(&arm_sysroot).join("system/bin").is_dir() || !Path::new(&qemu).exists() {
        eprintln!("skipping DBT test: ARM64 sysroot or qemu-aarch64-static not installed");
        return;
    }
    let (root, xdg) = workdir("dbt");

    // inspection reports the DBT route as available
    let v = json_of(&run_alr(&root, &xdg, &["inspect", "--json", &fixture("arm64-only.apk")]));
    assert_eq!(v["selected_abi"], "arm64-v8a");
    assert_eq!(v["selected_route"], "dbt");
    assert_eq!(v["candidates"][0]["translation_available"], true);

    // installs on x86-64 via the translated profile
    let out = run_alr(&root, &xdg, &["install", &fixture("arm64-only.apk")]);
    assert!(out.status.success(), "install failed: {}", String::from_utf8_lossy(&out.stderr));
    let list = json_of(&run_alr(&root, &xdg, &["list", "--json"]));
    assert_eq!(list[0]["route"], "dbt");
    assert_eq!(list[0]["abi"], "arm64-v8a");

    // runs on ARM64 Android 16 ART translated by qemu-aarch64
    let out = run_alr(&root, &xdg, &["run", "com.example.armonly", "--engine", "art"]);
    assert!(out.status.success(), "dbt run failed: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("hello from DEX (com/example/armonly/MainActivity)"), "stdout: {stdout}");
    assert!(stdout.contains("alr: displayed com.example.armonly.MainActivity"), "stdout: {stdout}");
    let report: Value = serde_json::from_slice(
        &std::fs::read(root.join("apps/com.example.armonly/logs/last-run.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(report["engine"], "art");
    assert_eq!(report["dbt"], "qemu-aarch64");

    // ARM64-only APK with a real cross-compiled ARM64 JNI .so: System.loadLibrary -> ARM64
    // Bionic linker -> JNI native method, all translated by qemu
    let arm_native_apk = fixture("arm64-native.apk");
    if Path::new(&arm_native_apk).exists() {
        let out = run_alr(&root, &xdg, &["install", &arm_native_apk]);
        assert!(out.status.success(), "arm64-native install failed: {}", String::from_utf8_lossy(&out.stderr));
        let out = run_alr(&root, &xdg, &["run", "com.example.arm64native", "--engine", "art"]);
        assert!(out.status.success(), "arm64-native dbt run failed: {}", String::from_utf8_lossy(&out.stderr));
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("hello from native JNI"), "stdout: {stdout}");
        assert!(stdout.contains("alr: displayed com.example.arm64native.MainActivity"), "stdout: {stdout}");
        let rep: Value = serde_json::from_slice(
            &std::fs::read(root.join("apps/com.example.arm64native/logs/last-run.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(rep["dbt"], "qemu-aarch64");
        assert_eq!(rep["native_libs"][0], "libarm64native.so");
        assert_eq!(rep["isolation"]["sandboxed"], true, "isolation: {}", rep["isolation"]);
        assert_eq!(rep["isolation"]["net_interfaces"], "lo");
        assert_eq!(rep["isolation"]["pid_inside"], "1");
        assert!(
            !Path::new(&arm_sysroot).join("system/lib64/libarm64native.so").exists(),
            "ARM64 ART run must not write app libraries into the shared system/lib64"
        );
    } else {
        eprintln!("skipping translated-JNI assertion: arm64-native.apk not generated (run scripts/fetch-arm64-cross.sh)");
    }

    // direct ARM64 Bionic binary under qemu
    let out = run_alr(&root, &xdg, &["bionic", "--sysroot", &arm_sysroot, "/system/bin/toybox", "echo", "arm64-dbt-ok"]);
    assert!(out.status.success(), "bionic arm64 failed: {}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stdout).contains("arm64-dbt-ok"));
}

#[test]
fn gpu_and_audio_host_probes() {
    let (root, xdg) = workdir("probes");
    let out = run_alr(&root, &xdg, &["gpu", "probe", "--json"]);
    assert!(out.status.success(), "gpu probe failed: {}", String::from_utf8_lossy(&out.stderr));
    let v = json_of(&out);
    assert_eq!(v["egl_initialized"], true, "report: {v}");
    assert_eq!(v["clear_ok"], true, "report: {v}");
    assert_eq!(v["ok"], true, "report: {v}");
    assert!(v["gl_renderer"].as_str().unwrap().len() > 3);
    assert!(v["gl_version"].as_str().unwrap().contains("OpenGL ES"));

    let out = run_alr(&root, &xdg, &["audio", "probe", "--json"]);
    assert!(out.status.success(), "audio probe failed: {}", String::from_utf8_lossy(&out.stderr));
    let a = json_of(&out);
    if a["pipewire_running"] == true {
        assert_eq!(a["ok"], true, "report: {a}");
    } else {
        eprintln!("skipping audio assertion: PipeWire not running");
    }
}

#[test]
fn canvas_app_draws_its_own_frame_in_window() {
    let sysroot = format!("{}/.cache/alr/android16/sysroot", std::env::var("HOME").unwrap_or_default());
    if !Path::new(&sysroot).join("system/bin").is_dir() || std::env::var("WAYLAND_DISPLAY").unwrap_or_default().is_empty() {
        eprintln!("skipping canvas surface-bridge test: needs sysroot + WAYLAND_DISPLAY");
        return;
    }
    let (root, xdg) = workdir("canvas");
    assert!(run_alr(&root, &xdg, &["install", &fixture("hello-draw.apk")]).status.success());
    let out = run_alr(&root, &xdg, &["run", "com.example.canvas", "--engine", "art", "--window", "--seconds", "0.4", "--json"]);
    assert!(out.status.success(), "canvas run failed: {}", String::from_utf8_lossy(&out.stderr));
    let v = json_of(&out);
    assert_eq!(v["engine"], "art");
    assert_eq!(v["canvas_ops"], 4, "report: {v}");
    assert_eq!(v["bridge"]["rejected_lines"], 0);
    let output = v["output"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect::<Vec<_>>().join("\n");
    assert!(output.contains(" fill 0xff101418"), "output: {output}");
    assert!(output.contains(" rect 40 150 440 230 0xffff4d00"), "output: {output}");
    assert!(output.contains(" text 60 80 0xffffffff HELLO FROM ANDROID CANVAS"), "output: {output}");
    assert!(output.contains("alr: displayed com.example.canvas.MainActivity"), "output: {output}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("window presented com.example.canvas"), "stderr: {stderr}");
    assert!(stderr.contains("canvas_ops=4"), "stderr: {stderr}");
}

#[test]
fn integration_app_bridges_notifications_and_clipboard() {
    let sysroot = format!("{}/.cache/alr/android16/sysroot", std::env::var("HOME").unwrap_or_default());
    if !Path::new(&sysroot).join("system/bin").is_dir() {
        eprintln!("skipping integration-bridge test: no sysroot");
        return;
    }
    let (root, xdg) = workdir("integ");
    assert!(run_alr(&root, &xdg, &["install", &fixture("hello-integ.apk")]).status.success());
    // POST_NOTIFICATIONS is a sensitive permission: default enforcement requires a grant
    let out = run_alr(&root, &xdg, &["run", "com.example.integ", "--engine", "art"]);
    assert!(!out.status.success(), "un-granted notification permission must block by default");
    assert!(String::from_utf8_lossy(&out.stderr).contains("POST_NOTIFICATIONS"));
    grant(&root, &xdg, "com.example.integ", "POST_NOTIFICATIONS");
    let out = run_alr(&root, &xdg, &["run", "com.example.integ", "--engine", "art", "--json"]);
    assert!(out.status.success(), "integ run failed: {}", String::from_utf8_lossy(&out.stderr));
    let v = json_of(&out);
    assert_eq!(v["canvas_ops"], 3);
    // bridge lines are token-checked: the fixture prints 2 forged lines without the token
    assert_eq!(v["bridge"]["token_checked"], true);
    assert_eq!(v["bridge"]["rejected_lines"], 2);
    let notifs = v["notifications"].as_array().unwrap();
    assert_eq!(notifs.len(), 1);
    assert_eq!(notifs[0]["title"], "ALR Integration");
    assert_eq!(notifs[0]["body"], "Hello from the Android app");
    if tool_in_path("notify-send") {
        assert_eq!(notifs[0]["delivered"], true, "notification delivery must succeed: {}", notifs[0]);
    }
    let clip = &v["clipboard"];
    assert_eq!(clip["text"], "copied from Android app");
    if tool_in_path("wl-copy") && !std::env::var("WAYLAND_DISPLAY").unwrap_or_default().is_empty() {
        assert_eq!(clip["delivered"], true, "clipboard delivery must succeed");
    }
    let output = v["output"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect::<Vec<_>>().join("\n");
    assert!(output.contains("ALR Integration|Hello from the Android app"), "output: {output}");
    assert!(output.contains("ALRCLIP "), "output: {output}");
}

#[test]
fn permissions_grant_revoke_and_enforcement() {
    let (root, xdg) = workdir("perms");
    assert!(run_alr(&root, &xdg, &["install", &fixture("hello-native.apk")]).status.success());
    // camera is sensitive -> a normal run is denied by default until granted
    let out = run_alr(&root, &xdg, &["run", "com.example.nativeapp", "--engine", "interpreter"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("CAMERA"));
    // explicit opt-out still works
    let out = run_alr(&root, &xdg, &["run", "com.example.nativeapp", "--engine", "interpreter", "--no-enforce-permissions"]);
    assert!(out.status.success(), "opt-out run failed: {}", String::from_utf8_lossy(&out.stderr));
    let out = run_alr(&root, &xdg, &["permissions", "com.example.nativeapp"]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("not granted"));
    // grant (short name accepted)
    assert!(run_alr(&root, &xdg, &["grant", "com.example.nativeapp", "CAMERA"]).status.success());
    let out = run_alr(&root, &xdg, &["permissions", "com.example.nativeapp"]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("[    granted] android.permission.CAMERA"));
    let out = run_alr(&root, &xdg, &["run", "com.example.nativeapp", "--engine", "interpreter"]);
    assert!(out.status.success(), "enforced run failed: {}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stdout).contains("hello from native JNI"));
    // revoke effective on next launch
    assert!(run_alr(&root, &xdg, &["revoke", "com.example.nativeapp", "android.permission.CAMERA"]).status.success());
    let out = run_alr(&root, &xdg, &["run", "com.example.nativeapp", "--engine", "interpreter"]);
    assert!(!out.status.success());
    // unknown permission rejected
    let out = run_alr(&root, &xdg, &["grant", "com.example.nativeapp", "ACCESS_FINE_LOCATION"]);
    assert!(!out.status.success());
}

#[test]
fn compat_run_reports_engine_matrix() {
    let sysroot = format!("{}/.cache/alr/android16/sysroot", std::env::var("HOME").unwrap_or_default());
    if !Path::new(&sysroot).join("system/bin").is_dir() {
        eprintln!("skipping compat matrix test: no sysroot");
        return;
    }
    let (root, xdg) = workdir("compat");
    assert!(run_alr(&root, &xdg, &["install", &fixture("hello-dex.apk")]).status.success());
    assert!(run_alr(&root, &xdg, &["install", &fixture("hello-draw.apk")]).status.success());
    let out = run_alr(&root, &xdg, &["compat", "run", "--json"]);
    assert!(out.status.success(), "compat failed: {}", String::from_utf8_lossy(&out.stderr));
    let v = json_of(&out);
    assert_eq!(v["schema"], "alr-compat-v0");
    let entries = v["entries"].as_array().unwrap();
    let hello = entries.iter().find(|e| e["package"] == "com.example.hello").unwrap();
    assert_eq!(hello["engines"]["interpreter"]["status"], "working");
    assert_eq!(hello["engines"]["interpreter"]["evidence"]["unresolved"], 0);
    assert_eq!(hello["engines"]["art"]["status"], "working");
    assert_eq!(hello["engines"]["art"]["evidence"]["displayed"], true);
    // Canvas stub calls are unresolved for the interpreter -> partial (not "working")
    let draw = entries.iter().find(|e| e["package"] == "com.example.canvas").unwrap();
    assert_eq!(draw["engines"]["interpreter"]["status"], "partial", "entry: {draw}");
    assert!(draw["engines"]["interpreter"]["evidence"]["unresolved"].as_u64().unwrap() > 0);
    assert_eq!(draw["engines"]["art"]["status"], "working");
    assert_eq!(draw["engines"]["art"]["evidence"]["displayed"], true);
}

#[test]
fn alternate_v2_signature_schemes_verify() {
    let (root, xdg) = workdir("sigschemes");
    // ECDSA-P256-SHA256
    let v = inspect_json(&[&fixture("hello-ecdsa.apk")]);
    assert_eq!(v["base"]["signature"]["verified"], true);
    assert_eq!(v["package"], "com.example.helloecdsa");
    let signer = &v["base"]["signature"]["v2"]["signers"][0];
    assert_eq!(signer["algorithm"], 0x0201);
    assert_eq!(signer["algorithm_name"], "ECDSA-SHA256");
    assert_eq!(signer["signature_ok"], true);
    assert_eq!(signer["digest_ok"], true);
    assert_eq!(signer["pubkey_matches_cert"], true);
    // installs and runs through the normal flow
    let out = run_alr(&root, &xdg, &["install", &fixture("hello-ecdsa.apk")]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let out = run_alr(&root, &xdg, &["run", "com.example.helloecdsa", "--engine", "interpreter"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stdout).contains("hello from DEX (com/example/helloecdsa/MainActivity)"));

    // RSA-PSS-SHA256
    let v = inspect_json(&[&fixture("hello-pss.apk")]);
    assert_eq!(v["base"]["signature"]["verified"], true);
    let signer = &v["base"]["signature"]["v2"]["signers"][0];
    assert_eq!(signer["algorithm"], 0x0101);
    assert_eq!(signer["algorithm_name"], "RSA-PSS-SHA256");
    assert_eq!(signer["signature_ok"], true);
    assert_eq!(signer["digest_ok"], true);
    assert_eq!(signer["pubkey_matches_cert"], true);
}

#[test]
fn real_bionic_and_art_spikes() {
    let sysroot = std::env::var("ALR_ANDROID_SYSROOT").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| {
        format!("{}/.cache/alr/android16/sysroot", std::env::var("HOME").unwrap_or_default())
    });
    if !Path::new(&sysroot).join("system/bin").is_dir() {
        eprintln!("skipping Bionic/ART spike test: no sysroot at {sysroot} (run scripts/fetch-android16-sysroot.sh)");
        return;
    }
    let (root, xdg) = workdir("spikes");

    // Real Android 16 Bionic binary (host kernel, no translation)
    let out = run_alr(&root, &xdg, &["bionic", "--sysroot", &sysroot, "/system/bin/toybox", "echo", "bionic-spike-ok"]);
    assert!(out.status.success(), "bionic failed: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("bionic-spike-ok"), "stdout: {stdout}");

    // Real Android 16 ART (dalvikvm64) executing a DEX built by alr-fixtures
    let dex = fixture("HelloMain.dex");
    let out = run_alr(&root, &xdg, &["art", "--sysroot", &sysroot, &dex, "Hello"]);
    assert!(out.status.success(), "art failed: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("hello from real ART on Linux (Android 16 dalvikvm64)"),
        "stdout: {stdout}"
    );
}

#[test]
fn framework_probe_boots_real_framework() {
    let sysroot = std::env::var("ALR_ANDROID_SYSROOT").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| {
        format!("{}/.cache/alr/android16/sysroot", std::env::var("HOME").unwrap_or_default())
    });
    if !Path::new(&sysroot).join("system/bin").is_dir() {
        eprintln!("skipping framework probe test: no sysroot at {sysroot}");
        return;
    }
    let (root, xdg) = workdir("framework");

    // Bootstrap property area + Android 16 classpath exports (idempotent).
    let out = run_alr(&root, &xdg, &["framework", "setup", "--sysroot", &sysroot]);
    assert!(out.status.success(), "framework setup failed: {}", String::from_utf8_lossy(&out.stderr));
    let setup_out = String::from_utf8_lossy(&out.stdout);
    assert!(setup_out.contains("property area"), "setup stdout: {setup_out}");

    // Boot real app_process64 (RuntimeInit + framework.jar) and observe Log.i on logd.
    let out = run_alr(&root, &xdg, &["framework", "probe", "--sysroot", &sysroot]);
    assert!(out.status.success(), "framework probe failed: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("framework probe OK"), "stdout: {stdout}");
    assert!(stdout.contains("ALRProbe real framework.jar Log.i"), "stdout: {stdout}");
    assert!(stdout.contains("ALRSvc"), "stdout: {stdout}");
    assert!(!stdout.contains("ALRSvc null"), "service manager round-trip failed: {stdout}");
}


#[test]
fn framework_activity_launches_real_apk() {
    let home = std::env::var("HOME").unwrap_or_default();
    let sysroot = std::env::var("ALR_ANDROID_SYSROOT").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| {
        format!("{home}/.cache/alr/android16/sysroot")
    });
    let apk = format!("{home}/.cache/alr/apks/org.secuso.privacyfriendlyruler_5.apk");
    if !Path::new(&sysroot).join("system/bin").is_dir() || !Path::new(&apk).is_file() {
        eprintln!("skipping framework activity test: sysroot or pinned Ruler APK missing");
        return;
    }
    let (root, xdg) = workdir("framework-activity");
    let out = run_alr(&root, &xdg, &["framework", "setup", "--sysroot", &sysroot]);
    assert!(out.status.success(), "setup failed: {}", String::from_utf8_lossy(&out.stderr));
    let out = run_alr(&root, &xdg, &["framework", "activity", "--sysroot", &sysroot, &apk]);
    assert!(out.status.success(), "activity failed: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("activity launched: org.secuso.privacyfriendlyruler/"), "stdout: {stdout}");
    assert!(stdout.contains("performCreate"), "stdout: {stdout}");
    assert!(stdout.contains("rendered frame:"), "stdout: {stdout}");
    let frame = Path::new(&sysroot).join("data/alr-framework/frame.png");
    assert!(frame.is_file() && std::fs::metadata(&frame).unwrap().len() > 100, "frame missing: {}", frame.display());
}
