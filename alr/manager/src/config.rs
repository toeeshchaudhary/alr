//! Settings: `~/.config/alr/config.toml`, with a section for each app that needs its own.
//!
//! ```toml
//! [default]
//! memory = 4096
//!
//! ["com.example.game"]
//! size = "1920x1080"
//! memory = 7168
//! ```
//!
//! Strongest first: the command line, `ALR_*` variables, the app's section, `[default]`, built in.
//! The file is the subset of TOML shown above. A name written `ALR_SOMETHING` sets that variable.

use std::path::{Path, PathBuf};

pub enum Kind { Bool, Number(i64, i64), Size, Text, Phone }

pub struct Setting {
    pub name: &'static str,
    /// The variable that carries it to the code using it.
    pub var: &'static str,
    pub kind: Kind,
    pub default: &'static str,
    pub help: &'static str,
}

const fn s(name: &'static str, var: &'static str, kind: Kind, default: &'static str, help: &'static str) -> Setting {
    Setting { name, var, kind, default, help }
}

pub const SETTINGS: &[Setting] = &[
    s("size", "ALR_FRAME_SIZE", Kind::Size, "", "screen in pixels, WIDTHxHEIGHT; empty: a phone, turned the way the app wants"),
    s("density", "ALR_FRAME_DENSITY", Kind::Number(80, 640), "", "screen density in dpi; empty: that of a 360 dp wide phone"),
    s("refresh", "ALR_DISPLAY_REFRESH", Kind::Number(30, 360), "", "display refresh rate in Hz; empty: the monitor's, at most 120"),
    s("phone", "ALR_PHONE", Kind::Phone, crate::phones::DEFAULT, "phone the app believes it runs on, for games that ask; alr: ALR Phone"),
    s("rotate", "ALR_AUTO_ROTATE", Kind::Bool, "true", "turn the screen when the app asks for it"),
    s("gpu", "ALR_HOST_VULKAN", Kind::Bool, "true", "draw with this computer's Vulkan driver"),
    s("gpu_ui", "ALR_GPU_UI", Kind::Bool, "true", "draw app screens on the GPU too, as a phone does"),
    s("audio", "ALR_AUDIO", Kind::Bool, "true", "play sound"),
    s("microphone", "ALR_MICROPHONE", Kind::Text, "", "microphone for apps you allow to record: a PipeWire source, or off; empty: the desktop's own"),
    s("network", "ALR_NETWORK", Kind::Bool, "true", "let apps that declare INTERNET use the network"),
    s("memory", "ALR_MEMORY_MIB", Kind::Number(256, 8192), "4096", "memory the app may use, in MiB"),
    s("translate", "ALR_TRANSLATE", Kind::Bool, "true", "run ARM64-only apps through Tachyon on x86-64"),
    s("compile", "ALR_COMPILE", Kind::Bool, "true", "compile an app's Java code once, after installing it"),
    s("gestures", "ALR_GESTURES", Kind::Bool, "true", "swipe from the side edges for back, up from the bottom for home (F1)"),
    s("mangohud", "ALR_MANGOHUD", Kind::Bool, "false", "start with the frame rate overlay shown (F1), when MangoHud is installed"),
    s("log_hud", "ALR_LOG_HUD", Kind::Bool, "false", "start with the app's log shown over its picture (F3)"),
    s("google", "ALR_GOOGLE", Kind::Bool, "true", "Google sign-in and services, through microG, for apps made for them"),
    s("microg", "ALR_MICROG_APK", Kind::Text, "", "microG Services APK to use; empty: the one from `alr play`, if any"),
    s("microg_sha256", "ALR_MICROG_SHA256", Kind::Text, "", "its SHA-256"),
];

pub type Entries = Vec<(String, String, String)>; // section, name, value

pub fn path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join(".config"));
    base.join("alr/config.toml")
}

fn unquote(v: &str) -> &str {
    v.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(v)
}

/// A line without its comment. A `#` between quotes is not one.
fn code(line: &str) -> &str {
    let mut quoted = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '#' if !quoted => return line[..i].trim(),
            _ => {}
        }
    }
    line.trim()
}

fn section(line: &str) -> Option<&str> {
    code(line).strip_prefix('[').and_then(|l| l.strip_suffix(']')).map(|l| unquote(l.trim()))
}

pub fn parse(text: &str) -> Result<Entries, String> {
    let (mut out, mut at) = (Entries::new(), "default".to_string());
    for (n, line) in text.lines().enumerate() {
        let l = code(line);
        if l.is_empty() { continue; }
        if let Some(name) = section(line) { at = name.into(); continue; }
        let (k, v) = l.split_once('=').ok_or_else(|| format!("line {}: expected name = value", n + 1))?;
        let (k, v) = (unquote(k.trim()), unquote(v.trim()));
        check(k, v).map_err(|e| format!("line {}: {e}", n + 1))?;
        out.push((at.clone(), k.into(), v.into()));
    }
    Ok(out)
}

