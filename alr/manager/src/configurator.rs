//! `alr settings`: see and change every setting, for all apps or for one. This is what it does; `tui.rs` is the terminal.

use crate::config::{self, Entries, Kind, Setting, SETTINGS};
use std::path::PathBuf;

/// The settings in the order they are shown.
pub const GROUPS: &[(&str, &[&str])] = &[
    ("Screen", &["size", "density", "refresh", "rotate", "phone"]),
    ("Speed", &["gpu", "gpu_ui", "memory", "compile", "translate"]),
    ("Sound and network", &["audio", "microphone", "network"]),
    ("Controls and overlays", &["gestures", "mangohud", "log_hud"]),
    ("Google", &["google", "microg", "microg_sha256"]),
];

pub enum Key { Up, Down, Left, Right, Home, End, PageUp, PageDown, Tab, Enter, Erase, Delete, Escape, Clear, Quit, Char(char) }

/// Whose settings: `default` for every app, or a package.
pub struct Place { pub section: String, pub label: String }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum From { BuiltIn, EveryApp, ThisApp }

#[derive(PartialEq)]
pub enum Mode {
    Browse,
    /// Typing a value: the text and the cursor in it, in characters.
    Edit(Vec<char>, usize),
    /// Choosing one of `choices`.
    Choose(usize),
}

pub struct Configurator {
    file: PathBuf,
    entries: Entries,
    pub places: Vec<Place>,
    pub place: usize,
    pub at: usize,
    pub on_places: bool,
    pub mode: Mode,
    /// What happened last, and whether it went wrong.
    pub message: Option<(String, bool)>,
    /// The file cannot be read as it is now.
    pub broken: Option<String>,
}

pub fn shown() -> impl Iterator<Item = &'static Setting> {
    GROUPS.iter().flat_map(|g| g.1).filter_map(|name| SETTINGS.iter().find(|s| s.name == *name))
}

pub fn readable(setting: &Setting, value: &str) -> String {
    match (&setting.kind, value) {
        (Kind::Bool, "true") => "on".into(),
        (Kind::Bool, _) => "off".into(),
        (Kind::Text, "") if setting.name == "microg_sha256" => "none".into(),
        (_, "") => "automatic".into(),
        (_, v) if setting.name == "memory" => format!("{v} MiB"),
        (_, v) if setting.name == "refresh" => format!("{v} Hz"),
        (_, v) if setting.name == "density" => format!("{v} dpi"),
        (_, v) => v.into(),
    }
}

impl Configurator {
    /// `apps` are packages and names of what is installed; `wanted` is the one to start with.
    pub fn new(file: PathBuf, apps: Vec<(String, String)>, wanted: Option<&str>) -> Result<Self, String> {
        let entries = config::read(&file)?;
        let mut places: Vec<Place> = apps.into_iter().map(|(section, label)| Place { section, label }).collect();
        places.sort_by_key(|p| p.label.to_lowercase());
        for section in entries.iter().map(|e| e.0.as_str()).chain(wanted) {
            if section != "default" && !places.iter().any(|p| p.section == section) {
                places.push(Place { section: section.into(), label: section.into() });
            }
        }
        places.insert(0, Place { section: "default".into(), label: "Every app".into() });
        let place = wanted.and_then(|w| places.iter().position(|p| p.section == w)).unwrap_or(0);
        Ok(Self { file, entries, places, place, at: 0, on_places: false, mode: Mode::Browse, message: None, broken: None })
    }

    pub fn section(&self) -> &str { &self.places[self.place].section }
    pub fn setting(&self) -> &'static Setting { shown().nth(self.at).expect("inside the list") }

    /// Take over what others wrote meanwhile, such as F1 in a running app.
    pub fn reload(&mut self) {
        match config::read(&self.file) {
            Ok(entries) => { self.entries = entries; self.broken = None; }
            Err(e) => self.broken = Some(e),
        }
    }

    pub fn has_own(&self, place: &Place) -> bool { self.entries.iter().any(|e| e.0 == place.section) }

    pub fn value(&self, setting: &Setting) -> (String, From) {
        match config::configured(&self.entries, self.section(), setting.name) {
            Some(("default", v)) => (v.into(), From::EveryApp),
            Some((_, v)) => (v.into(), From::ThisApp),
            None => (setting.default.into(), From::BuiltIn),
        }
    }

    /// Set right here, not taken over from somewhere else.
    pub fn is_here(&self, setting: &Setting) -> bool {
        self.entries.iter().any(|e| e.0 == self.section() && e.1 == setting.name)
    }

