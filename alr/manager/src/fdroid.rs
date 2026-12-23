//! Apps straight from F-Droid: `alr search`, `alr show`, `alr install <name>` and `alr update`.
//!
//! The repository's list of apps names the SHA-256 of every APK. The list's own SHA-256 is in a small
//! file signed with F-Droid's key, whose fingerprint is below. So whatever serves the files, only what
//! F-Droid published gets as far as the checks of `alr install`.
//!
//! Kept in `~/.cache/alr/fdroid`: the parts of the list used here, looked up again after a day.

use crate::{alr_root, install_set, installed_packages, load_record, print_json, AppRecord};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

const REPO: &str = "https://f-droid.org/repo";
/// From https://f-droid.org/docs/Release_Channels_and_Signing_Keys/
const KEY: &str = "43238d512c1e5eb2d6569f4a3afbf5523418b82e0a3ed1552770abb9a9c9ccab";
/// The Android version ALR runs.
const SDK: i64 = 36;
const FRESH: Duration = Duration::from_secs(24 * 3600);
/// Of the cached list. Another number: fetch it again.
const FORMAT: u32 = 1;

// ---------------------------------------------------------------------- the list of apps

#[derive(Serialize, Deserialize)]
struct Index { format: u32, timestamp: i64, sha256: String, apps: Vec<App> }

#[derive(Serialize, Deserialize, Clone)]
struct App {
    package: String,
    name: String,
    summary: String,
    description: String,
    license: String,
    website: String,
    source: String,
    /// Whose builds to install when there is a choice.
    signer: Option<String>,
    versions: Vec<Version>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Version {
    code: i64,
    name: String,
    file: String,
    sha256: String,
    size: u64,
    min_sdk: i64,
    max_sdk: Option<i64>,
    /// Empty: no native code.
    abis: Vec<String>,
    signers: Vec<String>,
    /// "Beta" and the like. Empty: an ordinary release.
    channels: Vec<String>,
    /// What F-Droid warns about.
    warnings: Vec<String>,
}

/// F-Droid's own format, https://f-droid.org/docs/All_our_APIs/ (index-v2).
mod raw {
    use super::*;
    pub type Text = BTreeMap<String, String>;
    #[derive(Deserialize)]
    pub struct Entry { pub timestamp: i64, pub index: File }
    #[derive(Deserialize)]
    pub struct File { pub name: String, pub sha256: String, pub size: u64 }
    #[derive(Deserialize)]
    pub struct Index { pub packages: BTreeMap<String, Package> }
    #[derive(Deserialize)]
    pub struct Package { pub metadata: Metadata, pub versions: HashMap<String, Version> }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", default)]
    #[derive(Default)]
    pub struct Metadata {
        pub name: Text, pub summary: Text, pub description: Text, pub license: String, pub web_site: String,
        pub source_code: String, pub preferred_signer: Option<String>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Version {
        pub file: File, pub manifest: Manifest,
        #[serde(default)] pub release_channels: Vec<String>,
        #[serde(default)] pub anti_features: BTreeMap<String, serde::de::IgnoredAny>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Manifest {
        pub version_code: i64,
        #[serde(default)] pub version_name: String,
        #[serde(default)] pub uses_sdk: Sdk,
        #[serde(default)] pub max_sdk_version: Option<i64>,
        #[serde(default)] pub nativecode: Vec<String>,
        #[serde(default)] pub signer: Signer,
    }
    #[derive(Deserialize, Default)]
    #[serde(rename_all = "camelCase", default)]
    pub struct Sdk { pub min_sdk_version: i64 }
    #[derive(Deserialize, Default)]
    pub struct Signer { pub sha256: Vec<String> }
}

/// Text from the list, safe to print: no control or direction characters, no markup.
fn clean(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    // Descriptions may use simple HTML.
    while let Some(i) = rest.find('<') {
        out += &rest[..i];
        match rest[i..].find('>') {
            Some(j) if rest[i + 1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') => {
                if rest[i..].starts_with("<br") || rest[i..].starts_with("<p") || rest[i..].starts_with("<li") { out.push('\n'); }
                rest = &rest[i + j + 1..];
            }
            _ => { out.push('<'); rest = &rest[i + 1..]; }
        }
    }
    out += rest;
    for (from, to) in [("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&amp;", "&")] { out = out.replace(from, to); }
    out.retain(|c| c == '\n' || !(c.is_control() || matches!(c as u32, 0x200b..=0x200f | 0x2028..=0x202e | 0x2060..=0x2069 | 0xfeff)));
    out.trim().into()
}

fn line(s: &str) -> String { clean(s).split_whitespace().collect::<Vec<_>>().join(" ") }

fn english(t: &raw::Text) -> &str {
    ["en-US", "en", "en-GB"].iter().find_map(|l| t.get(*l)).or_else(|| t.values().next()).map_or("", |s| s)
}

fn convert(json: &[u8], timestamp: i64, sha256: &str) -> Result<Index, String> {
    let raw: raw::Index = serde_json::from_slice(json).map_err(|e| format!("F-Droid's list of apps: {e}"))?;
    let apps = raw.packages.into_iter().filter(|(p, _)| alr_apk::model::is_valid_package_name(p)).map(|(package, p)| {
        let m = p.metadata;
        let mut versions: Vec<Version> = p.versions.into_values().map(|v| Version {
            code: v.manifest.version_code, name: line(&v.manifest.version_name), file: v.file.name, sha256: v.file.sha256,
            size: v.file.size, min_sdk: v.manifest.uses_sdk.min_sdk_version, max_sdk: v.manifest.max_sdk_version,
            abis: v.manifest.nativecode, signers: v.manifest.signer.sha256, channels: v.release_channels,
            warnings: v.anti_features.into_keys().collect(),
        }).collect();
        versions.sort_by(|a, b| (b.code, &a.sha256).cmp(&(a.code, &b.sha256)));
        let name = Some(line(english(&m.name))).filter(|n| !n.is_empty()).unwrap_or_else(|| package.clone());
        App { name, summary: line(english(&m.summary)), description: clean(english(&m.description)), license: line(&m.license),
            website: line(&m.web_site), source: line(&m.source_code), signer: m.preferred_signer, versions, package }
    }).collect();
    Ok(Index { format: FORMAT, timestamp, sha256: sha256.into(), apps })
}

// ---------------------------------------------------------------------- fetching

fn cache() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()).map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join(".cache"));
    base.join("alr/fdroid")
}

