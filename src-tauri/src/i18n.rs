//! Text for the tray, notifications and errors. The pages read the same two files.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

const EN: &str = include_str!("../../ui/lang/en.json");
const TR: &str = include_str!("../../ui/lang/tr.json");
static TURKISH: AtomicBool = AtomicBool::new(false);

type Table = HashMap<String, String>;

fn tables() -> &'static (Table, Table) {
    static T: OnceLock<(Table, Table)> = OnceLock::new();
    T.get_or_init(|| {
        let read = |s| serde_json::from_str(s).expect("language file");
        (read(EN), read(TR))
    })
}

/// "en", "tr", or anything else for the language of Windows.
pub fn set(lang: &str) {
    let tr = match lang {
        "tr" => true,
        "en" => false,
        // SAFETY: no arguments; the low 10 bits are the primary language, 0x1f is Turkish.
        _ => unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() & 0x3ff == 0x1f },
    };
    TURKISH.store(tr, Ordering::Relaxed);
}

pub fn current() -> &'static str {
    if TURKISH.load(Ordering::Relaxed) { "tr" } else { "en" }
}

pub fn t(key: &str) -> String {
    let (en, tr) = tables();
    let table = if TURKISH.load(Ordering::Relaxed) { tr } else { en };
    table.get(key).cloned().unwrap_or_else(|| key.to_string())
}

/// `t` with `{x}` in the text replaced by `value`.
pub fn tx(key: &str, value: impl std::fmt::Display) -> String {
    t(key).replace("{x}", &value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_languages_have_the_same_keys_and_placeholders() {
        let (en, tr) = tables();
        for (k, v) in en {
            let other = tr.get(k).unwrap_or_else(|| panic!("tr.json lacks {k}"));
            assert_eq!(v.contains("{x}"), other.contains("{x}"), "{k}");
        }
        assert_eq!(en.len(), tr.len(), "tr.json has extra keys");
    }

    /// Every key used in the Rust code and the pages exists.
    #[test]
    fn used_keys_exist() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut missing = Vec::new();
        for dir in ["src", "../ui", "../ui/js"] {
            for f in std::fs::read_dir(root.join(dir)).unwrap().flatten() {
                let Ok(text) = std::fs::read_to_string(f.path()) else { continue };
                for start in ["t(\"", "tx(\"", "t('", "data-t=\"", "data-tip=\"", "data-ph=\""] {
                    for (at, _) in text.match_indices(start) {
                        // `t(` must be the whole function name, not the end of another one
                        let before = text[..at].chars().next_back();
                        if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.') {
                            continue;
                        }
                        let rest = &text[at + start.len()..];
                        let key: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_').collect();
                        let closed = rest[key.len()..].starts_with(['"', '\'']);
                        if closed && key.contains('.') && !tables().0.contains_key(&key) {
                            missing.push(format!("{key} in {}", f.path().display()));
                        }
                    }
                }
            }
        }
        assert!(missing.is_empty(), "{missing:#?}");
    }
}