fn is_variable(name: &str) -> bool {
    name.starts_with("ALR_") && name.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_')
}

fn check(name: &str, value: &str) -> Result<(), String> {
    if value.contains(['"', '\n', '\0']) { return Err(format!("{name}: quotes and line breaks are not possible in a value")); }
    if is_variable(name) || value.is_empty() { return Ok(()); }
    let Some(setting) = SETTINGS.iter().find(|s| s.name == name) else {
        return Err(format!("no setting {name:?}; `alr config` lists them"));
    };
    let ok = match setting.kind {
        Kind::Bool => matches!(value, "true" | "false"),
        Kind::Number(low, high) => value.parse::<i64>().is_ok_and(|n| (low..=high).contains(&n)),
        Kind::Size => value.split_once('x').is_some_and(|(w, h)|
            w.parse().is_ok_and(|w: i32| (320..=2048).contains(&w)) && h.parse().is_ok_and(|h: i32| (240..=2048).contains(&h))),
        Kind::Text => true,
        Kind::Phone => crate::phones::identity(value).is_ok(),
    };
    if ok { return Ok(()); }
    Err(format!("{name} = {value}: expected {}", setting.kind.expects()))
}

impl Kind {
    pub fn expects(&self) -> String {
        match self {
            Kind::Bool => "true or false".into(),
            Kind::Phone => crate::phones::identity("").err().unwrap_or_default(),
            Kind::Number(low, high) => format!("a number from {low} to {high}"),
            Kind::Size => "WIDTHxHEIGHT, from 320x240 to 2048x2048".into(),
            Kind::Text => "any text".into(),
        }
    }
}

pub fn load() -> Result<Entries, String> { read(&path()) }

