//! What the Settings page can show: every setting by key, with how to read, write and reset
//! it on the user's `Settings`. Pure data; the page and the commands only look settings up here.
//!
//! Colour theme and display language are deliberately absent: they are offered by the
//! extensions that supply the themes and language packs, so the application lists neither.

use super::font;
use super::rules::Settings;

/// A value a control reads or writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Bool(bool),
    /// Integer in the units the control shows (see [`Kind::Number::factor`]).
    Int(i64),
    /// The stored identifier of one option, or free text.
    Text(String),
}

/// The part of the page a setting is listed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Area {
    Appearance,
    Editor,
    CodeIntelligence,
    Files,
    Markdown,
    Terminal,
    Explorer,
    SourceControl,
    Updates,
}

impl Area {
    pub const ALL: [Self; 9] = [
        Self::Appearance,
        Self::Editor,
        Self::CodeIntelligence,
        Self::Files,
        Self::Markdown,
        Self::Terminal,
        Self::Explorer,
        Self::SourceControl,
        Self::Updates,
    ];

    /// Stable id used by the `#area` search filter.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Appearance => "appearance",
            Self::Editor => "editor",
            Self::CodeIntelligence => "code-intelligence",
            Self::Files => "files",
            Self::Markdown => "markdown",
            Self::Terminal => "terminal",
            Self::Explorer => "explorer",
            Self::SourceControl => "source-control",
            Self::Updates => "updates",
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Editor => "Editor",
            Self::CodeIntelligence => "Code intelligence",
            Self::Files => "Files and encoding",
            Self::Markdown => "Markdown",
            Self::Terminal => "Terminal",
            Self::Explorer => "Explorer",
            Self::SourceControl => "Source control",
            Self::Updates => "Updates",
        }
    }
}

/// Settings whose control is not a plain switch, number or choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Custom {
    /// Interface scale: a percentage, or automatic.
    UiScale,
    /// Font family stack of the editor or the terminal.
    EditorFontFamily,
    TerminalFontFamily,
    DefaultShell,
}

#[derive(Clone, Copy, Debug)]
pub enum Kind {
    Switch,
    Number {
        min: i64,
        max: i64,
        step: i64,
        /// Stored value = shown value × `factor` (MiB shown, bytes stored).
        factor: i64,
        unit: &'static str,
        /// Shown as a multiple of 100, as line heights are: 160 reads "1.6".
        ratio: bool,
    },
    /// `(stored id, label)`.
    Choice(&'static [(&'static str, &'static str)]),
    Custom(Custom),
    /// An ordered list edited entry by entry.
    List(List),
}

/// The settings that are ordered lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    /// `encoding.candidates`: charsets tried when detecting an encoding.
    Encodings,
    /// `file_associations`: path pattern and language rules, first match wins.
    Associations,
}

/// One entry of a [`List`] as the page shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub main: String,
    /// The language of a file association; empty for an encoding.
    pub detail: String,
}

impl List {
    pub fn entries(self, settings: &Settings) -> Vec<Entry> {
        match self {
            Self::Encodings => settings
                .encoding
                .candidates
                .iter()
                .map(|charset| Entry {
                    main: charset_label(serde_name(charset)),
                    detail: String::new(),
                })
                .collect(),
            Self::Associations => settings
                .file_associations
                .iter()
                .map(|rule| Entry {
                    main: rule.pattern.clone(),
                    detail: rule.language.clone(),
                })
                .collect(),
        }
    }

    /// The whole list as one comparable text, so "changed" and Recent work like for any setting.
    fn snapshot(self, settings: &Settings) -> String {
        match self {
            Self::Encodings => serde_json::to_string(&settings.encoding.candidates),
            Self::Associations => serde_json::to_string(&settings.file_associations),
        }
        .unwrap_or_default()
    }

    pub fn remove(self, settings: &mut Settings, index: usize) {
        match self {
            Self::Encodings => remove_at(&mut settings.encoding.candidates, index),
            Self::Associations => remove_at(&mut settings.file_associations, index),
        }
    }

