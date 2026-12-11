//! The signature help card: the signature of the call being typed, with the
//! parameter the caret is on in bold.
use super::chrome;
use crate::features::localization::tr;
use super::docs;
use crate::ui::editor_binding::HoverAction;
use crate::ui::markdown::card::Document;
use crate::ui::{fonts, theme};
use lgui::core::{CursorIcon, EventPolicy, UiEventContext, clip};
use lgui::prelude::{Element, UiRect, VisualStyle, panel, scroll_view, selection_region, text};
use std::ops::Range;
use std::sync::Arc;

/// The same inset as the hover card, so both read as one family.
const PAD: f32 = 12.0;
const ROW: f32 = 18.0;
/// The title row (kind chip and name), as in the hover card.
const HEAD: f32 = 28.0;
/// The room around the signature inside its well.
const WELL_PAD: f32 = 8.0;
/// Between the well and the documentation.
const DOCS_GAP: f32 = 10.0;
const MAX_W: f32 = 640.0;
const GAP: f32 = 4.0;

#[derive(Clone)]
pub(crate) struct View {
    pub label: String,
    /// The active parameter as character offsets into the label.
    pub active: Option<Range<usize>>,
    pub docs: Option<Document>,
    /// Which signature of how many.
    pub position: Option<(usize, usize)>,
    /// The kind chip and the word beside it, as the hover card draws them.
    pub kind: (&'static str, &'static str),
    /// The server that answered, noted at the right of the footer.
    pub server: String,
    pub revision: u64,
}

/// What a footer button asks for: `None` copies the signature.
pub(crate) type Command = Arc<dyn Fn(Option<HoverAction>, &mut UiEventContext) + Send + Sync>;

/// The name of what is being called: `log` for `log(...data: any[]): void`.
fn callee(label: &str) -> &str {
    let head = label.split('(').next().unwrap_or(label).trim();
    head.rsplit('.').next().unwrap_or(head)
}

/// Draws the card below `anchor` (or above it when there is no room below).
/// It is not withheld while its documentation is being prepared: a card that
/// vanishes for a frame whenever the overload changes flickers worse than one
/// that grows downward.
pub(crate) fn render(
    view: &View,
    anchor: UiRect,
    area: UiRect,
    change: Arc<dyn Fn(bool) + Send + Sync>,
    actions: docs::Actions,
    command: Option<Command>,
) -> (UiRect, Element) {
    let size = theme::UI_SIZE;
    let char_w = fonts::editor().char_w * size / fonts::editor().size.max(1.0);
    let label_chars = view.label.chars().count();
    let max_width = MAX_W.min((area.width() - 2.0 * GAP).max(0.0));
    let docs = view
        .docs
        .as_ref()
        .map(|blocks| docs::layout(blocks, max_width - 2.0 * PAD));
    let label_w = label_chars as f32 * char_w;
    let navigation_w = if view.position.is_some() { 104.0 } else { 0.0 };
    // The title row: chip, name and the kind word at the right.
    let name = callee(&view.label);
    let title_w = 28.0 + chrome::measure(name) + 16.0 + chrome::measure(view.kind.1) + 24.0;
    // The same buttons the hover card has, under the documentation.
    let (buttons, foot_h, bottom_pad, foot_w) = footer_plan(view, command.is_some());
    let width = ((label_w + 2.0 * WELL_PAD)
        .max(navigation_w)
        .max(title_w)
        .max(foot_w)
        .max(docs.as_ref().map_or(0.0, |l| l.width))
        + 2.0 * PAD)
        .min(max_width);
    let docs_h = docs.as_ref().map_or(0.0, |l| l.height + DOCS_GAP);
    let navigation_h = if view.position.is_some() {
        ROW + GAP
    } else {
        0.0
    };
    let well_h = ROW + 2.0 * WELL_PAD;
    let height = (HEAD + well_h + navigation_h + docs_h + PAD + bottom_pad + foot_h)
        .min((area.height() - 2.0 * GAP).max(0.0));
    // Below the line, as the hover card sits; above it only where there is no room.
    let (_, top) = super::view::card_origin(anchor, area, width, height);
    let left = anchor
        .left
        .min(area.right - width - GAP)
        .max(area.left + GAP);
    let card = UiRect::new(left, top, left + width, top + height);
    let policy = EventPolicy {
        focus: false,
        ..EventPolicy::INTERACTIVE
    };
    let mut body = chrome::surface(card)
        .key("language-signature")
        .event_policy(policy)
        .on_pointer_down_with_button(|cx, _, _| cx.stop_propagation());
    let head_top = card.top + PAD + navigation_h;
    let well = UiRect::new(
        card.left + PAD,
        head_top + HEAD,
        card.right - PAD,
        (head_top + HEAD + well_h).min(card.bottom),
    );
    let label_top = well.top + WELL_PAD;
    // The title row of the hover card: the kind chip, then the name.
    body = title_block(body, view, card, head_top, well, name, size);
    let label_line = signature_line(view, well, label_top, card.bottom, char_w, size, label_w);
    if let Some((index, total)) = view.position {
        body = navigation(body, card, (index, total), &change, policy);
    }
    // The source label keeps its own selection; documentation is a controlled
    // reading surface with full logical selection and copy.
    let region_rect = UiRect::new(
        card.left + PAD,
        label_top.min(card.bottom),
        card.right - PAD,
        card.bottom - bottom_pad - foot_h,
    );
    let layers = document_layers(label_line, docs.as_ref(), &actions, card, well, region_rect);
    body = body.child(layers);
    if let Some(command) = command.filter(|_| foot_h > 0.0) {
        body = signature_footer(body, card, view, buttons, command);
    }
    (card, body)
}

