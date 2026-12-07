//! The hover card of a diagnostic or a server's documentation.

use super::*;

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
}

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
    server: Option<&'a str>,
    editor_focus: Option<UiFocusHandle>,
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
                w += 8.0 + measure(origin);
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
                "Go to definition",
                Some("Ctrl+click"),
            ),
            (Some(HoverAction::References), "References", None),
            (None, "Copy signature", None),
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
                        .map_or(0.0, |origin| 8.0 + measure(origin));
                    if line_w > text_w {
                        let height = text::layout(&TextLayoutRequest::for_style(
                            line,
                            UiRect::new(0.0, 0.0, text_w, 10_000.0),
                            &wrapped_style,
                        ))
                        .map_or(CARD_ROW, |laid_out| laid_out.height.max(CARD_ROW));
                        MessageRow {
                            height,
                            wrapped: true,
                            origin_below: origin_w > 0.0,
                        }
                    } else {
                        MessageRow {
                            height: CARD_ROW,
                            wrapped: false,
                            origin_below: line_w + origin_w > text_w && origin_w > 0.0,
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
        let mark_w = 14.0;
        let entries = diagnostic_entries(&found);
        let fixes = fixes.filter(|v| found.iter().any(|d| d.range == v.range));
        let natural = natural_width(&entries, fixes);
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
        let head_h = if title.is_some() { 26.0 } else { 0.0 };
        let actions = card_actions(name, binding.is_some());
        let (foot_h, bottom_pad) = footer_sizes(&actions);
        let foot_w = footer_width(&actions, server);
        let width = (diagnostics_w
            .max(documentation.as_ref().map_or(0.0, |l| l.width))
            .max(title.map_or(0.0, |(_, w)| w))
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
        let height = (head_h
            + diagnostics_h
            + separator
            + docs_h
            + fixes_h
            + CARD_PAD
            + bottom_pad
            + foot_h)
            .min((area.height() * 0.7).max(CARD_ROW * 3.0));
        let (card_rect, body) = card_placement(anchor, area, (width, height), (bottom_pad, foot_h));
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
            server,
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
                content = content.child(panel(
                    UiRect::new(body.left, y + 4.0, body.right, y + 5.0),
                    VisualStyle::filled(theme::c().border),
                ));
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

    fn entry_rows(
        &self,
        mut content: Element,
        texts: &mut Vec<Element>,
        mut y: f32,
    ) -> (Element, f32) {
        let (entries, rows, body, text_w, mark_w) = (
            &self.entries,
            &self.rows,
            self.body,
            self.text_w,
            self.mark_w,
        );
        let measure = card_measure;
        let message_style = theme::sans(theme::c().text_bright, self.size);
        let wrapped_style = message_style
            .wrap(lgui::prelude::TextWrap::Words)
            .vertical_align(text::TextVerticalAlign::Top);
        for (index, (severity, lines, origin)) in entries.iter().enumerate() {
            if index > 0 {
                content = content.child(panel(
                    UiRect::new(body.left, y + 4.0, body.right, y + 5.0),
                    VisualStyle::filled(theme::c().border),
                ));
                y += 9.0;
            }
            let dot_top = y + (CARD_ROW - 8.0) / 2.0;
            content = content.child(panel(
                UiRect::new(body.left, dot_top, body.left + 8.0, dot_top + 8.0),
                VisualStyle::filled(severity_colour(*severity)).radius(2.0),
            ));
            let text_left = body.left + mark_w;
            for (i, line) in lines.iter().enumerate() {
                let row = &rows[index][i];
                texts.push(if row.wrapped {
                    text(
                        UiRect::new(text_left, y, text_left + text_w, y + row.height),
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
                    // After the line, or on a row of its own when the line leaves no room.
                    let (after, origin_top) = if row.origin_below {
                        (text_left, y + row.height)
                    } else {
                        (text_left + measure(line) + 8.0, y)
                    };
                    let r = UiRect::new(
                        after,
                        origin_top,
                        body.right.max(after),
                        origin_top + CARD_ROW,
                    );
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
                        Semantics::new(SemanticRole::Button).name("Open diagnostic documentation"),
                    )
                    .on_pointer_down_with_button(|cx, _, _| cx.stop_propagation())
                    .on_click(move |cx: &mut lgui::core::UiEventContext| {
                        cx.stop_propagation();
                        send.send(Event::DiagnosticLink(url.clone()));
                    })
                    .child(text(
                        r,
                        origin.to_owned(),
                        theme::sans(theme::c().accent, size),
                    )),
            );
        } else {
            content = content.child(text(
                r,
                origin.to_owned(),
                theme::sans(theme::c().text_faint, size),
            ));
        }
        content
    }

    fn fix_rows(&self, mut content: Element, mut y: f32) -> (Element, f32) {
        let (body, size, fixes, binding) = (self.body, self.size, self.fixes, &self.binding);
        if let Some(fixes) = fixes
            && let Some(binding) = binding.clone()
        {
            y += 9.0;
            for (index, label) in fixes.labels.iter().enumerate() {
                let r = UiRect::new(body.left, y, body.right, y + CARD_ROW);
                let send = binding.clone();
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
                                .name(format!("Quick fix: {label}")),
                        )
                        .on_pointer_down_with_button(|cx, _, _| cx.stop_propagation())
                        .on_click(move |cx: &mut lgui::core::UiEventContext| {
                            cx.stop_propagation();
                            send.send(Event::QuickFix { revision, index });
                        })
                        .child(text(r, label.clone(), theme::sans(theme::c().accent, size))),
                );
                y += CARD_ROW;
            }
        }
        (content, y)
    }

    /// The buttons under a server's card.
    fn footer(&self, layers: Element) -> Element {
        let card_rect = self.card_rect;
        let (actions, server, foot_h) = (&self.actions, self.server, self.foot_h);
        let (editor_focus, binding) = (&self.editor_focus, &self.binding);
        let mut card = crate::ui::editor::chrome::surface(card_rect)
            .key("language-hover-card")
            .child(layers);
        if let Some(binding) = binding.clone().filter(|_| foot_h > 0.0) {
            let mut bar = crate::ui::editor::chrome::Footer::new(card_rect);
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
            if let Some(server) = server {
                bar = bar.note(server);
            }
            card = bar.attach(card);
        }
        card
    }
}
