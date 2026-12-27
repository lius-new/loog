//! The colors of the package theme in use, kept for the next start.
//!
//! Settings are read, and the first frame drawn, before any extension package
//! has loaded, so a theme that a package contributes would first draw as the
//! default one. The last chosen package theme is remembered here and offered
//! before settings are read; the package's own copy replaces it once published.
use crate::features::settings::theme_id::ThemeId;
use crate::ui::{theme, theme_package};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Mutex;

/// A hash of the text on disk, or `None` when there is no remembered theme.
static KEPT: Mutex<Option<u64>> = Mutex::new(None);

fn fingerprint(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// Offers the remembered theme. Call before settings are read.
pub(crate) fn restore() {
    let Some(text) = read() else {
        return;
    };
    let Some((id, source)) = text.split_once('\n') else {
        return;
    };
    // Built-in themes need nothing remembered, and an id is a short word.
    if id.is_empty() || id.len() > 200 || ThemeId::parse(id).is_some() {
        return;
    }
    let Ok(parsed) = theme_package::parse(source) else {
        return;
    };
    theme::offer_remembered(id, &parsed.name, parsed.palette);
    *KEPT.lock().unwrap() = Some(fingerprint(&text));
}

/// Keeps `chosen` for the next start when it is a package theme, and forgets
/// the remembered one when it is not. Does nothing, and touches no file, when
/// the file already holds what this would write.
pub(crate) fn remember(chosen: ThemeId) {
    let mut kept = KEPT.lock().unwrap();
    match theme::remembered_text(chosen) {
        Some(text) => {
            let print = fingerprint(&text);
            if *kept != Some(print) && write(&text) {
                *kept = Some(print);
            }
        }
        None => {
            if kept.take().is_some() {
                forget();
            }
        }
    }
}

// Tests must not touch the user's configuration directory.
#[cfg(not(test))]
fn read() -> Option<String> {
    crate::infrastructure::settings_filesystem::read_theme_memory()
}
#[cfg(not(test))]
fn write(text: &str) -> bool {
    crate::infrastructure::settings_filesystem::write_theme_memory(text).is_ok()
}
#[cfg(not(test))]
fn forget() {
    crate::infrastructure::settings_filesystem::forget_theme_memory();
}
#[cfg(test)]
fn read() -> Option<String> {
    tests::DISK.lock().unwrap().clone()
}
#[cfg(test)]
fn write(text: &str) -> bool {
    *tests::DISK.lock().unwrap() = Some(text.to_owned());
    true
}
#[cfg(test)]
fn forget() {
    *tests::DISK.lock().unwrap() = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::settings::theme_id::REGISTRY_TURN;

    /// Stands in for the file.
    pub(super) static DISK: Mutex<Option<String>> = Mutex::new(None);

    fn palette_named(source: &str) -> (String, theme::Palette) {
        let parsed = theme_package::parse(source).unwrap();
        (parsed.name, parsed.palette)
    }

    const NIGHT: &str = r##"{ "name": "Night", "colors": { "bg": "#101418", "accent": "#ff8800" },
        "ansi_backgrounds": { "3": "#223344" }, "shadow_alpha": 90 }"##;

    #[test]
    fn a_remembered_theme_is_found_by_settings_before_its_package_loads() {
        let _turn = REGISTRY_TURN.lock().unwrap_or_else(|e| e.into_inner());
        *DISK.lock().unwrap() = None;
        *KEPT.lock().unwrap() = None;
        let (name, palette) = palette_named(NIGHT);
        theme::set_package_themes(vec![("test.cache.night".into(), name, palette)]);
        let night = ThemeId::parse("test.cache.night").unwrap();
        remember(night);
        let text = DISK.lock().unwrap().clone().expect("written");
        assert!(text.starts_with("test.cache.night\n"));

        // A new run: nothing is loaded, the theme is only on disk.
        theme::set_package_themes(Vec::new());
        assert!(ThemeId::parse("test.cache.night").is_none());
        *KEPT.lock().unwrap() = None;
        restore();
        let found = ThemeId::parse("test.cache.night").expect("offered before packages load");
        assert_eq!(found.theme().palette.bg.hex(), 0x101418);
        assert_eq!(found.theme().palette.accent.hex(), 0xff8800);
        assert_eq!(found.theme().palette.ansi_backgrounds[3], Some(0x223344));
        assert_eq!(found.theme().palette.shadow_alpha, 90);
        assert_eq!(found.theme().name, "Night");

        // Choosing it again changes nothing on disk.
        *DISK.lock().unwrap() = Some("changed behind our back".into());
        remember(found);
        assert_eq!(
            DISK.lock().unwrap().as_deref(),
            Some("changed behind our back"),
            "what is already remembered is not written again"
        );
        theme::set_package_themes(Vec::new());
    }

    #[test]
    fn the_package_copy_replaces_the_remembered_one_and_keeps_its_place() {
        let _turn = REGISTRY_TURN.lock().unwrap_or_else(|e| e.into_inner());
        *KEPT.lock().unwrap() = None;
        let (name, palette) = palette_named(NIGHT);
        theme::offer_remembered("test.cache.swap", &name, palette);
        let offered = ThemeId::parse("test.cache.swap").unwrap();
        let first = offered.theme() as *const _;

        // The same theme comes from its package: the very same copy stays.
        let (name, palette) = palette_named(NIGHT);
        theme::set_package_themes(vec![("test.cache.swap".into(), name, palette)]);
        assert_eq!(ThemeId::parse("test.cache.swap"), Some(offered));
        assert!(std::ptr::eq(offered.theme(), first), "nothing was copied");

        // A changed theme replaces it at the same index.
        let changed = NIGHT.replace("#101418", "#000011");
        let (name, palette) = palette_named(&changed);
        theme::set_package_themes(vec![("test.cache.swap".into(), name, palette)]);
        assert_eq!(ThemeId::parse("test.cache.swap"), Some(offered));
        assert_eq!(offered.theme().palette.bg.hex(), 0x000011);
        theme::set_package_themes(Vec::new());
    }

    #[test]
    fn choosing_a_built_in_theme_forgets_the_remembered_one() {
        let _turn = REGISTRY_TURN.lock().unwrap_or_else(|e| e.into_inner());
        *DISK.lock().unwrap() = Some("test.cache.old\n{}".into());
        *KEPT.lock().unwrap() = Some(1);
        remember(ThemeId::default());
        assert!(DISK.lock().unwrap().is_none());
        // With nothing remembered, nothing is removed.
        *DISK.lock().unwrap() = Some("untouched".into());
        remember(ThemeId::default());
        assert_eq!(DISK.lock().unwrap().as_deref(), Some("untouched"));
    }

    #[test]
    fn damaged_or_built_in_text_offers_nothing() {
        let _turn = REGISTRY_TURN.lock().unwrap_or_else(|e| e.into_inner());
        for text in [
            "no newline",
            "test.cache.bad\nnot json",
            "aura-dark\n{}",
            "\n{}",
        ] {
            *DISK.lock().unwrap() = Some(text.into());
            *KEPT.lock().unwrap() = None;
            restore();
            assert!(ThemeId::parse("test.cache.bad").is_none(), "{text}");
            assert!(KEPT.lock().unwrap().is_none(), "{text}");
        }
    }

    #[test]
    fn the_text_round_trips_every_color() {
        let (name, palette) = palette_named(NIGHT);
        let text = theme_package::to_source(&name, &palette);
        let again = theme_package::parse(&text).unwrap();
        assert_eq!(format!("{:?}", again.palette), format!("{:?}", palette));
        assert_eq!(again.name, name);
    }
}