    /// Moves an entry one place up (`true`) or down; at either end nothing happens.
    pub fn shift(self, settings: &mut Settings, index: usize, up: bool) {
        match self {
            Self::Encodings => shift_at(&mut settings.encoding.candidates, index, up),
            Self::Associations => shift_at(&mut settings.file_associations, index, up),
        }
    }

    /// Encodings that can still be added: every one not listed yet, as `(id, label)`.
    pub fn available_encodings(settings: &Settings) -> Vec<(&'static str, &'static str)> {
        CHARSETS
            .iter()
            .copied()
            .filter(|(id, _)| {
                from_serde_name::<crate::domain::encoding::Charset>(id)
                    .is_some_and(|charset| !settings.encoding.candidates.contains(&charset))
            })
            .collect()
    }

    pub fn add_encoding(settings: &mut Settings, id: &str) {
        if let Some(charset) = from_serde_name::<crate::domain::encoding::Charset>(id) {
            if !settings.encoding.candidates.contains(&charset) {
                settings.encoding.candidates.push(charset);
            }
        }
    }

    /// Appends a rule after checking it the way `settings.json` is checked on load.
    pub fn add_association(
        settings: &mut Settings,
        pattern: &str,
        language: &str,
    ) -> Result<(), String> {
        let rule = super::rules::FileAssociation {
            pattern: pattern.trim().to_owned(),
            language: language.trim().to_owned(),
        };
        crate::domain::language::validate_association(rule.spec())?;
        settings.file_associations.push(rule);
        Ok(())
    }

    fn reset(self, settings: &mut Settings, default: &Settings) {
        match self {
            Self::Encodings => settings
                .encoding
                .candidates
                .clone_from(&default.encoding.candidates),
            Self::Associations => settings
                .file_associations
                .clone_from(&default.file_associations),
        }
    }
}

fn remove_at<T>(list: &mut Vec<T>, index: usize) {
    if index < list.len() {
        list.remove(index);
    }
}

fn shift_at<T>(list: &mut [T], index: usize, up: bool) {
    let to = if up {
        index.checked_sub(1)
    } else {
        Some(index + 1)
    };
    if let Some(to) = to.filter(|to| *to < list.len() && index < list.len()) {
        list.swap(index, to);
    }
}

fn charset_label(id: String) -> String {
    CHARSETS
        .iter()
        .find(|(known, _)| *known == id)
        .map_or(id, |(_, label)| (*label).to_owned())
}

pub struct Def {
    /// Dotted path of the setting in `settings.json`.
    pub key: &'static str,
    pub label: &'static str,
    pub desc: &'static str,
    pub area: Area,
    pub group: &'static str,
    pub kind: Kind,
    get: fn(&Settings) -> Value,
    set: fn(&mut Settings, Value),
}

impl Def {
    pub fn get(&self, settings: &Settings) -> Value {
        (self.get)(settings)
    }

    /// Writes `value` after bringing it into range; ignores a value of the wrong type or an
    /// option this setting does not have.
    pub fn set(&self, settings: &mut Settings, value: Value) {
        let value = match (self.kind, value) {
            (Kind::Switch, value @ Value::Bool(_)) => value,
            (Kind::Number { min, max, .. }, Value::Int(n)) => Value::Int(n.clamp(min, max)),
            (Kind::Choice(options), Value::Text(id)) => {
                if !options.iter().any(|(option, _)| *option == id) {
                    return;
                }
                Value::Text(id)
            }
            _ => return,
        };
        (self.set)(settings, value);
    }

    pub fn default_value(&self) -> Value {
        self.get(&Settings::default())
    }

    pub fn is_changed(&self, settings: &Settings) -> bool {
        self.get(settings) != self.default_value()
    }

    pub fn reset(&self, settings: &mut Settings) {
        let default = Settings::default();
        match self.kind {
            Kind::Custom(custom) => custom.reset(settings, &default),
            Kind::List(list) => list.reset(settings, &default),
            _ => (self.set)(settings, self.get(&default)),
        }
    }
}

