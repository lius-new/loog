//! The session tab strip: tabs, drag slots, scrolling and tooltips.
use super::*;
use crate::ui::components::display;
use crate::ui::components::item;

pub(super) struct TabStrip {
    pub(super) contents: Element,
    pub(super) extras: Element,
}

#[derive(PartialEq)]
pub(super) struct TabStripFrame {
    pub(super) rect: UiRect,
    pub(super) header: UiRect,
    pub(super) region: Option<u64>,
    pub(super) tabs: Vec<TerminalTab>,
    pub(super) active_id: u64,
    pub(super) scroll: f32,
    pub(super) renaming: Option<u64>,
    pub(super) menu: Option<TerminalTabMenuKind>,
    pub(super) theme: theme::ThemeId,
}

pub(crate) fn render_terminal_tabs(
    rect: UiRect,
    header: UiRect,
    region: Option<u64>,
    tabs: &[TerminalTab],
    active_id: u64,
    host: StripHost,
) -> Element {
    let StripHost {
        terminal_tabs,
        state,
        map,
        terminal_focus,
        editor_focus,
        application,
    } = host;
    let ui = state.get().ui;
    let frame = TabStripFrame {
        rect,
        header,
        region,
        tabs: tabs.to_vec(),
        active_id,
        scroll: tabs.first().map_or(0.0, |tab| ui.tab_scroll(tab.id)),
        renaming: ui.terminal_rename.as_ref().map(|editor| editor.target),
        menu: ui.terminal_tab_context_menu.as_ref().map(|menu| menu.kind),
        theme: theme::current(),
    };
    component(frame, move |cx, frame| {
        let rect = frame.rect;
        // Slot changes invalidate only this strip. Pointer-only motion is
        // applied by the retained floating layer.
        let floating = cx.use_observable(map.observable(), move |signal| {
            signal.floating.filter(|floating| floating.strip == rect)
        });
        let _scope = header::Scope::enter(frame.region);
        let strip = render_tab_strip(
            frame,
            floating,
            StripHost {
                terminal_tabs,
                state,
                map,
                terminal_focus,
                editor_focus,
                application,
            },
        );
        group(UiRect::default())
            .child(strip.contents)
            .child(tab_header_rule(frame.header))
            .child(strip.extras)
    })
    .key("terminal-tab-strip")
}

/// What every tab of the strip shares.
pub(super) struct TabCtx {
    pub(super) rect: UiRect,
    pub(super) viewport: UiRect,
    pub(super) close_width: f32,
    pub(super) strip_drag: StripDrag,
    pub(super) widths: Vec<f32>,
    pub(super) floating: Option<(FloatingTab, usize, usize, f32)>,
    pub(super) preview_links: Option<Vec<bool>>,
    pub(super) pointer_x: Option<Signal<f32>>,
    pub(super) active_id: u64,
    pub(super) renaming: Option<u64>,
    pub(super) terminal_tabs: Sessions,
    pub(super) state: Binding,
    pub(super) map: MapBinding,
    pub(super) terminal_focus: UiFocusHandle,
    pub(super) editor_focus: UiFocusHandle,
    pub(super) application: FrameRequest,
}

pub(super) type TabTip = (UiId, UiId, UiId, Element);

