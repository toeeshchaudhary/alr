//! Opt-in, per-launch GmsCore archive. Never install the provider as the hosted app.
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub const PACKAGE: &str = "com.google.android.gms";
/// Google's Play Store, and the certificate it has to be signed with.
pub const STORE: &str = "com.android.vending";
pub const STORE_SIGNER: &str = "f0fd6c5b410f25cb25c3b53346c8972fae30f8ee7411df910480ad6b2d60db83";
/// Where microG's data with the user's accounts is, for an app that may use them.
pub const ACCOUNT_DATA: &str = "/data/alr-google";
const SIGNER: &str = "9bd06727e62796c0130eb6dab39b73157451582cbd138e86c468acc395d14165";

pub struct Stage(PathBuf);
impl Drop for Stage {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_dir_all(&self.0) {
            eprintln!("alr: removing temporary provider directory: {e}");
        }
    }
}
impl Stage {
    pub fn guest_path(&self) -> String {
        format!(
            "/data/alr-framework/{}",
            self.0.file_name().unwrap().to_string_lossy()
        )
    }
}

/// The user's Google account is in the data of microG as an installed app. Only Google's own Play Store gets to
/// it (ALR_ACCOUNT_DATA, mounted for that launch); all other apps have a microG that knows no account. They sign in
/// through a window outside their sandbox (google.rs).
pub fn attach_accounts(root: &Path, rec: &crate::AppRecord) -> Result<(), String> {
    std::env::remove_var("ALR_ACCOUNT_DATA");
    std::env::remove_var("ALR_ACCOUNTS");
    let data = crate::app_dir(root, PACKAGE).join("data/internal");
    match rec.package.as_str() {
        PACKAGE => {
            let apk = crate::app_dir(root, PACKAGE).join("apks").join(rec.apk_files.first().ok_or("microG has no APK")?);
            let info = alr_apk::analyze_apk(&apk)?;
            if !info.signature.whole_file() || info.signature.signer_cert_sha256() != [SIGNER] {
                return Err("this com.google.android.gms is not microG: it gets no access to the account".into());
            }
            enable(&data)
        }
        STORE => {
            let apk = crate::app_dir(root, STORE).join("apks").join(rec.apk_files.first().ok_or("the Play Store has no APK")?);
            let info = alr_apk::analyze_apk(&apk)?;
            if !info.signature.whole_file() || info.signature.signer_cert_sha256() != [STORE_SIGNER] {
                return Err("this com.android.vending is not Google's Play Store: it gets no access to the account".into());
            }
            fs::create_dir_all(&data).map_err(|e| e.to_string())?;
            enable(&data)?;
            std::env::set_var("ALR_ACCOUNT_DATA", fs::canonicalize(&data).map_err(|e| e.to_string())?);
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Does this app come with Google's client libraries? All of them bring this mark along.
pub fn wanted(apk: &Path) -> bool {
    alr_apk::zip::Zip::open(apk).and_then(|zip| alr_apk::axml::parse(&zip.read("AndroidManifest.xml")?)).is_ok_and(|manifest|
        manifest.find_child("application").is_some_and(|app| app.children_named("meta-data")
            .any(|m| m.attr_str("name").as_deref() == Some("com.google.android.gms.version"))))
}

/// The microG that is there as an app, for apps that want one. Its own signature says that it is microG.
fn installed() -> Option<PathBuf> {
    let root = crate::alr_root();
    let rec = crate::load_record(&root, PACKAGE).ok()?;
    Some(crate::app_dir(&root, PACKAGE).join("apks").join(rec.apk_files.first()?))
}

pub fn stage(dir: &Path, hosted: &str, apk: &Path, abi: &str) -> Result<Option<Stage>, String> {
    if hosted == PACKAGE {
        return Ok(None);
    }
    let Some(path) = std::env::var_os("ALR_MICROG_APK").filter(|s| !s.is_empty()) else {
        return match crate::config::on("ALR_GOOGLE").then(installed).flatten().filter(|_| wanted(apk)) {
            Some(path) => prepare(dir, &path, None, abi).map(Some),
            None => Ok(None),
        };
    };
    let digest = std::env::var("ALR_MICROG_SHA256")
        .map_err(|_| "ALR_MICROG_SHA256 must pin the trusted microG APK")?;
    prepare(dir, Path::new(&path), Some(&digest), abi).map(Some)
}

fn prepare(dir: &Path, apk: &Path, digest: Option<&str>, abi: &str) -> Result<Stage, String> {
    use std::os::unix::fs::DirBuilderExt;
    if digest.is_some_and(|d| d.len() != 64 || !d.bytes().all(|c| c.is_ascii_hexdigit())) {
        return Err("invalid ALR_MICROG_SHA256".into());
    }
    remove_leftovers(dir);
    let path = dir.join(format!(
        "gms-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&path)
        .map_err(|e| e.to_string())?;
    let stage = Stage(path);
    let file = stage.0.join("microg.apk");
    let write = |path: &Path, bytes: &[u8]| -> Result<(), String> {
        fs::File::create_new(path)
            .and_then(|mut f| f.write_all(bytes))
            .map_err(|e| e.to_string())
    };
    let bytes = fs::read(apk).map_err(|e| format!("read microG APK: {e}"))?;
    if digest.is_some_and(|d| !format!("{:x}", Sha256::digest(&bytes)).eq_ignore_ascii_case(d)) {
        return Err("microG APK digest mismatch".into());
    }
    write(&file, &bytes)?;
    drop(bytes);
    let mut permissions = fs::metadata(&file).map_err(|e| e.to_string())?.permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&file, permissions).map_err(|e| e.to_string())?;
    let info = alr_apk::analyze_apk(&file)?;
    if info.package != PACKAGE
        || info.split.is_some()
        || !info.signature.whole_file()
        || info.signature.signer_cert_sha256() != [SIGNER]
    {
        return Err("expected a verified standalone microG Services APK signed by microG".into());
    }
    let lib = stage.0.join("lib");
    fs::create_dir(&lib).map_err(|e| e.to_string())?;
    let zip = alr_apk::zip::Zip::open(&file)?;
    let prefix = format!("lib/{abi}/");
    let mut count = 0;
    for entry in &zip.entries {
        if let Some(name) = entry.name.strip_prefix(&prefix) {
            if name.ends_with(".so") && !name.contains('/') {
                write(&lib.join(name), &zip.read(&entry.name)?)?;
                count += 1;
            }
        }
    }
    if count == 0 && !info.libs.is_empty() {
        return Err(format!("microG lacks {abi} libraries"));
    }
    write(&stage.0.join("components.tsv"), component_table(&info).as_bytes())?;
    // The data outlives the launch: a check-in registers a device with Google, which must not happen
    // again every time an app starts. Runs that share a sysroot take turns, so nobody else uses it.
    if std::env::var_os("ALR_ACCOUNT_DATA").is_some() {
        std::os::unix::fs::symlink(ACCOUNT_DATA, stage.0.join("data")).map_err(|e| e.to_string())?;
        return Ok(stage);
    }
    let data = dir.join("microg-data");
    fs::DirBuilder::new().mode(0o700).recursive(true).create(&data).map_err(|e| e.to_string())?;
    std::os::unix::fs::symlink("../microg-data", stage.0.join("data")).map_err(|e| e.to_string())?;
    enable(&data)?;
    Ok(stage)
}

fn enable(data: &Path) -> Result<(), String> {
    // microG ships with device check-in and the GCM connection switched off until its setup flow
    // enables them; without them every GCM/FCM registration fails with "Checkin disabled" and apps
    // that block startup on push/instance-id registration never finish. Enable what the setup flow would.
    // DroidGuard (Google's attestation code, fetched and run by microG) is off by default too.
    let prefs = data.join("shared_prefs");
    fs::create_dir_all(&prefs).map_err(|e| e.to_string())?;
    let file = prefs.join("com.google.android.gms_preferences.xml");
    if !file.exists() {
        fs::write(
            &file,
            b"<?xml version='1.0' encoding='utf-8' standalone='yes' ?>\n<map>\n    \
<boolean name=\"checkin_enable_service\" value=\"true\" />\n    \
<boolean name=\"gcm_enable_mcs_service\" value=\"true\" />\n    \
<boolean name=\"droidguard_enabled\" value=\"true\" />\n</map>\n",
        ).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Remove what runs that were killed left behind. Only stages whose data is elsewhere: there is
/// nothing in them but copies.
fn remove_leftovers(dir: &Path) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let (name, path) = (entry.file_name().to_string_lossy().into_owned(), entry.path());
        let Some(pid) = name.strip_prefix("gms-").and_then(|r| r.split('-').next()) else { continue };
        let running = pid.parse::<u32>().map_or(true, |p| Path::new(&format!("/proc/{p}")).exists());
        if !running && path.join("data").is_symlink() {
            let _ = fs::remove_dir_all(&path);
        }
    }
}

/// Intent actions of a package's services and receivers, one `kind, action, class` line each: Android's
/// archive parser does not hand out intent filters (read by java/alr/ServiceBinding.java).
pub fn component_table(info: &alr_apk::model::ApkInfo) -> String {
    let bad = ['\t', '\r', '\n'];
    let mut table = String::new();
    for c in info.components.iter().filter(|c| matches!(c.kind.as_str(), "service" | "receiver" | "activity")) {
        for action in &c.actions {
            if !action.contains(bad) && !c.name.contains(bad) {
                table.push_str(&format!("{}\t{action}\t{}\n", c.kind, c.name));
            }
        }
    }
    table
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bad_digest_does_not_leave_provider_files() {
        let root = std::env::temp_dir().join(format!("alr-mg-test-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let input = root.join("fixture");
        fs::write(&input, b"not an APK").unwrap();
        for pin in ["bad".to_owned(), "0".repeat(64)] {
            assert!(prepare(&root, &input, Some(&pin), "arm64-v8a").is_err());
            assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        }
        fs::remove_file(input).unwrap();
        fs::remove_dir(root).unwrap();
    }
    #[test]
    #[ignore = "requires the official GmsCore APK and digest"]
    fn real_archive() {
        let s = stage(&std::env::temp_dir(), "org.example.client", Path::new("/"), "arm64-v8a")
            .unwrap()
            .unwrap();
        let root = s.0.clone();
        assert!(root.join("lib/libc++_shared.so").is_file());
        assert!(fs::read_to_string(root.join("components.tsv"))
            .unwrap()
            .contains("com.google.android.gms."));
        drop(s);
        assert!(!root.exists());
    }

    #[test]
    fn only_leftover_copies_are_removed() {
        let dir = std::env::temp_dir().join(format!("alr-stages-{}", std::process::id()));
        let stage = |name: &str, link: bool| {
            let p = dir.join(name);
            fs::create_dir_all(&p).unwrap();
            if link { std::os::unix::fs::symlink("../microg-data", p.join("data")).unwrap() } else { fs::create_dir(p.join("data")).unwrap() }
            p
        };
        fs::create_dir_all(dir.join("microg-data")).unwrap();
        let dead = stage("gms-4294967294-1", true);
        let kept = [stage(&format!("gms-{}-1", std::process::id()), true), stage("gms-4294967294-2", false), dir.join("microg-data")];
        remove_leftovers(&dir);
        assert!(!dead.exists());
        assert!(kept.iter().all(|p| p.exists()));
        fs::remove_dir_all(&dir).unwrap();
    }
}