/// Fetch `name` of the repository into `to`, at most `limit` bytes.
fn download(name: &str, to: &Path, limit: u64) -> Result<(), String> {
    if !name.starts_with('/') || name.contains("..") || !name.bytes().all(|c| c.is_ascii_alphanumeric() || b"/._-+~%@,=".contains(&c)) {
        return Err(format!("unexpected file name in F-Droid's list: {name:?}"));
    }
    let mut curl = Command::new("curl");
    curl.args(["--disable", "--fail", "--location", "--proto", "=https", "--proto-redir", "=https", "--retry", "2",
        "--connect-timeout", "20", "--speed-limit", "1000", "--speed-time", "30", "--max-filesize"]).arg(limit.to_string());
    if name.ends_with(".json") { curl.arg("--compressed"); }
    if limit > 1 << 20 && std::io::stderr().is_terminal() { curl.arg("--progress-bar"); } else { curl.args(["--silent", "--show-error"]); }
    let status = curl.arg("--output").arg(to).arg(format!("{REPO}{name}")).status().map_err(|e| format!("curl: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("could not fetch {REPO}{name}")) }
}

fn sha256(data: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

/// Fetch a file whose size and SHA-256 are known.
fn download_checked(name: &str, to: &Path, size: u64, hash: &str) -> Result<Vec<u8>, String> {
    download(name, to, size)?;
    if fs::metadata(to).map_err(|e| e.to_string())?.len() == size {
        let data = fs::read(to).map_err(|e| e.to_string())?;
        if sha256(&data) == hash { return Ok(data); }
    }
    Err(format!("{REPO}{name} is not what F-Droid published; nothing was installed from it"))
}

/// A directory for one download, gone afterwards.
struct Incoming(PathBuf);

impl Incoming {
    fn new() -> Result<Incoming, String> {
        use std::os::unix::fs::DirBuilderExt;
        fs::create_dir_all(cache()).map_err(|e| format!("create {}: {e}", cache().display()))?;
        let nanos = SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        let path = cache().join(format!("incoming-{}-{nanos}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&path).map_err(|e| format!("create {}: {e}", path.display()))?;
        Ok(Incoming(path))
    }
}

impl Drop for Incoming {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

/// The list of apps, at most a day old, or with `latest` as of now. Without a connection: the last one.
fn index(latest: bool) -> Result<Index, String> {
    let path = cache().join("apps.json");
    let kept = fs::read(&path).ok().and_then(|d| serde_json::from_slice::<Index>(&d).ok()).filter(|i| i.format == FORMAT);
    let age = fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
    let tmp = Incoming::new()?;
    let jar = tmp.0.join("entry.jar");
    if let Some(kept) = kept {
        if !latest && age.is_some_and(|a| a < FRESH) { return Ok(kept); }
        if let Err(e) = download("/entry.jar", &jar, 1 << 20) {
            eprintln!("alr: {e}; using the list from {} ago", ago(age.unwrap_or_default()));
            return Ok(kept);
        }
        return renew(&tmp, &jar, &path, Some(kept));
    }
    download("/entry.jar", &jar, 1 << 20)?;
    renew(&tmp, &jar, &path, None)
}

fn ago(d: Duration) -> String {
    match d.as_secs() / 3600 { h @ 0..=47 => format!("{h} h"), h => format!("{} days", h / 24) }
}

fn renew(tmp: &Incoming, jar: &Path, path: &Path, kept: Option<Index>) -> Result<Index, String> {
    let entry = entry(jar)?;
    if let Some(kept) = kept {
        // Someone in between could offer an old list, to keep a known hole open.
        if entry.timestamp < kept.timestamp { return Err("F-Droid's server offers an older list of apps than before".into()); }
        if entry.index.sha256 == kept.sha256 {
            if let Ok(f) = fs::File::options().append(true).open(path) { let _ = f.set_modified(SystemTime::now()); }
            return Ok(kept);
        }
    }
    eprintln!("Fetching F-Droid's list of apps");
    let json = download_checked(&entry.index.name, &tmp.0.join("index.json"), entry.index.size, &entry.index.sha256)?;
    let new = convert(&json, entry.timestamp, &entry.index.sha256)?;
    let next = tmp.0.join("apps.json");
    fs::write(&next, serde_json::to_vec(&new).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    fs::rename(&next, path).map_err(|e| e.to_string())?;
    Ok(new)
}

fn entry(jar: &Path) -> Result<raw::Entry, String> {
    let json = alr_apk::sig::read_signed_jar_entry(&alr_apk::zip::Zip::open(jar)?, "entry.json", KEY)
        .map_err(|e| format!("F-Droid's list of apps: {e}"))?;
    serde_json::from_slice(&json).map_err(|e| format!("F-Droid's list of apps: {e}"))
}

// ---------------------------------------------------------------------- choosing

/// Best first.
fn host_abis() -> &'static [&'static str] {
    if crate::host_arch() == "x86_64" { &["x86_64", "arm64-v8a"] } else { &["arm64-v8a"] }
}

impl Version {
    /// 0: made for this computer, or for any; then what needs translation. None: cannot run.
    fn rank(&self, abis: &[&str]) -> Option<usize> {
        if self.min_sdk > SDK || self.max_sdk.is_some_and(|m| m < SDK) { return None; }
        if self.abis.is_empty() { return Some(0); }
        abis.iter().position(|a| self.abis.iter().any(|b| a == b))
    }
}

impl App {
    /// What to install. With `signer`, that of the installed app, only what can replace it.
    fn choose(&self, signer: Option<&[String]>, abis: &[&str]) -> Option<&Version> {
        let fits = |v: &&Version| v.channels.is_empty() && v.rank(abis).is_some() && match (signer, &self.signer) {
            (Some(s), _) => v.signers == s,
            (None, Some(s)) => v.signers.contains(s),
            _ => true,
        };
        let newest = self.versions.iter().find(fits)?;
        // One release can have an APK for each processor, each with a number of its own.
        self.versions.iter().filter(fits).filter(|v| v.name == newest.name).min_by_key(|v| (v.rank(abis), -v.code))
    }
}

fn installable(app: &App) -> Option<&Version> { app.choose(None, host_abis()) }

/// The apps that have every word, best match first.
fn find<'a>(index: &'a Index, words: &[String]) -> Vec<(&'a App, &'a Version)> {
    let words: Vec<String> = words.iter().flat_map(|w| w.split_whitespace()).map(str::to_lowercase).collect();
    let all = words.join(" ");
    let mut hits: Vec<_> = index.apps.iter().filter_map(|a| {
        let (name, package, summary) = (a.name.to_lowercase(), a.package.to_lowercase(), a.summary.to_lowercase());
        if !words.iter().all(|w| name.contains(w) || package.contains(w) || summary.contains(w)) { return None; }
        let score = if name == all || package == all { 0 } else if name.starts_with(&all) { 1 }
            else if words.iter().all(|w| name.contains(w)) { 2 } else if words.iter().all(|w| package.contains(w)) { 3 } else { 4 };
        Some((score, name, a, installable(a)?))
    }).collect();
    hits.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    hits.into_iter().map(|h| (h.2, h.3)).collect()
}

/// The app with this package name or, if only one has it, this name.
fn get<'a>(index: &'a Index, what: &str) -> Result<&'a App, String> {
    if let Some(a) = index.apps.iter().find(|a| a.package == what) { return Ok(a); }
    let hits = find(index, &[what.into()]);
    let same: Vec<_> = hits.iter().filter(|h| h.0.name.eq_ignore_ascii_case(what)).collect();
    if let [(app, _)] = same[..] { return Ok(app); }
    let list: String = hits.iter().take(8).map(|(a, _)| format!("\n  {}  {}", a.package, a.name)).collect();
    Err(match (same.len(), list.is_empty()) {
        (_, true) => format!("F-Droid has no app {what:?} that runs here"),
        (0, _) => format!("F-Droid has no app called {what:?}. Similar:{list}"),
        _ => format!("several apps are called {what:?}. Give the package name:{list}"),
    })
}

fn warning(id: &str) -> &str {
    match id {
        "Ads" => "shows advertising",
        "Tracking" => "tracks you or reports your activity",
        "NonFreeNet" => "depends on a non-free network service",
        "TetheredNet" => "depends on one particular network service",
        "NonFreeAdd" => "promotes non-free add-ons",
        "NonFreeDep" => "needs other non-free apps",
        "NonFreeAssets" => "contains non-free media",
        "NonFreeComp" => "contains non-free parts",
        "UpstreamNonFree" => "the original version is not entirely free",
        "KnownVuln" => "HAS A KNOWN SECURITY HOLE",
        "NoSourceSince" => "its source code is no longer available",
        "NSFW" => "contains things not everyone wants to see",
        "DisabledAlgorithm" => "signed with an unsafe algorithm",
        other => other,
    }
}

fn mb(bytes: u64) -> String { format!("{:.1} MB", bytes as f64 / 1e6) }

// ---------------------------------------------------------------------- commands

pub fn search(words: &[String], json: bool) -> Result<(), String> {
    if words.is_empty() { return Err("usage: alr search <words> [--json]".into()); }
    let index = index(false)?;
    let hits = find(&index, words);
    if json { return print_json(&hits.iter().map(|h| h.0).collect::<Vec<_>>()); }
    if hits.is_empty() { return Err(format!("F-Droid has nothing for {:?} that runs here", words.join(" "))); }
    const MOST: usize = 25;
    let shown = &hits[..hits.len().min(MOST)];
    let wide = shown.iter().map(|h| h.0.package.len()).max().unwrap_or(0);
    let root = alr_root();
    for (app, version) in shown {
        let have = if load_record(&root, &app.package).is_ok() { "  [installed]" } else { "" };
        println!("{:wide$}  {} {}{have}\n{:wide$}  {}", app.package, app.name, version.name, "", app.summary);
    }
    if hits.len() > MOST { println!("\n{} more. Add a word to narrow it down.", hits.len() - MOST); }
    Ok(())
}

pub fn show(what: &str, json: bool) -> Result<(), String> {
    let index = index(false)?;
    let app = get(&index, what)?;
    if json { return print_json(app); }
    println!("{}\n{}\n", app.name, app.summary);
    let mut rows = vec![("Package", app.package.clone())];
    match installable(app) {
        Some(v) => {
            rows.push(("Version", format!("{} ({}), {}", v.name, v.code, mb(v.size))));
            rows.push(("Runs", if v.rank(host_abis()) == Some(0) { "directly".into() } else { "translated (ARM64 only)".into() }));
        }
        None => rows.push(("Version", "none that runs here".into())),
    }
    if let Ok(rec) = load_record(&alr_root(), &app.package) {
        rows.push(("Installed", format!("{} ({})", rec.version_name.unwrap_or_default(), rec.version_code)));
    }
    rows.extend([("Licence", app.license.clone()), ("Website", app.website.clone()), ("Source", app.source.clone())]);
    for w in installable(app).iter().flat_map(|v| &v.warnings) { rows.push(("Note", warning(w).into())); }
    for (name, value) in rows.iter().filter(|r| !r.1.is_empty()) { println!("{name:<10} {value}"); }
    if !app.description.is_empty() { println!("\n{}", app.description); }
    Ok(())
}

fn fetch_and_install(app: &App, version: &Version, old: Option<&AppRecord>) -> Result<AppRecord, String> {
    println!("{} {}, {}", app.name, version.name, mb(version.size));
    for w in &version.warnings { println!("  Note: {}", warning(w)); }
    let tmp = Incoming::new()?;
    let apk = tmp.0.join(format!("{}_{}.apk", app.package, version.code));
    download_checked(&version.file, &apk, version.size, &version.sha256)?;
    install_set(&[apk], old.and_then(|o| o.installer.as_deref()))
}

pub fn install(names: &[String], json: bool) -> Result<(), String> {
    let index = index(false)?;
    // All names first: a typo should not leave half of them installed.
    let apps = names.iter().map(|n| get(&index, n)).collect::<Result<Vec<_>, _>>()?;
    let mut done = vec![];
    for app in apps {
        let old = load_record(&alr_root(), &app.package).ok();
        let version = app.choose(old.as_ref().map(|o| &o.signer_cert_sha256[..]), host_abis()).ok_or_else(|| match &old {
            Some(_) if installable(app).is_some() =>
                format!("the installed {} is from another source, with another signature. Remove it first: alr uninstall --purge {}", app.name, app.package),
            _ => format!("{} has no version that runs here", app.name),
        })?;
        if let Some(old) = old.as_ref().filter(|o| o.version_code >= version.code) {
            println!("{} {} is already installed", app.name, old.version_name.as_deref().unwrap_or_default());
            continue;
        }
        let rec = fetch_and_install(app, version, old.as_ref())?;
        if !json { println!("  installed. Start it from the menu or with: alr run {}", rec.package); }
        done.push(rec);
    }
    if json { print_json(&done) } else { Ok(()) }
}

pub fn update(only: &[String]) -> Result<(), String> {
    let root = alr_root();
    let mut installed = installed_packages(&root);
    if !only.is_empty() {
        for p in only { load_record(&root, p)?; }
        installed.retain(|r| only.contains(&r.package));
    }
    if installed.is_empty() { println!("No apps are installed."); return Ok(()); }
    let index = index(true)?;
    let (mut count, mut failed) = (0, 0);
    for old in &installed {
        let Some(app) = index.apps.iter().find(|a| a.package == old.package) else { continue };
        let Some(new) = app.choose(Some(&old.signer_cert_sha256), host_abis()).filter(|v| v.code > old.version_code) else { continue };
        print!("{} -> ", old.version_name.as_deref().unwrap_or("?"));
        match fetch_and_install(app, new, Some(old)) {
            Ok(_) => count += 1,
            Err(e) => { eprintln!("alr: {}: {e}", old.package); failed += 1; }
        }
    }
    if failed > 0 { return Err(format!("{failed} of {} updates failed", failed + count)); }
    println!("{}", match count { 0 => "Everything from F-Droid is up to date.".into(), 1 => "1 app updated.".into(), n => format!("{n} apps updated.") });
    Ok(())
}

/// Whether an argument of `alr install` is a file, and not the name of an app.
pub fn is_file(arg: &str) -> bool { arg.contains('/') || arg.to_lowercase().ends_with(".apk") || Path::new(arg).is_file() }

#[cfg(test)]
mod tests {
    use super::*;

    fn version(code: i64, name: &str, abis: &[&str]) -> Version {
        Version { code, name: name.into(), file: "/a.apk".into(), sha256: String::new(), size: 1, min_sdk: 24, max_sdk: None,
            abis: abis.iter().map(|a| a.to_string()).collect(), signers: vec!["f".into()], channels: vec![], warnings: vec![] }
    }

    fn app(package: &str, name: &str, versions: Vec<Version>) -> App {
        App { package: package.into(), name: name.into(), summary: "Notes and lists".into(), description: String::new(), license: String::new(),
            website: String::new(), source: String::new(), signer: Some("f".into()), versions }
    }

    const PC: &[&str] = &["x86_64", "arm64-v8a"];

    #[test]
    fn only_f_droids_signature_counts() {
        let jar = include_bytes!("../tests/fdroid-entry.jar");
        let read = |d: &[u8], key: &str| alr_apk::zip::Zip::from_bytes(d.to_vec())
            .and_then(|z| alr_apk::sig::read_signed_jar_entry(&z, "entry.json", key));
        let json = read(jar, KEY).unwrap();
        assert_eq!(serde_json::from_slice::<raw::Entry>(&json).unwrap().index.name, "/index-v2.json");
        assert!(read(jar, &KEY.replace('4', "5")).unwrap_err().contains("unexpected key"));
        // No single changed bit may go unnoticed in what is returned.
        for i in 0..jar.len() {
            let mut d = jar.to_vec();
            d[i] ^= 1;
            if let Ok(other) = read(&d, KEY) { assert_eq!(other, json, "byte {i}"); }
        }
    }

    #[test]
    fn the_right_version_is_chosen() {
        let mut beta = version(50, "3.0-beta", &[]);
        beta.channels = vec!["Beta".into()];
        let mut other = version(45, "2.2", &[]);
        other.signers = vec!["developer".into()];
        let mut future = version(44, "2.1", &[]);
        future.min_sdk = SDK + 1;
        let a = app("a.b", "A", vec![beta, other, future, version(43, "2.0", &["armeabi-v7a"]), version(42, "2.0", &["arm64-v8a"]),
            version(41, "2.0", &["x86_64"]), version(30, "1.0", &["x86_64"])]);
        assert_eq!(a.choose(None, PC).unwrap().code, 41, "native before translated");
        assert_eq!(a.choose(None, &["arm64-v8a"]).unwrap().code, 42);
        assert_eq!(a.choose(Some(&["developer".into()]), PC).unwrap().code, 45, "an update keeps the signer");
        assert!(a.choose(Some(&["else".into()]), PC).is_none());
        assert!(app("a.b", "A", vec![version(1, "1", &["armeabi-v7a", "x86"])]).choose(None, PC).is_none());
    }

    #[test]
    fn apps_are_found_by_name() {
        let v = || vec![version(1, "1", &[])];
        let index = Index { format: FORMAT, timestamp: 0, sha256: String::new(),
            apps: vec![app("org.notes.plus", "Notes Plus", v()), app("org.notes", "Notes", v()), app("x.y", "Twin", v()), app("x.z", "twin", v())] };
        let names = |w: &str| find(&index, &[w.into()]).iter().map(|h| h.0.package.clone()).collect::<Vec<_>>();
        assert_eq!(names("notes"), ["org.notes", "org.notes.plus", "x.y", "x.z"]);
        assert_eq!(names("LISTS plus"), ["org.notes.plus"]);
        assert_eq!(get(&index, "notes").unwrap().package, "org.notes");
        assert_eq!(get(&index, "x.z").unwrap().name, "twin");
        assert!(get(&index, "twin").err().unwrap().contains("several"));
        assert!(get(&index, "note").err().unwrap().contains("Similar"));
    }

    #[test]
    fn text_is_safe_to_print() {
        assert_eq!(clean("a <b>bold</b> 1 < 2 &amp;lt; \u{1b}[31mred\u{202e}<br>x"), "a bold 1 < 2 &lt; [31mred\nx");
        assert_eq!(line(" a\n b "), "a b");
    }

    #[test]
    fn odd_file_names_are_refused() {
        for name in ["x.apk", "/../x", "/a?b", "/a b", "/a\nb"] {
            assert!(download(name, Path::new("/nonexistent/x"), 1).unwrap_err().contains("unexpected"), "{name}");
        }
        assert!(is_file("./markor") && is_file("X.APK") && !is_file("org.example.app"));
    }
}
