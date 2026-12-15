//! The hover card of a diagnostic or a server's documentation.

use super::*;
use crate::features::localization::{tr, tr_with};

pub(super) const CARD_PAD: f32 = 12.0;
pub(super) const CARD_ROW: f32 = 18.0;
pub(super) const CARD_MAX_W: f32 = 640.0;

/// The gap between a hover card and the underline it explains.
pub(super) const CARD_GAP: f32 = 4.0;

/// One line of a diagnostic message as drawn: how tall it is, whether it wrapped,
/// and whether the origin after the message goes on a row below it.
pub(super) struct MessageRow {
    height: f32,
    wrapped: bool,
    origin_below: bool,
    /// The width the message wraps in: the row less the column the origin takes at the right.
    message_w: f32,
}

/// The space between a message and the origin at the right edge of its row.
const ORIGIN_GAP: f32 = 12.0;
/// The least width a message keeps beside its origin; with less, the origin takes a row below.
const MIN_MESSAGE_W: f32 = 120.0;

/// Where a `width` × `height` hover card for `anchor` opens: below the
/// underline, or above it when the space below is too short; starting at the
/// underline's left edge, or ending at its right edge when the space to the
/// right is too narrow. It stays inside `area` either way.
pub(crate) fn card_origin(anchor: UiRect, area: UiRect, width: f32, height: f32) -> (f32, f32) {
    let below = anchor.bottom + CARD_GAP;
    let above = anchor.top - CARD_GAP - height;
    let top = if below + height <= area.bottom || above < area.top {
        below
    } else {
        above
    };
    let left = if anchor.left + width <= area.right - CARD_GAP {
        anchor.left
    } else {
        anchor.right - width
    };
    let top = top.min(area.bottom - height).max(area.top);
    let left = left
        .min(area.right - width - CARD_GAP)
        .max(area.left + CARD_GAP);
    (left, top)
}

/// The hover card at `anchor`: the diagnostics there (each one's message beside
/// a mark of its severity, with the reporting tool and code faint after it, as
/// VS Code shows `rustc(E0425)`), then what the language servers say about the
/// text, as Markdown. It is placed by [`card_origin`]. `None` when there is
/// nothing to show.
#[cfg(test)]
pub(crate) fn info_card(
    found: &[&Diagnostic],
    docs: Option<&crate::ui::markdown::card::Document>,
    anchor: UiRect,
    area: UiRect,
) -> Option<(UiRect, Element)> {
    info_card_actions(
        CardContent {
            found,
            docs,
            fixes: None,
            name: None,
            kind: None,
            server: None,
        },
        anchor,
        area,
        None,
        None,
    )
}

/// `editor_focus` gets the keys back when a button of the card is used: the card
/// is gone by then, and what a button opens types into the editor.
/// What a hover card shows: the diagnostics, the documentation, the quick fixes and what the server said.
pub(super) struct CardContent<'a> {
    pub found: &'a [&'a Diagnostic],
    pub docs: Option<&'a crate::ui::markdown::card::Document>,
    pub fixes: Option<&'a crate::ui::editor_binding::QuickFixView>,
    pub name: Option<&'a str>,
    pub kind: Option<(&'static str, &'static str)>,
    pub server: Option<&'a str>,
}

pub(super) fn info_card_actions(
    content: CardContent<'_>,
    anchor: UiRect,
    area: UiRect,
    binding: Option<Binding>,
    editor_focus: Option<UiFocusHandle>,
) -> Option<(UiRect, Element)> {
    CardPlan::new(content, anchor, area, binding, editor_focus).map(CardPlan::draw)
}

pub(super) fn card_measure(s: &str) -> f32 {
    crate::ui::tabs::measure(s, theme::UI_SIZE, 400)
}

pub(super) type CardAction<'a> = (Option<HoverAction>, &'a str, Option<&'a str>);

/// The height of a quick fix row, as a button of the footer.
const FIX_ROW_H: f32 = 24.0;

/// The head of a card that holds only diagnostics, as the title is for documentation: a chip
/// for each kind of message, and how many there are.
pub(super) struct Header {
    /// The kind's label, its tint and the chip's width.
    chips: Vec<(String, Color, f32)>,
    right: Option<String>,
}

const CHIP_GAP: f32 = 6.0;

/// What a kind of diagnostic is called on its chip.
fn kind_label(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "ERROR",
        Severity::Warning => "WARNING",
        Severity::Information => "INFO",
        Severity::Hint => "HINT",
    }
}

/// A kind's colour on the card. A hint is quieter than an information, though the editor draws
/// both underlines in the accent colour.
fn kind_tint(severity: Severity) -> Color {
    match severity {
        Severity::Hint => theme::c().text_dim,
        other => severity_colour(other),
    }
}