/// One tab of the strip at `left`: its block, face, select and close handles,
/// or the rename field. A tab being dragged leaves its preview in `preview`.
/// The tab's block: lifted tabs leave only their slot, the others get a fill by
/// state, a pointer cursor and the right-click menu.
pub(super) fn tab_shell(
    tab_id: u64,
    tab_rect: UiRect,
    block_rect: UiRect,
    (lifted, active, editing): (bool, bool, bool),
    state: &Binding,
) -> Element {
    let menu_state = state.clone();
    let close_node_id = UiId::owned(format!("terminal-tab-close-{tab_id}"));
    let select_node_id = UiId::owned(format!("terminal-tab-select-{tab_id}"));
    Element::new(move |cx| {
        let id = UiId::owned(format!("terminal-tab-{tab_id}"));
        let panel = UiElement::panel(id.clone(), tab_rect, VisualStyle::default());
        if lifted {
            return panel
                .paint_bounds(UiRect::new(
                    tab_rect.left,
                    tab_rect.top,
                    tab_rect.left,
                    tab_rect.top,
                ))
                .children(cx.children);
        }
        let hovered = cx.context.interaction_flags(&id).hovered
            || cx.context.interaction_flags(&select_node_id).hovered
            || cx.context.interaction_flags(&close_node_id).hovered;
        // Every tab is a rounded block: the selected one in the strong fill, a
        // hovered one in the hover fill and the rest faintly, so a split
        // group's line always joins two visible blocks.
        let (fill, alpha) = if active || editing {
            (theme::c().active_tab, 255)
        } else if hovered {
            (theme::c().active_line, 255)
        } else {
            (theme::c().active_line, TAB_BLOCK_REST_ALPHA)
        };
        panel
            .child(tab_block_node(
                UiId::owned(format!("terminal-tab-background-{tab_id}")),
                block_rect,
                cx.context.scale(),
                fill,
                alpha,
            ))
            .children(cx.children)
    })
    .key(format!("terminal-tab-{tab_id}"))
    // Padding and the gap before the close button belong to the tab, so
    // they share its hand instead of showing an arrow.
    .cursor(CursorIcon::Pointer)
    .event_policy(EventPolicy {
        hover: true,
        press: false,
        focus: false,
    })
    .on_event_capture(lgui::core::UiEventKind::PointerDown, move |cx, payload| {
        if let lgui::core::UiEventPayload::PointerDown {
            pointer,
            button: PointerButton::Right,
        } = payload
        {
            menu_state.run(Command::OpenMenu {
                target: tab_id,
                position: (pointer.point.x, pointer.point.y),
                kind: crate::ui::terminal::state::TerminalTabMenuKind::Actions,
            });
            cx.stop_propagation();
        }
    })
}

/// The part of the tab that selects it and starts a drag.
pub(super) fn select_handle(
    ctx: &TabCtx,
    tab_id: u64,
    select_rect: UiRect,
    lifted: bool,
) -> Element {
    let select_tabs = ctx.terminal_tabs.clone();
    let select_focus = ctx.terminal_focus.clone();
    let press_state = ctx.state.clone();
    let select_map = ctx.map.clone();
    let select_strip = ctx.strip_drag.clone();
    component(
        (select_rect, lifted, select_strip),
        move |cx, (select_rect, lifted, select_strip)| {
            let (select_rect, lifted, select_strip) = (*select_rect, *lifted, select_strip.clone());
            let cursor = cx.use_observable(
                select_map.observable(),
                |s: &crate::ui::terminal::layout_binding::MapSignal| s.cursor,
            );
            let capture_map = select_map.clone();
            Element::new(move |cx| {
                let id = UiId::owned(format!("terminal-tab-select-{tab_id}"));
                if capture_map
                    .with(|d| d.is_some_and(|d| d.session == tab_id && d.release.is_none()))
                    && !cx.context.interaction_flags(&id).pressed
                {
                    capture_map.cancel();
                }
                let node =
                    UiElement::panel(id, select_rect, VisualStyle::default()).children(cx.children);
                if lifted {
                    node.paint_bounds(UiRect::new(
                        select_rect.left,
                        select_rect.top,
                        select_rect.left,
                        select_rect.top,
                    ))
                } else {
                    node
                }
            })
            .key(format!("terminal-tab-select-{tab_id}"))
            .event_policy(EventPolicy {
                hover: true,
                press: true,
                focus: false,
            })
            .cursor(cursor)
            .on_pointer_down_with_button(move |cx, pointer, button| {
                if button == PointerButton::Left {
                    if !commands::select(&press_state, &select_tabs, tab_id) {
                        return;
                    }
                    select_focus.focus();
                    select_map.run(MapCommand::Begin {
                        session: tab_id,
                        point: pointer.point,
                        strip: Some(select_strip.clone()),
                    });
                    cx.stop_propagation();
                }
            })
        },
    )
    .key(format!("terminal-tab-select-component-{tab_id}"))
}

