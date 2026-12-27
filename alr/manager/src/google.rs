//! "Sign in with Google" in other apps.
//!
//! An app never gets near the account. When it asks for Google's sign-in window, microG shows that window as an
//! app of its own: another sandbox, with other processes, another Binder and the account's folder, none of which the
//! asking app can reach. The user chooses there. What goes back is what Google issued for that one app.
//!
//! microG and Google go by the asking app's package name and signature. Both come from the registry on this side,
//! never from the app. The request and the answer are parcels only Java reads (java/alr/GoogleSignIn.java).

use crate::microg::{PACKAGE as MICROG, STORE};
use std::fs;
use std::os::unix::fs::{symlink, DirBuilderExt, MetadataExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

/// For the window: the app that asked, and the folder with `request`, where `answer` goes.
pub const FOR: &str = "ALR_GOOGLE_FOR";
pub const DIR: &str = "ALR_GOOGLE_DIR";
/// Far more than either parcel needs.
pub const MOST: u64 = 1 << 20;

/// The windows an app may ask for. Nothing else of microG's opens this way.
fn screen(name: &str) -> Option<&'static str> {
    match name {
        "signin" => Some("org.microg.gms.auth.signin.AuthSignInActivity"),
        "assisted" => Some("org.microg.gms.auth.signin.AssistedSignInActivity"),
        _ => None,
    }
}

/// Is this run the window, and for whom?
pub fn client(package: &str) -> Option<String> {
    if package != MICROG { return None; }
    std::env::var(FOR).ok().filter(|p| alr_apk::model::is_valid_package_name(p))
}

/// Open the window for `package`, which runs in `sysroot`.
pub fn open(package: &str, window: &str, sysroot: &Path, dir: &Path) -> Result<Child, String> {
    if package == MICROG || package == STORE { return Err("it has the account already".into()); }
    screen(window).ok_or("no such window")?;
    let mut c = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
    crate::fresh(&mut c);
    // A phone's screen, whatever the app has.
    for name in ["ALR_FRAME_SIZE", "ALR_FRAME_DENSITY", "ALR_REGISTRY_LOG", "ALR_PHONE", "ALR_PHONE_BUILT_IN", "ALR_PROPS"] { c.env_remove(name); }
    // It has no use without the app. Call this on a thread that outlives the window: the kernel goes by that.
    // SAFETY: a single system call.
    unsafe { c.pre_exec(|| { crate::sys::die_with_parent(); Ok(()) }); }
    c.args(["__google", window]).arg(sysroot)
        .env("ALR_ROOT", crate::alr_root()).env(FOR, package).env(DIR, dir)
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null())
        .spawn().map_err(|e| format!("sign-in window: {e}"))
}

/// `alr __google WINDOW SYSROOT`: become the run that is the window.
pub fn command(words: &[String]) -> Result<(), String> {
    let [window, sysroot] = words else { return Err("this is for ALR itself".into()) };
    let activity = screen(window).ok_or("no such window")?;
    crate::config::apply(MICROG)?;
    crate::play::have_microg()?;
    let view = view(&crate::alr_root(), Path::new(sysroot))?;
    let mut c = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
    crate::fresh(&mut c);
    c.args(["run", MICROG, "--engine", "framework", "--activity", activity, "--sysroot"]).arg(view).env("ALR_CLOSE_WHEN_DONE", "1");
    Err(format!("sign-in window: {}", c.exec()))
}

// ---------------------------------------------------------------------- a second run beside the app's

/// In a view: a link to the sysroot it is a view of.
const BASE: &str = ".alr-base";
/// What a run writes. A view has its own of these and shares the rest, which apps see read-only.
const OWN: [&str; 4] = ["data", "dev", "linkerconfig", "storage"];

