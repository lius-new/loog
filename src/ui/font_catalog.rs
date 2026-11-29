//! Font families installed on this computer, for the font stack on the
//! Settings page.
//!
//! The family list is read from the system once, when the picker first needs
//! it, and kept as plain names. Single names are checked on demand and
//! remembered; the font manager reports no face for a name that is not
//! installed.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use skia_safe as sk;

/// Every installed family, in alphabetical order.
fn catalog() -> &'static [String] {
    static CATALOG: OnceLock<Vec<String>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut names: Vec<String> = sk::FontMgr::default()
            .family_names()
            // Vertical-writing variants are listed separately on Windows.
            .filter(|name| !name.is_empty() && !name.starts_with('@'))
            .collect();
        names.sort_by_key(|name| name.to_lowercase());
        names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        names
    })
}

/// Whether a font with this family name is installed.
pub fn is_installed(name: &str) -> bool {
    static KNOWN: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    let key = name.trim().to_lowercase();
    if key.is_empty() {
        return false;
    }
    let mut known = KNOWN
        .get_or_init(Default::default)
        .lock()
        .expect("font lookup cache poisoned");
    *known.entry(key).or_insert_with(|| {
        sk::FontMgr::default()
            .match_family_style(name.trim(), sk::FontStyle::normal())
            .is_some()
    })
}

/// Installed families that contain `filter` (any case) and are not in
/// `exclude`, in alphabetical order.
pub fn matches(filter: &str, exclude: &[String]) -> Vec<&'static str> {
    let filter = filter.trim().to_lowercase();
    catalog()
        .iter()
        .filter(|name| filter.is_empty() || name.to_lowercase().contains(&filter))
        .filter(|name| !exclude.iter().any(|taken| taken.eq_ignore_ascii_case(name)))
        .map(String::as_str)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_families_are_not_installed_and_listed_ones_are() {
        assert!(!is_installed("Surely Not A Font 9f3a"));
        assert!(!is_installed("  "));
        let listed = catalog().first().cloned();
        if let Some(name) = listed {
            assert!(is_installed(&name), "{name}");
            assert!(!matches(&name, &[]).is_empty());
            assert!(matches(&name, std::slice::from_ref(&name)).is_empty());
        }
        let all = matches("", &[]);
        assert!(
            all.windows(2)
                .all(|pair| pair[0].to_lowercase() <= pair[1].to_lowercase())
        );
        #[cfg(windows)]
        {
            assert!(is_installed("consolas"));
            assert!(matches("consol", &[]).contains(&"Consolas"));
        }
    }
}
