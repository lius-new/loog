//! Welcome canvas shown when no project or document is open.
//!
//! The mark and the name are the focus of the page, large and centered. Everything else is
//! deliberately quiet: the start actions are plain rows (no fill, no border) and the recent
//! folders carry only a tinted tile, so nothing competes with the brand.

use lgui::core::{
    Color, CursorIcon, EventPolicy, IconStyle, OverlayStyle, RadialGradientLayer, SemanticRole,
    Semantics, Signal, TextAlign, TextStyle, UiElement, UiEventContext, UiEventKind, UiFocusHandle,
    UiId, UiNode, clip, precompiled,
};
use lgui::prelude::{Element, UiRect, VisualStyle, panel, text};

use crate::features::localization::{tr, tr_with};
use crate::ui::chrome::{HomeBinding, HomeCommand, HomeShortcuts, RecentRow};
use crate::ui::tabs::measure;
use crate::ui::theme;

/// The mark is drawn as two tinted icons so each stroke keeps its brand color.
pub const LOGO_HOOK_ICON: &str = "brand-hook";
pub const LOGO_HOOK_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="14 22 88 62" fill="none"><path d="M30 32V58C30 69 37 73 44 71M22 32H38" stroke="currentColor" stroke-width="8" stroke-linecap="round" stroke-linejoin="round"/></svg>"#;
pub const LOGO_WAVE_ICON: &str = "brand-wave";
pub const LOGO_WAVE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="14 22 88 62" fill="none"><path d="M44 71C50 69 52 64 54 62C58 52 66 52 72 64S88 76 94 64" stroke="currentColor" stroke-width="8" stroke-linecap="round" stroke-linejoin="round"/></svg>"#;
/// The brand colors do not follow the theme: the mark looks the same everywhere.
pub(crate) const BRAND_INDIGO: Color = Color(0x6366f1);
pub(crate) const BRAND_ROSE: Color = Color(0xfb7185);

const COLUMN_W: f32 = 440.0;
const PAGE_PAD_X: f32 = 32.0;
const MIN_PAD_Y: f32 = 24.0;
const SECTION_TITLE_H: f32 = 22.0;
const START_ROW_H: f32 = 32.0;
const RECENT_ROW_H: f32 = 46.0;
const ROW_GAP: f32 = 2.0;
const GROUP_GAP: f32 = 30.0;
const ROW_PAD_X: f32 = 10.0;
const START_ICON_GAP: f32 = 11.0;
const ROW_RADIUS: f32 = 8.0;
const TILE: f32 = 30.0;
const MAX_VISIBLE_RECENTS: usize = 5;
/// The square button on a recent row that forgets the folder.
const FORGET: f32 = 20.0;
const FORGET_ICON: f32 = 12.0;

/// The name is a small, wide-spaced label under the mark. The mark already spells an L and two
/// half-Os, so a large name would only repeat it; the label is there for whoever needs the name.
const NAME_SIZE: f32 = 13.0;
const NAME_TRACKING: f32 = 5.5;
const NAME_H: f32 = 16.0;

/// Size of the brand block. The compact one is used when the full page would not fit.
struct Brand {
    logo_w: f32,
    logo_h: f32,
    name_gap: f32,
    after: f32,
}

const BRAND_FULL: Brand = Brand {
    logo_w: 148.0,
    logo_h: 104.0,
    name_gap: 26.0,
    after: 38.0,
};
const BRAND_COMPACT: Brand = Brand {
    logo_w: 104.0,
    logo_h: 73.0,
    name_gap: 20.0,
    after: 28.0,
};

impl Brand {
    fn height(&self) -> f32 {
        self.logo_h + self.name_gap + NAME_H + self.after
    }
}

#[derive(Clone, Copy)]
enum StartAction {
    OpenFolder,
    OpenFile,
    CloneRepository,
    OpenCommandPalette,
    OpenSettings,
}

const ACTIONS: [StartAction; 5] = [
    StartAction::OpenFolder,
    StartAction::OpenFile,
    StartAction::CloneRepository,
    StartAction::OpenCommandPalette,
    StartAction::OpenSettings,
];