impl Header {
    /// `found` is sorted by severity and `kinds` lists each severity in it once.
    fn new(found: &[&Diagnostic], kinds: &[Severity]) -> Self {
        let chips = kinds
            .iter()
            .map(|&kind| {
                let count = found.iter().filter(|d| d.severity == kind).count();
                let label = if found.len() > 1 {
                    format!("{} {count}", kind_label(kind))
                } else {
                    kind_label(kind).to_owned()
                };
                let width = label.chars().count() as f32 * 6.4 + 14.0;
                (label, kind_tint(kind), width)
            })
            .collect();
        Self {
            chips,
            right: (found.len() > 1).then(|| format!("{} problems", found.len())),
        }
    }

    /// The width the chips and the count need.
    fn width(&self) -> f32 {
        let chips: f32 = self.chips.iter().map(|chip| chip.2 + CHIP_GAP).sum();
        chips
            + self
                .right
                .as_deref()
                .map_or(0.0, |right| card_measure(right) + 16.0)
    }
}

/// A hover card measured: what it holds and how much room each part takes.
pub(super) struct CardPlan<'a> {
    found: Vec<&'a Diagnostic>,
    /// Per diagnostic: its severity, message lines and the faint origin.
    entries: Vec<(Severity, Vec<&'a str>, Option<String>)>,
    rows: Vec<Vec<MessageRow>>,
    binding: Option<Binding>,
    size: f32,
    mark_w: f32,
    text_w: f32,
    body: UiRect,
    card_rect: UiRect,
    title: Option<(&'a str, f32)>,
    head_h: f32,
    kind: Option<(&'static str, &'static str)>,
    fixes: Option<&'a crate::ui::editor_binding::QuickFixView>,
    documentation: Option<crate::ui::markdown::card::Layout>,
    separator: f32,
    actions: Vec<CardAction<'a>>,
    foot_h: f32,
    bottom_pad: f32,
    note: Option<String>,
    /// Set on a card that holds only diagnostics: a chip per kind above the messages.
    header: Option<Header>,
    /// The messages the footer's copy button takes, on a card of diagnostics only.
    message_copy: Option<String>,
    /// The height of the quick fixes section above the footer of such a card.
    fix_block_h: f32,
    editor_focus: Option<UiFocusHandle>,
}

/// `style` with its text against the right edge of its box.
fn right_aligned(mut style: lgui::prelude::TextStyle) -> lgui::prelude::TextStyle {
    style.align = lgui::prelude::TextAlign::Right;
    style
}

pub(super) fn diagnostic_entries<'a>(
    found: &[&'a Diagnostic],
) -> Vec<(Severity, Vec<&'a str>, Option<String>)> {
    found
        .iter()
        .map(|d| {
            let origin = match (&d.source, &d.code) {
                (Some(source), Some(code)) => Some(format!("{source}({code})")),
                (Some(source), None) => Some(source.clone()),
                (None, Some(code)) => Some(code.clone()),
                (None, None) => None,
            };
            let lines = d.message.lines().filter(|l| !l.trim().is_empty()).collect();
            (d.severity, lines, origin)
        })
        .collect()
}

/// The widest line any entry or quick fix needs.
pub(super) fn natural_width(
    entries: &[(Severity, Vec<&str>, Option<String>)],
    fixes: Option<&crate::ui::editor_binding::QuickFixView>,
) -> f32 {
    let measure = card_measure;
    let mut natural = 0.0f32;
    for (_, lines, origin) in entries {
        for (i, line) in lines.iter().enumerate() {
            let mut w = measure(line);
            if i + 1 == lines.len()
                && let Some(origin) = origin
            {
                w += ORIGIN_GAP + measure(origin);
            }
            natural = natural.max(w);
        }
    }
    if let Some(fixes) = fixes {
        for label in &fixes.labels {
            natural = natural.max(measure(label) + 20.0);
        }
    }
    natural
}

/// The width of the footer's buttons, the server's note and their padding.
pub(super) fn footer_width(actions: &[CardAction], server: Option<&str>) -> f32 {
    actions
        .iter()
        .map(|(_, label, key)| {
            crate::ui::editor::chrome::measure(label)
                + key.map_or(0.0, |key| {
                    (crate::ui::editor::chrome::measure(key) + 10.0).max(16.0) + 5.0
                })
                + 20.0
        })
        .sum::<f32>()
        + server.map_or(0.0, |server| {
            crate::ui::editor::chrome::measure(server) + 40.0
        })
        + 20.0
        - 2.0 * CARD_PAD
}

/// The name above a server's card, with the width it needs.
pub(super) fn card_title<'a>(
    name: Option<&'a str>,
    kind: Option<(&'static str, &'static str)>,
) -> Option<(&'a str, f32)> {
    let measure = card_measure;
    name.map(|name| {
        let kind_w = kind.map_or(0.0, |(_, label)| measure(label) + 24.0);
        let chip_w = if kind.is_some() { 28.0 } else { 0.0 };
        (name, chip_w + measure(name) + 16.0 + kind_w)
    })
}

