//! The detail pane: the selected extension's identity and actions, its tabs,
//! the body of the tab that is open, and a footer with the facts that are only
//! looked up now and then.
use lgui::core::{
    LogicalKey, NamedKey, Overflow, PhysicalRect, SemanticAction, SemanticRole, Semantics,
    UiElement, group,
};
use lgui::prelude::{Element, UiRect, VisualStyle, panel};

use super::content::{self, Body};
use super::widgets::{self, Ids, Kind, Tone, line};
use crate::features::localization::{tr, tr_with};
use crate::ui::extensions_binding::{Action, Binding, Command, DetailTab, Entry, RegistryStatus};
use crate::ui::tabs::{ellipsize, ellipsize_sans, measure, measure_sans};
use crate::ui::theme;

const PAD_X: f32 = 32.0;
/// The width of the gutter `lgui::split` leaves between its two panes.
const SPLIT_GUTTER: f32 = 4.0;
const PAD_TOP: f32 = 24.0;
const TILE: f32 = 64.0;
const BUTTON_H: f32 = 28.0;
const TABS_H: f32 = 32.0;
/// The room the buttons need beside the title before they move under it.
const TITLE_MIN_W: f32 = 240.0;
const FOOT_PAD: f32 = 8.0;
const FOOT_LINE: f32 = 18.0;
const FOOT_GAP: f32 = 22.0;
/// The tabs in order. The first is the page of the extension; the others are
/// there when wanted and sit quietly at the right.
const TABS: [(DetailTab, &str); 3] = [
    (DetailTab::Details, "Readme"),
    (DetailTab::Contributions, "Contributions"),
    (DetailTab::Changelog, "Changelog"),
];

fn tab_strip(header: UiRect, active: DetailTab, state: &Binding) -> Element {
    // The first tab at the left edge, the rest from the right edge inward.
    let mut places: Vec<(usize, DetailTab, String, UiRect)> = Vec::new();
    let mut right = header.right - PAD_X;
    for (index, (tab, label)) in TABS.into_iter().enumerate().rev() {
        let label = tr(label).to_owned();
        let size = if index == 0 {
            theme::UI_SIZE
        } else {
            theme::SMALL + 1.0
        };
        // The outer tabs sit flush with the content's edges, text and underline alike.
        let width = measure_sans(&label, size, 400) + 2.0;
        let left = if index == 0 {
            header.left + PAD_X
        } else {
            right - width
        };
        places.push((
            index,
            tab,
            label,
            UiRect::new(left, header.top, left + width, header.bottom),
        ));
        if index != 0 {
            right = left - 18.0;
        }
    }
    let tabs = places
        .into_iter()
        .map(|(index, tab, label, rect)| {
            let selected = tab == active;
            let run = state.clone();
            Element::new(move |cx| {
                let c = theme::c();
                let primary = index == 0;
                let ink = if selected {
                    c.text_bright
                } else if primary {
                    c.text_muted
                } else {
                    c.text_dim
                };
                let size = if primary {
                    theme::UI_SIZE
                } else {
                    theme::SMALL + 1.0
                };
                let mut semantics = Semantics::new(SemanticRole::Tab)
                    .name(label.clone())
                    .action(SemanticAction::Click);
                semantics.state.selected = selected;
                let mut button = UiElement::button(cx.id.clone(), rect, VisualStyle::default())
                    .semantics(semantics)
                    .child(
                        UiElement::text(
                            cx.auto_id(),
                            rect,
                            label,
                            theme::sans(ink, size).centered(),
                        )
                        .overflow(Overflow::Ellipsis),
                    );
                if selected && rect.height() > 0.0 {
                    let scale = cx.context.scale();
                    let bottom = scale.physical_value(rect.bottom);
                    let edge = scale.logical_rect(PhysicalRect::new(
                        scale.physical_value(rect.left),
                        (bottom - scale.physical_length(2.0)).max(scale.physical_value(rect.top)),
                        scale.physical_value(rect.right),
                        bottom,
                    ));
                    button = button.child(
                        UiElement::panel(cx.auto_id(), edge, VisualStyle::filled(c.accent))
                            .hit_rect(UiRect::new(edge.left, edge.bottom, edge.left, edge.bottom)),
                    );
                }
                button
            })
            .key(index.to_string())
            .on_click(move || run.run(Command::SetTab(tab)))
        })
        .collect::<Vec<_>>();
    let run = state.clone();
    group(header)
        .semantics(Semantics::new(SemanticRole::TabList))
        .children(tabs)
        .on_key_down(move |cx, key| {
            let active = run.ui.get().tab;
            let current = TABS.iter().position(|(tab, _)| *tab == active).unwrap_or(0);
            let next = match key.key {
                LogicalKey::Named(NamedKey::ArrowRight) => (current + 1) % TABS.len(),
                LogicalKey::Named(NamedKey::ArrowLeft) => (current + TABS.len() - 1) % TABS.len(),
                LogicalKey::Named(NamedKey::Home) => 0,
                LogicalKey::Named(NamedKey::End) => TABS.len() - 1,
                _ => return,
            };
            cx.prevent_default();
            run.run(Command::SetTab(TABS[next].0));
        })
}

