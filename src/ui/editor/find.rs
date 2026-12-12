//! The find and replace box floating over the top right of an editor, after the terminal's find
//! box. Matches are marked and the current one selected by the editor itself, so the box only
//! holds the inputs, the options and the count.

use std::ops::Range;
use std::sync::{Arc, Mutex};

use lgui::core::{
    CursorIcon, EventPolicy, LogicalKey, SemanticRole, Semantics, UiFocusHandle, UiId,
};
use lgui::prelude::{Color, Element, ShadowStyle, UiRect, VisualStyle, component, panel, text};

use crate::features::localization::{tr, tr_with};

use crate::domain::identity::FileId;
use crate::ui::components::input::{
    self, AccessInputOptions, InputBinding, InputState, InputStyle,
};
use crate::ui::components::state_access::StateAccess;
use crate::ui::components::text::SingleLineText;
use crate::ui::drawer::drawer_icon;
use crate::ui::theme;

const MAX_W: f32 = 340.0;
const ROW_H: f32 = 30.0;
const BUTTON: f32 = 22.0;
const COUNT_W: f32 = 60.0;
const MARGIN_RIGHT: f32 = 14.0;
const MARGIN_TOP: f32 = 8.0;

/// What was typed in the box and how it searches. Lives for the window, not for a document.
#[derive(Clone, Default)]
pub struct FindState {
    pub open: bool,
    pub query: InputState,
    pub replace: InputState,
    pub replace_open: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
    /// Counts requests to put the keyboard in the query, opening or reopening the box.
    pub focus_request: u64,
    /// The same for the replacement.
    pub replace_focus_request: u64,
    /// The matches of the last count, shared by every copy of the state.
    pub cache: Arc<Mutex<Option<Arc<Found>>>>,
    /// The search of a text too large to match whole, shared by every copy of the state.
    pub background: Arc<Background>,
}

/// The matches of a query in one version of a document.
#[derive(Debug)]
pub struct Found {
    pub document: FileId,
    pub version: u64,
    pub query: (String, bool, bool, bool),
    /// Ascending and not overlapping, as the search finds them.
    pub ranges: Vec<Range<usize>>,
    /// The query is not a valid regular expression.
    pub invalid: bool,
    /// The text is too large to match whole: `ranges` is empty, matches are looked for from the
    /// caret on, and only those on the lines shown are known (`visible`).
    pub large: bool,
    /// The matches in the part of a large text last asked for, and which part that was.
    pub visible: Mutex<Option<VisibleMatches>>,
}

/// The part of a large text last asked for, and the matches found in it.
pub type VisibleMatches = (Range<usize>, Vec<Range<usize>>);

/// A search that found nothing: the document, its version and the query.
pub type MissedSearch = (FileId, u64, (String, bool, bool, bool));

/// How a search that runs beside the interface tells it the answer.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// What a search of a large text found.
#[derive(Debug)]
pub struct Outcome {
    pub generation: u64,
    pub document: FileId,
    pub version: u64,
    pub query: (String, bool, bool, bool),
    pub result: Result<Answer, String>,
}

/// The answer of such a search.
#[derive(Debug)]
pub enum Answer {
    /// The match to select, or none.
    Match(Option<Range<usize>>),
    /// What to replace, as ranges of the text searched.
    Replacements(Vec<(Range<usize>, String)>),
}

/// The searches of large texts: one runs at a time, and a newer one replaces an older one.
#[derive(Default)]
pub struct Background {
    /// Counts the searches started; only the answer to the last one is used.
    pub generation: std::sync::atomic::AtomicU64,
    /// A search is running.
    pub searching: std::sync::atomic::AtomicBool,
    /// Stops the running search.
    pub cancel: Mutex<Arc<std::sync::atomic::AtomicBool>>,
    /// The answer waiting to be taken by the interface.
    pub outcome: Mutex<Option<Outcome>>,
    /// Asks the interface to take it. Set while the box is shown.
    pub wake: Mutex<Option<Wake>>,
    /// A search that found nothing: the document, its version and the query.
    pub missed: Mutex<Option<MissedSearch>>,
}

impl std::fmt::Debug for Background {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Background")
    }
}

/// What the count area says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Count {
    Nothing,
    Invalid,
    /// A search of a large text is running.
    Searching,
    NoResults,
    /// The selection is the `current`th of `total` matches (counted from one).
    At {
        current: usize,
        total: usize,
    },
    Total(usize),
}