/// The height of the footer's buttons, and the padding under the content.
pub(super) fn footer_sizes(actions: &[CardAction]) -> (f32, f32) {
    let foot_h = if actions.is_empty() {
        0.0
    } else {
        crate::ui::editor::chrome::FOOTER_H
    };
    (foot_h, if foot_h > 0.0 { 4.0 } else { CARD_PAD })
}

/// The card's rectangle and the body inside its padding.
pub(super) fn card_placement(
    anchor: UiRect,
    area: UiRect,
    (width, height): (f32, f32),
    (bottom_pad, foot_h): (f32, f32),
) -> (UiRect, UiRect) {
    let (left, top) = card_origin(anchor, area, width, height);
    let card_rect = UiRect::new(left, top, left + width, top + height);
    let body = UiRect::new(
        card_rect.left + CARD_PAD,
        card_rect.top + CARD_PAD,
        card_rect.right - CARD_PAD,
        card_rect.bottom - bottom_pad - foot_h,
    );
    (card_rect, body)
}
pub(super) fn card_actions<'a>(name: Option<&str>, interactive: bool) -> Vec<CardAction<'a>> {
    if name.is_some() && interactive {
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
    }
}

pub(super) fn diagnostics_height(
    entries: &[(Severity, Vec<&str>, Option<String>)],
    rows: &[Vec<MessageRow>],
) -> f32 {
    if entries.is_empty() {
        0.0
    } else {
        rows.iter()
            .map(|lines| {
                lines
                    .iter()
                    .map(|row| row.height + if row.origin_below { CARD_ROW } else { 0.0 })
                    .sum::<f32>()
                    .max(CARD_ROW)
            })
            .sum::<f32>()
            + (entries.len() - 1) as f32 * 9.0
    }
}

/// How each message line lays out: wrapped, and whether its origin drops to a
/// row below.
pub(super) fn message_rows(
    entries: &[(Severity, Vec<&str>, Option<String>)],
    text_w: f32,
) -> Vec<Vec<MessageRow>> {
    let measure = card_measure;
    let message_style = theme::sans(theme::c().text_bright, theme::UI_SIZE);
    let wrapped_style = message_style
        .wrap(lgui::prelude::TextWrap::Words)
        .vertical_align(text::TextVerticalAlign::Top);
    entries
        .iter()
        .map(|(_, lines, origin)| {
            lines
                .iter()
                .enumerate()
                .map(|(i, line)| {
                    let line_w = measure(line);
                    let origin_w = origin
                        .as_ref()
                        .filter(|_| i + 1 == lines.len())
                        .map_or(0.0, |origin| ORIGIN_GAP + measure(origin));
                    // The origin is a column at the right; the message wraps in what is left. An
                    // origin too wide to leave a readable column goes on a row of its own.
                    let origin_below = origin_w > 0.0 && text_w - origin_w < MIN_MESSAGE_W;
                    let message_w = if origin_below {
                        text_w
                    } else {
                        text_w - origin_w
                    };
                    if line_w > message_w {
                        let height = text::layout(&TextLayoutRequest::for_style(
                            line,
                            UiRect::new(0.0, 0.0, message_w, 10_000.0),
                            &wrapped_style,
                        ))
                        .map_or(CARD_ROW, |laid_out| laid_out.height.max(CARD_ROW));
                        MessageRow {
                            height,
                            wrapped: true,
                            origin_below,
                            message_w,
                        }
                    } else {
                        MessageRow {
                            height: CARD_ROW,
                            wrapped: false,
                            origin_below,
                            message_w,
                        }
                    }
                })
                .collect()
        })
        .collect()
}

