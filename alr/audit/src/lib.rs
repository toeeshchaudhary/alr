//! Phase 0 dependency auditor (PRD §12.1).
//!
//! - `scan_root`: walks a real Android product filesystem (extracted system image / device
//!   root) and builds an inventory graph: ELF executables and shared objects with symbols
//!   and DT_NEEDED edges, APK/JAR/DEX contents, APEX modules, configuration files.
//! - `scan_sources`: scans AOSP source trees for AIDL/HIDL interface definitions and
//!   public native symbol maps.
//! - `closure`: transitive dependency closure per compatibility profile with missing-node
//!   and unclassified-dependency coverage reporting.
//! - `render_report`: human-readable audit report.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub const AOSP_REVISION: &str = "android-16.0.0_r1";
pub const DEFAULT_CLASSIFY: &str = include_str!("../classify.tsv");
pub const DEFAULT_PROFILES: &str = include_str!("../profiles.json");

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Node {
    pub id: String,
    pub aosp_revision: String,
    pub kind: String,
    pub abi: Option<String>,
    pub source_path: Option<String>,
    pub installed_paths: Vec<String>,
    pub depends_on: Vec<String>,
    pub symbols: Vec<String>,
    pub undefined_symbols: Vec<String>,
    pub binder_interfaces: Vec<String>,
    pub host_backends: Vec<String>,
    pub disposition: String,
    pub profile: Option<String>,
    pub status: String,
    pub evidence: Vec<String>,
    pub tests: Vec<String>,
    pub license_review: String,
    pub size: u64,
    pub sha256: String,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Graph {
    pub generated_at: u64,
    pub root: String,
    pub aosp_revision: String,
    pub scanned_files: usize,
    pub skipped_files: usize,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

#[derive(Debug, Clone)]
pub struct ScanOptions {
    pub include_symbols: bool,
    pub include_java_api: bool,
    pub classify_tsv: Option<String>,
}

impl Default for ScanOptions {
    fn default() -> Self {
        ScanOptions {
            include_symbols: true,
            include_java_api: true,
            classify_tsv: Some(DEFAULT_CLASSIFY.to_string()),
        }
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn sha256_hex(data: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            walk(&p, out);
        } else if p.is_file() {
            out.push(p);
        } else if p.is_symlink() {
            // record symlink targets as evidence on the parent inventory when relevant
        }
    }
}

fn is_elf(data: &[u8]) -> bool {
    data.len() >= 4 && &data[0..4] == b"\x7fELF"
}

struct Rules {
    exact: BTreeMap<String, RuleRow>,
    globs: Vec<(String, RuleRow)>,
}

#[derive(Clone, Default)]
struct RuleRow {
    disposition: String,
    profile: Option<String>,
    host_backends: Vec<String>,
    license_review: String,
    notes: String,
}

fn load_rules(tsv: &str) -> Rules {
    let mut rules = Rules { exact: BTreeMap::new(), globs: Vec::new() };
    for line in tsv.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 2 {
            continue;
        }
        let row = RuleRow {
            disposition: cols[1].to_string(),
            profile: cols.get(2).filter(|s| !s.is_empty()).map(|s| s.to_string()),
            host_backends: cols
                .get(3)
                .map(|s| s.split(',').filter(|x| !x.is_empty()).map(|x| x.to_string()).collect())
                .unwrap_or_default(),
            license_review: cols.get(4).unwrap_or(&"").to_string(),
            notes: cols.get(5).unwrap_or(&"").to_string(),
        };
        let id = cols[0];
        if id.contains('*') {
            rules.globs.push((id.to_string(), row));
        } else {
            rules.exact.insert(id.to_string(), row);
        }
    }
    rules
}

/// Simple wildcard match supporting `*` anywhere (e.g. `native:*-aidl-cpp.so`).
fn wildcard_match(pattern: &str, text: &str) -> bool {
    if !pattern.contains('*') {
        return pattern == text;
    }
    let parts: Vec<&str> = pattern.split('*').collect();
    let mut pos = 0usize;
    if let Some(first) = parts.first() {
        if !first.is_empty() {
            if !text.starts_with(first) {
                return false;
            }
            pos = first.len();
        }
    }
    for (i, part) in parts.iter().enumerate().skip(1) {
        if part.is_empty() {
            continue;
        }
        let is_last = i == parts.len() - 1;
        match text[pos..].find(part) {
            Some(idx) => {
                if is_last && idx + part.len() != text.len() - pos {
                    return false;
                }
                pos += idx + part.len();
            }
            None => return false,
        }
    }
    true
}

impl Rules {
    fn apply(&self, node: &mut Node) {
        let row = self
            .exact
            .get(&node.id)
            .or_else(|| self.globs.iter().find(|(p, _)| wildcard_match(p, &node.id)).map(|(_, r)| r));
        if let Some(r) = row {
            node.disposition = r.disposition.clone();
            node.profile = r.profile.clone();
            if !r.host_backends.is_empty() {
                node.host_backends = r.host_backends.clone();
            }
            node.license_review = r.license_review.clone();
            if !r.notes.is_empty() {
                node.notes = r.notes.clone();
            }
        } else if node.disposition.is_empty() {
            node.disposition = "unclassified".into();
        }
        if node.license_review.is_empty() {
            node.license_review = "pending".into();
        }
    }
}

/// Walk a product filesystem and build the inventory graph.
pub fn scan_root(root: &Path, opts: &ScanOptions) -> Graph {
    let rules = load_rules(opts.classify_tsv.as_deref().unwrap_or(""));
    let mut files = Vec::new();
    walk(root, &mut files);

    // Aggregate by node id so the same soname in multiple partitions is one node.
    let mut nodes: BTreeMap<String, Node> = BTreeMap::new();
    let mut edges: Vec<Edge> = Vec::new();
    let mut scanned = 0usize;
    let mut skipped = 0usize;

    for path in &files {
        let rel = path.strip_prefix(root).unwrap_or(path).to_string_lossy().to_string();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");

        let meta = match std::fs::metadata(path) {
            Ok(m) => m,
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        // Only inspect files we care about by extension; count the rest as skipped.
        let interesting = matches!(
            ext,
            "so" | "apk" | "jar" | "apex" | "dex" | "rc" | "xml" | "prop" | "csv" | "map" | "txt" | "json" | "conf" | "pb"
        ) || (meta.permissions().mode() & 0o111 != 0 && !name.contains('.'));
        if !interesting {
            skipped += 1;
            continue;
        }
        if meta.len() > 512 * 1024 * 1024 {
            skipped += 1;
            continue;
        }
        let data = match std::fs::read(path) {
            Ok(d) => d,
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        scanned += 1;
        let hash = if meta.len() <= 32 * 1024 * 1024 { sha256_hex(&data) } else { String::new() };

        if is_elf(&data) && (ext == "so" || ext.is_empty() || ext == "bin") {
            match alr_apk::elf::parse(&data) {
                Ok(info) => {
                    let id = format!("native:{name}");
                    let kind = if ext == "so" { "elf_shared_object" } else { "elf_executable" };
                    let e = nodes.entry(id.clone()).or_insert_with(|| Node {
                        id: id.clone(),
                        aosp_revision: AOSP_REVISION.into(),
                        kind: kind.into(),
                        disposition: String::new(),
                        status: "verified".into(),
                        ..Default::default()
                    });
                    e.installed_paths.push(rel.clone());
                    e.abi.get_or_insert(info.abi.clone());
                    e.size += data.len() as u64;
                    if e.sha256.is_empty() {
                        e.sha256 = hash.clone();
                    }
                    for n in &info.needed {
                        if !e.depends_on.contains(n) {
                            e.depends_on.push(n.clone());
                        }
                    }
                    e.evidence.push(format!("{rel} (elf {} machine {})", info.abi, info.machine));
                    if opts.include_symbols {
                        if let Ok(syms) = alr_apk::elf::symbols(&data) {
                            for s in syms.defined {
                                if !e.symbols.contains(&s) {
                                    e.symbols.push(s);
                                }
                            }
                            for s in syms.undefined {
                                if !e.undefined_symbols.contains(&s) {
                                    e.undefined_symbols.push(s);
                                }
                            }
                        }
                    }
                }
                Err(err) => {
                    skipped += 1;
                    let _ = err;
                }
            }
            continue;
        }

        match ext {
            "apk" | "jar" => {
                let kind = if ext == "apk" { "apk" } else { "jar" };
                let id = format!("{kind}:{rel}");
                let mut node = Node {
                    id: id.clone(),
                    aosp_revision: AOSP_REVISION.into(),
                    kind: kind.into(),
                    installed_paths: vec![rel.clone()],
                    size: data.len() as u64,
                    sha256: hash,
                    status: "verified".into(),
                    disposition: String::new(),
                    ..Default::default()
                };
                if let Ok(zip) = alr_apk::zip::Zip::from_bytes(data.clone()) {
                    let mut classes = Vec::new();
                    let mut package = None;
                    let mut dex_count = 0;
                    for entry in &zip.entries {
                        if entry.name.ends_with(".dex") && !entry.name.contains('/') {
                            if let Ok(dex_bytes) = zip.read(&entry.name) {
                                if let Ok(dex) = alr_apk::dex::Dex::parse(&dex_bytes) {
                                    dex_count += 1;
                                    for c in &dex.classes {
                                        classes.push(c.class.clone());
                                    }
                                }
                            }
                        }
                    }
                    if zip.find("AndroidManifest.xml").is_some() {
                        if let Ok(m) = zip.read("AndroidManifest.xml") {
                            if let Ok(ax) = alr_apk::axml::parse(&m) {
                                package = ax.attr_str("package");
                            }
                        }
                    }
                    node.notes = format!(
                        "entries={} dex_files={} classes={}{}",
                        zip.entries.len(),
                        dex_count,
                        classes.len(),
                        package.map(|p| format!(" package={p}")).unwrap_or_default()
                    );
                    if opts.include_java_api {
                        node.symbols = classes;
                    }
                }
                nodes.insert(id, node);
            }
            "apex" => {
                let id = format!("apex:{name}");
                let mut node = Node {
                    id: id.clone(),
                    aosp_revision: AOSP_REVISION.into(),
                    kind: "apex".into(),
                    installed_paths: vec![rel.clone()],
                    size: data.len() as u64,
                    sha256: hash,
                    status: "verified".into(),
                    disposition: String::new(),
                    ..Default::default()
                };
                if let Ok(zip) = alr_apk::zip::Zip::from_bytes(data.clone()) {
                    let mut pkg = None;
                    if let Ok(m) = zip.read("AndroidManifest.xml") {
                        if let Ok(ax) = alr_apk::axml::parse(&m) {
                            pkg = ax.attr_str("package");
                            if let Some(vc) = ax.attr_i32("versionCode") {
                                node.notes = format!("versionCode={vc}");
                            }
                        }
                    }
                    node.notes = format!(
                        "{} payload={} package={}",
                        node.notes,
                        zip.find("apex_payload.img").map(|_| "yes").unwrap_or("no"),
                        pkg.unwrap_or_default()
                    );
                }
                nodes.insert(id, node);
            }
            "dex" => {
                let id = format!("dex:{rel}");
                let mut node = Node {
                    id: id.clone(),
                    aosp_revision: AOSP_REVISION.into(),
                    kind: "dex".into(),
                    installed_paths: vec![rel.clone()],
                    size: data.len() as u64,
                    sha256: hash,
                    status: "verified".into(),
                    disposition: String::new(),
                    ..Default::default()
                };
                if let Ok(dex) = alr_apk::dex::Dex::parse(&data) {
                    node.notes = format!("classes={}", dex.classes.len());
                    if opts.include_java_api {
                        node.symbols = dex.classes.iter().map(|c| c.class.clone()).collect();
                    }
                }
                nodes.insert(id, node);
            }
            "rc" | "xml" | "prop" | "csv" | "map" | "txt" | "json" | "conf" | "pb" => {
                let id = format!("config:{rel}");
                let kind = if rel.contains("etc/permissions") || rel.ends_with(".xml") && rel.contains("vintf") {
                    "config"
                } else {
                    "config"
                };
                nodes.insert(
                    id.clone(),
                    Node {
                        id,
                        aosp_revision: AOSP_REVISION.into(),
                        kind: kind.into(),
                        installed_paths: vec![rel.clone()],
                        size: data.len() as u64,
                        sha256: hash,
                        status: "verified".into(),
                        disposition: String::new(),
                        ..Default::default()
                    },
                );
            }
            _ => {
                skipped += 1;
            }
        }
    }

    // Finalize: classify and build depends_on node ids/edges.
    let mut out_nodes = Vec::with_capacity(nodes.len());
    for (_, mut node) in nodes {
        if node.kind == "elf_shared_object" || node.kind == "elf_executable" {
            node.depends_on = node
                .depends_on
                .iter()
                .map(|n| format!("native:{n}"))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            for d in &node.depends_on {
                edges.push(Edge { from: node.id.clone(), to: d.clone(), kind: "dt_needed".into() });
            }
            node.symbols.sort();
            node.symbols.dedup();
            node.undefined_symbols.sort();
            node.undefined_symbols.dedup();
        }
        node.installed_paths.sort();
        rules.apply(&mut node);
        out_nodes.push(node);
    }
    out_nodes.sort_by(|a, b| a.id.cmp(&b.id));

    Graph {
        generated_at: now_secs(),
        root: root.display().to_string(),
        aosp_revision: AOSP_REVISION.into(),
        scanned_files: scanned,
        skipped_files: skipped,
        nodes: out_nodes,
        edges,
    }
}

// ---------------------------------------------------------------------------
// Source scanner: AIDL / HIDL / symbol maps
// ---------------------------------------------------------------------------

fn rel_path(base: &Path, p: &Path) -> String {
    p.strip_prefix(base).unwrap_or(p).to_string_lossy().to_string()
}

pub fn scan_sources(dirs: &[PathBuf], classify_tsv: Option<&str>) -> Vec<Node> {
    let rules = load_rules(classify_tsv.unwrap_or(DEFAULT_CLASSIFY));
    let mut out: BTreeMap<String, Node> = BTreeMap::new();
    for dir in dirs {
        let mut files = Vec::new();
        walk(dir, &mut files);
        for p in &files {
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
            let rel = rel_path(dir, p);
            match ext {
                "aidl" => {
                    if let Ok(text) = std::fs::read_to_string(p) {
                        if let Some((name, methods)) = parse_aidl(&text) {
                            let id = format!("aidl:{name}");
                            let e = out.entry(id.clone()).or_insert_with(|| Node {
                                id: id.clone(),
                                aosp_revision: AOSP_REVISION.into(),
                                kind: "aidl_interface".into(),
                                status: "verified".into(),
                                disposition: String::new(),
                                ..Default::default()
                            });
                            e.source_path = Some(rel.clone());
                            e.symbols.extend(methods);
                            e.binder_interfaces.push(name);
                            e.evidence.push(rel.clone());
                        }
                    }
                }
                "hal" => {
                    if let Ok(text) = std::fs::read_to_string(p) {
                        if let Some((name, methods)) = parse_hidl(&text) {
                            let id = format!("hidl:{name}");
                            let e = out.entry(id.clone()).or_insert_with(|| Node {
                                id: id.clone(),
                                aosp_revision: AOSP_REVISION.into(),
                                kind: "hidl_interface".into(),
                                status: "verified".into(),
                                disposition: String::new(),
                                ..Default::default()
                            });
                            e.source_path = Some(rel.clone());
                            e.symbols.extend(methods);
                            e.binder_interfaces.push(name);
                            e.evidence.push(rel.clone());
                        }
                    }
                }
                "txt" if p.file_name().and_then(|n| n.to_str()).map(|n| n.ends_with(".map.txt")).unwrap_or(false) => {
                    if let Ok(text) = std::fs::read_to_string(p) {
                        let syms = parse_symbol_map(&text);
                        let lib = p.file_name().unwrap().to_string_lossy().replace(".map.txt", ".so");
                        let id = format!("native-symbols:{lib}");
                        let e = out.entry(id.clone()).or_insert_with(|| Node {
                            id: id.clone(),
                            aosp_revision: AOSP_REVISION.into(),
                            kind: "public_symbol_map".into(),
                            status: "verified".into(),
                            disposition: String::new(),
                            ..Default::default()
                        });
                        e.source_path = Some(rel.clone());
                        e.symbols.extend(syms);
                        e.evidence.push(rel.clone());
                    }
                }
                _ => {}
            }
        }
    }
    let mut nodes: Vec<Node> = out.into_values().collect();
    for n in &mut nodes {
        n.symbols.sort();
        n.symbols.dedup();
        rules.apply(n);
    }
    nodes
}

fn strip_comments(s: &str) -> String {
    s.lines()
        .map(|l| {
            let l = l.split("//").next().unwrap_or("");
            l.split("/*").next().unwrap_or("").trim().to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Extract interface/parcelable name and method signatures from an AIDL file.
pub fn parse_aidl(text: &str) -> Option<(String, Vec<String>)> {
    let text = strip_comments(text);
    let package = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("package ").map(|s| s.trim_end_matches(';').trim().to_string()))?;
    let mut name = None;
    let mut methods = Vec::new();
    let mut in_iface = false;
    let mut depth = 0i32;
    for line in text.lines() {
        let t = line.trim();
        if !in_iface {
            if let Some(pos) = t.find("interface ") {
                let rest = &t[pos + "interface ".len()..];
                let iface: String = rest
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                if !iface.is_empty() {
                    name = Some(format!("{package}.{iface}"));
                    in_iface = true;
                    depth = t.chars().filter(|c| *c == '{').count() as i32
                        - t.chars().filter(|c| *c == '}').count() as i32;
                }
            }
            continue;
        }
        if t.contains('(') {
            let sig: String = t
                .split(';')
                .next()
                .unwrap_or(t)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if !sig.is_empty() {
                methods.push(sig);
            }
        }
        depth += t.chars().filter(|c| *c == '{').count() as i32;
        depth -= t.chars().filter(|c| *c == '}').count() as i32;
        if depth <= 0 {
            break;
        }
    }
    let name = name?;
    Some((name, methods))
}

/// Extract `package@version::interface` and method signatures from a HIDL file.
pub fn parse_hidl(text: &str) -> Option<(String, Vec<String>)> {
    let text = strip_comments(text);
    let mut package = None;
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("package ") {
            package = Some(rest.trim_end_matches(';').trim().to_string());
        }
    }
    let pkg = package?;
    let mut name = None;
    let mut methods = Vec::new();
    let mut in_iface = false;
    for line in text.lines() {
        let t = line.trim();
        if !in_iface {
            if let Some(pos) = t.find("interface ") {
                let rest = &t[pos + "interface ".len()..];
                let iface: String = rest
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                if !iface.is_empty() {
                    name = Some(format!("{pkg}::{iface}"));
                    in_iface = true;
                }
            }
            continue;
        }
        if t.starts_with('}') {
            break;
        }
        if t.contains('(') {
            let sig: String = t
                .split(';')
                .next()
                .unwrap_or(t)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if !sig.is_empty() {
                methods.push(sig);
            }
        }
    }
    Some((name?, methods))
}

/// Parse an NDK/AOSP `lib*.map.txt` public symbol list.
pub fn parse_symbol_map(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_local = false;
    let mut depth = 0i32;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.contains("local:") {
            in_local = true;
        }
        if line.starts_with("global:") || line.starts_with("local:") || line.starts_with('}') {
            if line.starts_with('}') {
                depth -= 1;
                if depth <= 0 {
                    in_local = false;
                }
            }
            continue;
        }
        if line.contains('{') {
            depth += 1;
            continue;
        }
        if in_local {
            continue;
        }
        let sym = line.trim_end_matches(';').trim();
        if !sym.is_empty() && !sym.contains(' ') && !sym.starts_with('*') {
            out.push(sym.to_string());
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Profiles and closure
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub description: String,
    pub roots: Vec<String>,
    #[serde(default)]
    pub required_backends: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profiles {
    pub profiles: Vec<Profile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClosureResult {
    pub profile: String,
    pub roots_found: usize,
    pub roots_missing: Vec<String>,
    pub nodes: Vec<String>,
    pub missing_dependencies: Vec<String>,
    pub unclassified: Vec<String>,
    pub classified: usize,
    pub total: usize,
    pub coverage: f64,
}

pub fn load_profiles(json: &str) -> Result<Vec<Profile>, String> {
    let p: Profiles = serde_json::from_str(json).map_err(|e| format!("profiles: {e}"))?;
    Ok(p.profiles)
}

pub fn closure(graph: &Graph, profile: &Profile) -> ClosureResult {
    let index: BTreeMap<&str, &Node> = graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut missing_deps: BTreeSet<String> = BTreeSet::new();
    let mut roots_missing = Vec::new();
    let mut queue: Vec<String> = Vec::new();
    for r in &profile.roots {
        if index.contains_key(r.as_str()) {
            queue.push(r.clone());
        } else {
            roots_missing.push(r.clone());
        }
    }
    while let Some(id) = queue.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        if let Some(node) = index.get(id.as_str()) {
            for d in &node.depends_on {
                if index.contains_key(d.as_str()) {
                    queue.push(d.clone());
                } else {
                    missing_deps.insert(d.clone());
                }
            }
        }
    }
    let mut unclassified = Vec::new();
    let mut classified = 0usize;
    for id in &seen {
        if let Some(n) = index.get(id.as_str()) {
            if n.disposition == "unclassified" || n.disposition.is_empty() {
                unclassified.push(id.clone());
            } else {
                classified += 1;
            }
        }
    }
    let total = seen.len();
    ClosureResult {
        profile: profile.name.clone(),
        roots_found: profile.roots.len() - roots_missing.len(),
        roots_missing,
        nodes: seen.into_iter().collect(),
        missing_dependencies: missing_deps.into_iter().collect(),
        unclassified,
        classified,
        total,
        coverage: if total == 0 { 0.0 } else { classified as f64 / total as f64 },
    }
}

pub fn closure_all(graph: &Graph, profiles_json: &str) -> Result<Vec<ClosureResult>, String> {
    let profiles = load_profiles(profiles_json)?;
    Ok(profiles.iter().map(|p| closure(graph, p)).collect())
}

// ---------------------------------------------------------------------------
// Report
// ---------------------------------------------------------------------------

pub fn render_report(graph: &Graph, closures: &[ClosureResult]) -> String {
    let mut s = String::new();
    s.push_str("# ALR Phase 0 dependency audit report\n\n");
    s.push_str(&format!("- AOSP revision pin: `{}`\n", graph.aosp_revision));
    s.push_str(&format!("- Scanned root: `{}`\n", graph.root));
    s.push_str(&format!("- Generated: unix {}\n", graph.generated_at));
    s.push_str(&format!("- Files scanned: {}, skipped: {}\n\n", graph.scanned_files, graph.skipped_files));

    let mut by_kind: BTreeMap<&str, (usize, u64)> = BTreeMap::new();
    let mut by_disp: BTreeMap<&str, usize> = BTreeMap::new();
    let mut abis: BTreeSet<String> = BTreeSet::new();
    for n in &graph.nodes {
        let e = by_kind.entry(n.kind.as_str()).or_insert((0, 0));
        e.0 += 1;
        e.1 += n.size;
        *by_disp.entry(n.disposition.as_str()).or_insert(0) += 1;
        if let Some(a) = &n.abi {
            abis.insert(a.clone());
        }
    }
    s.push_str("## Inventory summary\n\n");
    s.push_str(&format!("- Nodes: {}\n- Edges (DT_NEEDED): {}\n- ABIs: {}\n\n", graph.nodes.len(), graph.edges.len(), abis.into_iter().collect::<Vec<_>>().join(", ")));
    s.push_str("| kind | nodes | bytes |\n|---|---|---|\n");
    for (k, (c, sz)) in &by_kind {
        s.push_str(&format!("| {k} | {c} | {sz} |\n"));
    }
    s.push_str("\n### Disposition\n\n| disposition | nodes |\n|---|---|\n");
    for (d, c) in &by_disp {
        s.push_str(&format!("| {d} | {c} |\n"));
    }
    let total = graph.nodes.len();
    let classified: usize = graph
        .nodes
        .iter()
        .filter(|n| n.disposition != "unclassified" && !n.disposition.is_empty())
        .count();
    s.push_str(&format!(
        "\nCoverage: {classified}/{total} nodes classified ({:.1}%). Unclassified nodes are listed in `inventory.json` as actionable work.\n\n",
        if total == 0 { 0.0 } else { classified as f64 * 100.0 / total as f64 }
    ));

    s.push_str("## Profile closure\n\n");
    for c in closures {
        s.push_str(&format!("### {}\n\n", c.profile));
        s.push_str(&format!(
            "- nodes in closure: {}\n- classified: {} ({:.1}%)\n- roots missing: {}\n- missing dependencies: {}\n",
            c.total,
            c.classified,
            c.coverage * 100.0,
            if c.roots_missing.is_empty() { "none".into() } else { c.roots_missing.join(", ") },
            if c.missing_dependencies.is_empty() {
                "none".into()
            } else {
                c.missing_dependencies.join(", ")
            }
        ));
        if !c.unclassified.is_empty() {
            s.push_str(&format!("- unclassified in closure ({}): {}\n", c.unclassified.len(), c.unclassified.join(", ")));
        }
        s.push('\n');
    }

    s.push_str("## Required runtime libraries (classified)\n\n| id | kind | abi | disposition | profile | backends | license | deps |\n|---|---|---|---|---|---|---|---|\n");
    for n in &graph.nodes {
        if n.kind.starts_with("elf") && n.disposition != "unclassified" && !n.disposition.is_empty() {
            s.push_str(&format!(
                "| {} | {} | {} | {} | {} | {} | {} | {} |\n",
                n.id,
                n.kind,
                n.abi.clone().unwrap_or_default(),
                n.disposition,
                n.profile.clone().unwrap_or_default(),
                n.host_backends.join(","),
                n.license_review,
                n.depends_on.len()
            ));
        }
    }
    s.push_str("\n## Top unclassified native nodes (candidates for triage)\n\n");
    let mut un: Vec<&Node> = graph
        .nodes
        .iter()
        .filter(|n| n.kind.starts_with("elf") && (n.disposition == "unclassified" || n.disposition.is_empty()))
        .collect();
    un.sort_by(|a, b| b.size.cmp(&a.size));
    for n in un.iter().take(30) {
        s.push_str(&format!("- {} ({}, {} bytes, {} deps)\n", n.id, n.abi.clone().unwrap_or_default(), n.size, n.depends_on.len()));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_aidl_interface() {
        let src = r#"
package android.os;
import android.os.IInterface;
// a comment
oneway interface IMyService {
    void ping();
    int getValue(in String key);
}
"#;
        let (name, methods) = parse_aidl(src).unwrap();
        assert_eq!(name, "android.os.IMyService");
        assert_eq!(methods.len(), 2);
        assert!(methods[0].contains("ping"));
        assert!(methods[1].contains("getValue"));
    }

    #[test]
    fn parses_hidl_interface() {
        let src = r#"
package android.hardware.demo@1.0;
interface IDemo {
    ping();
    int32_t get(in int32_t x) generates (int32_t y);
};
"#;
        let (name, methods) = parse_hidl(src).unwrap();
        assert_eq!(name, "android.hardware.demo@1.0::IDemo");
        assert_eq!(methods.len(), 2);
    }

    #[test]
    fn parses_symbol_map() {
        let src = "LIBC {\n  global:\n    __libc_init;\n    abort; # comment\n  local:\n    *;\n};\n";
        let syms = parse_symbol_map(src);
        assert_eq!(syms, vec!["__libc_init".to_string(), "abort".to_string()]);
    }

    #[test]
    fn closure_reports_missing_and_unclassified() {
        let node = |id: &str, deps: Vec<String>, disp: &str| Node {
            id: id.into(),
            kind: "elf_shared_object".into(),
            depends_on: deps,
            disposition: disp.into(),
            ..Default::default()
        };
        let graph = Graph {
            generated_at: 0,
            root: "/".into(),
            aosp_revision: AOSP_REVISION.into(),
            scanned_files: 0,
            skipped_files: 0,
            edges: vec![],
            nodes: vec![
                node("native:libfoo.so", vec!["native:libc.so".into(), "native:libmissing.so".into()], "port"),
                node("native:libc.so", vec![], "reuse"),
            ],
        };
        let profile = Profile {
            name: "p".into(),
            description: String::new(),
            roots: vec!["native:libfoo.so".into(), "native:libbar.so".into()],
            required_backends: vec![],
        };
        let c = closure(&graph, &profile);
        assert_eq!(c.roots_found, 1);
        assert_eq!(c.roots_missing, vec!["native:libbar.so".to_string()]);
        assert_eq!(c.missing_dependencies, vec!["native:libmissing.so".to_string()]);
        assert_eq!(c.total, 2);
        assert_eq!(c.classified, 2);
    }

    #[test]
    fn wildcard_rules_match() {
        assert!(wildcard_match("native:libmedia*.so", "native:libmedia.so"));
        assert!(wildcard_match("native:libmedia*.so", "native:libmedia_jni_utils.so"));
        assert!(wildcard_match("native:*-aidl-cpp.so", "native:audioflinger-aidl-cpp.so"));
        assert!(wildcard_match("native:android.hardware.*", "native:android.hardware.common-V2-cpp.so"));
        assert!(!wildcard_match("native:libmedia*.so", "native:libstagefright.so"));
        let rules = load_rules(DEFAULT_CLASSIFY);
        let mut n = Node { id: "native:audioflinger-aidl-cpp.so".into(), disposition: String::new(), ..Default::default() };
        rules.apply(&mut n);
        assert_eq!(n.disposition, "reuse");
    }

    #[test]
    fn loads_default_profiles_and_rules() {
        let profiles = load_profiles(DEFAULT_PROFILES).unwrap();
        assert_eq!(profiles.len(), 5);
        let rules = load_rules(DEFAULT_CLASSIFY);
        let mut n = Node { id: "native:libc.so".into(), disposition: String::new(), ..Default::default() };
        rules.apply(&mut n);
        assert_eq!(n.disposition, "reuse");
        let mut u = Node { id: "native:libweird.so".into(), disposition: String::new(), ..Default::default() };
        rules.apply(&mut u);
        assert_eq!(u.disposition, "unclassified");
    }
}
