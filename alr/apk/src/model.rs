//! APK package analysis: manifest -> structured model, native library inventory,
//! split validation and host-aware ABI selection (PRD §5, §6, PKG-01..03, RUN-03).

use crate::axml::{self, Node, TypedValue};
use crate::dex::Dex;
use crate::elf::{self, ElfInfo};
use crate::sig::{self, VerifyReport};
use crate::zip::Zip;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct Component {
    pub kind: String,
    pub name: String,
    pub exported: bool,
    pub launcher: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_activity: Option<String>,
    pub actions: Vec<String>,
    pub categories: Vec<String>,
    /// `<meta-data android:name=... android:value=...>` children (e.g. NativeActivity lib_name).
    #[serde(default)]
    pub meta_data: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize)]
pub struct NativeLib {
    pub abi: String,
    pub name: String,
    pub path: String,
    pub elf: Option<ElfInfo>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ApkInfo {
    pub path: String,
    pub package: String,
    pub version_code: i64,
    pub version_name: Option<String>,
    pub min_sdk: Option<i32>,
    pub target_sdk: Option<i32>,
    pub label: Option<String>,
    pub split: Option<String>,
    pub permissions: Vec<String>,
    pub features: Vec<String>,
    pub components: Vec<Component>,
    pub libs: Vec<NativeLib>,
    pub abis: Vec<String>,
    pub dex_files: Vec<String>,
    pub dex_version: Option<String>,
    pub dex_class_count: usize,
    pub dex_classes: Vec<String>,
    pub signature: VerifyReport,
    pub file_count: usize,
    pub warnings: Vec<String>,
}

fn resolve_launcher<'a>(components: impl Iterator<Item = &'a Component> + Clone) -> Option<&'a Component> {
    components.clone().filter(|c| c.launcher).find_map(|c| match c.kind.as_str() {
        "activity" => Some(c),
        "activity-alias" => {
            let target = c.target_activity.as_ref()?;
            components.clone().find(|a| a.kind == "activity" && &a.name == target)
        }
        _ => None,
    })
}

impl ApkInfo {
    pub fn label_or_package(&self) -> String {
        self.label.clone().unwrap_or_else(|| self.package.clone())
    }

    pub fn launcher_activity(&self) -> Option<&Component> {
        resolve_launcher(self.components.iter())
            .or_else(|| self.components.iter().find(|c| c.kind == "activity"))
    }