/// The close button of a tab.
pub(super) fn close_handle(
    ctx: &TabCtx,
    tab_id: u64,
    close_id: UiId,
    close_rect: UiRect,
) -> Element {
    let close_tabs = ctx.terminal_tabs.clone();
    let close_state = ctx.state.clone();
    let close_terminal_focus = ctx.terminal_focus.clone();
    let close_editor_focus = ctx.editor_focus.clone();
    let close_application = ctx.application.clone();
    Element::new(move |cx| {
        UiElement::panel(close_id, close_rect, VisualStyle::default()).children(cx.children)
    })
    .key(format!("terminal-tab-close-{tab_id}"))
    .event_policy(EventPolicy::INTERACTIVE)
    .cursor(CursorIcon::Pointer)
    .on_click(move || {
        if !commands::close(
            &close_state,
            &close_tabs,
            tab_id,
            crate::features::terminal::actions::MenuAction::Close,
            &close_application,
        ) {
            return;
        }
        let closing_last_tab = close_tabs.get().is_empty();
        if closing_last_tab {
            close_editor_focus.focus();
        } else {
            close_terminal_focus.focus();
        }
    })
    .child(tab_close_text(close_rect))
}

/// The tab's slide animation wrapper, and the line that links it to the next
/// tab of its group.
pub(super) fn tab_slide(
    ctx: &TabCtx,
    tabs: &[TerminalTab],
    index: usize,
    tab: &TerminalTab,
    tab_rect: UiRect,
    block_rect: UiRect,
) -> (Element, Option<Element>) {
    let (floating, preview_links, tab_id) = (ctx.floating, &ctx.preview_links, tab.id);
    let offset = floating.map(|(_, from, to, distance)| {
        if from < index && index <= to {
            -distance
        } else if to <= index && index < from {
            distance
        } else {
            0.0
        }
    });
    let linked = preview_links.as_ref().map_or_else(
        || {
            tabs.get(index + 1)
                .is_some_and(|next| next.group_id == tab.group_id)
        },
        |links| links[index],
    );
    let link = linked.then(|| tab_link(tab_id, block_rect));
    let mut bounds = tab_rect;
    if link.is_some() {
        bounds.right += TAB_STRIP_GAP;
    }
    let motion =
        tab_motion::slide(bounds, 0.0, offset).key(format!("terminal-tab-motion-{tab_id}"));
    (motion, link)
}

/// Renaming replaces selecting and closing: the field fills the tab.
pub(super) fn rename_field(
    tab_element: Element,
    state: &Binding,
    terminal_focus: &UiFocusHandle,
    tab_rect: UiRect,
    block_rect: UiRect,
) -> Element {
    tab_element
        .child(theme::bordered(
            block_rect,
            theme::c().active_tab,
            theme::c().accent,
            TAB_BLOCK_RADIUS,
            1.0,
        ))
        .child(crate::ui::terminal::rename::input(
            UiRect::new(
                tab_rect.left + 6.0,
                tab_rect.top + 4.0,
                tab_rect.right - 6.0,
                tab_rect.bottom - 4.0,
            ),
            state.clone(),
            terminal_focus.clone(),
        ))
}

