//! The hover card, the popup list and the signature help.

use super::*;

/// The layers drawn over everything else, in the order they stack.
pub(super) struct Floating {
    pub(super) card: Option<Element>,
    pub(super) signature: Option<Element>,
    pub(super) popup: Option<Element>,
}

/// Where the card, its bridge, the popup and the signature help sit; the
/// pointer over any of them leaves hover alone.
#[derive(Clone, Copy)]
pub(super) struct Rects {
    pub(super) card_rect: Option<UiRect>,
    pub(super) card_bridge: Option<UiRect>,
    pub(super) popup_rect: Option<UiRect>,
    pub(super) signature_rect: Option<UiRect>,
}

/// The hover card, the popup list and the signature help, with the pointer
/// handlers that keep them open.
pub(super) fn hover_layers(
    root: Element,
    f: &Frame,
    diagnostic_hits: Vec<(UiRect, Range<usize>)>,
) -> (Element, Floating) {
    let hover_area = f.hover_area();
    let (card, card_anchor) = hover_card(f, hover_area, &diagnostic_hits);
    let popup = snippet_popup(f, hover_area);
    let signature = signature_card(f, hover_area);
    let popup_rect = popup.as_ref().map(|(rect, _)| *rect);
    let signature_rect = signature.as_ref().map(|(rect, _)| *rect);
    let card_rect = card
        .as_ref()
        .map(|(rect, _)| *rect)
        .filter(|_| popup_rect.is_none());
    // The strip between the word and its card: the pointer crossing it on
    // the way to the card must not dismiss the card.
    let card_bridge = card_rect.zip(card_anchor).and_then(|(card, anchor)| {
        let (left, right) = (card.left.min(anchor.left), card.right.max(anchor.right));
        if card.top >= anchor.bottom {
            Some(UiRect::new(left, anchor.bottom, right, card.top))
        } else if card.bottom <= anchor.top {
            Some(UiRect::new(left, card.bottom, right, anchor.top))
        } else {
            None
        }
    });
    let rects = Rects {
        card_rect,
        card_bridge,
        popup_rect,
        signature_rect,
    };
    let root = hover_handlers(root, f, hover_area, rects, diagnostic_hits);
    let floating = Floating {
        card: card.filter(|_| popup.is_none()).map(|(_, card)| card),
        signature: signature.map(|(_, signature)| signature),
        popup: popup.map(|(_, popup)| popup),
    };
    (root, floating)
}

/// The pointer over an underline opens its message, as in VS Code and
/// IntelliJ. Where two overlap, the more serious one wins.
pub(super) fn hover_card(
    f: &Frame,
    hover_area: UiRect,
    diagnostic_hits: &[(UiRect, Range<usize>)],
) -> (Option<(UiRect, Element)>, Option<UiRect>) {
    let (s, pane, state, editor_focus) = (f.s, f.pane, f.state, f.editor_focus);
    let (buffer, projection, metrics) = (&f.buffer, &f.projection, f.metrics);
    let (code_left, code_top, layout_right) = (f.code_left, f.code_top, f.layout_right);
    let (scroll_x, scroll_y) = (f.scroll_x, f.scroll_y);
    let hovered_diagnostic = s
        .editor_diagnostic_hover
        .as_ref()
        .filter(|(hovered_pane, _)| *hovered_pane == pane)
        .and_then(|(_, range)| diagnostic_hits.iter().rev().find(|(_, r)| r == range))
        .cloned();
    // The card: a server hover text with the diagnostics under it, or just the
    // diagnostic the pointer is on.
    let mut card_anchor: Option<UiRect> = None;
    let card = if let Some(hover) = &s.hover {
        let anchor = anchor_rect_in(
            buffer,
            projection,
            &hover.anchor,
            (code_left, code_top, layout_right),
            (scroll_x, scroll_y),
            metrics.viewport_w,
        );
        card_anchor = anchor;
        let found: Vec<&Diagnostic> = s
            .diagnostics
            .iter()
            .filter(|d| {
                d.range.start < hover.anchor.end
                    && hover.anchor.start < d.range.end.max(d.range.start + 1)
            })
            .collect();
        anchor.and_then(|anchor| {
            info_card_actions(
                CardContent {
                    found: &found,
                    docs: Some(&hover.docs),
                    fixes: s.quickfix.as_ref(),
                    name: Some(&hover.name),
                    kind: hover.kind,
                    server: Some(&hover.server),
                },
                anchor,
                hover_area,
                Some(state.clone()),
                Some(editor_focus.clone()),
            )
        })
    } else if let Some((anchor, range)) = &hovered_diagnostic {
        card_anchor = Some(*anchor);
        let found: Vec<_> = s.diagnostics.iter().filter(|d| d.range == *range).collect();
        info_card_actions(
            CardContent {
                found: &found,
                docs: None,
                fixes: s.quickfix.as_ref(),
                name: None,
                kind: None,
                server: None,
            },
            *anchor,
            hover_area,
            Some(state.clone()),
            Some(editor_focus.clone()),
        )
    } else {
        None
    };
    (card, card_anchor)
}