impl StartAction {
    fn label(self) -> &'static str {
        match self {
            Self::OpenFolder => tr("Open Folder..."),
            Self::OpenFile => tr("Open File..."),
            Self::CloneRepository => tr("Clone Repository..."),
            Self::OpenCommandPalette => tr("Open Command Palette"),
            Self::OpenSettings => tr("Open Settings"),
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::OpenFolder => "folder-opened",
            Self::OpenFile => "open-file",
            Self::CloneRepository => "cloud-download",
            Self::OpenCommandPalette => "menu-command",
            Self::OpenSettings => "settings",
        }
    }

    fn command(self) -> HomeCommand {
        match self {
            Self::OpenFolder => HomeCommand::OpenFolder,
            Self::OpenFile => HomeCommand::OpenFile,
            Self::CloneRepository => HomeCommand::CloneRepository,
            Self::OpenCommandPalette => HomeCommand::OpenCommandPalette,
            Self::OpenSettings => HomeCommand::OpenSettings,
        }
    }

    /// The key bound to the action, when it has one. Opening files, folders and the clone
    /// dialog have no default binding.
    fn shortcut(self, shortcuts: &HomeShortcuts) -> Option<String> {
        match self {
            Self::OpenCommandPalette => shortcuts.command_palette.clone(),
            Self::OpenSettings => shortcuts.settings.clone(),
            _ => None,
        }
    }
}

/// Height of `count` stacked rows of `row_h`.
fn list_height(count: usize, row_h: f32) -> f32 {
    if count == 0 {
        return 0.0;
    }
    count as f32 * row_h + (count - 1) as f32 * ROW_GAP
}

pub fn render(
    rect: UiRect,
    state: HomeBinding,
    surface_id: UiId,
    editor_focus: UiFocusHandle,
) -> Element {
    let snapshot = state.frame();
    let snapshot_hover = snapshot.hover;

    // ---- Layout: one centered column, brand first -----------------------------------------
    let start_h = SECTION_TITLE_H + list_height(ACTIONS.len(), START_ROW_H);
    let recents_wanted = snapshot.recents.len().min(MAX_VISIBLE_RECENTS);
    let recents_h = if recents_wanted == 0 {
        0.0
    } else {
        GROUP_GAP + SECTION_TITLE_H + list_height(recents_wanted, RECENT_ROW_H)
    };
    let content_h = |brand: &Brand| brand.height() + start_h + recents_h;
    let brand = if rect.height() >= content_h(&BRAND_FULL) + MIN_PAD_Y * 2.0 {
        BRAND_FULL
    } else {
        BRAND_COMPACT
    };
    let top = rect.top + ((rect.height() - content_h(&brand)) / 2.0).max(MIN_PAD_Y);
    let page_w = (rect.width() - PAGE_PAD_X * 2.0).clamp(0.0, COLUMN_W);
    let left = rect.left + (rect.width() - page_w) / 2.0;
    let right = left + page_w;

    let hover_signal = state.hover_signal().cloned();
    let hover_of = move |index: usize| Hover {
        signal: hover_signal.clone(),
        index,
        hovered: snapshot_hover == Some(index),
    };
    let clear_hover = state.clone();
    let mut welcome = Element::new(move |cx| {
        UiElement::panel(surface_id, rect, VisualStyle::filled(theme::c().bg))
            .semantics(Semantics::new(SemanticRole::Group).name(tr("Welcome")))
            .children(cx.children)
    })
    .event_policy(EventPolicy::INTERACTIVE)
    // Bubble phase, not capture: a row stops the event, so only pointer moves over the empty
    // page clear the hover. A capture handler also ran for every move over a row and flipped the
    // hover to none and back, which re-rendered the page on each pointer move.
    .on_event(UiEventKind::PointerMove, move |_cx, _payload| {
        clear_hover.run(HomeCommand::Hover(None));
    });
    welcome = crate::ui::track_main_surface_focus(welcome, state.clone());

    // ---- Brand: a faint glow, the mark, the name ----------------------------------------
    let (next, name_top) = brand_block(welcome, rect, top, &brand);
    welcome = next;
    // ---- Start ----------------------------------------------------------------------------
    let home = Home {
        snapshot: &snapshot,
        hover_of: &hover_of,
        state: &state,
    };
    let edges = Edges { left, right };
    let (next, row_top) = start_section(
        welcome,
        name_top + NAME_H,
        edges,
        &brand,
        &home,
        &editor_focus,
    );
    welcome = next;

    // ---- Recent: only when there is something to list ---------------------------------------
    welcome = recent_section(welcome, rect, edges, row_top, &home);

    clip(rect, 0.0, 0.0).child(welcome)
}