/// The state shown under the name, with its colour.
fn state_label(entry: &Entry) -> (&'static str, Tone) {
    match &entry.installed {
        None => (tr("Not installed"), Tone::Quiet),
        Some(installed) if !installed.enabled => (tr("Disabled"), Tone::Quiet),
        Some(_) if entry.failed() => (tr("Could not start"), Tone::Bad),
        Some(_) => (tr("Enabled"), Tone::Ok),
    }
}

struct HeadButton {
    label: String,
    icon: Option<&'static str>,
    kind: Kind,
    command: Option<Command>,
}

/// What the detail needs to know besides the extension itself.
#[derive(Clone, Copy)]
pub(super) struct Context<'a> {
    pub registry: &'a RegistryStatus,
    /// What installing or updating it asks for, in words.
    pub asks: &'a [String],
    /// The user is being asked whether to accept `asks`.
    pub confirming: bool,
}

fn button(label: impl Into<String>, kind: Kind, command: Option<Command>) -> HeadButton {
    HeadButton {
        label: label.into(),
        icon: None,
        kind,
        command,
    }
}

fn actions(entry: &Entry, context: Context) -> Vec<HeadButton> {
    let id = entry.id.clone();
    let act = |action| Some(Command::Act(action, id.clone()));
    let busy = context.registry.installing.contains(&entry.id);
    let Some(installed) = &entry.installed else {
        return if busy {
            vec![button(tr("Installing…"), Kind::Plain, None)]
        } else if context.confirming {
            vec![
                button(
                    tr("Accept and install"),
                    Kind::Primary,
                    act(Action::Install),
                ),
                button(tr("Cancel"), Kind::Plain, Some(Command::CancelInstall)),
            ]
        } else {
            vec![button(tr("Install"), Kind::Primary, act(Action::Install))]
        };
    };
    let mut buttons = Vec::new();
    if let Some(update) = &installed.update {
        if busy {
            buttons.push(button(tr("Updating…"), Kind::Plain, None));
        } else if context.confirming {
            buttons.push(button(
                tr("Accept and update"),
                Kind::Primary,
                act(Action::Update),
            ));
            buttons.push(button(
                tr("Cancel"),
                Kind::Plain,
                Some(Command::CancelInstall),
            ));
        } else {
            buttons.push(button(
                tr_with("Update to {version}", &[("version", &update.version)]),
                Kind::Primary,
                act(Action::Update),
            ));
        }
    }
    if !installed.bundled {
        if let Some(previous) = &installed.previous {
            buttons.push(button(
                tr_with("Go Back to {version}", &[("version", previous)]),
                Kind::Plain,
                act(Action::Rollback),
            ));
        }
    }
    if installed.enabled {
        buttons.push(button(tr("Disable"), Kind::Plain, act(Action::Disable)));
    } else {
        buttons.push(button(tr("Enable"), Kind::Primary, act(Action::Enable)));
    }
    if entry.failed() {
        buttons.push(HeadButton {
            label: tr("Reload").to_owned(),
            icon: Some("refresh"),
            kind: Kind::Primary,
            command: act(Action::Reload),
        });
    }
    if !installed.bundled {
        buttons.push(button(tr("Uninstall"), Kind::Plain, act(Action::Uninstall)));
    }
    buttons
}