pub(super) fn build_tab(
    ctx: &TabCtx,
    tabs: &[TerminalTab],
    index: usize,
    tab: &TerminalTab,
    left: f32,
    tips: &mut Vec<TabTip>,
    preview: &mut Option<Element>,
) -> Element {
    let TabCtx {
        rect,
        viewport,
        close_width,
        floating,
        pointer_x,
        active_id,
        renaming,
        ..
    } = ctx;
    let (rect, viewport, close_width, active_id, renaming) =
        (*rect, *viewport, *close_width, *active_id, *renaming);
    let floating = *floating;
    let state = ctx.state.clone();
    let terminal_focus = ctx.terminal_focus.clone();
    let widths = &ctx.widths;
    let active = tab.id == active_id;
    let tab_width = widths[index];
    let tab_rect = UiRect::new(left, rect.top, left + tab_width, rect.bottom);
    let lifted = floating.is_some_and(|(_, from, _, _)| from == index);
    let block_rect = tab_block(tab_rect);
    let close_left = tab_rect.right - TAB_PAD - close_width;
    let close_rect = UiRect::new(
        close_left,
        tab_rect.top,
        tab_rect.right - TAB_PAD,
        tab_rect.bottom,
    );
    if tab_rect.right > viewport.left && tab_rect.left < viewport.right {
        let tip_id = UiId::owned(format!("terminal-tab-tip-{}", tab.id));
        tips.push((
            UiId::owned(format!("terminal-tab-select-{}", tab.id)),
            UiId::owned(format!("terminal-tab-close-{}", tab.id)),
            tip_id.clone(),
            tab_tooltip(tip_id, rect, tab_rect, tab),
        ));
    }
    let editing = renaming == Some(tab.id);
    let tab_id = tab.id;
    let close_id = UiId::owned(format!("terminal-tab-close-{tab_id}"));
    let mut tab_element = tab_shell(
        tab_id,
        tab_rect,
        block_rect,
        (lifted, active, editing),
        &state,
    )
    .semantics(item::semantics(item::Kind::Tab, tab.label(), active));
    let (motion, link) = tab_slide(ctx, tabs, index, tab, tab_rect, block_rect);
    if renaming == Some(tab_id) {
        return motion
            .child(rename_field(
                tab_element,
                &state,
                &terminal_focus,
                tab_rect,
                block_rect,
            ))
            .content(link);
    }
    if !lifted {
        tab_element = tab_element.child(tab_face(tab, tab_rect, close_left, active));
    }
    let select_rect = UiRect::new(
        tab_rect.left,
        tab_rect.top,
        (close_left - TAB_CONTENT_GAP).max(tab_rect.left),
        tab_rect.bottom,
    );
    // The pressed handle owns the cursor while dragging. As its own
    // component it follows the map's cursor without re-rendering the strip.
    tab_element = tab_element.child(select_handle(ctx, tab_id, select_rect, lifted));

    if lifted && let Some(((drag, _, _, _), pointer_x)) = floating.zip(pointer_x.as_ref()) {
        let local = UiRect::new(0.0, tab_rect.top, tab_width, tab_rect.bottom);
        *preview = Some(render_floating_tab(
            tab,
            local,
            close_width,
            drag.grab_x,
            pointer_x.clone(),
        ));
        return motion.child(tab_element);
    }

    tab_element = tab_element.child(close_handle(ctx, tab_id, close_id, close_rect));

    motion.child(tab_element).content(link)
}

/// The slots of the tabs along the strip, for drag-to-reorder.
pub(super) fn drag_slots(
    rect: UiRect,
    viewport: UiRect,
    tabs: &[TerminalTab],
    widths: &[f32],
    scroll: f32,
) -> StripDrag {
    let mut left = rect.left + TAB_STRIP_PAD - scroll;
    let slots = tabs
        .iter()
        .zip(widths)
        .map(|(tab, width)| {
            let slot = (tab.id, left, left + width);
            left += width + TAB_STRIP_GAP;
            slot
        })
        .collect();
    StripDrag {
        rect,
        viewport,
        tabs: slots,
    }
}

/// Which tabs would be linked to their right neighbour after moving `from` to `to`.
pub(super) fn link_flags(tabs: &[TerminalTab], from: usize, to: usize) -> Vec<bool> {
    let mut order = (0..tabs.len()).collect::<Vec<_>>();
    order.remove(from);
    order.insert(to, from);
    let mut links = vec![false; tabs.len()];
    for pair in order.windows(2) {
        let (left, right) = (pair[0], pair[1]);
        links[left] = left != from && right != from && tabs[left].group_id == tabs[right].group_id;
    }
    links
}