/// Brand: a faint glow, the mark, the name.
fn brand_block(mut welcome: Element, rect: UiRect, top: f32, brand: &Brand) -> (Element, f32) {
    let colors = theme::c();
    let center_x = rect.left + rect.width() / 2.0;
    let logo = UiRect::new(
        center_x - brand.logo_w / 2.0,
        top,
        center_x + brand.logo_w / 2.0,
        top + brand.logo_h,
    );
    welcome = welcome.child(glow(logo));
    for (id, key, color) in [
        ("welcome.logo.hook", LOGO_HOOK_ICON, BRAND_INDIGO),
        ("welcome.logo.wave", LOGO_WAVE_ICON, BRAND_ROSE),
    ] {
        welcome = welcome.child(precompiled(
            UiElement::icon(UiId::new(id), logo, key).icon_style(IconStyle::new(color)),
        ));
    }
    let name_top = logo.bottom + brand.name_gap;
    let mut name_style = TextStyle::new(colors.text_muted, NAME_SIZE, 500)
        .font_families(crate::ui::fonts::SANS_FAMILIES)
        .tracking(NAME_TRACKING);
    name_style.align = TextAlign::Center;
    // Tracking adds space after the last letter too; shift the box to keep the word centered.
    welcome = welcome.child(text(
        UiRect::new(
            rect.left + NAME_TRACKING / 2.0,
            name_top,
            rect.right + NAME_TRACKING / 2.0,
            name_top + NAME_H,
        ),
        "LOOG",
        name_style,
    ));

    (welcome, name_top)
}

/// The left and right edges of the welcome column.
#[derive(Clone, Copy)]
struct Edges {
    left: f32,
    right: f32,
}

/// What the sections read: the home frame, how a row is hovered and the binding to act through.
#[derive(Clone, Copy)]
struct Home<'a> {
    snapshot: &'a crate::ui::chrome::HomeFrame,
    hover_of: &'a dyn Fn(usize) -> Hover,
    state: &'a HomeBinding,
}

/// Start: the actions, each with its shortcut.
fn start_section(
    mut welcome: Element,
    name_bottom: f32,
    edges: Edges,
    brand: &Brand,
    home: &Home<'_>,
    editor_focus: &UiFocusHandle,
) -> (Element, f32) {
    let Edges { left, right } = edges;
    let Home {
        snapshot,
        hover_of,
        state,
    } = *home;
    let start_top = name_bottom + brand.after;
    welcome = welcome.child(section_title(
        UiRect::new(left, start_top, right, start_top + SECTION_TITLE_H),
        tr("START"),
    ));
    let mut row_top = start_top + SECTION_TITLE_H;
    for (index, action) in ACTIONS.into_iter().enumerate() {
        let row = UiRect::new(left, row_top, right, row_top + START_ROW_H);
        welcome = welcome.child(start_row(
            row,
            action,
            action.shortcut(&snapshot.shortcuts),
            hover_of(index),
            state.clone(),
            editor_focus.clone(),
        ));
        row_top += START_ROW_H + ROW_GAP;
    }
    (welcome, row_top)
}