/// The popup list, drawn over the code; the pointer on it leaves hover alone.
pub(super) fn snippet_popup(f: &Frame, hover_area: UiRect) -> Option<(UiRect, Element)> {
    let (s, state, editor_focus) = (f.s, f.state, f.editor_focus);
    let (buffer, projection, metrics) = (&f.buffer, &f.projection, f.metrics);
    let (code_left, code_top, layout_right) = (f.code_left, f.code_top, f.layout_right);
    let (scroll_x, scroll_y) = (f.scroll_x, f.scroll_y);
    let choice_revision = s.snippet_choices.as_ref().map(|(revision, _)| *revision);

    s.snippet_choices
        .as_ref()
        .map(|(_, view)| view)
        .or(s.popup.as_ref())
        .map(|view| {
            let anchor = view.anchor.and_then(|offset| {
                anchor_rect_in(
                    buffer,
                    projection,
                    &(offset..offset),
                    (code_left, code_top, layout_right),
                    (scroll_x, scroll_y),
                    metrics.viewport_w,
                )
            });
            let send = state.clone();
            // The list never owns the keys: pressing it returns them to the editor,
            // which is what types into the list's filter, and so does choosing a row,
            // since the list closes under the click.
            let focus = editor_focus.clone();
            crate::ui::editor::popup::render(
                view,
                anchor,
                hover_area,
                std::sync::Arc::new(move |event| {
                    if matches!(
                        event,
                        crate::ui::editor::popup::Event::Focus
                            | crate::ui::editor::popup::Event::Pick(_)
                    ) {
                        focus.focus();
                    }
                    send.send(match choice_revision {
                        Some(revision) => Event::SnippetChoice { revision, event },
                        None => Event::Popup(event),
                    })
                }),
            )
        })
}

pub(super) fn signature_card(f: &Frame, hover_area: UiRect) -> Option<(UiRect, Element)> {
    let (s, state, editor_focus) = (f.s, f.state, f.editor_focus);
    let (buffer, projection, metrics) = (&f.buffer, &f.projection, f.metrics);
    let (code_left, code_top, layout_right) = (f.code_left, f.code_top, f.layout_right);
    let (scroll_x, scroll_y) = (f.scroll_x, f.scroll_y);

    s.signature.as_ref().and_then(|(anchor, view)| {
        let rect = anchor_rect_in(
            buffer,
            projection,
            &(*anchor..*anchor),
            (code_left, code_top, layout_right),
            (scroll_x, scroll_y),
            metrics.viewport_w,
        )?;
        let send = state.clone();
        let revision = view.revision;
        let (links, selections) = (state.clone(), state.clone());
        let (commands, focus) = (state.clone(), editor_focus.clone());
        Some(crate::ui::editor::signature::render(
            view,
            rect,
            hover_area,
            std::sync::Arc::new(move |forward| {
                send.send(Event::Signature { revision, forward });
            }),
            crate::ui::editor::docs::Actions {
                open_link: std::sync::Arc::new(move |url| links.send(Event::OpenLink(url))),
                select: std::sync::Arc::new(move |text| {
                    selections.send(Event::SignatureSelect { revision, text })
                }),
            },
            Some(std::sync::Arc::new(move |action, cx| match action {
                Some(action) => {
                    focus.focus();
                    commands.send(Event::SignatureAction(action))
                }
                None => commands.send(Event::SignatureCopy(cx.application().clipboard())),
            })),
        ))
    })
}

pub(super) fn hover_handlers(
    mut root: Element,
    f: &Frame,
    hover_area: UiRect,
    rects: Rects,
    diagnostic_hits: Vec<(UiRect, Range<usize>)>,
) -> Element {
    let (s, pane, state) = (f.s, f.pane, f.state);
    let (code_left, metrics) = (f.code_left, f.metrics);
    let Rects {
        card_rect,
        card_bridge,
        popup_rect,
        signature_rect,
    } = rects;
    let st_diagnostic_hover = state.clone();
    let dragging = s.dragging;
    root = root.on_event_capture(UiEventKind::PointerMove, move |_cx, payload| {
        if let UiEventPayload::PointerMove { pointer } = payload {
            let point = pointer.point;
            // On the card itself nothing changes: it must stay to be read.
            if card_rect.is_some_and(|rect| rect.contains(point))
                || card_bridge.is_some_and(|rect| rect.contains(point))
                || popup_rect.is_some_and(|rect| rect.contains(point))
                || signature_rect.is_some_and(|rect| rect.contains(point))
            {
                return;
            }
            if !dragging && hover_area.contains(point) {
                st_diagnostic_hover.send(Event::HoverMove {
                    point: (point.x, point.y),
                    code_left,
                    metrics,
                });
            } else {
                st_diagnostic_hover.send(Event::HoverLeave);
            }
            let hovered = (!dragging && hover_area.contains(point))
                .then(|| {
                    diagnostic_hits
                        .iter()
                        .rev()
                        .find(|(r, _)| r.contains(point))
                })
                .flatten()
                .map(|(_, range)| (pane, range.clone()));
            st_diagnostic_hover.send(Event::DiagnosticHover(hovered));
        }
    });
    // A drag that began on the card keeps it, wherever the pointer goes.
    let st_press = state.clone();
    root = root.on_event_capture(UiEventKind::PointerDown, move |_cx, payload| {
        if let UiEventPayload::PointerDown { pointer, .. } = payload
            && card_rect.is_some_and(|rect| rect.contains(pointer.point))
        {
            st_press.send(Event::HoverPress(true));
        }
    });
    let st_release = state.clone();
    root = root.on_event_capture(UiEventKind::PointerUp, move |_cx, _payload| {
        st_release.send(Event::HoverPress(false));
    });
    root
}