/// Wheel scrolling of the strip, and bringing the active tab into view.
pub(super) fn strip_scrolling(
    mut strip: Element,
    state: &Binding,
    metrics: &strip::Layout,
    (strip_key, active_id): (u64, u64),
    tabs: &[TerminalTab],
    rect: UiRect,
) -> Element {
    if metrics.scrolls() {
        let wheel_state = state.clone();
        let max = metrics.max_scroll;
        strip = strip.on_wheel(move |cx, delta| {
            let primary = if delta.x.abs() > delta.y.abs() {
                delta.x
            } else {
                delta.y
            };
            let step = match delta.unit {
                WheelUnit::Lines => primary * 48.0,
                WheelUnit::Pixels => primary,
            };
            // Wheel down or right moves toward the later tabs.
            wheel_state
                .ui
                .update(|ui| ui.scroll_tabs(strip_key, -step, max));
            cx.stop_propagation();
        });
    }
    // Selecting a tab that is out of view, or a changed room or count, brings the
    // active tab into view once; scrolling by hand afterwards is left alone.
    let active_index = tabs.iter().position(|t| t.id == active_id).unwrap_or(0);
    let reveal_state = state.clone();
    let reveal_layout = metrics.clone();
    strip = strip.child(
        component(rect, move |cx, _| {
            let state = reveal_state.clone();
            let layout = reveal_layout.clone();
            cx.use_effect(
                (
                    strip_key,
                    active_id,
                    active_index,
                    (layout.widths.iter().sum::<f32>() * 10.0) as i32,
                    (layout.viewport_w * 10.0) as i32,
                ),
                move || {
                    state.ui.update(|ui| {
                        let current = ui.tab_scroll(strip_key);
                        let next = strip::reveal(
                            current,
                            &layout,
                            active_index,
                            TAB_STRIP_PAD,
                            TAB_STRIP_GAP,
                        );
                        ui.set_tab_scroll(strip_key, next);
                    });
                },
            );
            group(UiRect::new(rect.left, rect.top, rect.left, rect.top))
        })
        .key(format!("terminal-tab-reveal-{strip_key}")),
    );
    strip
}

/// Outside the clip: the full-list button, the hover tooltips and the drag preview.
/// The state and layout bindings the strip's extras act through.
pub(super) struct Bindings<'a> {
    pub state: &'a Binding,
    pub map: &'a MapBinding,
}

pub(super) fn strip_extras(
    frame: &TabStripFrame,
    metrics: &strip::Layout,
    viewport: UiRect,
    tips: Vec<TabTip>,
    preview: Option<Element>,
    bindings: Bindings<'_>,
    active_id: u64,
) -> Element {
    let Bindings { state, map } = bindings;
    let (rect, renaming) = (frame.rect, frame.renaming);
    let map = map.clone();
    let mut extras = group(UiRect::new(rect.left, rect.top, rect.left, rect.top));
    if metrics.scrolls() {
        let button = UiRect::new(
            viewport.right + 2.0,
            rect.top + 3.0,
            rect.right - 2.0,
            rect.bottom - 3.0,
        );
        let list_state = state.clone();
        let list_open = frame.menu == Some(TerminalTabMenuKind::Sessions);
        extras = extras.child(header::button(
            "terminal-sessions",
            button,
            "terminal-list",
            "All terminals",
            list_open,
            theme::c().text_soft,
            move || {
                list_state.run(Command::OpenMenu {
                    target: active_id,
                    // The list aligns its right edge with the button.
                    position: (button.right, button.bottom + 2.0),
                    kind: TerminalTabMenuKind::Sessions,
                });
            },
        ));
    }
    let tips_allowed = renaming.is_none() && frame.menu.is_none();
    let hover_ids = tips
        .iter()
        .map(|(select, close, tip, _)| (select.clone(), close.clone(), tip.clone()))
        .collect::<Vec<_>>();
    let mut tooltips = Element::new(move |mut cx| {
        let hovered = if tips_allowed && !map.is_dragging() {
            hover_ids
                .iter()
                .find(|(select, close, _)| tab_tooltip::is_hovered(&cx, select, close))
                .map(|(_, _, tip)| tip.clone())
        } else {
            None
        };
        let visible = tab_tooltip::ready(&cx, hovered);
        let children = if let Some(visible) = visible {
            cx.compile_deferred_children()
                .into_iter()
                .filter(|child| child.node().id == visible)
                .collect()
        } else {
            Vec::new()
        };
        UiElement::group(cx.id, rect).children(children)
    })
    .defer_children_compile()
    .key("terminal-tab-tips");
    for (_, _, _, tip) in tips {
        tooltips = tooltips.child(tip);
    }
    extras = extras.child(tooltips);
    if let Some(preview) = preview {
        extras = extras.child(preview);
    }
    extras
}