/// Recent: only when there is something to list.
fn recent_section(
    mut welcome: Element,
    rect: UiRect,
    edges: Edges,
    row_top: f32,
    home: &Home<'_>,
) -> Element {
    let Edges { left, right } = edges;
    let Home {
        snapshot,
        hover_of,
        state,
    } = *home;
    if !snapshot.recents.is_empty() {
        let section_top = row_top - ROW_GAP + GROUP_GAP;
        welcome = welcome.child(section_title(
            UiRect::new(left, section_top, right, section_top + SECTION_TITLE_H),
            tr("RECENT"),
        ));
        let list_top = section_top + SECTION_TITLE_H;
        let available = (rect.bottom - MIN_PAD_Y - list_top).max(RECENT_ROW_H);
        let visible = (((available + ROW_GAP) / (RECENT_ROW_H + ROW_GAP)).floor() as usize)
            .clamp(1, MAX_VISIBLE_RECENTS);
        let mut row_top = list_top;
        for (recent_index, entry) in snapshot.recents.iter().take(visible).enumerate() {
            let row = UiRect::new(left, row_top, right, row_top + RECENT_ROW_H);
            welcome = welcome.child(recent_row(
                row,
                entry,
                hover_of(ACTIONS.len() + recent_index),
                state.clone(),
            ));
            row_top += RECENT_ROW_H + ROW_GAP;
        }
    }
    welcome
}

/// A soft indigo and rose glow behind the mark, so it reads as the center of the page.
fn glow(logo: UiRect) -> Element {
    const W: f32 = 520.0;
    const H: f32 = 320.0;
    let center_y = (logo.top + logo.bottom) / 2.0 + 24.0;
    let center_x = (logo.left + logo.right) / 2.0;
    let rect = UiRect::new(
        center_x - W / 2.0,
        center_y - H / 2.0,
        center_x + W / 2.0,
        center_y + H / 2.0,
    );
    let style = OverlayStyle::new()
        .radial(RadialGradientLayer::new(BRAND_INDIGO, 0.16, 0.5, 0.5, 0.5))
        .radial(RadialGradientLayer::new(BRAND_ROSE, 0.05, 0.5, 0.5, 0.35));
    Element::new(move |cx| UiElement::overlay(cx.id, rect, style.clone()))
}

fn section_title(rect: UiRect, label: &'static str) -> Element {
    text(
        UiRect::new(
            rect.left + ROW_PAD_X,
            rect.top,
            rect.right,
            rect.top + SECTION_TITLE_H,
        ),
        label,
        theme::mono(theme::c().text_dim, theme::SMALL).tracking(0.8),
    )
    .into()
}

/// One start action: an icon, a label and, where it has one, its shortcut. No fill and no
/// border until hovered.
fn start_row(
    rect: UiRect,
    action: StartAction,
    shortcut: Option<String>,
    hover: Hover,
    state: HomeBinding,
    editor_focus: UiFocusHandle,
) -> Element {
    let colors = theme::c();
    let label = action.label();
    let hover_state = state.clone();
    let hover_index = hover.index;
    let icon_left = rect.left + ROW_PAD_X;
    let label_left = icon_left + theme::ICON_SIZE + START_ICON_GAP;
    let mut row = hover_fill(rect, ROW_RADIUS, &hover)
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .semantics(Semantics::new(SemanticRole::Button).name(label))
        .on_pointer_move(move |cx, _pointer| {
            cx.stop_propagation();
            hover_state.run(HomeCommand::Hover(Some(hover_index)));
        })
        .on_click(move || {
            if state.run(action.command()) && matches!(action, StartAction::OpenFile) {
                editor_focus.focus();
            }
        })
        .child(precompiled(
            UiElement::icon(
                UiId::owned(format!("welcome.start.{hover_index}.icon")),
                theme::icon_rect(UiRect::new(
                    icon_left,
                    rect.top,
                    icon_left + theme::ICON_SIZE,
                    rect.bottom,
                )),
                action.icon(),
            )
            .icon_style(IconStyle::new(colors.text_dim)),
        ))
        .child(hover_text(
            UiRect::new(label_left, rect.top, rect.right - ROW_PAD_X, rect.bottom),
            label,
            |color| theme::sans(color, theme::UI_SIZE + 1.0),
            colors.text_muted,
            colors.text_bright,
            &hover,
        ));
    if let Some(shortcut) = shortcut {
        row = row.child(text(
            UiRect::new(
                rect.left + ROW_PAD_X,
                rect.top,
                rect.right - ROW_PAD_X,
                rect.bottom,
            ),
            shortcut,
            theme::mono_right(colors.text_faint, theme::SMALL),
        ));
    }
    row
}

/// One row's hover state: it follows `signal` in place when there is one, so moving over rows
/// repaints the rows involved instead of re-rendering the page.
#[derive(Clone)]
struct Hover {
    signal: Option<Signal<Option<usize>>>,
    index: usize,
    hovered: bool,
}