/// The hover card's buttons under the documentation, and the room they need.
/// One footer button: its action, label and shortcut hint.
type FooterButton = (Option<HoverAction>, &'static str, Option<&'static str>);

fn footer_plan(view: &View, has_command: bool) -> (Vec<FooterButton>, f32, f32, f32) {
    let buttons: Vec<(Option<HoverAction>, &str, Option<&str>)> = if has_command {
        vec![
            (
                Some(HoverAction::Definition),
                tr("Go to definition"),
                Some("Ctrl+click"),
            ),
            (Some(HoverAction::References), tr("References"), None),
            (None, tr("Copy signature"), None),
        ]
    } else {
        Vec::new()
    };
    let foot_h = if buttons.is_empty() {
        0.0
    } else {
        chrome::FOOTER_H
    };
    let bottom_pad = if foot_h > 0.0 { 4.0 } else { PAD };
    let foot_w = buttons
        .iter()
        .map(|(_, label, key)| {
            chrome::measure(label)
                + key.map_or(0.0, |key| (chrome::measure(key) + 10.0).max(16.0) + 5.0)
                + 20.0
        })
        .sum::<f32>()
        + if view.server.is_empty() {
            0.0
        } else {
            chrome::measure(&view.server) + 40.0
        }
        + 20.0
        - 2.0 * PAD;
    (buttons, foot_h, bottom_pad, foot_w)
}

/// The title row of the hover card: the kind chip, the name, the kind in words, and the well.
fn title_block(
    mut body: Element,
    view: &View,
    card: UiRect,
    head_top: f32,
    well: UiRect,
    name: &str,
    size: f32,
) -> Element {
    let (badge, kind_label) = view.kind;
    let tint = super::popup::chip_tint(badge);
    let chip = UiRect::new(
        card.left + PAD,
        head_top + 1.0,
        card.left + PAD + 20.0,
        head_top + 19.0,
    );
    let mut chip_style = theme::mono(tint, theme::SMALL);
    chip_style.align = lgui::prelude::TextAlign::Center;
    body = body
        .child(
            panel(
                chip,
                VisualStyle::filled(crate::ui::palette::mix(theme::c().surface, tint, 0.16))
                    .radius(4.0),
            )
            .child(text(chip, badge, chip_style)),
        )
        // The kind in words at the right edge of the title row.
        .child(text(
            UiRect::new(
                card.left + PAD + 28.0,
                head_top,
                card.right - PAD,
                head_top + 20.0,
            ),
            kind_label,
            {
                let mut style = theme::sans(theme::c().text_faint, theme::SMALL);
                style.align = lgui::prelude::TextAlign::Right;
                style
            },
        ))
        .child(text(
            UiRect::new(
                card.left + PAD + 28.0,
                head_top,
                card.right - PAD,
                head_top + 20.0,
            ),
            name.to_owned(),
            {
                let mut style = theme::mono(theme::c().text_bright, size);
                style.weight = 700;
                style
            },
        ))
        // The signature sits in the same well as the hover card's code.
        .child(crate::ui::markdown::reader::well(
            well,
            theme::c().bg,
            theme::c().border,
        ));
    body
}