/// The close glyph's width and each tab's natural width.
pub(super) fn natural_tab_widths(tabs: &[TerminalTab]) -> (f32, Vec<f32>) {
    let close_width = measure("✕", theme::SMALL, 400);
    // A tab is as wide as its name asks, between the minimum and the maximum
    // width. The name leaves out the running program, so selecting, hovering or
    // a program starting or exiting never moves a tab or its close button.
    let fixed_width =
        TAB_PAD + GLYPH + GLYPH_GAP + TAB_CONTENT_GAP + close_width + TAB_PAD + TEXT_MARGIN;
    let naturals = tabs
        .iter()
        .map(|tab| fixed_width + measure(&stable_name(tab), theme::UI_SIZE, 400))
        .collect::<Vec<_>>();
    (close_width, naturals)
}

/// What the tab strip acts through: the sessions, the state and layout bindings, both focus handles and the window.
pub(crate) struct StripHost {
    pub terminal_tabs: Sessions,
    pub state: Binding,
    pub map: MapBinding,
    pub terminal_focus: UiFocusHandle,
    pub editor_focus: UiFocusHandle,
    pub application: FrameRequest,
}

pub(super) fn render_tab_strip(
    frame: &TabStripFrame,
    floating: Option<FloatingTab>,
    host: StripHost,
) -> TabStrip {
    let StripHost {
        terminal_tabs,
        state,
        map,
        terminal_focus,
        editor_focus,
        application,
    } = host;
    let (rect, tabs, active_id, renaming) =
        (frame.rect, &frame.tabs, frame.active_id, frame.renaming);
    let mut strip = panel(rect, VisualStyle::filled(theme::c().sidebar));
    if tabs.is_empty() || rect.width() <= 0.0 {
        return TabStrip {
            contents: strip,
            extras: group(UiRect::new(rect.left, rect.top, rect.left, rect.top)),
        };
    }

    let (close_width, naturals) = natural_tab_widths(tabs);
    let metrics = strip::layout(rect.width(), &naturals, TAB_STRIP_PAD, TAB_STRIP_GAP);
    let strip_key = tabs[0].id;
    let scroll = frame.scroll.clamp(0.0, metrics.max_scroll);
    let widths = metrics.widths.clone();
    let viewport = UiRect::new(
        rect.left,
        rect.top,
        rect.left + metrics.viewport_w,
        rect.bottom,
    );
    let mut tips: Vec<(UiId, UiId, UiId, Element)> = Vec::new();
    let strip_drag = drag_slots(rect, viewport, tabs, &widths, scroll);
    let pointer_x = map.pointer_x();
    let floating = floating.filter(|_| pointer_x.is_some()).and_then(|drag| {
        let from = tabs.iter().position(|tab| tab.id == drag.session)?;
        let to = drag.index.min(tabs.len() - 1);
        let distance = widths[from] + TAB_STRIP_GAP;
        Some((drag, from, to, distance))
    });
    let preview_links = floating.map(|(_, from, to, _)| link_flags(tabs, from, to));
    let ctx = TabCtx {
        rect,
        viewport,
        close_width,
        strip_drag,
        widths: widths.clone(),
        floating,
        preview_links,
        pointer_x,
        active_id,
        renaming,
        terminal_tabs: terminal_tabs.clone(),
        state: state.clone(),
        map: map.clone(),
        terminal_focus: terminal_focus.clone(),
        editor_focus: editor_focus.clone(),
        application: application.clone(),
    };
    let mut preview = None;
    let mut left = rect.left + TAB_STRIP_PAD - scroll;
    for (index, tab) in tabs.iter().enumerate() {
        strip = strip.child(build_tab(
            &ctx,
            tabs,
            index,
            tab,
            left,
            &mut tips,
            &mut preview,
        ));
        left += widths[index] + TAB_STRIP_GAP;
    }

    strip = strip_scrolling(
        strip,
        &state,
        &metrics,
        (strip_key, active_id),
        &tabs[..],
        rect,
    );

    let extras = strip_extras(
        frame,
        &metrics,
        viewport,
        tips,
        preview,
        Bindings {
            state: &state,
            map: &map,
        },
        active_id,
    );

    TabStrip {
        contents: clip(viewport, 0.0, 0.0).child(strip),
        extras,
    }
}