impl Hover {
    fn bind(
        &self,
        element: Element,
        patch: impl Fn(bool, &mut UiNode) + Send + Sync + 'static,
    ) -> Element {
        let Some(signal) = &self.signal else {
            return element;
        };
        let index = self.index;
        element.bind(signal, move |hover, node| {
            patch(*hover == Some(index), node)
        })
    }
}

fn fill_style(fill: Option<Color>, radius: f32) -> VisualStyle {
    match fill {
        Some(color) => VisualStyle::filled(color).radius(radius),
        None => VisualStyle::default().radius(radius),
    }
}

/// A row surface with no border: filled only while hovered.
fn hover_fill(rect: UiRect, radius: f32, hover: &Hover) -> Element {
    let hot = theme::c().active_line;
    let pick = move |hovered: bool| hovered.then_some(hot);
    hover.bind(
        panel(rect, fill_style(pick(hover.hovered), radius)),
        move |hovered, node| node.style = fill_style(pick(hovered), radius),
    )
}

/// Text whose colour follows the hover.
fn hover_text(
    rect: UiRect,
    value: impl Into<std::borrow::Cow<'static, str>>,
    style: impl Fn(Color) -> TextStyle + Send + Sync + 'static,
    idle: Color,
    hot: Color,
    hover: &Hover,
) -> Element {
    let initial = style(if hover.hovered { hot } else { idle });
    hover.bind(text(rect, value, initial).into(), move |hovered, node| {
        if let Some(text_style) = node.text_style.as_mut() {
            text_style.color = if hovered { hot } else { idle };
        }
    })
}

/// The color of a folder's tile: the same every time for the same name.
fn tile_color(name: &str) -> Color {
    let palette = theme::c();
    let colors = [
        palette.accent,
        palette.git.staged,
        palette.warning,
        palette.git.deleted,
        palette.git.added,
    ];
    let sum: usize = name.bytes().map(usize::from).sum();
    colors[sum % colors.len()]
}

