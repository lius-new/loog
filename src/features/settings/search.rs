//! Finding settings by what the user types: words, `@changed` and `#area`.

use super::registry::{self, Area, Def};
use super::rules::Settings;

/// What a query asks for, split into its parts.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Query {
    /// `@changed`: only settings that differ from their default.
    pub changed: bool,
    /// `#area`: only settings of areas whose id starts with this text.
    pub areas: Vec<String>,
    /// Every word has to occur in the setting's text.
    pub words: Vec<String>,
}

impl Query {
    pub fn parse(text: &str) -> Self {
        let mut query = Self::default();
        for token in text.split_whitespace() {
            let token = token.to_lowercase();
            if token == "@changed" {
                query.changed = true;
            } else if let Some(area) = token.strip_prefix('#') {
                if !area.is_empty() {
                    query.areas.push(area.to_owned());
                }
            } else if token != "@" && token != "#" {
                query.words.push(token);
            }
        }
        query
    }

    /// Nothing to look for: the page shows its front page instead of results.
    pub fn is_empty(&self) -> bool {
        !self.changed && self.areas.is_empty() && self.words.is_empty()
    }
}

/// The settings the query matches, those whose label matches first, in registry order
/// otherwise. `text_of` gives the words a setting is searched by, in the display language.
pub fn find(
    query: &Query,
    settings: &Settings,
    text_of: impl Fn(&'static Def) -> Searchable,
) -> Vec<&'static Def> {
    if query.is_empty() {
        return Vec::new();
    }
    let mut by_label = Vec::new();
    let mut by_other = Vec::new();
    for def in registry::defs() {
        if query.changed && !def.is_changed(settings) {
            continue;
        }
        if !query
            .areas
            .iter()
            .all(|prefix| def.area.id().starts_with(prefix.as_str()))
        {
            continue;
        }
        let text = text_of(def);
        let label = text.label.to_lowercase();
        let rest = format!(
            "{} {} {} {} {}",
            text.area.to_lowercase(),
            text.group.to_lowercase(),
            text.desc.to_lowercase(),
            def.key,
            label
        );
        if !query.words.iter().all(|word| rest.contains(word.as_str())) {
            continue;
        }
        if !query.words.is_empty() && query.words.iter().all(|word| label.contains(word.as_str())) {
            by_label.push(def);
        } else {
            by_other.push(def);
        }
    }
    by_label.extend(by_other);
    by_label
}

/// The texts of one setting a search looks through.
pub struct Searchable {
    pub label: String,
    pub desc: String,
    pub group: String,
    pub area: String,
}

impl Searchable {
    /// The English texts; callers translate them for the display language.
    pub fn english(def: &Def) -> Self {
        Self {
            label: def.label.to_owned(),
            desc: def.desc.to_owned(),
            group: def.group.to_owned(),
            area: def.area.name().to_owned(),
        }
    }
}

/// Areas an `#area` filter can name, for the hint row under the search box.
pub fn filter_areas() -> [Area; 2] {
    [Area::Editor, Area::Terminal]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::settings::registry::Value;

    fn keys(query: &str, settings: &Settings) -> Vec<&'static str> {
        find(&Query::parse(query), settings, |def| {
            Searchable::english(def)
        })
        .into_iter()
        .map(|def| def.key)
        .collect()
    }

    #[test]
    fn an_empty_query_finds_nothing_and_filters_are_parsed() {
        let settings = Settings::default();
        assert!(keys("   ", &settings).is_empty());
        assert!(keys("@ #", &settings).is_empty());
        let query = Query::parse("Wrap @Changed #Editor lines");
        assert!(query.changed);
        assert_eq!(query.areas, ["editor"]);
        assert_eq!(query.words, ["wrap", "lines"]);
    }

    #[test]
    fn words_match_text_and_labels_rank_first() {
        let found = keys("wrap", &Settings::default());
        assert_eq!(found.first(), Some(&"editor.soft_wrap"));
        let found = keys("caret", &Settings::default());
        assert_eq!(
            found.first(),
            Some(&"smooth_caret"),
            "label hit before description hits"
        );
        assert!(found.len() > 1, "{found:?}");
        assert!(keys("wrap zzzz", &Settings::default()).is_empty());
    }

    #[test]
    fn area_and_changed_filters_combine() {
        let mut settings = Settings::default();
        assert!(keys("@changed", &settings).is_empty());
        registry::find("vim.enabled")
            .unwrap()
            .set(&mut settings, Value::Bool(true));
        registry::find("terminal_cursor_blink")
            .unwrap()
            .set(&mut settings, Value::Bool(false));
        assert_eq!(
            keys("@changed", &settings),
            ["vim.enabled", "terminal_cursor_blink"]
        );
        assert_eq!(keys("@changed #term", &settings), ["terminal_cursor_blink"]);
        assert!(keys("#term vim", &settings).is_empty());
        assert!(
            keys("#code", &settings)
                .iter()
                .all(|key| key.starts_with("language_features"))
        );
    }
}
