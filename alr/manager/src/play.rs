//! `alr play`: Google's own Play Store, with the user's Google account in microG.
//!
//! The account is in the data of microG installed as an app; see `microg::attach_accounts` for who gets to it.
use crate::microg::{PACKAGE as MICROG, STORE};
use std::path::PathBuf;
use std::process::Command;

/// The microG release this ALR is tested with, from microG's own releases.
const MICROG_URL: &str = "https://github.com/microg/GmsCore/releases/download/v0.3.18.252432/com.google.android.gms-252432036.apk";
const MICROG_SHA256: &str = "1094fa60ace2367ac52bd08d1bd4f33fa8144ba930e355121b28234b8ebbf382";
const MICROG_SIZE: u64 = 108_520_063;

const SIGN_IN: &str = "org.microg.gms.auth.login.LoginActivity";

fn accounts() -> Option<String> {
    std::fs::read_to_string(crate::app_dir(&crate::alr_root(), MICROG).join("data/internal/alr-accounts.json")).ok()
}

fn signed_in() -> bool {
    accounts().and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .is_some_and(|v| v.as_array().is_some_and(|a| !a.is_empty()))
}

fn installed(package: &str) -> bool { crate::load_record(&crate::alr_root(), package).is_ok() }

fn install(apk: PathBuf, package: &str) -> Result<(), String> {
    let info = alr_apk::analyze_apk(&apk)?;
    if info.package != package { return Err(format!("{} is not {package}", apk.display())); }
    crate::install_set(&[apk], None).map(|_| ())
}

/// Have microG as an app, which is where the account goes.
pub fn have_microg() -> Result<(), String> {
    if installed(MICROG) { return Ok(()); }
    let apk = std::env::var("ALR_MICROG_APK").ok().filter(|p| !p.is_empty())
        .ok_or("this needs microG: set `microg` and `microg_sha256` first, see README.md")?;
    install(apk.into(), MICROG)
}

/// The same, fetching it when nobody named one.
fn fetch_microg() -> Result<(), String> {
    use sha2::{Digest, Sha256};
    if installed(MICROG) || std::env::var("ALR_MICROG_APK").is_ok_and(|p| !p.is_empty()) { return have_microg(); }
    let dir = crate::alr_root().join("play-store");
    std::fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let apk = dir.join("microg.apk");
    println!("Downloading microG, which stands in for Google's services ({} MB)", MICROG_SIZE / 1_000_000);
    let ok = Command::new("curl").args(["--disable", "--fail", "--location", "--proto", "=https", "--proto-redir", "=https", "--retry", "3",
        "--connect-timeout", "20", "--speed-limit", "1000", "--speed-time", "30", "--progress-bar", "--max-filesize"]).arg(MICROG_SIZE.to_string())
        .arg("--output").arg(&apk).arg(MICROG_URL).status().map_err(|e| format!("curl: {e}"))?.success();
    let result = if !ok { Err("microG could not be downloaded".into()) } else {
        std::fs::read(&apk).map_err(|e| e.to_string()).and_then(|data| {
            if format!("{:x}", Sha256::digest(&data)) != MICROG_SHA256 { return Err("the download is not the microG expected; nothing was installed".into()); }
            install(apk.clone(), MICROG)
        })
    };
    let _ = std::fs::remove_file(&apk);
    result
}

fn set_up() -> Result<(), String> {
    if !crate::framework_ready() { return Err("Android is not set up yet; run scripts/setup.sh first, see README.md".into()); }
    fetch_microg()?;
    if !installed(STORE) {
        let apk = crate::alr_root().join("play-store/Phonesky.apk");
        if !apk.is_file() {
            let script = crate::find_repo_script("fetch-play-store.sh").ok_or("scripts/fetch-play-store.sh not found")?;
            let ok = Command::new("bash").arg(script).arg(&apk)
                .env("ALR_ANDROID_SYSROOT", crate::default_sysroot().unwrap_or_default()).status().map_err(|e| format!("bash: {e}"))?.success();
            if !ok { return Err("the Play Store could not be fetched".into()); }
        }
        install(apk, STORE)?;
    }
    Ok(())
}

pub fn command(words: &[String], options: &[String]) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    crate::config::apply(STORE)?;
    let alr = |args: &[&str]| -> Result<Command, String> {
        let mut c = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        crate::fresh(&mut c);
        c.args(args);
        Ok(c)
    };
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] | ["signin"] => {
            set_up()?;
            if !words.is_empty() || !signed_in() {
                let before = accounts();
                println!("Sign in to Google in the window. The account stays in microG's own data. The Play Store uses it; other apps only get the sign-ins you choose for them.");
                alr(&["run", MICROG, "--engine", "framework", "--activity", SIGN_IN])?.env("ALR_CLOSE_WHEN_DONE", "1").args(options).status().map_err(|e| e.to_string())?;
                if !signed_in() || accounts() == before { return Err("not signed in".into()); }
            }
            Err(format!("start the Play Store: {}", alr(&["run", STORE, "--engine", "framework"])?.args(options).exec()))
        }
        ["install"] => {
            if installed(MICROG) && installed(STORE) {
                println!("Google Play is installed already. Open it with: alr play");
                return Ok(());
            }
            set_up()?;
            println!("Google Play is installed. Open it, and sign in, with: alr play");
            Ok(())
        }
        ["signout"] => {
            if !installed(MICROG) { return Ok(()); }
            crate::cmd_uninstall(MICROG, true)?;
            if installed(STORE) { crate::cmd_uninstall(STORE, true)?; }
            println!("The account and the Play Store's data are gone from this computer.");
            Ok(())
        }
        _ => Err("usage: alr play [install|signin|signout]".into()),
    }
}