fn recent_row(rect: UiRect, entry: &RecentRow, hover: Hover, state: HomeBinding) -> Element {
    let colors = theme::c();
    let name = entry.label.clone();
    let name_label = name.clone();
    let initial: String = name
        .chars()
        .next()
        .map(|first| first.to_uppercase().collect())
        .unwrap_or_default();
    let tint = tile_color(&name);
    let unavailable = entry.unavailable.is_some();

    let (tile, forget_rect) = row_rects(rect);
    let text_left = tile.right + 12.0;
    let text_right = forget_rect.left - 6.0;
    let detail_label = entry.detail.as_ref().map(|detail| {
        shorten_path(detail, (text_right - text_left).max(0.0), |value| {
            measure(value, theme::SMALL, 400)
        })
    });

    let hover_state = state.clone();
    let forget_state = state.clone();
    let click_state = state;
    let hover_index = hover.index;
    let open_id = entry.id.clone();
    let forget_id = entry.id.clone();
    let forget_key = format!("welcome.recent.{}.forget", hover.index);

    // The forget button shows only while its row is hovered. A row that cannot be opened
    // takes no hover, so its button is always shown.
    let forget_icon = if unavailable {
        forget_icon_shown(forget_rect, &forget_key)
    } else {
        forget_icon(&hover, forget_rect, &forget_key)
    };

    let mut tile_letter = theme::mono_bold(tint, theme::UI_SIZE + 1.0);
    tile_letter.align = TextAlign::Center;
    let tile_mark: Element = match entry.icon.as_deref().filter(|icon| *icon != "folder") {
        Some(icon) => precompiled(
            UiElement::icon(
                UiId::owned(format!("welcome.recent.{hover_index}.icon")),
                theme::icon_rect(tile),
                icon.to_owned(),
            )
            .icon_style(IconStyle::new(tint)),
        )
        .into(),
        None => text(tile, initial, tile_letter).into(),
    };
    let (name_idle, name_hot) = if unavailable {
        (colors.text_dim, colors.text_dim)
    } else {
        (colors.text_soft, colors.text_bright)
    };
    let mut row = if unavailable {
        panel(rect, VisualStyle::default().radius(ROW_RADIUS))
    } else {
        hover_fill(rect, ROW_RADIUS, &hover)
    };
    let mut semantics = Semantics::new(SemanticRole::Button).name(name.clone());
    if let Some(reason) = &entry.unavailable {
        semantics = semantics.description(reason.clone());
    } else if let Some(detail) = &entry.detail {
        semantics = semantics.description(detail.clone());
    }
    row = row
        .event_policy(EventPolicy::INTERACTIVE)
        .semantics(semantics);
    if !unavailable {
        row = row
            .cursor(CursorIcon::Pointer)
            .on_pointer_move(move |cx, _pointer| {
                cx.stop_propagation();
                hover_state.run(HomeCommand::Hover(Some(hover_index)));
            })
            .on_click(move || {
                click_state.run(HomeCommand::OpenRecent(open_id.clone()));
            });
    }
    row = row
        .child(
            panel(
                tile,
                VisualStyle::filled(crate::ui::palette::mix(colors.bg, tint, 0.18)).radius(8.0),
            )
            .child(tile_mark),
        )
        .child(hover_text(
            UiRect::new(text_left, rect.top + 6.0, text_right, rect.top + 24.0),
            name,
            |color| theme::sans(color, theme::UI_SIZE + 1.0),
            name_idle,
            name_hot,
            &hover,
        ));
    if let Some(label) = entry.unavailable.clone().or(detail_label) {
        row = row.child(text(
            UiRect::new(text_left, rect.top + 24.0, text_right, rect.bottom - 4.0),
            label,
            theme::mono(colors.text_dim, theme::SMALL),
        ));
    }
    row.child(
        panel(forget_rect, VisualStyle::default().radius(4.0))
            .key(forget_key)
            .event_policy(EventPolicy::INTERACTIVE)
            .cursor(CursorIcon::Pointer)
            .semantics(Semantics::new(SemanticRole::Button).name(tr_with(
                "Remove {name} from the recent list",
                &[("name", &name_label)],
            )))
            // The press must not reach the row, which would open the entry.
            .on_pointer_down_with_button(|cx, _pointer, _button| cx.stop_propagation())
            .on_click(move |cx: &mut UiEventContext| {
                forget_state.run(HomeCommand::ForgetRecent(forget_id.clone()));
                cx.stop_propagation();
            })
            .child(forget_icon),
    )
}

/// The folder's tile at the left and the forget button at the right.
fn row_rects(rect: UiRect) -> (UiRect, UiRect) {
    let tile = UiRect::new(
        rect.left + ROW_PAD_X,
        rect.top + (rect.height() - TILE) / 2.0,
        rect.left + ROW_PAD_X + TILE,
        rect.top + (rect.height() - TILE) / 2.0 + TILE,
    );
    let forget_rect = UiRect::new(
        rect.right - ROW_PAD_X - FORGET,
        rect.top + (rect.height() - FORGET) / 2.0,
        rect.right - ROW_PAD_X,
        rect.top + (rect.height() - FORGET) / 2.0 + FORGET,
    );
    (tile, forget_rect)
}

/// The forget button shows only while its row is hovered.
fn forget_icon(hover: &Hover, forget_rect: UiRect, forget_key: &str) -> Element {
    let colors = theme::c();
    let muted = colors.text_muted;
    let forget_icon_style =
        move |hovered: bool| IconStyle::new(muted).alpha(if hovered { 255 } else { 0 });

    hover.bind(
        precompiled(
            UiElement::icon(
                UiId::owned(format!("{forget_key}.icon")),
                UiRect::new(
                    (forget_rect.left + forget_rect.right - FORGET_ICON) / 2.0,
                    (forget_rect.top + forget_rect.bottom - FORGET_ICON) / 2.0,
                    (forget_rect.left + forget_rect.right + FORGET_ICON) / 2.0,
                    (forget_rect.top + forget_rect.bottom + FORGET_ICON) / 2.0,
                ),
                "close",
            )
            .icon_style(forget_icon_style(hover.hovered)),
        ),
        move |hovered, node| node.icon_style = forget_icon_style(hovered),
    )
}