impl Custom {
    fn reset(self, settings: &mut Settings, default: &Settings) {
        match self {
            Self::UiScale => settings.ui_scale = default.ui_scale,
            Self::EditorFontFamily => {
                settings
                    .editor_font
                    .family
                    .clone_from(&default.editor_font.family);
            }
            Self::TerminalFontFamily => {
                settings
                    .terminal_font
                    .family
                    .clone_from(&default.terminal_font.family);
            }
            Self::DefaultShell => settings.default_shell = default.default_shell,
        }
    }
}

/// The value one step up or down from `value`, on the grid that starts at `min`, so a value
/// written by hand lines up again with the first step.
pub fn stepped(value: i64, min: i64, step: i64, up: bool) -> i64 {
    let step = step.max(1);
    let offset = value - min;
    let next = if up {
        (offset.div_euclid(step) + 1) * step
    } else if offset.rem_euclid(step) == 0 {
        offset - step
    } else {
        offset.div_euclid(step) * step
    };
    min + next
}

fn nothing(_: &mut Settings, _: Value) {}

macro_rules! switch {
    ($key:literal, $label:literal, $desc:literal, $area:ident, $group:literal,
     $($path:ident).+) => {
        Def {
            key: $key,
            label: $label,
            desc: $desc,
            area: Area::$area,
            group: $group,
            kind: Kind::Switch,
            get: |s| Value::Bool(s.$($path).+),
            set: |s, v| {
                if let Value::Bool(v) = v {
                    s.$($path).+ = v;
                }
            },
        }
    };
}

/// `factor` converts shown units to stored ones; `unit` and `ratio` only affect display.
macro_rules! number {
    ($key:literal, $label:literal, $desc:literal, $area:ident, $group:literal,
     $min:expr, $max:expr, $step:expr, $factor:expr, $unit:literal, $ratio:literal;
     $($path:ident).+) => {
        Def {
            key: $key,
            label: $label,
            desc: $desc,
            area: Area::$area,
            group: $group,
            kind: Kind::Number {
                min: $min as i64,
                max: $max as i64,
                step: $step as i64,
                factor: $factor,
                unit: $unit,
                ratio: $ratio,
            },
            get: |s| Value::Int(i64::try_from(s.$($path).+).unwrap_or(i64::MAX) / $factor),
            set: |s, v| {
                if let Value::Int(v) = v {
                    s.$($path).+ = (v * $factor) as _;
                }
            },
        }
    };
}

const CARET_MOTIONS: &[(&str, &str)] = &[("glide", "Glide"), ("trail", "Trail"), ("spring", "Spring"), ("arc", "Arc")];
const CARET_BLINKS: &[(&str, &str)] = &[("blink", "Blink"), ("breathe", "Breathe"), ("off", "Off")];
const COMPLETION_KEYS: &[(&str, &str)] = &[
    ("enter_and_tab", "Enter and Tab"),
    ("enter", "Enter"),
    ("tab", "Tab"),
];
const SEMANTIC: &[(&str, &str)] = &[("combined", "Combined"), ("off", "Off")];
const LINE_ENDINGS: &[(&str, &str)] = &[("lf", "LF"), ("crlf", "CRLF")];
const CHARSETS: &[(&str, &str)] = &[
    ("utf8", "UTF-8"),
    ("utf16le", "UTF-16 LE"),
    ("utf16be", "UTF-16 BE"),
    ("gbk", "GBK"),
    ("gb18030", "GB18030"),
    ("big5", "Big5"),
    ("shift_jis", "Shift JIS"),
    ("euc-jp", "EUC-JP"),
    ("euc-kr", "EUC-KR"),
    ("windows-1252", "Windows-1252"),
];

fn serde_name<T: serde::Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(name)) => name,
        _ => String::new(),
    }
}

fn from_serde_name<T: serde::de::DeserializeOwned>(name: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(name.to_owned())).ok()
}