    pub fn lib_names_for(&self, abi: &str) -> Vec<String> {
        self.libs.iter().filter(|l| l.abi == abi).map(|l| l.name.clone()).collect()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AbiCandidate {
    pub abi: String,
    pub libs: Vec<String>,
    pub complete: bool,
    /// Native = host ISA matches the APK ABI.
    pub host_native: bool,
    /// `native`, `native-compat`, or `dbt` (translation required).
    pub route: String,
    /// Whether the configured translator backend can execute this ABI on this host.
    pub translation_available: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PackageSet {
    pub package: String,
    pub version_code: i64,
    pub version_name: Option<String>,
    pub label: Option<String>,
    pub base: ApkInfo,
    pub splits: Vec<ApkInfo>,
    pub abis: Vec<String>,
    pub candidates: Vec<AbiCandidate>,
    pub selected_abi: Option<String>,
    pub selected_route: Option<String>,
    pub host_arch: String,
    pub warnings: Vec<String>,
}

impl PackageSet {
    pub fn merged_permissions(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for p in std::iter::once(&self.base).chain(self.splits.iter()) {
            for perm in &p.permissions {
                if !out.contains(perm) {
                    out.push(perm.clone());
                }
            }
        }
        out
    }

    pub fn launcher_activity(&self) -> Option<Component> {
        resolve_launcher(self.all_apks().flat_map(|apk| &apk.components))
            .or_else(|| self.base.launcher_activity()).cloned()
    }

    /// All APK paths in install order (base first).
    pub fn apk_paths(&self) -> Vec<PathBuf> {
        let mut v = vec![PathBuf::from(&self.base.path)];
        v.extend(self.splits.iter().map(|s| PathBuf::from(&s.path)));
        v
    }

    pub fn all_apks(&self) -> impl Iterator<Item = &ApkInfo> + Clone {
        std::iter::once(&self.base).chain(self.splits.iter())
    }

    pub fn libs_for_abi(&self, abi: &str) -> Vec<NativeLib> {
        let mut out = Vec::new();
        for p in self.all_apks() {
            for l in &p.libs {
                if l.abi == abi && !out.iter().any(|x: &NativeLib| x.name == l.name) {
                    out.push(l.clone());
                }
            }
        }
        out
    }
}

/// Android ABI preference order for a host CPU, best first.
pub fn host_abi_preference(host_arch: &str) -> Vec<&'static str> {
    match host_arch {
        "x86_64" => vec!["x86_64", "arm64-v8a", "armeabi-v7a", "x86"],
        "aarch64" | "arm64" => vec!["arm64-v8a", "armeabi-v7a", "x86_64", "x86"],
        _ => Vec::new(),
    }
}

fn host_native_abis(host_arch: &str) -> Vec<&'static str> {
    match host_arch {
        "x86_64" => vec!["x86_64"],
        "aarch64" | "arm64" => vec!["arm64-v8a"],
        _ => Vec::new(),
    }
}

/// Translator backends integrated for cross-ISA execution. Currently the Phase 4
/// `qemu-aarch64` user-mode backend (ARM64 guest on x86-64 host) when its static binary is
/// installed (ALR_QEMU_AARCH64, or the default ~/.cache/alr/qemu/aarch64 cache, or the
/// ARM64 sysroot). Setting ALR_DISABLE_DBT=1 forces translation off (used by tests).
fn translation_backends_enabled() -> Vec<Backend> {
    if std::env::var("ALR_DISABLE_DBT").map(|v| !v.is_empty()).unwrap_or(false) {
        return Vec::new();
    }
    let mut v = Vec::new();
    let qemu_present = std::env::var("ALR_QEMU_AARCH64")
        .map(|p| std::path::Path::new(&p).is_file())
        .unwrap_or(false)
        || std::env::var_os("ALR_ANDROID_SYSROOT_ARM64")
            .filter(|p| !p.is_empty())
            .is_some_and(|p| std::path::Path::new(&p).join("qemu-aarch64-static").is_file())
        || {
            let home = std::env::var("HOME").unwrap_or_default();
            [
                format!("{home}/.cache/alr/qemu/qemu-aarch64-static"),
                format!("{home}/.cache/alr/qemu/usr/bin/qemu-aarch64-static"),
                format!("{home}/.cache/alr/android16-arm64/sysroot/qemu-aarch64-static"),
            ]
            .iter()
            .any(|p| std::path::Path::new(p).exists())
        };
    if qemu_present {
        v.push(Backend { name: "qemu-aarch64", guest_abi: "arm64-v8a", host_arch: "x86_64" });
    }
    v
}

/// Validate an Android package name used as a filesystem path component by the registry.
pub fn is_valid_package_name(pkg: &str) -> bool {
    if pkg.is_empty() || pkg.len() > 255 {
        return false;
    }
    for seg in pkg.split('.') {
        if seg.is_empty() {
            return false;
        }
        let mut chars = seg.chars();
        let first = chars.next().unwrap();
        if !(first.is_ascii_alphabetic() || first == '_') {
            return false;
        }
        if !seg.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return false;
        }
    }
    true
}

pub fn normalize_component_name(package: &str, name: &str) -> String {
    if let Some(rest) = name.strip_prefix('.') {
        format!("{package}.{rest}")
    } else if !name.contains('.') {
        format!("{package}.{name}")
    } else {
        name.to_string()
    }
}

fn node_label(node: &Node, arsc: Option<&[u8]>) -> Option<String> {
    match node.attr("label")? {
        TypedValue::String(s) => Some(s.clone()),
        TypedValue::Ref(r) => arsc
            .and_then(|a| crate::arsc::resolve_string(a, *r))
            .or_else(|| Some(format!("@0x{r:08x}"))),
        TypedValue::Int(i) => Some(i.to_string()),
        _ => None,
    }
}