/// The forget button of a row that takes no hover: always drawn.
fn forget_icon_shown(forget_rect: UiRect, forget_key: &str) -> Element {
    precompiled(
        UiElement::icon(
            UiId::owned(format!("{forget_key}.icon")),
            UiRect::new(
                (forget_rect.left + forget_rect.right - FORGET_ICON) / 2.0,
                (forget_rect.top + forget_rect.bottom - FORGET_ICON) / 2.0,
                (forget_rect.left + forget_rect.right + FORGET_ICON) / 2.0,
                (forget_rect.top + forget_rect.bottom + FORGET_ICON) / 2.0,
            ),
            "close",
        )
        .icon_style(IconStyle::new(theme::c().text_muted)),
    )
    .into()
}

/// `path` cut to `max_width`: the front gives way first, so the last two parts, which name the
/// folder, stay readable. A path with fewer parts is cut at its end.
fn shorten_path(path: &str, max_width: f32, measure: impl Fn(&str) -> f32) -> String {
    const ELLIPSIS: &str = "…";
    if measure(path) <= max_width {
        return path.to_owned();
    }
    let trimmed = path.trim_end_matches(['\\', '/']);
    let tail_start = trimmed
        .rmatch_indices(['\\', '/'])
        .nth(1)
        .map_or(0, |(index, _)| index);
    let (head, tail) = path.split_at(tail_start);
    let (head, tail) = if measure(&format!("{ELLIPSIS}{tail}")) <= max_width {
        (head, tail)
    } else {
        (path, "")
    };
    let chars: Vec<char> = head.chars().collect();
    let (mut low, mut high) = (0, chars.len());
    while low < high {
        let middle = (low + high).div_ceil(2);
        let candidate = format!(
            "{}{ELLIPSIS}{tail}",
            chars[..middle].iter().collect::<String>()
        );
        if measure(&candidate) <= max_width {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    format!(
        "{}{ELLIPSIS}{tail}",
        chars[..low].iter().collect::<String>()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::recent::{Owner, RecentId};
    use crate::ui::chrome::HomeFrame;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{InputEvent, Point, PointerButton, PointerData, UiScale};
    use lgui::session::UiSession;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    fn heard_name(command: HomeCommand) -> String {
        match command {
            HomeCommand::OpenRecent(id) => format!("open {}", id.key),
            HomeCommand::ForgetRecent(id) => format!("forget {}", id.key),
            HomeCommand::OpenFolder => "folder".to_owned(),
            HomeCommand::OpenFile => "file".to_owned(),
            HomeCommand::CloneRepository => "clone".to_owned(),
            HomeCommand::OpenCommandPalette => "palette".to_owned(),
            HomeCommand::OpenSettings => "settings".to_owned(),
            _ => "other".to_owned(),
        }
    }

    fn folder_row(path: &std::path::Path) -> RecentRow {
        RecentRow {
            id: RecentId::new(Owner::Application, path.to_string_lossy().into_owned()),
            label: path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
            detail: Some(path.to_string_lossy().into_owned()),
            icon: Some("folder".to_owned()),
            source: None,
            unavailable: None,
            current: false,
        }
    }

    /// Render the page with `recents`, click the button whose name satisfies `target`, and
    /// return the commands the page ran.
    fn click_named(recents: Vec<RecentRow>, target: impl Fn(&str) -> bool) -> Vec<String> {
        let heard = Arc::new(Mutex::new(Vec::<String>::new()));
        let log = heard.clone();
        let viewport = UiRect::new(0.0, 0.0, 900.0, 700.0);
        let view: AppView = Arc::new(move |cx| {
            let log = log.clone();
            let recents = recents.clone();
            let binding = HomeBinding::new(
                move || HomeFrame {
                    paths: Vec::new(),
                    recents: recents.clone(),
                    hover: None,
                    shortcuts: HomeShortcuts {
                        command_palette: Some("Ctrl+Shift+P".to_owned()),
                        settings: None,
                    },
                },
                move |command| {
                    log.lock().unwrap().push(heard_name(command));
                    true
                },
            );
            render(
                viewport,
                binding,
                UiId::new("welcome-test"),
                cx.focus_handle(UiId::new("welcome-test-editor")),
            )
        });
        let mut session = UiSession::new();
        session.render_view(&view, viewport, UiScale::ONE);
        let button = session
            .tree()
            .nodes()
            .iter()
            .find(|node| {
                node.semantics
                    .as_ref()
                    .and_then(|s| s.name.as_deref())
                    .is_some_and(&target)
            })
            .expect("the page has the button")
            .layout_rect;
        let point = Point::new(
            (button.left + button.right) / 2.0,
            (button.top + button.bottom) / 2.0,
        );
        let context = ApplicationContext::empty(Default::default());
        for input in [
            InputEvent::PointerDown {
                pointer: PointerData::mouse(point),
                button: PointerButton::Left,
            },
            InputEvent::PointerUp {
                pointer: PointerData::mouse(point),
                button: PointerButton::Left,
            },
        ] {
            session.dispatch_input(
                input,
                &context,
                &lgui::window::WindowId::new("welcome-click"),
            );
        }

        heard.lock().unwrap().clone()
    }

    #[test]
    fn the_button_on_a_recent_row_forgets_the_folder_without_opening_it() {
        let folder = PathBuf::from("projects").join("loog");
        let heard = click_named(vec![folder_row(&folder)], |name| {
            name.starts_with("Remove loog")
        });
        assert!(
            heard.contains(&format!("forget {}", folder.display())),
            "{heard:?}"
        );
        assert!(
            !heard.iter().any(|entry| entry.starts_with("open")),
            "the press reached the row: {heard:?}"
        );
    }

    #[test]
    fn a_row_that_cannot_be_opened_takes_no_press_but_can_be_removed() {
        let mut row = folder_row(&PathBuf::from("remote").join("box"));
        row.id = RecentId::new(Owner::Extension("ext".into()), "box-1");
        row.unavailable = Some("Extension disabled".to_owned());

        let heard = click_named(vec![row.clone()], |name| name == "box");
        assert!(
            !heard.iter().any(|entry| entry.starts_with("open")),
            "a disabled row ran its entry: {heard:?}"
        );
        let heard = click_named(vec![row], |name| name.starts_with("Remove box"));
        assert!(heard.contains(&"forget box-1".to_owned()), "{heard:?}");
    }

    #[test]
    fn an_extension_row_with_its_own_icon_opens_by_identity() {
        let mut row = folder_row(&PathBuf::from("remote").join("box"));
        row.id = RecentId::new(Owner::Extension("ext".into()), "box-1");
        row.icon = Some("svg-path:8x8:M0 0L8 8".to_owned());
        let heard = click_named(vec![row], |name| name == "box");
        assert!(heard.iter().any(|entry| entry == "open box-1"), "{heard:?}");
    }

    #[test]
    fn each_start_row_runs_its_command() {
        for (label, expected) in [
            ("Open Folder...", "folder"),
            ("Open File...", "file"),
            ("Clone Repository...", "clone"),
            ("Open Command Palette", "palette"),
            ("Open Settings", "settings"),
        ] {
            // Pressing the page also focuses it, which reports as "other".
            let heard: Vec<String> = click_named(Vec::new(), |name| name == label)
                .into_iter()
                .filter(|command| command != "other")
                .collect();
            assert_eq!(heard, [expected], "{label}");
        }
    }

    #[test]
    fn a_long_path_keeps_its_last_two_parts() {
        let width = |value: &str| value.chars().count() as f32;
        let path = r"D:\Documents\cprojects\clients\billing-api";
        assert_eq!(
            shorten_path(path, 80.0, width),
            path,
            "a path that fits is kept"
        );
        let short = shorten_path(path, 26.0, width);
        assert!(short.ends_with(r"\clients\billing-api"), "{short}");
        assert!(short.starts_with('D') && short.contains('…'), "{short}");
        assert!(width(&short) <= 26.0, "{short}");
    }

    #[test]
    fn a_path_with_two_parts_is_cut_at_its_end() {
        let width = |value: &str| value.chars().count() as f32;
        let short = shorten_path(r"C:\very-long-folder-name", 10.0, width);
        assert!(short.starts_with("C:") && short.ends_with('…'), "{short}");
        assert!(width(&short) <= 10.0, "{short}");
    }
}