/// A fact of the footer: a label and its value.
struct Fact {
    label: &'static str,
    value: String,
    mono: bool,
}

/// The facts about the extension that are looked up now and then: who made it,
/// what it is called to the registry, where it is and what kind it is.
fn facts(entry: &Entry) -> Vec<Fact> {
    let mut facts = vec![
        Fact {
            label: tr("Publisher"),
            value: entry.publisher.clone(),
            mono: false,
        },
        Fact {
            label: tr("Identifier"),
            value: entry.id.clone(),
            mono: true,
        },
    ];
    if !entry.updated.is_empty() {
        facts.push(Fact {
            label: tr("Updated"),
            value: entry.updated.clone(),
            mono: false,
        });
    }
    if !entry.categories.is_empty() {
        facts.push(Fact {
            label: tr("Categories"),
            value: entry.categories.join(", "),
            mono: false,
        });
    }
    if let Some(installed) = &entry.installed {
        facts.push(Fact {
            label: tr("Location"),
            value: installed.location.clone(),
            mono: true,
        });
    }
    facts
}

const FOOT_SIZE: f32 = theme::SMALL + 1.0;

fn fact_widths(fact: &Fact) -> (f32, f32) {
    let label = measure_sans(fact.label, FOOT_SIZE, 400) + 6.0;
    let value = if fact.mono {
        measure(&fact.value, FOOT_SIZE, 400)
    } else {
        measure_sans(&fact.value, FOOT_SIZE, 400)
    };
    (label, value)
}

/// Where each fact goes in a footer `width` wide: its line and its left edge, and
/// how many lines there are. Facts that do not fit the rest of a line start the next.
fn place(facts: &[Fact], width: f32) -> (Vec<(usize, f32)>, usize) {
    let mut places = Vec::with_capacity(facts.len());
    let (mut line_no, mut x) = (0usize, 0.0f32);
    for fact in facts {
        let (label_w, value_w) = fact_widths(fact);
        let total = (label_w + value_w).min(width);
        if x > 0.0 && x + total > width {
            line_no += 1;
            x = 0.0;
        }
        places.push((line_no, x));
        x += total + FOOT_GAP;
    }
    (places, line_no + 1)
}

/// The footer, pinned to the bottom of the pane while the body scrolls above it.
fn footer(rect: UiRect, facts: &[Fact], places: &[(usize, f32)]) -> Element {
    let c = theme::c();
    let mut root =
        panel(rect, VisualStyle::filled(c.sidebar)).child(crate::ui::components::divider::top(
            UiRect::new(rect.left, rect.top, rect.right, rect.top + 1.0),
        ));
    let width = rect.width() - PAD_X * 2.0;
    for (fact, (line_no, x)) in facts.iter().zip(places) {
        let (label_w, value_w) = fact_widths(fact);
        let left = rect.left + PAD_X + x;
        let top = rect.top + FOOT_PAD + *line_no as f32 * FOOT_LINE;
        root = root.child(line(
            UiRect::new(left, top, left + label_w, top + 16.0),
            fact.label.to_owned(),
            theme::sans(c.text_dim, FOOT_SIZE),
        ));
        let room = (width - x - label_w).max(30.0);
        let (text, style) = if fact.mono {
            (
                ellipsize(&fact.value, room.min(value_w + 2.0), FOOT_SIZE, 400),
                theme::mono(c.text_muted, FOOT_SIZE),
            )
        } else {
            (
                ellipsize_sans(&fact.value, room.min(value_w + 2.0), FOOT_SIZE, 400),
                theme::sans(c.text_muted, FOOT_SIZE),
            )
        };
        root = root.child(line(
            UiRect::new(left + label_w, top, left + label_w + room + 4.0, top + 16.0),
            text,
            style,
        ));
    }
    root
}