impl<'a> CardPlan<'a> {
    fn new(
        content: CardContent<'a>,
        anchor: UiRect,
        area: UiRect,
        binding: Option<Binding>,
        editor_focus: Option<UiFocusHandle>,
    ) -> Option<Self> {
        let CardContent {
            found,
            docs,
            fixes,
            name,
            kind,
            server,
        } = content;
        let server = server.filter(|server| !server.is_empty());
        let docs = docs.filter(|blocks| !blocks.is_empty());
        let name = name.filter(|name| !name.is_empty());
        if found.is_empty() && docs.is_none() {
            return None;
        }
        let mut found = found.to_vec();
        found.sort_by_key(|d| d.severity);
        let size = theme::UI_SIZE;
        let diagnostics_only = docs.is_none() && name.is_none();
        let mut kinds: Vec<Severity> = found.iter().map(|d| d.severity).collect();
        kinds.dedup();
        // With one kind the header says it for every message; a mix keeps a mark on each.
        let mark_w = if diagnostics_only && kinds.len() < 2 {
            0.0
        } else {
            14.0
        };
        let header = diagnostics_only.then(|| Header::new(&found, &kinds));
        let mut entries = diagnostic_entries(&found);
        if header.is_some() {
            // The footer names the tools; a message keeps only its code.
            for (entry, d) in entries.iter_mut().zip(&found) {
                entry.2 = d.code.clone();
            }
        }
        let fixes = fixes.filter(|v| found.iter().any(|d| d.range == v.range));
        let natural = natural_width(&entries, fixes);
        let natural = if header.is_some() {
            // The quick fixes are rows of the section above the footer, inset like its buttons.
            natural.max(fixes.map_or(0.0, |v| {
                v.labels
                    .iter()
                    .map(|label| card_measure(label))
                    .fold(0.0, f32::max)
                    + 36.0
            }))
        } else {
            natural
        };
        let diagnostics_w = if entries.is_empty() {
            0.0
        } else {
            natural + mark_w
        };
        let max_width = CARD_MAX_W.min((area.width() - 8.0).max(80.0));
        let documentation =
            docs.map(|blocks| crate::ui::editor::docs::layout(blocks, max_width - 2.0 * CARD_PAD));
        // Sized from the placeholder it would open as a short card below the text
        // and then jump above it once the real height is known.
        if documentation
            .as_ref()
            .is_some_and(|layout| !layout.measured)
        {
            return None;
        }
        let title = card_title(name, kind);
        let head_h = if title.is_some() || header.is_some() {
            26.0
        } else {
            0.0
        };
        let actions = card_actions(name, binding.is_some());
        let message_copy = (header.is_some() && binding.is_some()).then(|| {
            found
                .iter()
                .map(|d| d.message.trim())
                .collect::<Vec<_>>()
                .join(
                    "
",
                )
        });
        let note = server.map(str::to_owned).or_else(|| {
            header.as_ref()?;
            let mut sources: Vec<&str> = found.iter().filter_map(|d| d.source.as_deref()).collect();
            sources.dedup();
            (!sources.is_empty()).then(|| sources.join(", "))
        });
        let (foot_h, bottom_pad) = if message_copy.is_some() {
            (crate::ui::editor::chrome::FOOTER_H, CARD_PAD)
        } else {
            footer_sizes(&actions)
        };
        let mut sized = actions.clone();
        if message_copy.is_some() {
            sized.push((None, tr("Copy message"), None));
        }
        let foot_w = footer_width(&sized, note.as_deref());
        let header_w = header.as_ref().map_or(0.0, Header::width);
        let width = (diagnostics_w
            .max(documentation.as_ref().map_or(0.0, |l| l.width))
            .max(title.map_or(0.0, |(_, w)| w))
            .max(header_w)
            .max(foot_w)
            + 2.0 * CARD_PAD)
            .min(max_width);
        // A message line wider than the card wraps onto more lines; when only the
        // origin after the last line would not fit, it takes a row of its own.
        let text_w = (width - 2.0 * CARD_PAD - mark_w).max(40.0);
        let rows = message_rows(&entries, text_w);
        let diagnostics_h = diagnostics_height(&entries, &rows);
        let separator = if entries.is_empty() || documentation.is_none() {
            0.0
        } else {
            9.0
        };
        let docs_h = documentation.as_ref().map_or(0.0, |l| l.height);
        let fixes_h = fixes.map_or(0.0, |v| v.labels.len() as f32 * CARD_ROW + 9.0);
        // On a card of diagnostics only the fixes are a section between the messages and the footer.
        let (fixes_h, fix_block_h) = if header.is_some() {
            (
                0.0,
                fixes.map_or(0.0, |v| v.labels.len() as f32 * FIX_ROW_H + 9.0),
            )
        } else {
            (fixes_h, 0.0)
        };
        let foot_total = foot_h + fix_block_h;
        let height = (head_h
            + diagnostics_h
            + separator
            + docs_h
            + fixes_h
            + CARD_PAD
            + bottom_pad
            + foot_total)
            .min((area.height() * 0.7).max(CARD_ROW * 3.0));
        let (card_rect, body) =
            card_placement(anchor, area, (width, height), (bottom_pad, foot_total));
        Some(Self {
            found,
            entries,
            rows,
            binding,
            size,
            mark_w,
            text_w,
            body,
            card_rect,
            title,
            head_h,
            kind,
            fixes,
            documentation,
            separator,
            actions,
            foot_h,
            bottom_pad,
            note,
            header,
            message_copy,
            fix_block_h,
            editor_focus,
        })
    }

