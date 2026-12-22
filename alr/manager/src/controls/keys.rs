//! Names for Linux input codes: they label the overlay and are what profiles store.

pub const MOUSE_LEFT: u32 = 0x110;
/// The two sticks are axes, not buttons; these codes stand for them in bindings.
pub const LEFT_STICK: u32 = 0x1000;
pub const RIGHT_STICK: u32 = 0x1001;

/// (code, stored name, short label)
const TABLE: &[(u32, &str, &str)] = &[
    (1, "Esc", "Esc"), (2, "1", "1"), (3, "2", "2"), (4, "3", "3"), (5, "4", "4"), (6, "5", "5"), (7, "6", "6"),
    (8, "7", "7"), (9, "8", "8"), (10, "9", "9"), (11, "0", "0"), (12, "-", "-"), (13, "=", "="),
    (14, "Backspace", "Bksp"), (15, "Tab", "Tab"), (16, "Q", "Q"), (17, "W", "W"), (18, "E", "E"), (19, "R", "R"),
    (20, "T", "T"), (21, "Y", "Y"), (22, "U", "U"), (23, "I", "I"), (24, "O", "O"), (25, "P", "P"), (26, "[", "["),
    (27, "]", "]"), (28, "Enter", "Enter"), (29, "Left Ctrl", "Ctrl"), (30, "A", "A"), (31, "S", "S"), (32, "D", "D"),
    (33, "F", "F"), (34, "G", "G"), (35, "H", "H"), (36, "J", "J"), (37, "K", "K"), (38, "L", "L"), (39, ";", ";"),
    (40, "'", "'"), (41, "`", "~"), (42, "Left Shift", "Shift"), (43, "\\", "\\"), (44, "Z", "Z"), (45, "X", "X"),
    (46, "C", "C"), (47, "V", "V"), (48, "B", "B"), (49, "N", "N"), (50, "M", "M"), (51, ",", ","), (52, ".", "."),
    (53, "/", "/"), (54, "Right Shift", "R Shift"), (56, "Left Alt", "Alt"), (57, "Space", "Space"),
    (58, "Caps Lock", "Caps"), (62, "F4", "F4"), (63, "F5", "F5"), (64, "F6", "F6"), (65, "F7", "F7"), (66, "F8", "F8"),
    (67, "F9", "F9"), (68, "F10", "F10"), (87, "F11", "F11"), (88, "F12", "F12"),
    (71, "Num 7", "N7"), (72, "Num 8", "N8"), (73, "Num 9", "N9"), (75, "Num 4", "N4"), (76, "Num 5", "N5"),
    (77, "Num 6", "N6"), (79, "Num 1", "N1"), (80, "Num 2", "N2"), (81, "Num 3", "N3"), (82, "Num 0", "N0"),
    (97, "Right Ctrl", "R Ctrl"), (100, "Right Alt", "R Alt"), (102, "Home", "Home"), (103, "Up", "\u{2191}"),
    (104, "Page Up", "PgUp"), (105, "Left", "\u{2190}"), (106, "Right", "\u{2192}"), (107, "End", "End"),
    (108, "Down", "\u{2193}"), (109, "Page Down", "PgDn"), (110, "Insert", "Ins"), (111, "Delete", "Del"),
    (MOUSE_LEFT, "Mouse left", "M1"), (0x111, "Mouse right", "M2"), (0x112, "Mouse middle", "M3"),
    (0x113, "Mouse back", "M4"), (0x114, "Mouse forward", "M5"),
    (0x130, "Pad A", "A"), (0x131, "Pad B", "B"), (0x133, "Pad X", "X"), (0x134, "Pad Y", "Y"), (0x136, "Pad LB", "LB"),
    (0x137, "Pad RB", "RB"), (0x138, "Pad LT", "LT"), (0x139, "Pad RT", "RT"), (0x13a, "Pad Select", "Sel"),
    (0x13b, "Pad Start", "Start"), (0x13d, "Pad L3", "L3"), (0x13e, "Pad R3", "R3"),
    (0x220, "Pad Up", "\u{2191}"), (0x221, "Pad Down", "\u{2193}"), (0x222, "Pad Left", "\u{2190}"),
    (0x223, "Pad Right", "\u{2192}"), (LEFT_STICK, "Left stick", "LS"), (RIGHT_STICK, "Right stick", "RS"),
];

pub const PAD_BUTTONS: &[u32] = &[0x130, 0x131, 0x133, 0x134, 0x136, 0x137, 0x138, 0x139, 0x13a, 0x13b, 0x13d, 0x13e];

pub fn name(code: u32) -> &'static str {
    TABLE.iter().find(|t| t.0 == code).map_or("", |t| t.1)
}

pub fn label(code: u32) -> &'static str {
    TABLE.iter().find(|t| t.0 == code).map_or("", |t| t.2)
}

pub fn known(code: u32) -> bool { TABLE.iter().any(|t| t.0 == code) }
pub fn is_mouse(code: u32) -> bool { (0x110..0x118).contains(&code) }
pub fn is_pad(code: u32) -> bool { (0x130..0x140).contains(&code) || (0x220..0x224).contains(&code) || code >= LEFT_STICK }

/// KeyEvent.KEYCODE_BUTTON_*. The d-pad reaches apps as hat axes, as it does on a phone.
pub fn android_pad(code: u32) -> Option<u16> {
    Some(match code {
        0x130 => 96, 0x131 => 97, 0x133 => 99, 0x134 => 100, 0x136 => 102, 0x137 => 103, 0x138 => 104, 0x139 => 105,
        0x13d => 106, 0x13e => 107, 0x13b => 108, 0x13a => 109, 0x13c => 110,
        _ => return None,
    })
}

fn parse<E: serde::de::Error>(s: &str) -> Result<u32, E> {
    if s.is_empty() { return Ok(0); }
    TABLE.iter().find(|t| t.1.eq_ignore_ascii_case(s)).map(|t| t.0)
        .ok_or_else(|| E::custom(format!("unknown key {s:?}")))
}

/// serde for one code.
pub mod name {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(code: &u32, s: S) -> Result<S::Ok, S::Error> { s.serialize_str(super::name(*code)) }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
        super::parse(&String::deserialize(d)?)
    }
}

/// serde for a list of codes.
pub mod names {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(codes: &[u32], s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(codes.iter().map(|c| super::name(*c)))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u32>, D::Error> {
        Vec::<String>::deserialize(d)?.iter().map(|s| super::parse(s)).collect()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_are_unique() {
        for (i, a) in super::TABLE.iter().enumerate() {
            for b in &super::TABLE[i + 1..] {
                assert!(a.0 != b.0 && !a.1.eq_ignore_ascii_case(b.1), "{a:?} {b:?}");
            }
        }
    }
}