fn parse_manifest(
    manifest: &[u8],
    arsc: Option<&[u8]>,
    warnings: &mut Vec<String>,
) -> Result<(String, i64, Option<String>, Option<i32>, Option<i32>, Option<String>, Option<String>, Vec<String>, Vec<String>, Vec<Component>), String> {
    let root = axml::parse(manifest)?;
    if root.name != "manifest" {
        return Err(format!("manifest: root element is <{}>, expected <manifest>", root.name));
    }
    let package = root
        .attr_str("package")
        .ok_or("manifest: missing package attribute")?;
    if !is_valid_package_name(&package) {
        return Err(format!("manifest: invalid package name {package:?}"));
    }
    let version_code = root.attr_i32("versionCode").map(|v| v as i64).unwrap_or(0);
    let version_name = root.attr_str("versionName");
    let split = root.attr_str("split");

    let (mut min_sdk, mut target_sdk) = (None, None);
    if let Some(sdk) = root.find_child("uses-sdk") {
        min_sdk = sdk.attr_i32("minSdkVersion");
        target_sdk = sdk.attr_i32("targetSdkVersion");
    }

    let mut permissions = Vec::new();
    let mut features = Vec::new();
    for child in &root.children {
        match child.name.as_str() {
            "uses-permission" | "uses-permission-sdk-23" => {
                if let Some(n) = child.attr_str("name") {
                    if !permissions.contains(&n) {
                        permissions.push(n);
                    }
                }
            }
            "uses-feature" => {
                if let Some(n) = child.attr_str("name") {
                    if !features.contains(&n) {
                        features.push(n);
                    }
                }
            }
            _ => {}
        }
    }

    let mut label = None;
    let mut components = Vec::new();
    if let Some(app) = root.find_child("application") {
        label = node_label(app, arsc);
        for comp in &app.children {
            let kind = match comp.name.as_str() {
                "activity" | "activity-alias" | "service" | "receiver" | "provider" => comp.name.clone(),
                _ => continue,
            };
            let raw_name = match comp.attr_str("name") {
                Some(n) => n,
                None => {
                    warnings.push(format!("component <{kind}> has no android:name; skipped"));
                    continue;
                }
            };
            let name = normalize_component_name(&package, &raw_name);
            let declared_exported = comp.attr_bool("exported");
            let mut actions = Vec::new();
            let mut categories = Vec::new();
            for f in comp.children_named("intent-filter") {
                for a in f.children_named("action") {
                    if let Some(n) = a.attr_str("name") {
                        actions.push(n);
                    }
                }
                for c in f.children_named("category") {
                    if let Some(n) = c.attr_str("name") {
                        categories.push(n);
                    }
                }
            }
            // Exported defaults (PackageParser): an omitted attribute means exported when the
            // component declares an intent filter, not exported otherwise. Providers default to
            // not exported for targetSdk >= 17; keep that.
            let exported = declared_exported.unwrap_or(kind != "provider" && !actions.is_empty());
            let launcher = actions.iter().any(|a| a == "android.intent.action.MAIN")
                && categories.iter().any(|c| c == "android.intent.category.LAUNCHER");
            let mut meta_data = Vec::new();
            for md in comp.children_named("meta-data") {
                if let Some(k) = md.attr_str("name") {
                    let v = md.attr_str("value").or_else(|| node_label(md, arsc)).unwrap_or_default();
                    meta_data.push((k, v));
                }
            }
            let target_activity = if kind == "activity-alias" {
                comp.attr_str("targetActivity").map(|n| normalize_component_name(&package, &n))
            } else { None };
            components.push(Component {
                target_activity,
                kind,
                name,
                exported,
                launcher,
                actions,
                categories,
                meta_data,
            });
        }
    }

    Ok((package, version_code, version_name, min_sdk, target_sdk, label, split, permissions, features, components))
}

/// Analyze one APK archive (base or split) without cross-file validation.
pub fn analyze_apk(path: &Path) -> Result<ApkInfo, String> {
    let zip = Zip::open(path)?;
    let mut warnings = Vec::new();
    let manifest = zip.read("AndroidManifest.xml").map_err(|e| format!("{}: {e}", path.display()))?;
    let arsc = zip.read("resources.arsc").ok();
    let (package, version_code, version_name, min_sdk, target_sdk, label, split, permissions, features, components) =
        parse_manifest(&manifest, arsc.as_deref(), &mut warnings)?;

    let signature = sig::verify_apk(&zip);

    // native libs
    let mut libs = Vec::new();
    for e in &zip.entries {
        if let Some(rest) = e.name.strip_prefix("lib/") {
            if let Some((abi, file)) = rest.split_once('/') {
                if !file.contains('/') && file.ends_with(".so") {
                    let elf = match zip.read(&e.name) {
                        Ok(bytes) => match elf::parse(&bytes) {
                            Ok(info) => {
                                if info.abi != abi {
                                    warnings.push(format!(
                                        "{}: ELF is {} but stored under lib/{abi}/",
                                        e.name, info.abi
                                    ));
                                }
                                Some(info)
                            }
                            Err(err) => {
                                warnings.push(format!("{}: {err}", e.name));
                                None
                            }
                        },
                        Err(err) => {
                            warnings.push(err);
                            None
                        }
                    };
                    libs.push(NativeLib {
                        abi: abi.to_string(),
                        name: file.to_string(),
                        path: e.name.clone(),
                        elf,
                    });
                }
            }
        }
    }
    let mut abis: Vec<String> = libs.iter().map(|l| l.abi.clone()).collect();
    abis.sort();
    abis.dedup();

    // DEX
    let mut dex_files = Vec::new();
    let mut dex_version = None;
    let mut dex_class_count = 0usize;
    let mut dex_classes = Vec::new();
    for e in &zip.entries {
        if e.name.ends_with(".dex") && !e.name.contains('/') {
            dex_files.push(e.name.clone());
            match zip.read(&e.name).and_then(|b| Dex::parse(&b)) {
                Ok(dex) => {
                    if dex_version.is_none() {
                        dex_version = Some(dex.version.clone());
                    }
                    dex_class_count += dex.classes.len();
                    if dex_classes.len() < 64 {
                        dex_classes.extend(dex.classes.iter().map(|c| c.class.clone()));
                    }
                }
                Err(err) => warnings.push(format!("{}: {err}", e.name)),
            }
        }
    }

    Ok(ApkInfo {
        path: path.display().to_string(),
        package,
        version_code,
        version_name,
        min_sdk,
        target_sdk,
        label,
        split,
        permissions,
        features,
        components,
        libs,
        abis,
        dex_files,
        dex_version,
        dex_class_count,
        dex_classes,
        signature,
        file_count: zip.entries.len(),
        warnings,
    })
}