/// The signature, the active parameter bold, scrolling sideways when long.
fn signature_line(
    view: &View,
    well: UiRect,
    label_top: f32,
    bottom: f32,
    char_w: f32,
    size: f32,
    label_w: f32,
) -> Element {
    let mut label_pieces: Vec<Element> = Vec::new();
    let chars: Vec<char> = view.label.chars().collect();
    let (from, to) = view
        .active
        .as_ref()
        .map_or((chars.len(), chars.len()), |r| {
            (r.start.min(chars.len()), r.end.min(chars.len()))
        });
    let pieces = [(0, from, false), (from, to, true), (to, chars.len(), false)];
    let text_left = well.left + WELL_PAD;
    for (start, end, active) in pieces {
        if start >= end {
            continue;
        }
        let piece: String = chars[start..end].iter().collect();
        let x = text_left + start as f32 * char_w;
        let style = if active {
            theme::mono_bold(theme::c().accent, size)
        } else {
            theme::mono(theme::c().text, size)
        };
        label_pieces.push(
            text(
                UiRect::new(
                    x,
                    label_top,
                    x + (end - start) as f32 * char_w + 4.0,
                    label_top + ROW,
                ),
                piece,
                style,
            )
            .into(),
        );
    }
    // A long signature scrolls sideways in its line rather than being cut off.
    let label_view = UiRect::new(
        text_left,
        label_top,
        (well.right - WELL_PAD).max(text_left),
        (label_top + ROW).min(bottom),
    );
    let label_line = scroll_view(label_view, (label_w, ROW))
        .horizontal()
        .thumb_color(theme::c().text_faint)
        .children(label_pieces);
    label_line.into()
}

/// Previous and next overload with the number of the shown one.
fn navigation(
    mut body: Element,
    card: UiRect,
    position: (usize, usize),
    change: &Arc<dyn Fn(bool) + Send + Sync>,
    policy: EventPolicy,
) -> Element {
    let (index, total) = position;
    let label = format!("{index}/{total}");
    let button_w = 24.0_f32.min((card.width() - 2.0 * PAD).max(0.0) / 3.0);
    for (forward, x, label, key) in [
        (false, card.left + PAD, "↑", "signature-previous"),
        (true, card.right - PAD - button_w, "↓", "signature-next"),
    ] {
        let button = UiRect::new(x, card.top + PAD, x + button_w, card.top + PAD + ROW);
        let change = change.clone();
        body = body.child(
            panel(
                button,
                VisualStyle::filled(theme::c().active_line).radius(3.0),
            )
            .key(key)
            .event_policy(policy)
            .cursor(CursorIcon::Pointer)
            .on_click(move |cx: &mut UiEventContext| {
                change(forward);
                cx.stop_propagation();
            })
            .child(text(
                button,
                label,
                theme::sans(theme::c().text_soft, theme::SMALL),
            )),
        );
    }
    body = body.child(text(
        UiRect::new(
            card.left + PAD + button_w + GAP,
            card.top + PAD,
            card.right - PAD - button_w - GAP,
            card.top + PAD + ROW,
        ),
        label,
        theme::sans(theme::c().text_faint, theme::SMALL),
    ));
    body
}

/// The signature and the documentation under it, selectable as one region.
fn document_layers(
    label_line: Element,
    docs: Option<&crate::ui::markdown::card::Layout>,
    actions: &docs::Actions,
    card: UiRect,
    well: UiRect,
    region_rect: UiRect,
) -> Element {
    let interaction = actions.interaction();
    let texts: Vec<Element> = vec![label_line];
    let mut layers = clip(region_rect, 0.0, 0.0);
    let mut links = None;
    if let Some(layout) = &docs {
        let documentation = docs::render(
            layout,
            card.left + PAD,
            well.bottom + DOCS_GAP,
            Some(&interaction),
            (region_rect.bottom - well.bottom - DOCS_GAP).max(1.0),
        );
        links = Some(documentation);
    }
    let on_select = interaction.on_select.clone();
    let mut region = selection_region(region_rect)
        .selection_color(theme::c().accent)
        .children(texts);
    if let Some(on_select) = on_select {
        region = region.on_select(move |_cx, text| on_select(text));
    }
    layers = layers.child(region);
    if let Some(links) = links {
        layers = layers.child(links);
    }
    layers
}

/// The same buttons the hover card has, with the server's name.
fn signature_footer(
    mut body: Element,
    card: UiRect,
    view: &View,
    buttons: Vec<(Option<HoverAction>, &str, Option<&str>)>,
    command: Command,
) -> Element {
    let mut bar = chrome::Footer::new(card);
    for (action, label, key) in buttons {
        let command = command.clone();
        // The card was sized for the idle label; only the words change.
        let label = if action.is_none() {
            chrome::copy_label()
        } else {
            label
        };
        bar = bar.button(label, key, move |cx| command(action, cx));
    }
    if !view.server.is_empty() {
        bar = bar.note(&view.server);
    }
    body = bar.attach(body);
    body
}