impl Count {
    pub fn label(self) -> String {
        match self {
            Count::Nothing => String::new(),
            Count::Invalid => tr("Invalid pattern").into(),
            Count::Searching => tr("Searching…").into(),
            Count::NoResults => tr("No results").into(),
            Count::At { current, total } => format!("{current}/{total}"),
            Count::Total(total) => tr_with("{count} results", &[("count", &total.to_string())]),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// The query or an option changed: select the first match from the caret.
    Changed,
    /// Select the next (1) or previous (-1) match.
    Step(isize),
    /// Enter in the query: the next match, or the previous one while Shift is down.
    Submit,
    Close,
    ToggleReplace,
    ToggleCase,
    ToggleWord,
    ToggleRegex,
    ReplaceOne,
    ReplaceAll,
}

#[derive(Clone)]
pub struct Commands(Arc<dyn Fn(Command) + Send + Sync>);
impl Commands {
    pub fn new(dispatch: impl Fn(Command) + Send + Sync + 'static) -> Self {
        Self(Arc::new(dispatch))
    }
    pub fn dispatch(&self, command: Command) {
        (self.0)(command);
    }
}

/// The box's rectangle inside the editor body; two rows tall while replacing.
pub fn card(body: UiRect, replacing: bool) -> UiRect {
    let width = MAX_W.min((body.width() - MARGIN_RIGHT * 2.0).max(0.0));
    let right = body.right - MARGIN_RIGHT;
    let top = body.top + MARGIN_TOP;
    let rows = if replacing { 2.0 } else { 1.0 };
    UiRect::new(right - width, top, right, top + ROW_H * rows)
}

fn tool(
    rect: UiRect,
    icon: &'static str,
    name: &'static str,
    (active, enabled): (bool, bool),
    click: impl Fn() + Send + Sync + 'static,
) -> Element {
    let colour = if !enabled {
        theme::c().text_faint
    } else if active {
        theme::c().accent
    } else {
        theme::c().text_soft
    };
    let mut semantics = Semantics::new(SemanticRole::Button).name(name);
    semantics.state.selected = active;
    let style = if active {
        VisualStyle::filled(theme::c().accent).alpha(28).radius(4.0)
    } else {
        VisualStyle::default()
    };
    let mut button = panel(rect, style)
        .key(format!("editor-find-{name}"))
        .semantics(semantics)
        .child(drawer_icon(
            UiId::owned(format!("editor-find-icon-{name}")),
            icon,
            theme::icon_rect(rect),
            colour,
        ));
    if enabled {
        button = button
            .event_policy(EventPolicy {
                hover: true,
                press: true,
                focus: false,
            })
            .cursor(CursorIcon::Pointer)
            .on_click(click);
    }
    button
}

fn field(
    rect: UiRect,
    state: StateAccess<FindState>,
    commands: Commands,
    editor_focus: UiFocusHandle,
    replacement: bool,
) -> Element {
    component(rect, move |cx, &rect| {
        let id = cx.use_stable_id();
        let focus = cx.focus_handle(id.clone());
        let app = state.get();
        let (request, query) = if replacement {
            (app.replace_focus_request, app.replace.text().to_owned())
        } else {
            (app.focus_request, app.query.text().to_owned())
        };
        let focused = focus.clone();
        cx.use_effect(request, move || focused.focus());
        if !replacement {
            // Every change of the query or an option selects the first match from the caret,
            // and so does opening the box with a query already in it.
            let searching = commands.clone();
            cx.use_effect(
                (query, app.case_sensitive, app.whole_word, app.regex),
                move || searching.dispatch(Command::Changed),
            );
        }
        let read: fn(&FindState) -> &InputState = if replacement {
            |find| &find.replace
        } else {
            |find| &find.query
        };
        let write: fn(&mut FindState) -> &mut InputState = if replacement {
            |find| &mut find.replace
        } else {
            |find| &mut find.query
        };
        let submit = commands.clone();
        let cancel = commands.clone();
        let cancel_focus = editor_focus.clone();
        let label = if replacement {
            tr("Replace with")
        } else {
            tr("Find in file")
        };
        input::render_access(
            rect,
            id,
            focus,
            InputBinding::new_access(state.clone(), read, write),
            AccessInputOptions {
                label,
                placeholder: if replacement {
                    tr("Replace")
                } else {
                    tr("Find")
                },
                style: InputStyle {
                    text: theme::mono(theme::c().text, theme::UI_SIZE),
                    placeholder: theme::mono(theme::c().text_faint, theme::UI_SIZE),
                    caret: theme::c().text,
                    selection: theme::c().accent,
                },
                on_submit: Some(Arc::new(move || {
                    submit.dispatch(if replacement {
                        Command::ReplaceOne
                    } else {
                        Command::Submit
                    });
                })),
                on_cancel: Some(Arc::new(move || {
                    cancel.dispatch(Command::Close);
                    cancel_focus.focus();
                })),
                on_blur: None,
            },
        )
    })
    .key(if replacement {
        "editor-find-replace-input"
    } else {
        "editor-find-input"
    })
    .semantics(
        Semantics::new(SemanticRole::TextInput).name(if replacement {
            tr("Replace with")
        } else {
            tr("Find in file")
        }),
    )
}

/// The box over `body`.
pub fn render(
    body: UiRect,
    state: StateAccess<FindState>,
    count: Count,
    commands: Commands,
    editor_focus: UiFocusHandle,
) -> Element {
    let find = state.get();
    let card = card(body, find.replace_open);
    let colour = theme::c();
    let key_commands = commands.clone();
    let mut surface = theme::bordered(card, colour.surface, colour.border, 6.0, 1.0)
        .shadow(
            ShadowStyle::new(Color::BLACK)
                .alpha(colour.shadow_alpha)
                .offset(0.0, 2.0)
                .blur(3.0),
        )
        .key("editor-find")
        .event_policy(EventPolicy::INTERACTIVE)
        .on_input(|cx, _| cx.stop_propagation())
        .on_key_down(move |cx, event| {
            // Keys typed here belong to the box, never to the editor beneath it. Alt toggles
            // the options, as it does in the Search section.
            if event.modifiers.alt()
                && let LogicalKey::Character(letter) = &event.key
            {
                let command = match letter.to_lowercase().as_str() {
                    "c" => Some(Command::ToggleCase),
                    "w" => Some(Command::ToggleWord),
                    "r" => Some(Command::ToggleRegex),
                    _ => None,
                };
                if let Some(command) = command {
                    key_commands.dispatch(command);
                }
            }
            cx.stop_propagation();
        });

    // Buttons from the right: close, next, previous.
    let mut right = card.right - 4.0;
    let mut slot = || {
        let top = card.top + (ROW_H - BUTTON) / 2.0;
        let rect = UiRect::new(right - BUTTON, top, right, top + BUTTON);
        right -= BUTTON + 2.0;
        rect
    };
    let (close, next, previous) = (slot(), slot(), slot());
    let has_matches = matches!(count, Count::At { .. } | Count::Total(_));
    let (c1, c2, c3) = (commands.clone(), commands.clone(), commands.clone());
    let close_focus = editor_focus.clone();
    surface = surface
        .child(tool(
            previous,
            "chevron-up",
            tr("Previous match"),
            (false, has_matches),
            move || c1.dispatch(Command::Step(-1)),
        ))
        .child(tool(
            next,
            "chevron-down",
            tr("Next match"),
            (false, has_matches),
            move || c2.dispatch(Command::Step(1)),
        ))
        .child(tool(
            close,
            "close",
            tr("Close find"),
            (false, true),
            move || {
                c3.dispatch(Command::Close);
                close_focus.focus();
            },
        ));

    let count_right = right + 2.0;
    let mut style = theme::sans(
        if matches!(count, Count::NoResults | Count::Invalid) {
            colour.error_text
        } else {
            colour.text_muted
        },
        theme::SMALL + 1.0,
    );
    style.align = lgui::prelude::TextAlign::Right;
    // The count is as wide as its words, so the options sit against it and no gap opens
    // between them when the words are short.
    let label = count.label();
    let words = if label.is_empty() {
        0.0
    } else {
        SingleLineText::new(label.clone(), UiRect::new(0.0, 0.0, 10_000.0, ROW_H), style).width()
            + 6.0
    };
    let count_rect = UiRect::new(
        (count_right - words.min(COUNT_W)).max(card.left),
        card.top,
        count_right,
        card.top + ROW_H,
    );
    surface = surface.child(text(count_rect, label, style));

    // The options sit left of the count while the box is wide enough to keep a field.
    let mut field_right = count_rect.left - 4.0;
    if card.width() >= 300.0 {
        let names = [
            ("search-case", tr("Match case (Alt+C)"), find.case_sensitive),
            (
                "search-word",
                tr("Match whole word (Alt+W)"),
                find.whole_word,
            ),
            (
                "search-regex",
                tr("Use regular expression (Alt+R)"),
                find.regex,
            ),
        ];
        let commands_for = [
            Command::ToggleCase,
            Command::ToggleWord,
            Command::ToggleRegex,
        ];
        let first = count_rect.left - 4.0 - 3.0 * (BUTTON + 2.0);
        for (index, (icon, name, active)) in names.into_iter().enumerate() {
            let left = first + index as f32 * (BUTTON + 2.0);
            let top = card.top + (ROW_H - BUTTON) / 2.0;
            let toggle = commands.clone();
            let command = commands_for[index];
            surface = surface.child(tool(
                UiRect::new(left, top, left + BUTTON, top + BUTTON),
                icon,
                name,
                (active, true),
                move || toggle.dispatch(command),
            ));
        }
        field_right = first - 4.0;
    }

    // The chevron at the left opens the replacement beneath the query.
    let chevron = UiRect::new(
        card.left + 4.0,
        card.top + (ROW_H - BUTTON) / 2.0,
        card.left + 4.0 + 16.0,
        card.top + (ROW_H - BUTTON) / 2.0 + BUTTON,
    );
    let toggle = commands.clone();
    surface = surface.child(tool(
        chevron,
        if find.replace_open {
            "chevron-down"
        } else {
            "chevron-right"
        },
        tr("Toggle replace"),
        (false, true),
        move || toggle.dispatch(Command::ToggleReplace),
    ));
    let query_left = chevron.right + 2.0;
    surface = surface.child(field(
        UiRect::new(
            query_left,
            card.top + 3.0,
            field_right.max(query_left),
            card.top + ROW_H - 3.0,
        ),
        state.clone(),
        commands.clone(),
        editor_focus.clone(),
        false,
    ));

    if find.replace_open {
        let top = card.top + ROW_H;
        let mut right = card.right - 4.0;
        let mut slot = || {
            let rect = UiRect::new(
                right - BUTTON,
                top + (ROW_H - BUTTON) / 2.0,
                right,
                top + (ROW_H - BUTTON) / 2.0 + BUTTON,
            );
            right -= BUTTON + 2.0;
            rect
        };
        let (all, one) = (slot(), slot());
        let (replace_one, replace_all) = (commands.clone(), commands.clone());
        surface = surface
            .child(tool(
                one,
                "search-replace",
                tr("Replace"),
                (false, has_matches),
                move || replace_one.dispatch(Command::ReplaceOne),
            ))
            .child(tool(
                all,
                "search-replace-all",
                tr("Replace all"),
                (false, has_matches),
                move || replace_all.dispatch(Command::ReplaceAll),
            ))
            .child(field(
                UiRect::new(
                    query_left,
                    top + 3.0,
                    (right - 2.0).max(query_left),
                    top + ROW_H - 3.0,
                ),
                state,
                commands,
                editor_focus,
                true,
            ));
    }
    surface
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_count_names_what_the_query_found() {
        assert_eq!(Count::Nothing.label(), "");
        assert_eq!(Count::NoResults.label(), "No results");
        assert_eq!(
            Count::At {
                current: 3,
                total: 12
            }
            .label(),
            "3/12"
        );
        assert_eq!(Count::Total(8).label(), "8 results");
    }

    #[test]
    fn the_box_hangs_from_the_top_right_and_grows_by_a_row_when_replacing() {
        let body = UiRect::new(0.0, 50.0, 800.0, 300.0);
        let find = card(body, false);
        assert_eq!(find.width(), MAX_W);
        assert_eq!(find.right, 800.0 - MARGIN_RIGHT);
        assert_eq!(find.top, 50.0 + MARGIN_TOP);
        assert_eq!(card(body, true).height(), find.height() * 2.0);
        assert!(card(UiRect::new(0.0, 0.0, 200.0, 100.0), false).left >= 0.0);
    }
}