pub(super) fn tab_block(rect: UiRect) -> UiRect {
    let inset = ((rect.height() - TAB_BLOCK_H) / 2.0).max(0.0);
    UiRect::new(rect.left, rect.top + inset, rect.right, rect.bottom - inset)
}

pub(super) fn tab_block_node(
    id: UiId,
    block: UiRect,
    scale: UiScale,
    fill: Color,
    alpha: u8,
) -> UiElement {
    UiElement::panel(
        id,
        scale.logical_rect(scale.physical_rect(block)),
        VisualStyle::filled(fill)
            .alpha(alpha)
            .radius(TAB_BLOCK_RADIUS),
    )
    .hit_rect(UiRect::new(block.left, block.top, block.left, block.top))
}

pub(super) fn tab_face(tab: &TerminalTab, rect: UiRect, close_left: f32, active: bool) -> Element {
    let glyph_top = rect.top + (rect.height() - GLYPH) / 2.0;
    let glyph_left = rect.left + TAB_PAD;
    let name_left = glyph_left + GLYPH + GLYPH_GAP;
    let name_width = (close_left - TAB_CONTENT_GAP - name_left).max(0.0);
    let display_name = ellipsize(
        &tab.title,
        (name_width - TEXT_MARGIN).max(0.0),
        theme::UI_SIZE,
        400,
    );
    group(rect)
        .child(session_glyph(
            tab.id,
            UiRect::new(glyph_left, glyph_top, glyph_left + GLYPH, glyph_top + GLYPH),
            tab.activity == crate::features::terminal::activity::CommandActivity::Running,
        ))
        .child(text(
            UiRect::new(name_left, rect.top, name_left + name_width, rect.bottom),
            display_name,
            theme::mono(
                if active {
                    theme::c().text_bright
                } else {
                    theme::c().text_muted
                },
                theme::UI_SIZE,
            ),
        ))
}

pub(super) fn tab_close_text(close: UiRect) -> Element {
    text(
        UiRect::new(
            close.left,
            close.top,
            close.right + TEXT_MARGIN,
            close.bottom,
        ),
        "✕",
        theme::mono(theme::c().text_dim, theme::SMALL),
    )
    .into()
}

pub(super) fn render_floating_tab(
    tab: &TerminalTab,
    rect: UiRect,
    close_width: f32,
    grab_x: f32,
    pointer_x: Signal<f32>,
) -> Element {
    let close = UiRect::new(
        rect.right - TAB_PAD - close_width,
        rect.top,
        rect.right - TAB_PAD,
        rect.bottom,
    );
    tab_motion::floating("terminal-dragged-tab", rect, grab_x, pointer_x)
        .child(Element::new(move |cx| {
            tab_block_node(
                cx.id,
                tab_block(rect),
                cx.context.scale(),
                theme::c().active_tab,
                255,
            )
        }))
        .child(tab_face(tab, rect, close.left, true))
        .child(tab_close_text(close))
}