/// Analyze a base APK plus optional split APKs, validate consistency and select an ABI.
pub fn analyze_package(paths: &[PathBuf], host_arch: &str) -> Result<PackageSet, String> {
    if paths.is_empty() {
        return Err("no APK paths given".into());
    }
    let mut infos = Vec::with_capacity(paths.len());
    for p in paths {
        infos.push(analyze_apk(p)?);
    }
    // Identify the base APK: the one without a split name, and with the manifest application.
    let base_idx = infos
        .iter()
        .position(|i| i.split.is_none())
        .ok_or("no base APK found (every APK declares a split name)")?;
    let base = infos.remove(base_idx);
    let mut splits = infos;
    for split in &splits {
        if split.package != base.package {
            return Err(format!(
                "split {} belongs to package {} but base is {}",
                split.path, split.package, base.package
            ));
        }
        let name = split.split.as_deref().ok_or("multiple base APKs in package")?;
        if name.split('.').any(str::is_empty)
            || !name.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)) {
            return Err(format!("invalid split name: {name}"));
        }
    }
    splits.sort_by(|a, b| a.split.cmp(&b.split));

    let mut warnings = Vec::new();
    for s in &splits {
        if s.version_code != base.version_code {
            return Err(format!(
                "split {} has versionCode {} but base has {}",
                s.path, s.version_code, base.version_code
            ));
        }
        if s.signature.verified != base.signature.verified
            || s.signature.signer_cert_sha256() != base.signature.signer_cert_sha256()
        {
            return Err(format!(
                "split {} is signed by a different signer than the base APK",
                s.path
            ));
        }
    }
    for pair in splits.windows(2) {
        if pair[0].split == pair[1].split {
            return Err(format!("duplicate split name: {}", pair[0].split.as_deref().unwrap()));
        }
    }

    // union of ABIs and per-ABI library sets
    let mut by_abi: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for apk in std::iter::once(&base).chain(splits.iter()) {
        for l in &apk.libs {
            let entry = by_abi.entry(l.abi.clone()).or_default();
            if !entry.contains(&l.name) {
                entry.push(l.name.clone());
            }
        }
    }
    let native_abis = host_native_abis(host_arch);
    let backends = translation_backends_enabled();
    let mut candidates = Vec::new();
    for abi in host_abi_preference(host_arch) {
        if let Some(libs) = by_abi.get(abi) {
            let complete = std::iter::once(&base)
                .chain(splits.iter())
                .flat_map(|apk| &apk.libs)
                .filter(|lib| lib.abi == abi)
                // Apps also put archives and programs' data there, named like libraries; Android just unpacks those.
                .all(|lib| lib.elf.as_ref().is_none_or(|elf| elf.abi == abi));
            let host_native = native_abis.contains(&abi);
            let (route, available) = if host_native {
                ("native".to_string(), true)
            } else {
                let avail = backends.iter().any(|b| b.supports(abi, host_arch));
                ("dbt".to_string(), avail)
            };
            candidates.push(AbiCandidate {
                abi: abi.to_string(),
                libs: libs.clone(),
                complete,
                host_native,
                route,
                translation_available: available,
            });
        }
    }
    // ABIs shipped but not in the host preference list (e.g. mips)
    for abi in by_abi.keys() {
        if !candidates.iter().any(|c| &c.abi == abi) {
            warnings.push(format!("ABI {abi} is not supported on host {host_arch}"));
        }
    }
    let selected = candidates
        .iter()
        .find(|c| c.complete && c.translation_available && !lacks_engine(c, &candidates))
        // A stray library of another processor in the folder keeps nobody from installing on Android either.
        .or_else(|| candidates.iter().find(|c| c.host_native && std::iter::once(&base).chain(splits.iter())
            .flat_map(|apk| &apk.libs)
            .any(|lib| lib.abi == c.abi && lib.elf.as_ref().is_some_and(|elf| elf.abi == c.abi))));

    let abis: Vec<String> = by_abi.keys().cloned().collect();
    Ok(PackageSet {
        package: base.package.clone(),
        version_code: base.version_code,
        version_name: base.version_name.clone(),
        label: base.label.clone(),
        base,
        splits,
        abis,
        selected_abi: selected.map(|c| c.abi.clone()),
        selected_route: selected.map(|c| c.route.clone()),
        candidates,
        host_arch: host_arch.to_string(),
        warnings,
    })
}

