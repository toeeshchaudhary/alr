//! Opt-in, per-launch GmsCore archive. Never install the provider as the hosted app.
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

const PACKAGE: &str = "com.google.android.gms";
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

pub fn stage(dir: &Path, hosted: &str, abi: &str) -> Result<Option<Stage>, String> {
    let Some(path) = std::env::var_os("ALR_MICROG_APK").filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if hosted == PACKAGE {
        return Ok(None);
    }
    let digest = std::env::var("ALR_MICROG_SHA256")
        .map_err(|_| "ALR_MICROG_SHA256 must pin the trusted microG APK")?;
    prepare(dir, Path::new(&path), &digest, abi).map(Some)
}

fn prepare(dir: &Path, apk: &Path, digest: &str, abi: &str) -> Result<Stage, String> {
    use std::os::unix::fs::DirBuilderExt;
    if digest.len() != 64 || !digest.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("invalid ALR_MICROG_SHA256".into());
    }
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
    if !format!("{:x}", Sha256::digest(&bytes)).eq_ignore_ascii_case(digest) {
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
        || !info.signature.verified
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
    let mut actions = String::new();
    for c in info
        .components
        .iter()
        .filter(|c| c.kind == "service" && c.exported)
    {
        for action in &c.actions {
            if !action.contains(['\t', '\r', '\n']) && !c.name.contains(['\t', '\r', '\n']) {
                actions.push_str(&format!("{action}\t{}\n", c.name));
            }
        }
    }
    write(&stage.0.join("actions.tsv"), actions.as_bytes())?;
    fs::create_dir(stage.0.join("data")).map_err(|e| e.to_string())?;
    // microG ships with device check-in and the GCM connection switched off until its setup flow
    // enables them; without them every GCM/FCM registration fails with "Checkin disabled" and apps
    // that block startup on push/instance-id registration never finish. Enable what the setup flow would.
    let prefs = stage.0.join("data/shared_prefs");
    fs::create_dir(&prefs).map_err(|e| e.to_string())?;
    write(
        &prefs.join("com.google.android.gms_preferences.xml"),
        b"<?xml version='1.0' encoding='utf-8' standalone='yes' ?>\n<map>\n    \
<boolean name=\"checkin_enable_service\" value=\"true\" />\n    \
<boolean name=\"gcm_enable_mcs_service\" value=\"true\" />\n</map>\n",
    )?;
    Ok(stage)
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
            assert!(prepare(&root, &input, &pin, "arm64-v8a").is_err());
            assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        }
        fs::remove_file(input).unwrap();
        fs::remove_dir(root).unwrap();
    }
    #[test]
    #[ignore = "requires the official GmsCore APK and digest"]
    fn real_archive() {
        let s = stage(&std::env::temp_dir(), "org.example.client", "arm64-v8a")
            .unwrap()
            .unwrap();
        let root = s.0.clone();
        assert!(root.join("lib/libc++_shared.so").is_file());
        assert!(fs::read_to_string(root.join("actions.tsv"))
            .unwrap()
            .contains("com.google.android.gms."));
        drop(s);
        assert!(!root.exists());
    }
}