pub(super) fn tab_link(id: u64, block: UiRect) -> Element {
    Element::new(move |cx| {
        let scale = cx.context.scale();
        let middle = scale.physical_value((block.top + block.bottom) / 2.0);
        let line = scale.logical_rect(PhysicalRect::new(
            scale.physical_value(block.right),
            middle,
            scale.physical_value(block.right + TAB_STRIP_GAP),
            middle + scale.physical_length(1.0),
        ));
        UiElement::panel(
            UiId::owned(format!("terminal-tab-link-{id}")),
            line,
            VisualStyle::filled(theme::c().text_faint),
        )
        .hit_rect(UiRect::new(line.left, line.top, line.left, line.top))
    })
    .key(format!("terminal-tab-link-{id}"))
}

/// The name that decides a tab's width: the user's name or the shell's label,
/// and the purpose. The running program is left out because it comes and goes.
pub(super) fn stable_name(tab: &TerminalTab) -> String {
    let name = tab.title_override.as_deref().unwrap_or(&tab.short_label);
    match tab.purpose.as_deref() {
        Some(purpose) => format!("{name} · {purpose}"),
        None => name.to_owned(),
    }
}

/// The card shown under a hovered tab with its full name and where it runs.
pub(super) fn tab_tooltip(id: UiId, strip: UiRect, tab_rect: UiRect, tab: &TerminalTab) -> Element {
    let title = tab.label();
    let directory = tab.resource_directory.clone().or_else(|| {
        tab.working_directory()
            .map(|path| path.display().to_string())
    });
    let detail = match directory {
        Some(dir) => format!("{} · {}", tab.short_label, dir),
        None => tab.short_label.clone(),
    };
    let width = (measure(&title, theme::SMALL, 400).max(measure(&detail, theme::SMALL, 400))
        + 20.0)
        .clamp(120.0, 520.0);
    let left = tab_rect.left.max(strip.left);
    let card = UiRect::new(
        left,
        strip.bottom + 4.0,
        left + width,
        strip.bottom + 4.0 + 44.0,
    );
    let line = |top: f32, content: String, color| {
        text(
            UiRect::new(card.left + 9.0, top, card.right - 9.0, top + 18.0),
            ellipsize(&content, width - 18.0, theme::SMALL, 400),
            theme::mono(color, theme::SMALL),
        )
    };
    let body = display::tooltip(card)
        .child(line(card.top + 5.0, title, theme::c().text))
        .child(line(card.top + 23.0, detail, theme::c().text_muted));
    Element::new(move |cx| UiElement::group(id.clone(), card).children(cx.children))
        .key("terminal-tab-tip")
        .child(body)
}

/// A spinner while a program runs in the session, a quiet dot otherwise.
pub(super) fn session_glyph(id: u64, rect: UiRect, running: bool) -> Element {
    if running {
        return crate::ui::components::loading_indicator::render(
            rect,
            theme::c().diff.add_mark,
            format!("terminal-spin-{id}"),
        );
    }
    let (x, y) = (
        (rect.left + rect.right) / 2.0,
        (rect.top + rect.bottom) / 2.0,
    );
    panel(
        UiRect::new(x - 3.0, y - 3.0, x + 3.0, y + 3.0),
        VisualStyle::filled(theme::c().text_dim).radius(3.0),
    )
}

// Paint the header's bottom edge outside the fractional tab clip without
// intercepting selecting or dragging a tab.
pub(crate) fn tab_header_rule(header: UiRect) -> Element {
    Element::new(move |cx| {
        let no_hit = UiRect::new(header.left, header.bottom, header.left, header.bottom);
        cx.compile(crate::ui::components::divider::bottom(header))
            .hit_rect(no_hit)
    })
}
