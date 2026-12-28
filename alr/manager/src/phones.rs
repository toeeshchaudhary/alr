//! Which phone an app believes it runs on. Some games offer high frame rates or better graphics only on phones they
//! know by name. Apps are told the one with the fastest screen unless the `phone` setting names another one, or `alr` for ALR's own name.
//!
//! Only names change: maker, model, device, chip. The build fingerprint stays ALR's own, so this is no way past
//! Play Integrity and is not meant to be one.

struct Phone { name: &'static str, maker: &'static str, model: &'static str, device: &'static str, chip: (&'static str, &'static str), hz: u32 }

const fn p(name: &'static str, maker: &'static str, model: &'static str, device: &'static str, chip: (&'static str, &'static str), hz: u32) -> Phone {
    Phone { name, maker, model, device, chip, hz }
}

/// Models and devices as in Google's list of supported devices.
const PHONES: &[Phone] = &[
    p("galaxy-s24-ultra", "samsung", "SM-S928B", "e3q", ("QTI", "SM8650"), 120),
    p("galaxy-s25-ultra", "samsung", "SM-S938B", "pa3q", ("QTI", "SM8750"), 120),
    p("oneplus-12", "OnePlus", "CPH2581", "OP595DL1", ("QTI", "SM8650"), 120),
    p("oneplus-13", "OnePlus", "CPH2653", "OP5D55L1", ("QTI", "SM8750"), 120),
    p("pixel-9-pro", "Google", "Pixel 9 Pro", "caiman", ("Google", "Tensor G4"), 120),
    p("pixel-10-pro", "Google", "Pixel 10 Pro", "blazer", ("Google", "Tensor G5"), 120),
    p("rog-phone-7", "asus", "ASUS_AI2205_A", "ASUS_AI2205", ("QTI", "SM8550"), 165),
    p("rog-phone-8", "asus", "ASUS_AI2401_A", "ASUS_AI2401", ("QTI", "SM8650"), 165),
    p("rog-phone-9-pro", "asus", "ASUSAI2501C", "ASUSAI2501", ("QTI", "SM8750"), 185),
    p("xiaomi-14", "Xiaomi", "23127PN0CG", "houji", ("QTI", "SM8650"), 120),
    p("xiaomi-15", "Xiaomi", "24129PN74G", "dada", ("QTI", "SM8750"), 120),
];

/// Names and fastest screens, to choose from.
pub fn all() -> impl Iterator<Item = (&'static str, u32)> { PHONES.iter().map(|p| (p.name, p.hz)) }

pub const DEFAULT: &str = "rog-phone-9-pro";

/// Refresh rate for a monitor. Phones have 60 to 120 Hz, some for games more. Drawing more often than 120 costs power
/// for little, so it takes a phone somebody chose.
pub fn refresh(monitor: u32, phone: Option<&Identity>, chosen: bool) -> u32 {
    monitor.clamp(30, phone.and_then(|p| p.hz).filter(|_| chosen).unwrap_or(120))
}

/// What a `phone` setting means: system properties, and the fastest screen that phone has.
#[derive(Debug, PartialEq)]
pub struct Identity { pub props: String, pub hz: Option<u32> }

pub fn identity(value: &str) -> Result<Identity, String> {
    if value == "alr" { return Ok(Identity { props: String::new(), hz: None }); } // identity.h has it
    if let Some(p) = PHONES.iter().find(|p| p.name == value) {
        let brand = if p.maker == "Google" { "google" } else { p.maker };
        let chip = format!(";ro.soc.manufacturer={};ro.soc.model={}", p.chip.0, p.chip.1);
        return Ok(Identity { props: props(brand, p.maker, p.model, p.device) + &chip, hz: Some(p.hz) });
    }
    let parts: Vec<&str> = value.split('/').map(str::trim).collect();
    let good = |s: &&str| !s.is_empty() && s.len() < 60 && s.chars().all(|c| c == ' ' || c.is_ascii_graphic() && !";=\"".contains(c));
    match parts[..] {
        [maker, model, device] if parts.iter().all(good) => Ok(Identity { props: props(maker, maker, model, device), hz: None }),
        _ => Err(format!("one of alr, {}, or a phone of your own as MAKER/MODEL/DEVICE", PHONES.iter().map(|p| p.name).collect::<Vec<_>>().join(", "))),
    }
}

fn props(brand: &str, maker: &str, model: &str, device: &str) -> String {
    let mut out = vec![format!("ro.build.product={device}"), format!("ro.product.board={device}")];
    for part in ["", "vendor.", "odm."] {
        for (key, value) in [("brand", brand), ("manufacturer", maker), ("model", model), ("name", device), ("device", device)] {
            out.push(format!("ro.product.{part}{key}={value}"));
        }
    }
    out.join(";")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_and_own_phones() {
        for p in PHONES {
            let i = identity(p.name).unwrap();
            assert!(i.props.contains(&format!(";ro.product.model={};", p.model)) && i.hz == Some(p.hz), "{}", p.name);
            assert!(i.props.len() < 1500 && !i.props.contains("fingerprint"), "identity.h has a 2048 byte buffer");
        }
        let best = identity(DEFAULT).unwrap();
        assert!(PHONES.iter().all(|p| Some(p.hz) <= best.hz));
        assert_eq!([refresh(240, Some(&best), true), refresh(240, Some(&best), false), refresh(60, Some(&best), true), refresh(240, None, true)], [185, 120, 60, 120]);
        assert_eq!(identity("alr"), Ok(Identity { props: String::new(), hz: None }));
        let own = identity("Acme/Phone 3/acme3").unwrap();
        assert!(own.props.contains("ro.product.manufacturer=Acme;ro.product.model=Phone 3;") && own.hz.is_none());
        for bad in ["nokia", "a/b", "a/b/c/d", "a//c", "a/b;ro.secure=0/c", "a/b=1/c"] { assert!(identity(bad).is_err(), "{bad}"); }
    }
}
