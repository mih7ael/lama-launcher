//! Interface language for messages made here (errors, launch notes, checks).
//! Uses the same dictionaries as the interface (src/i18n/<code>.json): the
//! English text is the key, and a missing translation falls back to English.
//! Placeholders are written {name}; see the `tr!` macro.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

const DICTIONARIES: [(&str, &str); 6] = [
    ("de", include_str!("../../src/i18n/de.json")),
    ("hr", include_str!("../../src/i18n/hr.json")),
    ("fr", include_str!("../../src/i18n/fr.json")),
    ("es", include_str!("../../src/i18n/es.json")),
    ("ru", include_str!("../../src/i18n/ru.json")),
    ("nb", include_str!("../../src/i18n/nb.json")),
];

/// 0 = English, otherwise index into DICTIONARIES + 1.
static CURRENT: AtomicUsize = AtomicUsize::new(0);
static PARSED: OnceLock<Vec<HashMap<String, String>>> = OnceLock::new();

fn parsed() -> &'static Vec<HashMap<String, String>> {
    PARSED.get_or_init(|| DICTIONARIES.iter().map(|(_, json)| serde_json::from_str(json).unwrap_or_default()).collect())
}

/// Windows display language as one of LAMA's codes (English otherwise).
fn windows_language() -> &'static str {
    let id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    match id & 0x3ff {
        0x07 => "de",
        0x1a => "hr",
        0x0c => "fr",
        0x0a => "es",
        0x19 => "ru",
        0x14 => "nb",
        _ => "en",
    }
}

/// Use the Windows display language. Called once at startup.
pub fn init() {
    set_code(windows_language());
}

fn set_code(code: &str) {
    let idx = DICTIONARIES.iter().position(|(c, _)| *c == code).map(|i| i + 1).unwrap_or(0);
    CURRENT.store(idx, Ordering::Relaxed);
}

/// The language in use ("en", "de", ...), for the interface.
pub fn current() -> &'static str {
    match CURRENT.load(Ordering::Relaxed) {
        0 => "en",
        i => DICTIONARIES[i - 1].0,
    }
}

/// Translate `text` and fill its {placeholders}. Use the `tr!` macro.
pub fn translate(text: &str, vars: &[(&str, &dyn std::fmt::Display)]) -> String {
    let idx = CURRENT.load(Ordering::Relaxed);
    let base = match idx {
        0 => text,
        i => parsed()[i - 1].get(text).map(String::as_str).filter(|s| !s.is_empty()).unwrap_or(text),
    };
    let mut out = base.to_string();
    for (k, v) in vars {
        out = out.replace(&format!("{{{k}}}"), &v.to_string());
    }
    out
}

/// `tr!("Closed {name}.", name = store.name)`: a translated message.
#[macro_export]
macro_rules! tr {
    ($text:literal) => {
        $crate::i18n::translate($text, &[])
    };
    ($text:literal, $($k:ident = $v:expr),+ $(,)?) => {
        $crate::i18n::translate($text, &[$((stringify!($k), &$v as &dyn std::fmt::Display)),+])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dictionaries_parse_and_fill_placeholders() {
        for (code, json) in DICTIONARIES {
            assert!(serde_json::from_str::<HashMap<String, String>>(json).is_ok(), "{code}.json is not valid");
        }
        set_code("en");
        let name = "Fortnite";
        assert_eq!(tr!("{name} is already running.", name = name), "Fortnite is already running.");
    }
}