fn footer_top(area: UiRect, lines: usize) -> f32 {
    (area.bottom - FOOT_PAD * 2.0 - lines as f32 * FOOT_LINE).max(area.top)
}

/// The footer's fill across the gutter `lgui::split` leaves between the list and
/// the detail, so the strip reaches the list's divider without a gap. It is drawn
/// by the page, outside the detail pane, which cannot paint beyond its own bounds.
pub(super) fn footer_gutter(area: UiRect, entry: &Entry) -> Element {
    let (_, lines) = place(&facts(entry), area.width() - PAD_X * 2.0);
    let top = footer_top(area, lines);
    let rect = UiRect::new(area.left - SPLIT_GUTTER, top, area.left, area.bottom);
    panel(rect, VisualStyle::filled(theme::c().sidebar)).child(crate::ui::components::divider::top(
        UiRect::new(rect.left, top, rect.right, top + 1.0),
    ))
}

pub(super) fn render(
    area: UiRect,
    entry: &Entry,
    tab: DetailTab,
    context: Context,
    state: &Binding,
) -> Element {
    let c = theme::c();
    let mut ids = Ids::new("ext.detail", state);
    let mut root = panel(area, VisualStyle::filled(c.bg));

    // The footer takes the bottom; everything else lives above it.
    let facts = facts(entry);
    let (places, lines) = place(&facts, area.width() - PAD_X * 2.0);
    let footer_top = footer_top(area, lines);
    let footer_rect = UiRect::new(area.left, footer_top, area.right, area.bottom);

    let top = area.top + PAD_TOP;
    let tile_rect = UiRect::new(area.left + PAD_X, top, area.left + PAD_X + TILE, top + TILE);
    root = root.child(widgets::extension_tile(
        &mut ids, tile_rect, entry, false, state,
    ));
    let left = tile_rect.right + 18.0;
    let right = (area.right - PAD_X).max(left + 80.0);

    // The buttons sit at the right of the head when there is room beside the
    // title, and under the title when there is not.
    let buttons = actions(entry, context);
    let widths: Vec<f32> = buttons
        .iter()
        .map(|b| widgets::button_width(&b.label, b.icon.is_some(), theme::UI_SIZE))
        .collect();
    let buttons_w = widths.iter().sum::<f32>() + 8.0 * widths.len().saturating_sub(1) as f32;
    let inline = right - left - buttons_w >= TITLE_MIN_W;
    let title_w = if inline {
        right - left - buttons_w - 20.0
    } else {
        right - left
    };
    let (titled, text_bottom) = header_title(root, entry, left, top, title_w);
    root = titled;
    let mut y = text_bottom;
    let (mut button_left, button_top) = if inline {
        (right - buttons_w, top)
    } else {
        (left, text_bottom + 4.0)
    };
    for (index, (action, width)) in buttons.into_iter().zip(widths).enumerate() {
        let rect = UiRect::new(
            button_left,
            button_top,
            button_left + width,
            button_top + BUTTON_H,
        );
        let run = state.clone();
        let command = action.command;
        root = root.child(widgets::button(
            &mut ids,
            format!("ext.head.{}.{index}", entry.id),
            rect,
            &action.label,
            action.icon,
            action.kind,
            move || {
                if let Some(command) = command.clone() {
                    run.run(command);
                }
            },
        ));
        button_left = rect.right + 8.0;
    }
    if !inline {
        y = button_top + BUTTON_H;
    }
    y = y.max(tile_rect.bottom);

    // What accepting would let the extension do, when the user is being asked.
    if context.confirming && !context.asks.is_empty() {
        let (boxed, bottom) = install_asks(root, y + 12.0, left, right, context.asks);
        root = boxed;
        y = bottom;
    }

    let tabs_top = (y + 18.0).min(footer_top);
    let tabs_bottom = (tabs_top + TABS_H).min(footer_top.max(tabs_top));
    let header = UiRect::new(area.left, tabs_top, area.right, tabs_bottom);
    let body = UiRect::new(
        area.left,
        tabs_bottom,
        area.right,
        footer_top.max(tabs_bottom),
    );
    // The rule under the tabs runs from the content's left edge to its right edge.
    let rule = UiRect::new(
        header.left + PAD_X,
        header.top,
        header.right - PAD_X,
        header.bottom,
    );
    root.child(crate::ui::components::divider::bottom(rule))
        .child(tab_strip(header, tab, state))
        .child(
            group(body)
                .semantics(Semantics::new(SemanticRole::TabPanel))
                .child(content::render(body, &mut ids, Body { entry, tab, state })),
        )
        .child(footer(footer_rect, &facts, &places))
}