pub fn read(file: &Path) -> Result<Entries, String> {
    match std::fs::read_to_string(file) {
        Ok(text) => parse(&text).map_err(|e| format!("{}: {e}", file.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(format!("read {}: {e}", file.display())),
    }
}

pub fn configured<'a>(entries: &'a Entries, package: &str, name: &str) -> Option<(&'a str, &'a str)> {
    [package, "default"].iter().find_map(|at| entries.iter().rev().find(|e| e.0 == *at && e.1 == name))
        .map(|e| (e.0.as_str(), e.2.as_str()))
}

/// Value of a setting for an app and where it came from.
fn value(entries: &Entries, package: &str, setting: &Setting) -> (String, &'static str) {
    if let Ok(v) = std::env::var(setting.var) {
        let v = match (&setting.kind, v.as_str()) { (Kind::Bool, "1") => "true".into(), (Kind::Bool, "0") => "false".into(), _ => v };
        if !v.is_empty() { return (v, "environment"); }
    }
    match configured(entries, package, setting.name) {
        Some(("default", v)) => (v.into(), "default section"),
        Some((_, v)) => (v.into(), "app section"),
        None => (setting.default.into(), "built in"),
    }
}

/// Put the settings for `package` into the variables the rest of ALR reads. Before any threads start.
pub fn apply(package: &str) -> Result<(), String> {
    let entries = load()?;
    for setting in SETTINGS {
        let (v, from) = value(&entries, package, setting);
        if v.is_empty() || from == "environment" { continue; }
        if setting.name == "phone" && from == "built in" { std::env::set_var("ALR_PHONE_BUILT_IN", "1"); }
        std::env::set_var(setting.var, match v.as_str() { "true" => "1", "false" => "0", v => v });
    }
    for name in entries.iter().map(|e| &e.1).filter(|n| is_variable(n)) {
        if std::env::var_os(name).is_none() {
            if let Some((_, v)) = configured(&entries, package, name) { std::env::set_var(name, v); }
        }
    }
    Ok(())
}

pub fn on(var: &str) -> bool { std::env::var(var).as_deref() == Ok("1") }

/// `text` with one setting changed; comments and everything else stay as they are.
fn edited(text: &str, at: &str, name: &str, value: &str) -> String {
    let mut lines: Vec<String> = text.lines().map(Into::into).collect();
    let quoted = if value.bytes().all(|c| c.is_ascii_digit()) || matches!(value, "true" | "false") { value.to_string() }
        else { format!("\"{value}\"") };
    let entry = (!value.is_empty()).then(|| format!("{name} = {quoted}"));
    // Settings above the first section belong to [default].
    let (mut inside, mut end, mut found) = (at == "default", (at == "default").then_some(0), None);
    for (i, line) in lines.iter().enumerate() {
        if let Some(s) = section(line) { inside = s == at; if inside { end = Some(i + 1); } continue; }
        if !inside || code(line).is_empty() { continue; }
        end = Some(i + 1);
        if code(line).split_once('=').is_some_and(|(k, _)| unquote(k.trim()) == name) { found = Some(i); }
    }
    match (found, entry, end) {
        (Some(i), Some(e), _) => lines[i] = e,
        (Some(i), None, _) => { lines.remove(i); }
        (None, None, _) => {}
        (None, Some(e), Some(i)) if i > 0 => lines.insert(i, e),
        (None, Some(e), _) => {
            if !lines.is_empty() { lines.push(String::new()); }
            lines.push(if at == "default" { "[default]".into() } else { format!("[\"{at}\"]") });
            lines.push(e);
        }
    }
    lines.join("\n") + "\n"
}

/// Change settings in the section `at`.
pub fn set(at: &str, changes: &[(&str, &str)]) -> Result<(), String> {
    write(&path(), at, changes)
}

pub fn write(file: &Path, at: &str, changes: &[(&str, &str)]) -> Result<(), String> {
    read(file)?;
    let mut text = std::fs::read_to_string(file).unwrap_or_default();
    for (k, v) in changes {
        check(k, v)?;
        text = edited(&text, at, k, v);
    }
    std::fs::create_dir_all(file.parent().unwrap()).map_err(|e| e.to_string())?;
    let new = file.with_extension("toml.new");
    std::fs::write(&new, text).and_then(|_| std::fs::rename(&new, file)).map_err(|e| format!("write {}: {e}", file.display()))
}

/// `alr config [PACKAGE] [NAME=VALUE...]`: show the settings, or change some.
pub fn command(args: &[String]) -> Result<(), String> {
    let (package, changes) = match args.first() {
        Some(p) if !p.contains('=') => (p.as_str(), &args[1..]),
        _ => ("default", args),
    };
    if package != "default" && !alr_apk::model::is_valid_package_name(package) {
        return Err(format!("{package:?} is neither a package nor NAME=VALUE"));
    }
    let file = path();
    if !changes.is_empty() {
        let changes: Vec<_> = changes.iter().map(|c| c.split_once('=').ok_or_else(|| format!("{c:?}: expected NAME=VALUE")))
            .collect::<Result<_, _>>()?;
        set(package, &changes)?;
    }
    let entries = load()?;
    println!("{}{}\n", file.display(), if file.exists() { "" } else { " (not there yet: everything built in)" });
    for setting in SETTINGS {
        let (v, from) = value(&entries, package, setting);
        println!("{:<14} {:<12} {:<16} {}", setting.name, if v.is_empty() { "-" } else { &v }, from, setting.help);
    }
    let mut sections: Vec<&str> = entries.iter().map(|e| e.0.as_str()).filter(|s| *s != "default").collect();
    sections.dedup();
    if !sections.is_empty() { println!("\napps with settings of their own: {}", sections.join(", ")); }
    println!("\nchange: alr config [PACKAGE] NAME=VALUE    back to normal: alr config [PACKAGE] NAME=");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_documented_form() {
        let e = parse("memory = 4096 # MiB\n[\"a.b\"]\nsize = \"1920x1080\"\naudio = false\nALR_EGL = \"x#y\"\n").unwrap();
        assert_eq!(e[0], ("default".into(), "memory".into(), "4096".into()));
        assert_eq!(configured(&e, "a.b", "size"), Some(("a.b", "1920x1080")));
        assert_eq!(configured(&e, "a.b", "memory"), Some(("default", "4096")));
        assert_eq!(configured(&e, "c.d", "size"), None);
        assert_eq!(configured(&e, "a.b", "ALR_EGL"), Some(("a.b", "x#y")));
        for bad in ["memory = 1", "size = big", "audio = 1", "colour = red", "nonsense"] {
            assert!(parse(bad).unwrap_err().starts_with("line 1"), "{bad}");
        }
    }

    #[test]
    fn edits_keep_the_rest() {
        let text = "# mine\n[default]\naudio = true # loud\n\n[\"a.b\"]\nsize = \"640x480\"\n";
        let t = edited(text, "default", "memory", "2048");
        assert_eq!(t, "# mine\n[default]\naudio = true # loud\nmemory = 2048\n\n[\"a.b\"]\nsize = \"640x480\"\n");
        assert_eq!(edited(&t, "default", "memory", ""), text);
        assert_eq!(edited(text, "a.b", "size", "800x600"), text.replace("640x480", "800x600"));
        assert_eq!(edited("", "a.b", "audio", "false"), "[\"a.b\"]\naudio = false\n");
        assert_eq!(edited("audio = false\n", "default", "audio", "true"), "audio = true\n");
        assert!(parse(&edited(text, "c.d", "rotate", "false")).unwrap().contains(&("c.d".into(), "rotate".into(), "false".into())));
    }
}
