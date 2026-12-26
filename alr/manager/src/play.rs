//! `alr play`: Google's own Play Store, with the user's Google account in microG.
//!
//! The account is in the data of microG installed as an app; see `microg::attach_accounts` for who gets to it.
use crate::microg::{PACKAGE as MICROG, STORE};
use std::path::PathBuf;
use std::process::Command;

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

fn set_up() -> Result<(), String> {
    have_microg()?;
    if !installed(STORE) {
        let apk = crate::alr_root().join("play-store/Phonesky.apk");
        if !apk.is_file() {
            let script = crate::find_repo_script("fetch-play-store.sh").ok_or("scripts/fetch-play-store.sh not found")?;
            let ok = Command::new("bash").arg(script).arg(&apk).status().map_err(|e| format!("bash: {e}"))?.success();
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
        ["signout"] => {
            if !installed(MICROG) { return Ok(()); }
            crate::cmd_uninstall(MICROG, true)?;
            if installed(STORE) { crate::cmd_uninstall(STORE, true)?; }
            println!("The account and the Play Store's data are gone from this computer.");
            Ok(())
        }
        _ => Err("usage: alr play [signin|signout]".into()),
    }
}