    fn draw(self) -> (UiRect, Element) {
        let (body, head_h) = (self.body, self.head_h);
        let (binding, documentation, separator) =
            (&self.binding, &self.documentation, self.separator);
        let mut content = clip(
            UiRect::new(body.left, body.top, body.right + CARD_PAD, body.bottom),
            0.0,
            0.0,
        );
        // The selectable text of the card, in reading order: the diagnostics, then the docs.
        let mut texts: Vec<Element> = Vec::new();
        let mut y = body.top;
        if let Some((name, _)) = self.title {
            content = self.title_row(content, name, y);
            y += head_h;
        }
        if let Some(header) = &self.header {
            content = self.header_row(content, header, y);
            y += head_h;
        }
        (content, y) = self.entry_rows(content, &mut texts, y);
        // Links and selection act the same in every card over the code.
        let interaction = binding.as_ref().map(|binding| {
            let (links, selections) = (binding.clone(), binding.clone());
            crate::ui::editor::docs::Actions {
                open_link: std::sync::Arc::new(move |url| links.send(Event::OpenLink(url))),
                select: std::sync::Arc::new(move |text| selections.send(Event::HoverSelect(text))),
            }
            .interaction()
        });
        let docs_interaction = interaction.clone();
        let on_select = interaction.and_then(|i| i.on_select);
        (content, y) = self.fix_rows(content, y);
        if let Some(layout) = &documentation {
            if separator > 0.0 {
                content = content.child(crate::ui::components::divider::top(UiRect::new(
                    body.left,
                    y + 4.0,
                    body.right,
                    y + 5.0,
                )));
                y += separator;
            }
            let documentation = crate::ui::editor::docs::render_beside(
                layout,
                body.left,
                y,
                docs_interaction.as_ref(),
                (body.bottom - y).max(1.0),
            );
            content = content.child(documentation);
        }
        // Metadata uses its own text selection; the shared reader controls the
        // documentation selection, links and copy independently.
        // The documentation scrollbar sits in the padding right of the body.
        let mut layers = clip(
            UiRect::new(body.left, body.top, body.right + CARD_PAD, body.bottom),
            0.0,
            0.0,
        );
        match on_select {
            Some(on_select) => {
                layers = layers.child(
                    selection_region(body)
                        .selection_color(theme::c().accent)
                        .on_select(move |_cx, text| on_select(text))
                        .children(texts),
                );
            }
            None => layers = layers.children(texts),
        }
        let layers = layers.child(content);
        let card = self.footer(layers);
        (self.card_rect, card)
    }

    fn title_row(&self, mut content: Element, name: &str, y: f32) -> Element {
        let (body, kind, size) = (self.body, self.kind, self.size);
        let row = UiRect::new(body.left, y, body.right, y + 20.0);
        let mut left = body.left;
        if let Some((badge, label)) = kind {
            // The same chip the completion list shows for this kind.
            let tint = crate::ui::editor::popup::chip_tint(badge);
            let chip = UiRect::new(left, y + 1.0, left + 20.0, y + 19.0);
            let mut style = theme::mono(tint, theme::SMALL);
            style.align = lgui::prelude::TextAlign::Center;
            content = content.child(
                panel(
                    chip,
                    VisualStyle::filled(crate::ui::palette::mix(theme::c().surface, tint, 0.16))
                        .radius(4.0),
                )
                .child(text(chip, badge, style)),
            );
            left += 28.0;
            let mut kind_style = theme::sans(theme::c().text_faint, theme::SMALL);
            kind_style.align = lgui::prelude::TextAlign::Right;
            content = content.child(text(
                UiRect::new(left, row.top, row.right, row.bottom),
                label,
                kind_style,
            ));
        }
        content = content.child(text(
            UiRect::new(left, row.top, row.right, row.bottom),
            name.to_owned(),
            {
                let mut style = theme::mono(theme::c().text_bright, size);
                style.weight = 700;
                style
            },
        ));
        content
    }

