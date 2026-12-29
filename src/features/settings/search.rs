//! Finding settings by what the user types: words, `@` state filters and `#area`.

use super::registry::{self, Area, Def, Kind, Value};
use super::rules::Settings;

/// The `@` filters, with what each one means.
pub const STATES: [(&str, &str); 4] = [
    ("@changed", "what you changed"),
    ("@recent", "latest first"),
    ("@on", "switches that are on"),
    ("@off", "switches that are off"),
];

/// What a query asks for, split into its parts.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Query {
    /// `@changed`: only settings that differ from their default.
    pub changed: bool,
    /// `@recent`: only the settings changed lately, the latest first.
    pub recent: bool,
    /// `@on` and `@off`: only switches that are on, or off.
    pub on: bool,
    pub off: bool,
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
            } else if token == "@recent" {
                query.recent = true;
            } else if token == "@on" {
                query.on = true;
            } else if token == "@off" {
                query.off = true;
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
        !(self.changed || self.recent || self.on || self.off)
            && self.areas.is_empty()
            && self.words.is_empty()
    }
}

/// The settings the query matches, those whose label matches first, in registry order
/// otherwise; `@recent` lists them in the order of `recent`, the latest first. `text_of` gives
/// the words a setting is searched by, in the display language.
pub fn find(
    query: &Query,
    settings: &Settings,
    recent: &[&str],
    text_of: impl Fn(&'static Def) -> Searchable,
) -> Vec<&'static Def> {
    if query.is_empty() {
        return Vec::new();
    }
    let mut by_label = Vec::new();
    let mut by_other = Vec::new();
    for def in registry::defs() {
        if (query.changed || query.recent) && !def.is_changed(settings) {
            continue;
        }
        if query.recent && !recent.contains(&def.key) {
            continue;
        }
        if query.on || query.off {
            let state = match (&def.kind, def.get(settings)) {
                (Kind::Switch, Value::Bool(state)) => state,
                _ => continue,
            };
            if state && query.off || !state && query.on {
                continue;
            }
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
    if query.recent {
        by_label.sort_by_key(|def| recent.iter().position(|key| *key == def.key));
    }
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

/// What a suggested filter stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hint {
    Status(&'static str),
    Area(Area),
}

/// A filter the last word being typed could become.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub filter: String,
    pub hint: Hint,
}

/// Filters the word being typed (the text must not end in a space) points at: `@` lists the state
/// filters, `#` the areas, each narrowed by what follows. A plain word suggests an area only when
/// it is that area's whole name. Filters already in the text, and one typed in full, are left out.
pub fn suggestions(text: &str) -> Vec<Suggestion> {
    if text.ends_with(char::is_whitespace) {
        return Vec::new();
    }
    let mut words = text.split_whitespace().rev().map(str::to_lowercase);
    let Some(token) = words.next() else {
        return Vec::new();
    };
    let used: Vec<String> = words.collect();
    let area = |area: Area| Suggestion {
        filter: format!("#{}", area.id()),
        hint: Hint::Area(area),
    };
    let fresh = |filter: &str| filter != token && !used.iter().any(|word| word == filter);
    if token.starts_with('@') {
        return STATES
            .iter()
            .filter(|(filter, _)| filter.starts_with(token.as_str()) && fresh(filter))
            .map(|(filter, meaning)| Suggestion {
                filter: (*filter).to_owned(),
                hint: Hint::Status(meaning),
            })
            .collect();
    }
    let areas = Area::ALL.into_iter();
    if let Some(prefix) = token.strip_prefix('#') {
        return areas
            .filter(|a| a.id().starts_with(prefix) && fresh(&format!("#{}", a.id())))
            .map(area)
            .collect();
    }
    areas
        .filter(|a| {
            (a.id() == token || a.name().eq_ignore_ascii_case(&token))
                && fresh(&format!("#{}", a.id()))
        })
        .map(area)
        .collect()
}

/// `text` with the word being typed replaced by `filter`, ready for the next word.
pub fn accept(text: &str, filter: &str) -> String {
    match text.rsplit_once(char::is_whitespace) {
        Some((head, _)) => format!("{head} {filter} "),
        None => format!("{filter} "),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::settings::registry::Value;

    fn keys(query: &str, settings: &Settings) -> Vec<&'static str> {
        find(&Query::parse(query), settings, &[], |def| {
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
        registry::find("git_inline_blame")
            .unwrap()
            .set(&mut settings, Value::Bool(true));
        registry::find("terminal_cursor_blink")
            .unwrap()
            .set(&mut settings, Value::Bool(false));
        let changed = keys("@changed", &settings);
        assert_eq!(changed.len(), 2);
        assert!(changed.contains(&"git_inline_blame") && changed.contains(&"terminal_cursor_blink"));
        assert_eq!(keys("@changed #term", &settings), ["terminal_cursor_blink"]);
        assert!(keys("#term blame", &settings).is_empty());
        assert!(
            keys("#code", &settings)
                .iter()
                .all(|key| key.starts_with("language_features"))
        );
    }

    #[test]
    fn state_filters_pick_switches_and_recent_changes() {
        let mut settings = Settings::default();
        let blame = registry::find("git_inline_blame").unwrap();
        assert_eq!(blame.get(&settings), Value::Bool(false));
        assert!(!keys("@on", &settings).contains(&"git_inline_blame"));
        assert!(keys("@off", &settings).contains(&"git_inline_blame"));
        assert!(keys("@on @off", &settings).is_empty(), "no switch is both");
        assert!(
            keys("@off", &settings)
                .iter()
                .all(|key| matches!(registry::find(key).unwrap().kind, Kind::Switch)),
            "only switches have a state"
        );
        blame.set(&mut settings, Value::Bool(true));
        assert!(keys("@on", &settings).contains(&"git_inline_blame"));
        assert_eq!(keys("@on @changed", &settings), ["git_inline_blame"]);

        let wrap = registry::find("editor.soft_wrap").unwrap();
        let Value::Bool(was) = wrap.get(&settings) else {
            panic!("a switch");
        };
        wrap.set(&mut settings, Value::Bool(!was));
        let find_recent = |recent: &[&str]| -> Vec<&'static str> {
            find(&Query::parse("@recent"), &settings, recent, |def| {
                Searchable::english(def)
            })
            .into_iter()
            .map(|def| def.key)
            .collect()
        };
        assert_eq!(
            find_recent(&["editor.soft_wrap", "git_inline_blame", "terminal_cursor_blink"]),
            ["editor.soft_wrap", "git_inline_blame"],
            "latest first, only what is still changed"
        );
        assert!(find_recent(&[]).is_empty());
    }

    #[test]
    fn typing_a_filter_prefix_suggests_the_filter() {
        let filters = |text: &str| -> Vec<String> {
            suggestions(text).into_iter().map(|s| s.filter).collect()
        };
        assert_eq!(filters("@"), ["@changed", "@recent", "@on", "@off"]);
        assert_eq!(filters("@o"), ["@on", "@off"]);
        assert_eq!(filters("@r"), ["@recent"]);
        assert!(filters("@on").is_empty(), "typed in full");
        assert!(filters("@on ").is_empty(), "the word is finished");
        assert_eq!(filters("@changed @"), ["@recent", "@on", "@off"]);
        assert_eq!(filters("#").len(), Area::ALL.len());
        assert_eq!(filters("#te"), ["#terminal"]);
        assert_eq!(filters("#code"), ["#code-intelligence"]);
        assert!(filters("#files").is_empty());
        assert_eq!(filters("wrap #ed"), ["#editor"]);
        assert_eq!(filters("terminal"), ["#terminal"], "a whole area name");
        assert!(filters("term").is_empty(), "part of a word is not enough");
        assert!(filters("#terminal terminal").is_empty(), "already used");
        assert!(filters("").is_empty());
    }

    #[test]
    fn accepting_a_suggestion_replaces_the_word_being_typed() {
        assert_eq!(accept("@", "@changed"), "@changed ");
        assert_eq!(accept("wrap #te", "#terminal"), "wrap #terminal ");
        assert_eq!(accept("a  b", "#editor"), "a  #editor ");
    }
}