/// Libraries that an app built with them cannot start without.
const ENGINES: [&str; 5] = ["libflutter.so", "libunity.so", "libil2cpp.so", "libreactnative.so", "libgodot_android.so"];

/// Some apps are built for ARM only while a plugin of theirs brings x86 libraries along. Android would pick
/// those, and the app would end at once for want of its engine.
fn lacks_engine(c: &AbiCandidate, all: &[AbiCandidate]) -> bool {
    let has = |c: &AbiCandidate, engine: &str| c.libs.iter().any(|l| l == engine);
    ENGINES.iter().any(|e| !has(c, e) && all.iter().any(|o| o.complete && o.translation_available && has(o, e)))
}

/// A translator backend description (Phase 1: registry is empty; backends arrive in Phase 4).
pub struct Backend {
    pub name: &'static str,
    pub guest_abi: &'static str,
    pub host_arch: &'static str,
}

impl Backend {
    pub fn supports(&self, abi: &str, host_arch: &str) -> bool {
        self.guest_abi == abi && self.host_arch == host_arch
    }
}

#[cfg(test)]
mod pkg_tests {
    use super::*;

    #[test]
    fn qualifies_relative_android_classes() {
        for name in [".Main", "Main", "org.example.Main"] {
            assert_eq!(normalize_component_name("org.example", name), "org.example.Main");
        }
        assert_eq!(normalize_component_name("org.example", "android.app.Application"), "android.app.Application");
    }

    #[test]
    fn launcher_alias_resolves_to_declared_activity() {
        let activity = |name: &str| Component {
            kind: "activity".into(), name: name.into(), exported: false, launcher: false,
            target_activity: None, actions: vec![], categories: vec![], meta_data: vec![],
        };
        let mut alias = activity("app.Icon");
        alias.kind = "activity-alias".into();
        alias.launcher = true;
        alias.target_activity = Some("app.Home".into());
        let entries = [activity("app.Other"), activity("app.Home"), alias];
        assert_eq!(resolve_launcher(entries.iter()).unwrap().name, "app.Home");
        assert!(resolve_launcher(entries[2..].iter()).is_none());
    }

    #[test]
    fn an_abi_without_the_engine_is_passed_over() {
        let abi = |libs: &[&str], usable| AbiCandidate {
            abi: String::new(), libs: libs.iter().map(|l| l.to_string()).collect(), complete: true, host_native: false,
            route: String::new(), translation_available: usable,
        };
        let (plugin, app) = (abi(&["libopus.so"], true), abi(&["libopus.so", "libflutter.so"], true));
        assert!(lacks_engine(&plugin, &[plugin.clone(), app.clone()]));
        assert!(!lacks_engine(&app, &[plugin.clone(), app.clone()]));
        // Without a translator there is nothing better.
        assert!(!lacks_engine(&plugin, &[plugin.clone(), abi(&["libflutter.so"], false)]));
        assert!(!lacks_engine(&plugin, &[plugin.clone(), abi(&["libextra.so"], true)]));
    }

    #[test]
    fn validates_package_names() {
        assert!(is_valid_package_name("com.example.hello"));
        assert!(is_valid_package_name("a"));
        assert!(is_valid_package_name("com.example.arm64_native"));
        assert!(!is_valid_package_name(""));
        assert!(!is_valid_package_name("../../escape"));
        assert!(!is_valid_package_name("com/example"));
        assert!(!is_valid_package_name("com..example"));
        assert!(!is_valid_package_name("com.1example"));
        assert!(!is_valid_package_name("com.example-app"));
    }
}