    /// The kind chips and the count above the messages.
    fn header_row(&self, mut content: Element, header: &Header, y: f32) -> Element {
        let body = self.body;
        let mut left = body.left;
        for (label, tint, width) in &header.chips {
            let chip = UiRect::new(left, y + 1.0, left + width, y + 19.0);
            let mut style = theme::mono(*tint, theme::SMALL);
            style.align = lgui::prelude::TextAlign::Center;
            content = content.child(
                panel(
                    chip,
                    VisualStyle::filled(crate::ui::palette::mix(theme::c().surface, *tint, 0.16))
                        .radius(4.0),
                )
                .child(text(chip, label.clone(), style)),
            );
            left += width + CHIP_GAP;
        }
        if let Some(right) = &header.right {
            let mut style = theme::sans(theme::c().text_faint, theme::SMALL);
            style.align = lgui::prelude::TextAlign::Right;
            content = content.child(text(
                UiRect::new(left, y, body.right, y + 20.0),
                right.clone(),
                style,
            ));
        }
        content
    }

    fn entry_rows(
        &self,
        mut content: Element,
        texts: &mut Vec<Element>,
        mut y: f32,
    ) -> (Element, f32) {
        let (entries, rows, body, mark_w) = (&self.entries, &self.rows, self.body, self.mark_w);
        let measure = card_measure;
        let message_style = theme::sans(theme::c().text_bright, self.size);
        let wrapped_style = message_style
            .wrap(lgui::prelude::TextWrap::Words)
            .vertical_align(text::TextVerticalAlign::Top);
        for (index, (severity, lines, origin)) in entries.iter().enumerate() {
            if index > 0 {
                content = content.child(crate::ui::components::divider::top(UiRect::new(
                    body.left,
                    y + 4.0,
                    body.right,
                    y + 5.0,
                )));
                y += 9.0;
            }
            if mark_w > 0.0 {
                let dot_top = y + (CARD_ROW - 8.0) / 2.0;
                content = content.child(panel(
                    UiRect::new(body.left, dot_top, body.left + 8.0, dot_top + 8.0),
                    VisualStyle::filled(kind_tint(*severity)).radius(2.0),
                ));
            }
            let text_left = body.left + mark_w;
            for (i, line) in lines.iter().enumerate() {
                let row = &rows[index][i];
                texts.push(if row.wrapped {
                    text(
                        UiRect::new(text_left, y, text_left + row.message_w, y + row.height),
                        (*line).to_owned(),
                        wrapped_style,
                    )
                    .into()
                } else {
                    text(
                        UiRect::new(text_left, y, text_left + measure(line) + 6.0, y + CARD_ROW),
                        (*line).to_owned(),
                        message_style,
                    )
                    .into()
                });
                if i + 1 == lines.len()
                    && let Some(origin) = origin
                {
                    // At the right edge of the row, or on a row of its own when the message leaves no room.
                    let origin_top = if row.origin_below { y + row.height } else { y };
                    let left = (body.right - measure(origin) - 6.0).max(text_left);
                    let r = UiRect::new(left, origin_top, body.right, origin_top + CARD_ROW);
                    content = self.origin_label(content, index, r, origin);
                }
                y += row.height + if row.origin_below { CARD_ROW } else { 0.0 };
            }
            if lines.is_empty() {
                y += CARD_ROW;
            }
        }
        (content, y)
    }

    /// The origin after a message: a link to the diagnostic's documentation
    /// when it has one, plain faint text otherwise.
    fn origin_label(&self, mut content: Element, index: usize, r: UiRect, origin: &str) -> Element {
        let (found, binding, size) = (&self.found, &self.binding, self.size);
        let href = found[index].documentation_url.as_deref();
        if let Some(href) = href.filter(|u| u.starts_with("https://") || u.starts_with("http://"))
            && let Some(binding) = binding.as_ref()
        {
            let send = binding.clone();
            let url = href.to_owned();
            content = content.child(
                panel(r, VisualStyle::default())
                    .event_policy(EventPolicy {
                        focus: false,
                        ..EventPolicy::INTERACTIVE
                    })
                    .cursor(CursorIcon::Pointer)
                    .semantics(
                        Semantics::new(SemanticRole::Button)
                            .name(tr("Open diagnostic documentation")),
                    )
                    .on_pointer_down_with_button(|cx, _, _| cx.stop_propagation())
                    .on_click(move |cx: &mut lgui::core::UiEventContext| {
                        cx.stop_propagation();
                        send.send(Event::DiagnosticLink(url.clone()));
                    })
                    .child(text(
                        r,
                        origin.to_owned(),
                        right_aligned(theme::sans(theme::c().accent, size)),
                    )),
            );
        } else {
            content = content.child(text(
                r,
                origin.to_owned(),
                right_aligned(theme::sans(theme::c().text_faint, size)),
            ));
        }
        content
    }