/// One app at a time has the sysroot. This makes one for the window: links to Android itself, and its own
/// folders for all that a run writes.
fn view(root: &Path, sysroot: &Path) -> Result<PathBuf, String> {
    let fail = |what: &Path, e: std::io::Error| format!("sign-in window: {}: {e}", what.display());
    let base = fs::canonicalize(sysroot).map_err(|e| fail(sysroot, e))?;
    let id = base.metadata().map_err(|e| fail(&base, e))?;
    let view = root.join(format!("google/{}-{}", id.dev(), id.ino()));
    let dir = |p: &Path| fs::DirBuilder::new().recursive(true).mode(0o700).create(p).map_err(|e| fail(p, e));
    dir(&view)?;
    let link = |to: &Path, at: &Path| -> Result<(), String> {
        if fs::read_link(at).is_ok_and(|now| now == to) { return Ok(()); }
        let _ = fs::remove_file(at);
        symlink(to, at).map_err(|e| fail(at, e))
    };
    for entry in fs::read_dir(&base).map_err(|e| fail(&base, e))?.flatten() {
        let name = entry.file_name();
        let shown = name.to_string_lossy();
        if OWN.contains(&shown.as_ref()) || shown.starts_with('.') { continue; }
        link(&entry.path(), &view.join(&name))?;
    }
    for name in ["data/alr-framework", "data/dalvik-cache", "dev/__properties__", "linkerconfig", "storage"] { dir(&view.join(name))?; }
    // What `alr framework setup` made, as it is now. Everything else a run brings itself.
    for name in ["data/classpath.env", "data/alr-framework/libselinux_shim.so", "dev/__properties__/property_info"] {
        let (from, to) = (base.join(name), view.join(name));
        let _ = fs::remove_file(&to);
        fs::copy(&from, &to).map_err(|e| fail(&from, e))?;
    }
    link(&base, &view.join(BASE))?;
    Ok(view)
}

/// In the sandbox, before anything else is mounted: put a view's own folders over those of the sysroot, for this
/// run only. The sysroot to go on with; the same one when it is not a view.
pub fn enter(sysroot: PathBuf) -> Result<PathBuf, String> {
    let Ok(base) = fs::canonicalize(sysroot.join(BASE)) else { return Ok(sysroot) };
    for name in OWN { crate::sys::bind_into(&base, &sysroot.join(name), name)?; }
    Ok(base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_sign_in_windows_open() {
        assert!(screen("signin").is_some() && screen("assisted").is_some());
        for name in ["", "org.microg.gms.ui.SettingsActivity", "org.microg.gms.auth.login.LoginActivity"] { assert!(screen(name).is_none(), "{name}"); }
        for package in [MICROG, STORE] { assert!(open(package, "signin", Path::new("/"), Path::new("/")).is_err()); }
        assert!(client("org.example.app").is_none(), "only microG is ever the window");
    }

    #[test]
    fn a_view_shares_android_and_nothing_an_app_wrote() {
        let top = std::env::temp_dir().join(format!("alr-view-{}", std::process::id()));
        let base = top.join("sysroot");
        for d in ["system/bin", "data/alr-framework/microg-data", "data/alr-private", "dev/__properties__", "linkerconfig", "storage"] { fs::create_dir_all(base.join(d)).unwrap(); }
        for f in ["system/bin/sh", "data/classpath.env", "data/alr-framework/libselinux_shim.so", "data/alr-framework/app.apk",
            "dev/__properties__/property_info", ".alr-framework.lock"] { fs::write(base.join(f), f).unwrap(); }
        let v = view(&top.join("root"), &base).unwrap();
        assert_eq!(v, view(&top.join("root"), &base).unwrap(), "again, over the old one");
        assert_eq!(fs::read(v.join("system/bin/sh")).unwrap(), b"system/bin/sh");
        assert_eq!(fs::read(v.join("data/classpath.env")).unwrap(), b"data/classpath.env");
        for own in OWN { assert!(!v.join(own).is_symlink(), "{own}"); }
        for not in ["data/alr-framework/app.apk", "data/alr-framework/microg-data", "data/alr-private", ".alr-framework.lock"] {
            assert!(!v.join(not).exists(), "{not}");
        }
        assert_eq!(fs::canonicalize(v.join(BASE)).unwrap(), fs::canonicalize(&base).unwrap());
        assert_eq!(enter(base.clone()).unwrap(), base, "a sysroot is no view");
        fs::remove_dir_all(&top).unwrap();
    }
}