static DEFS: &[Def] = &[
    Def {
        key: "ui_scale",
        label: "Interface scale",
        desc: "Scale the entire app, including tabs, panels and menus.",
        area: Area::Appearance,
        group: "",
        kind: Kind::Custom(Custom::UiScale),
        // Automatic is stored as null and shown as "Auto"; -1 stands for it here.
        get: |s| Value::Int(s.ui_scale.map_or(-1, i64::from)),
        set: nothing,
    },
    Def {
        key: "editor_font.family",
        label: "Font family",
        desc: "Tried in order, top to bottom. The first installed font draws each character.",
        area: Area::Editor,
        group: "Text",
        kind: Kind::Custom(Custom::EditorFontFamily),
        get: |s| Value::Text(s.editor_font.family.clone()),
        set: nothing,
    },
    number!("editor_font.size", "Font size", "Size of code text in pixels.", Editor, "Text",
        font::MIN_SIZE, font::MAX_SIZE, 1, 1, "px", false; editor_font.size),
    number!("editor_font.weight", "Font weight", "400 is regular, 700 is bold.", Editor, "Text",
        font::MIN_WEIGHT, font::MAX_WEIGHT, font::WEIGHT_STEP, 1, "", false; editor_font.weight),
    number!("editor_font.line_height", "Line height",
        "Height of each code line, as a multiple of the font size.", Editor, "Text",
        font::MIN_LINE_HEIGHT, font::MAX_LINE_HEIGHT, font::LINE_HEIGHT_STEP, 1, "", true;
        editor_font.line_height),
    switch!(
        "smooth_caret",
        "Smooth caret movement",
        "Animate the caret when typing, navigating or clicking.",
        Editor,
        "Text",
        smooth_caret
    ),
    Def {
        key: "caret_motion",
        label: "Caret movement style",
        desc: "How the caret travels when smooth movement is on.",
        area: Area::Editor,
        group: "Text",
        kind: Kind::Choice(CARET_MOTIONS),
        get: |s| Value::Text(serde_name(&s.caret_motion)),
        set: |s, v| {
            if let Value::Text(name) = v {
                if let Some(chosen) = from_serde_name(&name) {
                    s.caret_motion = chosen;
                }
            }
        },
    },
    Def {
        key: "caret_blink",
        label: "Caret blinking",
        desc: "How the resting caret blinks.",
        area: Area::Editor,
        group: "Text",
        kind: Kind::Choice(CARET_BLINKS),
        get: |s| Value::Text(serde_name(&s.caret_blink)),
        set: |s, v| {
            if let Value::Text(name) = v {
                if let Some(chosen) = from_serde_name(&name) {
                    s.caret_blink = chosen;
                }
            }
        },
    },
    switch!(
        "caret_squash",
        "Caret squash and stretch",
        "Stretch the caret in flight and flatten it where it lands.",
        Editor,
        "Text",
        caret_squash
    ),
    switch!(
        "caret_landing",
        "Caret landing ring",
        "Ring the place the caret jumped far to.",
        Editor,
        "Text",
        caret_landing
    ),
    switch!(
        "editor.soft_wrap",
        "Soft wrap",
        "Wrap long lines to the editor width without changing the text.",
        Editor,
        "Display",
        editor.soft_wrap
    ),
    switch!(
        "editor.match_brackets",
        "Matching brackets",
        "Highlight the bracket that pairs with the one at the caret.",
        Editor,
        "Display",
        editor.match_brackets
    ),
    switch!(
        "editor.indent_guides",
        "Indent guides",
        "Draw a vertical line at each indentation level.",
        Editor,
        "Display",
        editor.indent_guides
    ),
    switch!(
        "editor.sticky_scroll",
        "Sticky scroll",
        "Keep the enclosing scopes pinned to the top while scrolling.",
        Editor,
        "Display",
        editor.sticky_scroll
    ),
    number!("editor.sticky_scroll_max_lines", "Sticky scroll lines",
        "Most scope lines pinned at once.", Editor, "Display", 1, 20, 1, 1, "", false;
        editor.sticky_scroll_max_lines),
    switch!(
        "editor.show_whitespace",
        "Visible whitespace",
        "Draw spaces and tabs as faint marks.",
        Editor,
        "Display",
        editor.show_whitespace
    ),
    switch!(
        "editor.fold_by_indent",
        "Fold by indentation",
        "Offer folds from indentation when no syntax tree or server provides them.",
        Editor,
        "Display",
        editor.fold_by_indent
    ),
    switch!(
        "editor.use_tabs",
        "Indent with tabs",
        "Insert a tab character instead of spaces.",
        Editor,
        "Indentation",
        editor.use_tabs
    ),
    number!("editor.indent_size", "Indent size", "Columns per indentation level.", Editor,
        "Indentation", 1, 16, 1, 1, "", false; editor.indent_size),
    number!("editor.tab_width", "Tab width", "Columns a tab character occupies.", Editor,
        "Indentation", 1, 16, 1, 1, "", false; editor.tab_width),
    switch!(
        "editor.auto_pairs",
        "Close brackets and quotes",
        "Type an opening bracket or quote and get the closing one.",
        Editor,
        "Indentation",
        editor.auto_pairs
    ),
    Def {
        key: "editor.new_file_line_ending",
        label: "Line ending of new files",
        desc: "Existing files keep theirs.",
        area: Area::Editor,
        group: "Indentation",
        kind: Kind::Choice(LINE_ENDINGS),
        get: |s| Value::Text(serde_name(&s.editor.new_file_line_ending)),
        set: |s, v| {
            if let Value::Text(name) = v {
                if let Some(ending) = from_serde_name(&name) {
                    s.editor.new_file_line_ending = ending;
                }
            }
        },
    },
    switch!(
        "vim.enabled",
        "Vim mode",
        "Modal editing with Vim keys.",
        Editor,
        "Vim",
        vim.enabled
    ),
    switch!(
        "vim.system_clipboard",
        "Use system clipboard",
        "Yank, delete and put without a register use the system clipboard.",
        Editor,
        "Vim",
        vim.system_clipboard
    ),
    switch!(
        "vim.ignore_case",
        "Ignore case in search",
        "Search ignores letter case.",
        Editor,
        "Vim",
        vim.ignore_case
    ),
    switch!(
        "vim.smart_case",
        "Smart case",
        "Ignore case unless the pattern has a capital letter.",
        Editor,
        "Vim",
        vim.smart_case
    ),
    switch!(
        "vim.hlsearch",
        "Highlight search matches",
        "Keep the matches of the last search highlighted.",
        Editor,
        "Vim",
        vim.hlsearch
    ),
    switch!(
        "language_features.completion.auto",
        "Open completions while typing",
        "Off: the list opens only with Ctrl+Space.",
        CodeIntelligence,
        "Completion",
        language_features.completion.auto
    ),
    Def {
        key: "language_features.completion.accept_on",
        label: "Accept a completion with",
        desc: "Key that inserts the selected item.",
        area: Area::CodeIntelligence,
        group: "Completion",
        kind: Kind::Choice(COMPLETION_KEYS),
        get: |s| Value::Text(s.language_features.completion.accept_on.clone()),
        set: |s, v| {
            if let Value::Text(name) = v {
                s.language_features.completion.accept_on = name;
            }
        },
    },
    switch!(
        "language_features.completion.words_fallback",
        "Complete words of the file",
        "Suggest words from the file when no server answers.",
        CodeIntelligence,
        "Completion",
        language_features.completion.words_fallback
    ),
    number!("language_features.hover_delay_ms", "Hover delay",
        "How long the pointer rests before hover opens.", CodeIntelligence, "Display",
        0, 10_000, 50, 1, "ms", false; language_features.hover_delay_ms),
    switch!(
        "language_features.inlay_hints",
        "Inlay hints",
        "Show parameter names and inferred types inside the code.",
        CodeIntelligence,
        "Display",
        language_features.inlay_hints
    ),
    Def {
        key: "language_features.semantic_highlighting",
        label: "Semantic highlighting",
        desc: "Combine server colours with the syntax colours.",
        area: Area::CodeIntelligence,
        group: "Display",
        kind: Kind::Choice(SEMANTIC),
        get: |s| Value::Text(s.language_features.semantic_highlighting.clone()),
        set: |s, v| {
            if let Value::Text(name) = v {
                s.language_features.semantic_highlighting = name;
            }
        },
    },
    number!("language_features.max_document_bytes", "Largest file sent to servers",
        "Larger files are not sent to language servers.", CodeIntelligence, "Limits",
        1, 512, 1, 1024 * 1024, "MiB", false; language_features.max_document_bytes),
    Def {
        key: "encoding.new_file.charset",
        label: "Encoding of new files",
        desc: "Existing files keep the encoding they were read with.",
        area: Area::Files,
        group: "Encoding",
        kind: Kind::Choice(CHARSETS),
        get: |s| Value::Text(serde_name(&s.encoding.new_file.charset)),
        set: |s, v| {
            if let Value::Text(name) = v {
                if let Some(charset) = from_serde_name(&name) {
                    s.encoding.new_file.charset = charset;
                    // A byte order mark exists only in the Unicode encodings.
                    s.encoding.new_file.bom &= s.encoding.new_file.charset.unicode();
                }
            }
        },
    },
    switch!(
        "encoding.new_file.bom",
        "Byte order mark on new files",
        "Write a BOM at the start of new files. Only the Unicode encodings have one.",
        Files,
        "Encoding",
        encoding.new_file.bom
    ),
    switch!(
        "encoding.auto_detect",
        "Detect encoding when opening",
        "Guess the encoding of files that are not valid UTF-8.",
        Files,
        "Encoding",
        encoding.auto_detect
    ),
    Def {
        key: "encoding.candidates",
        label: "Encodings to try",
        desc: "Tried in order when detecting.",
        area: Area::Files,
        group: "Encoding",
        kind: Kind::List(List::Encodings),
        get: |s| Value::Text(List::Encodings.snapshot(s)),
        set: nothing,
    },
    Def {
        key: "file_associations",
        label: "File associations",
        desc: "Treat files that match a pattern as a language. First match wins.",
        area: Area::Files,
        group: "Associations",
        kind: Kind::List(List::Associations),
        get: |s| Value::Text(List::Associations.snapshot(s)),
        set: nothing,
    },
    number!("markdown.font_size", "Text size", "Size of body text in the preview, in pixels.",
        Markdown, "", 10, 32, 1, 1, "px", false; markdown.font_size),
    number!("markdown.line_height", "Line height",
        "Height of each line of preview text, in pixels.", Markdown, "", 14, 80, 1, 1, "px",
        false; markdown.line_height),
    number!("markdown.max_width", "Reading width", "Widest the preview text column grows.",
        Markdown, "", 320, 1800, 20, 1, "px", false; markdown.max_width),
    Def {
        key: "terminal_font.family",
        label: "Font family",
        desc: "Empty: follow the editor font.",
        area: Area::Terminal,
        group: "Text",
        kind: Kind::Custom(Custom::TerminalFontFamily),
        get: |s| Value::Text(s.terminal_font.family.clone()),
        set: nothing,
    },
    number!("terminal_font.size", "Font size", "Size of terminal text in pixels.", Terminal, "Text",
        font::MIN_SIZE, font::MAX_SIZE, 1, 1, "px", false; terminal_font.size),
    number!("terminal_font.weight", "Font weight", "400 is regular, 700 is bold.", Terminal, "Text",
        font::MIN_WEIGHT, font::MAX_WEIGHT, font::WEIGHT_STEP, 1, "", false;
        terminal_font.weight),
    number!("terminal_font.line_height", "Line height",
        "Height of each terminal line, as a multiple of the font size.", Terminal, "Text",
        font::MIN_LINE_HEIGHT, font::MAX_LINE_HEIGHT, font::LINE_HEIGHT_STEP, 1, "", true;
        terminal_font.line_height),
    Def {
        key: "default_shell",
        label: "Default shell",
        desc: "Used when a new terminal opens without picking a shell.",
        area: Area::Terminal,
        group: "Shell",
        kind: Kind::Custom(Custom::DefaultShell),
        get: |s| Value::Text(format!("{:?}", s.default_shell)),
        set: nothing,
    },
    switch!(
        "terminal_cursor_blink",
        "Cursor blinking",
        "Blink the terminal cursor while it has focus.",
        Terminal,
        "Shell",
        terminal_cursor_blink
    ),
    switch!(
        "explorer_auto_reveal",
        "Auto reveal active file",
        "Expand the file tree to the active editor's file when you switch tabs.",
        Explorer,
        "",
        explorer_auto_reveal
    ),
    switch!(
        "git_inline_blame",
        "Inline blame",
        "Show who last changed the line at the caret.",
        SourceControl,
        "",
        git_inline_blame
    ),
    switch!(
        "git_split_diff",
        "Side-by-side diff",
        "Open diffs with the old and new versions in two columns.",
        SourceControl,
        "",
        git_split_diff
    ),
    switch!(
        "git_diff_change_highlight",
        "Highlight matching changes",
        "Preview and focus the corresponding change in a split diff.",
        SourceControl,
        "",
        git_diff_change_highlight
    ),
    switch!(
        "git_tree_view",
        "Tree view",
        "Group changed files by folder in Source Control.",
        SourceControl,
        "",
        git_tree_view
    ),
    switch!(
        "check_for_updates",
        "Check for updates",
        "Look for a new release at startup and daily, and offer it in the title bar.",
        Updates,
        "",
        check_for_updates
    ),
];