    fn fix_rows(&self, mut content: Element, mut y: f32) -> (Element, f32) {
        let (body, size, fixes, binding) = (self.body, self.size, self.fixes, &self.binding);
        if let Some(fixes) = fixes
            && self.header.is_none()
            && let Some(binding) = binding.clone()
        {
            y += 9.0;
            for (index, label) in fixes.labels.iter().enumerate() {
                let r = UiRect::new(body.left, y, body.right, y + CARD_ROW);
                let send = binding.clone();
                let focus = self.editor_focus.clone();
                let revision = fixes.revision;
                content = content.child(
                    panel(r, VisualStyle::default())
                        .event_policy(EventPolicy {
                            focus: false,
                            ..EventPolicy::INTERACTIVE
                        })
                        .cursor(CursorIcon::Pointer)
                        .semantics(
                            Semantics::new(SemanticRole::Button)
                                .name(tr_with("Quick fix: {label}", &[("label", label)])),
                        )
                        .on_pointer_down_with_button(|cx, _, _| cx.stop_propagation())
                        .on_click(move |cx: &mut lgui::core::UiEventContext| {
                            cx.stop_propagation();
                            // The card goes with the click; the keys go back to the editor.
                            if let Some(focus) = &focus {
                                focus.focus();
                            }
                            send.send(Event::QuickFix { revision, index });
                        })
                        .child(text(r, label.clone(), theme::sans(theme::c().accent, size))),
                );
                y += CARD_ROW;
            }
        }
        (content, y)
    }

    /// The quick fixes of a card of diagnostics only: a rule and a row each, as buttons of the
    /// footer under them.
    fn fix_section(&self, mut card: Element, binding: Binding) -> Element {
        let (Some(fixes), Some(_)) = (self.fixes, &self.header) else {
            return card;
        };
        if fixes.labels.is_empty() {
            return card;
        }
        let rect = self.card_rect;
        let top = rect.bottom - 1.0 - self.foot_h - self.fix_block_h;
        card = card.child(crate::ui::components::divider::top(UiRect::new(
            rect.left + 1.0,
            top,
            rect.right - 1.0,
            top + 1.0,
        )));
        let mut y = top + 1.0 + 4.0;
        for (index, label) in fixes.labels.iter().enumerate() {
            let r = UiRect::new(rect.left + 7.0, y, rect.right - 7.0, y + FIX_ROW_H);
            let send = binding.clone();
            let focus = self.editor_focus.clone();
            let revision = fixes.revision;
            card = card.child(
                panel(r, VisualStyle::default().radius(5.0))
                    .event_policy(EventPolicy {
                        focus: false,
                        ..EventPolicy::INTERACTIVE
                    })
                    .cursor(CursorIcon::Pointer)
                    .semantics(
                        Semantics::new(SemanticRole::Button)
                            .name(tr_with("Quick fix: {label}", &[("label", label)])),
                    )
                    .on_pointer_down_with_button(|cx, _, _| cx.stop_propagation())
                    .on_click(move |cx: &mut lgui::core::UiEventContext| {
                        cx.stop_propagation();
                        // The card goes with the click; the keys go back to the editor.
                        if let Some(focus) = &focus {
                            focus.focus();
                        }
                        send.send(Event::QuickFix { revision, index });
                    })
                    .child(text(
                        UiRect::new(r.left + 8.0, r.top, r.right, r.bottom),
                        label.clone(),
                        theme::sans(theme::c().accent, self.size),
                    )),
            );
            y += FIX_ROW_H;
        }
        card
    }

    /// The buttons under a server's card.
    fn footer(&self, layers: Element) -> Element {
        let card_rect = self.card_rect;
        let (actions, foot_h) = (&self.actions, self.foot_h);
        let (editor_focus, binding) = (&self.editor_focus, &self.binding);
        let mut card = crate::ui::editor::chrome::surface(card_rect)
            .key("language-hover-card")
            .child(layers);
        if let Some(binding) = binding.clone().filter(|_| foot_h > 0.0) {
            card = self.fix_section(card, binding.clone());
            let mut bar = crate::ui::editor::chrome::Footer::new(card_rect);
            if let Some(messages) = &self.message_copy {
                let (send, messages) = (binding.clone(), messages.clone());
                bar = bar.button(
                    crate::ui::editor::chrome::copy_label_for("Copy message"),
                    None,
                    move |cx| {
                        send.send(Event::DiagnosticCopy(
                            cx.application().clipboard(),
                            messages.clone(),
                        ))
                    },
                );
            }
            for (action, label, key) in actions.iter().cloned() {
                let send = binding.clone();
                let focus = editor_focus.clone();
                // The card was sized for the idle label; only the words change.
                let label = if action.is_none() {
                    crate::ui::editor::chrome::copy_label()
                } else {
                    label
                };
                bar = bar.button(label, key, move |cx| match action {
                    Some(action) => {
                        if let Some(focus) = &focus {
                            focus.focus();
                        }
                        send.send(Event::HoverAction(action))
                    }
                    None => send.send(Event::HoverCopy(cx.application().clipboard())),
                });
            }
            if let Some(note) = &self.note {
                bar = bar.note(note);
            }
            card = bar.attach(card);
        }
        card
    }
}