    /// What counts when nothing is set here.
    fn normal(&self, setting: &Setting) -> String {
        Some(self.section()).filter(|s| *s != "default")
            .and_then(|_| config::configured(&self.entries, "default", setting.name))
            .map_or(setting.default, |v| v.1).into()
    }

    pub fn choices(&self) -> Vec<(String, String)> {
        let normal = self.normal(self.setting());
        let mut out = vec![(String::new(), format!("back to normal ({normal})")), ("alr".into(), "the truth: ALR Phone".into())];
        out.extend(crate::phones::all().map(|(name, hz)| (name.into(), format!("up to {hz} Hz"))));
        out.push(("/".into(), "a phone of your own...".into()));
        out
    }

    fn save(&mut self, value: &str) -> bool {
        let setting = self.setting();
        let section = self.section().to_string();
        if let Err(e) = config::write(&self.file, &section, &[(setting.name, value)]) {
            self.message = Some((e, true));
            return false;
        }
        self.reload();
        let whom = if section == "default" { "apps" } else { self.places[self.place].label.as_str() };
        let start = if section == "default" { "start" } else { "starts" };
        let now = readable(setting, &self.value(setting).0);
        self.message = Some((format!("Saved: {} is {now} the next time {whom} {start}.", setting.name), false));
        true
    }

    fn change(&mut self) {
        let setting = self.setting();
        let now = self.value(setting).0;
        match setting.kind {
            Kind::Bool => {
                let new = if now == "true" { "false" } else { "true" };
                // What is normal anyway needs no line in the file.
                let new = if self.normal(setting) == new { "" } else { new };
                self.save(new);
            }
            Kind::Phone => {
                let now = if self.is_here(setting) { now } else { String::new() };
                let choices = self.choices();
                self.mode = Mode::Choose(choices.iter().position(|c| c.0 == now).unwrap_or(choices.len() - 1));
            }
            _ => self.edit(now),
        }
    }

    fn edit(&mut self, text: String) {
        let text: Vec<char> = text.chars().collect();
        let end = text.len();
        self.mode = Mode::Edit(text, end);
    }

    /// False when it is time to leave.
    pub fn key(&mut self, key: Key) -> bool {
        if matches!(key, Key::Quit) { return false; }
        self.message = None;
        match std::mem::replace(&mut self.mode, Mode::Browse) {
            Mode::Browse => return self.browse(key),
            Mode::Edit(text, at) => self.typed(key, text, at),
            Mode::Choose(at) => {
                let choices = self.choices();
                match key {
                    Key::Escape | Key::Left => {}
                    Key::Enter | Key::Char(' ') => match choices[at].0.as_str() {
                        "/" => {
                            let now = self.value(self.setting()).0;
                            self.edit(if now.contains('/') { now } else { String::new() });
                        }
                        value => { self.save(value); }
                    },
                    key => self.mode = Mode::Choose(moved(at, choices.len(), &key)),
                }
            }
        }
        true
    }

    fn typed(&mut self, key: Key, mut text: Vec<char>, mut at: usize) {
        match key {
            Key::Escape => return,
            Key::Enter => {
                let value: String = text.iter().collect();
                if self.save(value.trim()) { return; }
            }
            Key::Char(c) => { text.insert(at, c); at += 1; }
            Key::Erase if at > 0 => { at -= 1; text.remove(at); }
            Key::Delete if at < text.len() => { text.remove(at); }
            Key::Clear => { text.clear(); at = 0; }
            Key::Left => at = at.saturating_sub(1),
            Key::Right => at = (at + 1).min(text.len()),
            Key::Home => at = 0,
            Key::End => at = text.len(),
            _ => {}
        }
        self.mode = Mode::Edit(text, at);
    }

    fn browse(&mut self, key: Key) -> bool {
        match key {
            Key::Escape | Key::Char('q') => return false,
            Key::Tab => self.on_places = !self.on_places,
            Key::Left => self.on_places = true,
            Key::Right => self.on_places = false,
            Key::Enter | Key::Char(' ') if self.on_places => self.on_places = false,
            Key::Enter | Key::Char(' ') => self.change(),
            Key::Erase | Key::Delete if !self.on_places => {
                if self.is_here(self.setting()) { self.save(""); }
                else { self.message = Some((format!("{} is not changed here.", self.setting().name), false)); }
            }
            key if self.on_places => self.place = moved(self.place, self.places.len(), &key),
            key => self.at = moved(self.at, shown().count(), &key),
        }
        true
    }
}