pub fn defs() -> &'static [Def] {
    DEFS
}

pub fn find(key: &str) -> Option<&'static Def> {
    DEFS.iter().find(|def| def.key == key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json_at<'a>(root: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
        key.split('.').try_fold(root, |node, part| node.get(part))
    }

    #[test]
    fn keys_are_unique_and_name_real_settings_json_paths() {
        let document = serde_json::to_value(Settings::default()).unwrap();
        let mut seen = std::collections::HashSet::new();
        for def in defs() {
            assert!(seen.insert(def.key), "{} is listed twice", def.key);
            assert!(
                json_at(&document, def.key).is_some(),
                "{} is not in settings.json",
                def.key
            );
        }
    }

    #[test]
    fn every_setting_is_unchanged_by_default_and_reset_returns_there() {
        let mut settings = Settings::default();
        for def in defs() {
            assert!(
                !def.is_changed(&settings),
                "{} differs from its default",
                def.key
            );
        }
        for def in defs() {
            let other = match (def.kind, def.default_value()) {
                (Kind::Switch, Value::Bool(on)) => Value::Bool(!on),
                (Kind::Number { min, max, step, .. }, Value::Int(n)) => {
                    Value::Int(if n + step <= max {
                        n + step
                    } else {
                        (n - step).max(min)
                    })
                }
                (Kind::Choice(options), Value::Text(now)) => Value::Text(
                    options
                        .iter()
                        .find(|(id, _)| *id != now)
                        .unwrap()
                        .0
                        .to_owned(),
                ),
                _ => continue,
            };
            def.set(&mut settings, other);
            assert!(def.is_changed(&settings), "{} did not change", def.key);
            def.reset(&mut settings);
            assert!(!def.is_changed(&settings), "{} did not reset", def.key);
        }
        assert_eq!(settings, Settings::default());
    }

    #[test]
    fn numbers_are_clamped_and_converted_to_stored_units() {
        let mut settings = Settings::default();
        let indent = find("editor.indent_size").unwrap();
        indent.set(&mut settings, Value::Int(99));
        assert_eq!(settings.editor.indent_size, 16);
        indent.set(&mut settings, Value::Int(-3));
        assert_eq!(settings.editor.indent_size, 1);

        let limit = find("language_features.max_document_bytes").unwrap();
        assert_eq!(limit.default_value(), Value::Int(8));
        limit.set(&mut settings, Value::Int(2));
        assert_eq!(
            settings.language_features.max_document_bytes,
            2 * 1024 * 1024
        );
    }

    #[test]
    fn choices_reject_unknown_options_and_a_bom_follows_the_encoding() {
        let mut settings = Settings::default();
        let charset = find("encoding.new_file.charset").unwrap();
        charset.set(&mut settings, Value::Text("klingon".into()));
        assert_eq!(charset.get(&settings), Value::Text("utf8".into()));

        settings.encoding.new_file.bom = true;
        charset.set(&mut settings, Value::Text("gbk".into()));
        assert!(!settings.encoding.new_file.bom);
        assert_eq!(charset.get(&settings), Value::Text("gbk".into()));
    }

    #[test]
    fn steps_snap_to_the_grid_from_the_minimum() {
        assert_eq!(stepped(400, 100, 100, true), 500);
        assert_eq!(stepped(400, 100, 100, false), 300);
        assert_eq!(
            stepped(450, 100, 100, true),
            500,
            "a hand-written value snaps up"
        );
        assert_eq!(stepped(450, 100, 100, false), 400, "and down");
        assert_eq!(stepped(8, 1, 1, true), 9);
        assert_eq!(stepped(0, 0, 50, false), -50, "callers clamp afterwards");
    }

    #[test]
    fn the_settings_of_a_group_are_listed_together() {
        // The page lists an area in registry order and starts a heading whenever the group
        // changes, so a group split in two would be headed twice.
        for area in Area::ALL {
            let mut seen: Vec<&str> = Vec::new();
            for def in defs().iter().filter(|def| def.area == area) {
                if seen.last() != Some(&def.group) {
                    assert!(
                        !seen.contains(&def.group) || def.group.is_empty(),
                        "{} is split in {:?}",
                        def.group,
                        area
                    );
                    seen.push(def.group);
                }
            }
        }
    }

    #[test]
    fn encoding_lists_add_only_new_entries_and_move_and_remove_in_place() {
        let mut settings = Settings::default();
        let def = find("encoding.candidates").unwrap();
        let Kind::List(list) = def.kind else {
            panic!("a list");
        };
        let first = list.entries(&settings);
        assert_eq!(first.len(), 7);
        assert_eq!(first[0].main, "GBK");
        assert!(!def.is_changed(&settings));

        let available = List::available_encodings(&settings);
        assert!(available.iter().all(|(id, _)| *id != "gbk"));
        assert!(available.iter().any(|(id, _)| *id == "utf8"));
        List::add_encoding(&mut settings, "utf8");
        List::add_encoding(&mut settings, "utf8");
        List::add_encoding(&mut settings, "klingon");
        assert_eq!(
            list.entries(&settings).len(),
            8,
            "added once, unknown ignored"
        );
        assert!(def.is_changed(&settings));

        list.shift(&mut settings, 0, true);
        list.shift(&mut settings, 7, false);
        assert_eq!(list.entries(&settings)[0].main, "GBK", "ends stay put");
        list.shift(&mut settings, 0, false);
        assert_eq!(list.entries(&settings)[1].main, "GBK");
        list.remove(&mut settings, 99);
        list.remove(&mut settings, 1);
        assert_eq!(list.entries(&settings).len(), 7);

        def.reset(&mut settings);
        assert!(!def.is_changed(&settings));
        assert_eq!(settings, Settings::default());
    }

    #[test]
    fn associations_are_checked_before_they_are_added() {
        let mut settings = Settings::default();
        let def = find("file_associations").unwrap();
        assert!(List::add_association(&mut settings, "  *.conf ", " ini ").is_ok());
        assert!(List::add_association(&mut settings, "", "ini").is_err());
        assert!(List::add_association(&mut settings, "*.x", "").is_err());
        let Kind::List(list) = def.kind else {
            panic!("a list");
        };
        let entries = list.entries(&settings);
        assert_eq!(entries.len(), 1);
        assert_eq!(
            (entries[0].main.as_str(), entries[0].detail.as_str()),
            ("*.conf", "ini")
        );
        assert!(def.is_changed(&settings));
        def.reset(&mut settings);
        assert!(settings.file_associations.is_empty());
    }

    #[test]
    fn values_of_the_wrong_type_are_ignored() {
        let mut settings = Settings::default();
        find("editor.soft_wrap")
            .unwrap()
            .set(&mut settings, Value::Int(1));
        find("editor.indent_size")
            .unwrap()
            .set(&mut settings, Value::Bool(true));
        assert_eq!(settings, Settings::default());
    }

    #[test]
    fn themes_and_display_languages_are_left_to_their_extensions() {
        assert!(find("theme").is_none());
        assert!(find("ui_language").is_none());
    }
}