#[cfg(test)]
mod header_tests {
    use super::*;

    fn diagnostic(severity: Severity, source: Option<&str>) -> Diagnostic {
        Diagnostic {
            range: 0..2,
            severity,
            message: "cannot find `rn`".into(),
            source: source.map(str::to_owned),
            code: None,
            documentation_url: None,
        }
    }

    fn plan<'a>(found: &'a [&'a Diagnostic], name: Option<&'a str>) -> CardPlan<'a> {
        let content = CardContent {
            found,
            docs: None,
            fixes: None,
            name,
            kind: None,
            server: None,
        };
        let area = UiRect::new(0.0, 0.0, 800.0, 600.0);
        let anchor = UiRect::new(100.0, 100.0, 120.0, 118.0);
        CardPlan::new(content, anchor, area, None, None).expect("a card")
    }

    #[test]
    fn a_card_of_one_kind_names_it_once_and_marks_no_message() {
        let error = diagnostic(Severity::Error, Some("rustc"));
        let found = [&error];
        let plan = plan(&found, None);
        let header = plan.header.as_ref().expect("a header");
        let labels: Vec<_> = header.chips.iter().map(|chip| chip.0.as_str()).collect();
        assert_eq!(labels, ["ERROR"]);
        assert_eq!(header.right, None);
        assert_eq!(plan.mark_w, 0.0);
        assert_eq!(plan.note.as_deref(), Some("rustc"));
    }

    #[test]
    fn a_mix_counts_each_kind_and_keeps_a_mark_on_every_message() {
        let (error, hint) = (
            diagnostic(Severity::Error, Some("rustc")),
            diagnostic(Severity::Hint, Some("rustc")),
        );
        let found = [&hint, &error];
        let plan = plan(&found, None);
        let header = plan.header.as_ref().expect("a header");
        let labels: Vec<_> = header.chips.iter().map(|chip| chip.0.as_str()).collect();
        assert_eq!(labels, ["ERROR 1", "HINT 1"], "the most severe first");
        assert_eq!(header.right.as_deref(), Some("2 problems"));
        assert_eq!(plan.mark_w, 14.0);
        assert_eq!(
            plan.note.as_deref(),
            Some("rustc"),
            "one source, named once"
        );
    }

    #[test]
    fn the_origin_is_a_column_at_the_right_and_the_message_wraps_beside_it() {
        let entry = |message: &'static str, origin: &str| {
            vec![(Severity::Error, vec![message], Some(origin.to_owned()))]
        };
        let short = message_rows(&entry("short", "E0425"), 400.0);
        let row = &short[0][0];
        assert!(
            !row.wrapped && !row.origin_below,
            "it fits beside the origin"
        );
        assert!(
            row.message_w < 400.0,
            "the origin keeps a column of its own"
        );

        let long = "a message long enough that it cannot stay on one line beside its origin";
        let wrapped = message_rows(&entry(long, "E0425"), 300.0);
        let row = &wrapped[0][0];
        assert!(
            row.wrapped && !row.origin_below,
            "the message wraps, the origin stays at the right"
        );
        assert!(row.message_w < 300.0);

        let wide = message_rows(
            &entry(long, "rust-analyzer(some-very-long-diagnostic-code)"),
            300.0,
        );
        assert!(wide[0][0].origin_below, "no room for a readable column");
        assert_eq!(wide[0][0].message_w, 300.0);
    }

    #[test]
    fn a_hint_is_quieter_than_an_information() {
        assert_ne!(
            kind_tint(Severity::Hint),
            kind_tint(Severity::Information),
            "the two no longer share a colour"
        );
        assert_eq!(kind_tint(Severity::Error), severity_colour(Severity::Error));
    }

    #[test]
    fn a_card_that_names_a_symbol_has_no_diagnostic_header() {
        let warning = diagnostic(Severity::Warning, None);
        let found = [&warning];
        let plan = plan(&found, Some("run"));
        assert!(plan.header.is_none());
        assert_eq!(plan.mark_w, 14.0);
    }
}