fn moved(at: usize, count: usize, key: &Key) -> usize {
    match key {
        Key::Up | Key::Char('k') => at.saturating_sub(1),
        Key::Down | Key::Char('j') => at + 1,
        Key::PageUp => at.saturating_sub(10),
        Key::PageDown => at + 10,
        Key::Home => 0,
        Key::End => count,
        _ => at,
    }.min(count - 1)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn sample(name: &str, text: &str) -> Configurator {
        let dir = std::env::temp_dir().join(format!("alr-configurator-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.toml");
        std::fs::write(&file, text).unwrap();
        Configurator::new(file, vec![("z.b".into(), "Notes".into()), ("a.b".into(), "Zebra".into())], None).unwrap()
    }
    pub fn finish(c: Configurator) { std::fs::remove_dir_all(c.file.parent().unwrap()).unwrap(); }
    pub fn select(c: &mut Configurator, name: &str) { c.at = shown().position(|s| s.name == name).unwrap(); }
    fn text(c: &Configurator) -> String { std::fs::read_to_string(&c.file).unwrap() }
    fn types(c: &mut Configurator, s: &str) { for ch in s.chars() { c.key(Key::Char(ch)); } }

    #[test]
    fn every_setting_is_shown_once() {
        let mut a: Vec<_> = shown().map(|s| s.name).collect();
        let mut b: Vec<_> = SETTINGS.iter().map(|s| s.name).collect();
        a.sort();
        b.sort();
        assert_eq!(a, b);
    }

    #[test]
    fn switches_and_goes_back() {
        let mut c = sample("switch", "# mine\n[default]\naudio = false\n");
        assert_eq!(c.places.iter().map(|p| p.label.as_str()).collect::<Vec<_>>(), ["Every app", "Notes", "Zebra"]);
        select(&mut c, "audio");
        assert_eq!(c.value(c.setting()), ("false".into(), From::EveryApp));
        c.place = 1;
        assert!(!c.is_here(c.setting()));
        c.key(Key::Enter);
        assert!(text(&c).ends_with("[\"z.b\"]\naudio = true\n") && c.is_here(c.setting()));
        assert_eq!(c.value(c.setting()), ("true".into(), From::ThisApp));
        c.key(Key::Enter); // the same as for every app: no line needed
        assert!(!c.is_here(c.setting()) && !text(&c).contains("audio = true"));
        c.place = 0;
        c.key(Key::Erase);
        assert_eq!(c.value(c.setting()), ("true".into(), From::BuiltIn));
        assert!(text(&c).starts_with("# mine\n"));
        finish(c);
    }

    #[test]
    fn types_values_and_refuses_bad_ones() {
        let mut c = sample("type", "");
        select(&mut c, "memory");
        c.key(Key::Enter);
        c.key(Key::Clear);
        types(&mut c, "99");
        c.key(Key::Enter);
        assert!(c.message.as_ref().unwrap().1 && matches!(c.mode, Mode::Edit(..)) && text(&c).is_empty());
        types(&mut c, "q9");
        c.key(Key::Left);
        c.key(Key::Erase);
        c.key(Key::End);
        c.key(Key::Erase);
        types(&mut c, "9");
        c.key(Key::Enter);
        assert_eq!(text(&c), "[default]\nmemory = 999\n");
        assert!(c.mode == Mode::Browse && !c.message.as_ref().unwrap().1);
        c.key(Key::Enter);
        types(&mut c, "1");
        c.key(Key::Escape);
        assert_eq!(text(&c), "[default]\nmemory = 999\n");
        finish(c);
    }

    #[test]
    fn chooses_a_phone() {
        let mut c = sample("phone", "");
        select(&mut c, "phone");
        c.key(Key::Enter);
        assert!(c.mode == Mode::Choose(0));
        c.key(Key::Down);
        c.key(Key::Enter);
        assert_eq!(text(&c), "[default]\nphone = \"alr\"\n");
        c.key(Key::Enter);
        assert!(c.mode == Mode::Choose(1));
        c.key(Key::End);
        c.key(Key::Enter);
        types(&mut c, "Acme/Phone 3/acme3");
        c.key(Key::Enter);
        assert_eq!(c.value(c.setting()).0, "Acme/Phone 3/acme3");
        finish(c);
    }

    #[test]
    fn a_file_broken_meanwhile_is_left_alone() {
        let mut c = sample("broken", "");
        std::fs::write(&c.file, "nonsense\n").unwrap();
        c.reload();
        assert!(c.broken.is_some());
        select(&mut c, "audio");
        c.key(Key::Enter);
        assert!(c.message.as_ref().unwrap().1);
        assert_eq!(text(&c), "nonsense\n");
        finish(c);
    }
}