/// The name, the state with the version, and the tagline of the header. Returns
/// the element and the y below them.
fn header_title(
    mut root: Element,
    entry: &Entry,
    left: f32,
    top: f32,
    title_w: f32,
) -> (Element, f32) {
    let c = theme::c();
    root = root.child(line(
        UiRect::new(left, top, left + title_w, top + 30.0),
        ellipsize_sans(&entry.name, title_w, 22.0, 600),
        theme::sans_semibold(c.text_bright, 22.0),
    ));
    let y = top + 33.0;
    let (state_text, state_tone) = state_label(entry);
    let ink = widgets::tone(state_tone);
    let state_w = measure_sans(state_text, theme::SMALL + 1.0, 400) + 4.0;
    root = root
        .child(panel(
            UiRect::new(left, y + 6.0, left + 6.0, y + 12.0),
            VisualStyle::filled(ink).radius(3.0),
        ))
        .child(line(
            UiRect::new(left + 14.0, y, left + 14.0 + state_w, y + 18.0),
            state_text,
            theme::sans(ink, theme::SMALL + 1.0),
        ));
    let version = format!("v{}", entry.version);
    let version_left = left + 14.0 + state_w + 8.0;
    if version_left < left + title_w {
        root = root.child(line(
            UiRect::new(version_left, y, left + title_w, y + 18.0),
            ellipsize(&version, left + title_w - version_left, theme::SMALL, 400),
            theme::mono(c.text_dim, theme::SMALL),
        ));
    }
    let y = y + 24.0;
    root = root.child(line(
        UiRect::new(left, y, left + title_w, y + 22.0),
        ellipsize_sans(&entry.tagline, title_w, theme::UI_SIZE + 2.0, 400),
        theme::sans(c.text_muted, theme::UI_SIZE + 2.0),
    ));
    (root, y + 28.0)
}

/// The box listing what installing would let the extension do. Returns the
/// element and the bottom of the box.
fn install_asks(
    mut root: Element,
    y: f32,
    left: f32,
    right: f32,
    asks: &[String],
) -> (Element, f32) {
    let c = theme::c();
    let title = tr("Installing this lets it:");
    let mut lines = vec![line(
        UiRect::new(left + 12.0, y + 8.0, right - 12.0, y + 26.0),
        title,
        theme::sans_semibold(c.text_bright, theme::UI_SIZE),
    )];
    let mut inner = y + 30.0;
    for ask in asks {
        let (text, height) = widgets::paragraph(
            left + 12.0,
            inner,
            right - left - 24.0,
            &format!("• {ask}"),
            theme::sans(c.text, theme::UI_SIZE),
            19.0,
        );
        lines.extend(text);
        inner += height + 2.0;
    }
    let bottom = inner + 8.0;
    let box_rect = UiRect::new(left, y, right, bottom);
    root = root.child(theme::bordered(
        box_rect,
        widgets::blend(c.bg, c.accent, 0.06),
        widgets::blend(c.border, c.accent, 0.4),
        6.0,
        1.0,
    ));
    for element in lines {
        root = root.child(element);
    }
    (root, bottom)
}
