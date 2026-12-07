//! The Problems view: severity toggles, file rows and item rows.

use super::*;

/// One severity's toggle: its name, node key, icon, count, colour, and the
/// filter flag it switches.
pub(super) type SeverityKind = (
    &'static str,
    &'static str,
    &'static str,
    usize,
    Color,
    fn(&mut Filter) -> &mut bool,
);

pub(super) const SEVERITY_PAD: f32 = 6.0;
pub(super) const SEVERITY_ICON: f32 = 16.0;

/// A severity's icon and count, which shows or hides that severity. Lit while
/// the severity is shown and dim while it is hidden; a fill appears only under
/// the pointer, so the row stays quiet.
/// A severity filter button: its icon, label, count, colour and whether it is on.
pub(super) struct ToggleLook {
    pub(super) icon: &'static str,
    pub(super) name: String,
    pub(super) count: usize,
    pub(super) color: Color,
    pub(super) on: bool,
}

pub(super) fn severity_toggle(
    key: &'static str,
    rect: UiRect,
    severity: ToggleLook,
    click: impl Fn() + Send + Sync + 'static,
) -> Element {
    let ToggleLook {
        icon,
        name,
        count,
        color,
        on,
    } = severity;
    let node_id = UiId::owned(key);
    let mut semantics = Semantics::new(SemanticRole::Button).name(name);
    semantics.state.selected = on;
    let icon_slot = UiRect::new(
        rect.left + SEVERITY_PAD,
        rect.top,
        rect.left + SEVERITY_PAD + SEVERITY_ICON,
        rect.bottom,
    );
    let mut count_style = theme::mono(color, theme::SMALL);
    count_style.align = TextAlign::Left;
    let value = count.to_string();
    let count_rect = digits_centered(
        UiRect::new(icon_slot.right + 4.0, rect.top, rect.right, rect.bottom),
        &value,
        count_style,
    );
    Element::new(move |cx| {
        let flags = cx.context.interaction_flags(&node_id);
        let style = if flags.hovered || flags.pressed {
            VisualStyle::filled(theme::c().surface).radius(3.0)
        } else {
            VisualStyle::default()
        };
        UiElement::panel(node_id.clone(), rect, style).children(cx.children)
    })
    .key(key)
    .event_policy(EventPolicy::INTERACTIVE)
    .cursor(CursorIcon::Pointer)
    .semantics(semantics)
    .on_click(click)
    .child(
        Element::new(move |cx| {
            UiElement::icon(cx.id, theme::icon_rect(icon_slot), icon)
                .icon_style(IconStyle::new(color))
        })
        .key(format!("{key}-icon")),
    )
    .child(text(count_rect, value, count_style))
}

/// Logical pixels, per 10px of font size, that digits are moved down from the
/// layout's own baseline so their painted ink is centred. How far the painted
/// digits sit from the reported baseline depends on the monospace font the
/// platform resolves: measured on Windows it is one pixel; on Linux and macOS the
/// same placement was already centred to within a pixel.
pub(super) const DIGIT_BASELINE_BIAS: f32 = if cfg!(windows) { 1.0 } else { 0.0 };

/// `rect` moved vertically so the digits of `value` sit on the rectangle's
/// middle line. A box centred around the font's whole line puts digits high or
/// low, because they have neither ascenders nor descenders; this places them by
/// their own height, so they line up with an icon beside them.
pub(super) fn digits_centered(
    rect: UiRect,
    value: &str,
    style: lgui::prelude::TextStyle,
) -> UiRect {
    use lgui::text::{self as shaping, TextLayoutRequest};
    let Some(baseline) = shaping::layout(&TextLayoutRequest::for_style(value, rect, &style))
        .and_then(|layout| layout.lines().first().map(|line| line.baseline))
    else {
        return rect;
    };
    // Digits are about as tall as capitals: 0.72 of the font size.
    let wanted = (rect.top + rect.bottom) / 2.0 + style.height * 0.72 / 2.0;
    // The baseline the layout reports lies a little below where the glyphs are
    // painted; the rendered pixels of a 10px count were measured one pixel high
    // without this (see `the_count_is_painted_on_the_togglers_middle_line`).
    rect.translate(
        0.0,
        wanted - baseline + DIGIT_BASELINE_BIAS * style.height / 10.0,
    )
}

pub(super) fn problems_toolbar(
    free: UiRect,
    bar: UiRect,
    state: &AppContext,
    panel_state: &LogPanel,
    counts: problems::Counts,
) -> Element {
    let c = theme::c();
    let tools = header::dock_tools(bar, 1);
    let mut root = toolbar_root(bar, "problems-toolbar").child(header::rule(bar, tools.rule));
    let _ = free;
    let top = bar.top + (bar.height() - 22.0) / 2.0;
    // The three severities are icons with their counts at the right end, beside the
    // tools, rather than labelled chips on the left: right to left, so the order on
    // screen is errors, warnings, information.
    let mut right = tools.slots[0].left - 6.0;
    let kinds: [SeverityKind; 3] = [
        (
            "Information",
            "problems-infos",
            "info",
            counts.infos,
            c.accent,
            |f| &mut f.infos,
        ),
        (
            "Warnings",
            "problems-warnings",
            "warning",
            counts.warnings,
            c.warning,
            |f| &mut f.warnings,
        ),
        (
            "Errors",
            "problems-errors",
            "problem-error",
            counts.errors,
            c.error_text,
            |f| &mut f.errors,
        ),
    ];
    for (name, key, icon, count, color, field) in kinds {
        let mut filter = panel_state.severities;
        let on = *field(&mut filter);
        let width = SEVERITY_PAD * 2.0
            + SEVERITY_ICON
            + 4.0
            + crate::ui::tabs::measure(&count.to_string(), theme::SMALL, 400);
        let rect = UiRect::new(right - width, top, right, top + 22.0);
        right = rect.left - 2.0;
        let click = state.clone();
        root = root.child(severity_toggle(
            key,
            rect,
            ToggleLook {
                icon,
                name: format!("{name}: {count}"),
                count,
                color: if on { color } else { c.text_faint },
                on,
            },
            move || {
                set(&click, move |p| {
                    let flag = field(&mut p.severities);
                    *flag = !*flag;
                });
            },
        ));
    }
    let slot = tools.slots[0];
    let click = state.clone();
    root.child(header::button(
        "problems-current",
        slot,
        "go-to-file",
        "Only the active file",
        panel_state.current_only,
        c.text_soft,
        move || {
            set(&click, |p| p.current_only = !p.current_only);
        },
    ))
}

/// A file's heading row: its name, the folder it is in, and its problem count.
pub(super) fn file_row(
    state: &AppContext,
    roots: &[PathBuf],
    (index, rect): (usize, UiRect),
    path: &Path,
    count: usize,
    collapsed: bool,
    hover: Option<&str>,
) -> Element {
    let c = theme::c();
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    // The folder the file is in, relative to the open folder.
    let relative = readable_path(roots, path);
    let dir = relative
        .rsplit_once('/')
        .map(|(dir, _)| dir.to_owned())
        .unwrap_or_default();
    let toggle = state.clone();
    let fold = path.to_path_buf();
    data_row(
        format!("problems-file-{index}"),
        rect,
        (state, hover),
        DataRow {
            icon: (
                if collapsed {
                    "chevron-right"
                } else {
                    "chevron-down"
                },
                c.text_soft,
            ),
            lead: &name,
            detail: (!dir.is_empty()).then_some(dir),
            note: format!("{count}"),
            tint: c.text,
            bold: true,
        },
        move || {
            let path = fold.clone();
            set(&toggle, move |p| {
                if !p.collapsed.remove(&path) {
                    p.collapsed.insert(path);
                }
            });
        },
    )
    .key(format!("problems-file-{}", path.display()))
}

/// One problem's row; clicking it moves the caret there.
pub(super) fn item_row(
    state: &AppContext,
    editor_focus: &UiFocusHandle,
    editor: UiRect,
    (index, rect): (usize, UiRect),
    path: &Path,
    problem: &problems::Problem,
    hover: Option<&str>,
) -> Element {
    let jump = state.clone();
    let focus = editor_focus.clone();
    let (path, offset, span) = (path.to_path_buf(), problem.offset, problem.span);
    let mut message = problem
        .message
        .lines()
        .next()
        .unwrap_or_default()
        .to_owned();
    if let Some(source) = &problem.source {
        message = match &problem.code {
            Some(code) => format!("{message}  {source}({code})"),
            None => format!("{message}  {source}"),
        };
    }
    let roots = state.get().explorer.model.roots().to_vec();
    let copy = ProblemText {
        message: problem.message.clone(),
        located: format!(
            "{}:{}:{}: {}",
            readable_path(&roots, &path),
            problem.line,
            problem.column,
            problem.message
        ),
    };
    let go: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        let place = match span {
            // A file that is not open: go there in the service's own terms.
            Some(span) => {
                super::super::language_ui::navigate::Place::span(open_spelling(&jump, &path), span)
            }
            None => super::super::language_ui::navigate::Place::bytes(path.clone(), offset..offset),
        };
        super::super::language_ui::navigate::go(&jump, place, editor, true);
        // The caret shows only in the focused editor.
        focus.focus();
    });
    let (click, secondary, menu_state) = (go.clone(), go, state.clone());
    data_row(
        format!("problems-item-{index}"),
        rect,
        (state, hover),
        DataRow {
            icon: (
                severity_icon(problem.severity),
                severity_color(problem.severity),
            ),
            lead: &message,
            detail: None,
            note: format!("{}:{}", problem.line, problem.column),
            tint: theme::c().text,
            bold: false,
        },
        move || click(),
    )
    // A right press does what a left press does, then opens the row's menu.
    .on_pointer_down_with_button(move |cx, pointer, button| {
        if button != PointerButton::Right {
            return;
        }
        secondary();
        let point = cx.window_point(pointer.point);
        let copy = copy.clone();
        set(&menu_state, move |p| {
            p.problem_menu = Some(copy);
            p.menu = Some(Menu::Problem((point.x, point.y)));
        });
        cx.stop_propagation();
    })
}

pub(super) fn problems_body(
    body: UiRect,
    editor: UiRect,
    state: &AppContext,
    editor_focus: &UiFocusHandle,
    panel_state: &LogPanel,
    groups: &[FileProblems],
) -> Element {
    let c = theme::c();
    let shown = problems::filtered(groups, panel_state.severities);
    let rows = rows(&shown, &panel_state.collapsed);
    let backdrop = panel(body, VisualStyle::filled(c.bg)).key("log-problems-body");
    if rows.is_empty() {
        return backdrop.child(empty_note(
            body,
            if groups.is_empty() {
                "No problems in the open files"
            } else {
                "Nothing matches the filter"
            },
        ));
    }
    let (scroll, max_scroll) = scroll_extent(
        rows.len(),
        body.height(),
        panel_state.problems_scroll,
        false,
    );
    let first = ((scroll - PAD_Y) / ROW_H).floor().max(0.0) as usize;
    let last = (first + (body.height() / ROW_H).ceil() as usize + 2).min(rows.len());
    let mut content = clip(body, 0.0, -scroll);
    let roots = state.get().explorer.model.roots().to_vec();
    let hover = panel_state.row_hover.as_deref();
    for (index, row) in rows.iter().enumerate().take(last).skip(first) {
        let top = body.top + PAD_Y + index as f32 * ROW_H;
        let rect = UiRect::new(body.left, top, body.right, top + ROW_H);
        content = content.child(match row {
            Row::File {
                path,
                count,
                collapsed,
            } => file_row(
                state,
                &roots,
                (index, rect),
                path,
                *count,
                *collapsed,
                hover,
            ),
            Row::Item { path, problem } => item_row(
                state,
                editor_focus,
                editor,
                (index, rect),
                path,
                problem,
                hover,
            ),
        });
    }
    let wheel_state = state.clone();
    let viewport = clear_row_hover_on_move(backdrop.child(content), state).on_event(
        UiEventKind::Wheel,
        move |cx, payload| {
            if let UiEventPayload::Wheel { delta } = payload {
                let step = match delta.unit {
                    WheelUnit::Lines => delta.y * ROW_H * 3.0,
                    WheelUnit::Pixels => delta.y,
                };
                set(&wheel_state, move |p| {
                    p.problems_scroll = (scroll - step).clamp(0.0, max_scroll);
                });
                cx.stop_propagation();
            }
        },
    );
    viewport.child(scrollbar(
        body,
        state,
        Pane::Problems,
        scroll,
        max_scroll,
        panel_state,
    ))
}

/// One clickable row: leading text (tinted by `tint`), an optional dimmer
/// detail after it, and a right-aligned note.
/// What a list row shows: its icon, text, dimmed detail, right-hand note and weight.
pub(super) struct DataRow<'a> {
    pub(super) icon: (&'static str, Color),
    pub(super) lead: &'a str,
    pub(super) detail: Option<String>,
    pub(super) note: String,
    pub(super) tint: Color,
    pub(super) bold: bool,
}

pub(super) fn data_row(
    key: String,
    rect: UiRect,
    (state, hover): (&AppContext, Option<&str>),
    row: DataRow<'_>,
    click: impl Fn() + Send + Sync + 'static,
) -> Element {
    let DataRow {
        icon,
        lead,
        detail,
        note,
        tint,
        bold,
    } = row;
    let c = theme::c();
    let icon_key = format!("{key}-icon");
    let node_id = UiId::owned(key.clone());
    let hovered = hover == Some(key.as_str());
    let hover_key = key.clone();
    let mut row = Element::new(move |cx| {
        UiElement::panel(
            node_id.clone(),
            rect,
            if hovered {
                VisualStyle::filled(c.active_line)
            } else {
                VisualStyle::default()
            },
        )
        .children(cx.children)
    })
    .key(key)
    .event_policy(EventPolicy::INTERACTIVE)
    .cursor(CursorIcon::Pointer)
    .semantics(Semantics::new(SemanticRole::Button).name(lead.to_owned()))
    .on_click(click);
    let note_w = crate::ui::tabs::measure(&note, theme::SMALL, 400) + 12.0;
    let lead_w = crate::ui::tabs::measure(lead, theme::UI_SIZE, if bold { 600 } else { 400 });
    let text_left = rect.left + 12.0 + 22.0;
    let text_right = (rect.right - note_w - 10.0).max(text_left);
    let style = if bold {
        theme::sans_semibold(tint, theme::UI_SIZE)
    } else {
        theme::sans(tint, theme::UI_SIZE)
    };
    let (glyph, glyph_color) = icon;
    let (icon_rect, glyph) = (
        theme::icon_rect(UiRect::new(
            rect.left + 10.0,
            rect.top,
            rect.left + 28.0,
            rect.bottom,
        )),
        glyph,
    );
    row = row
        .child(
            Element::new(move |cx| {
                UiElement::icon(cx.id, icon_rect, glyph).icon_style(IconStyle::new(glyph_color))
            })
            .key(icon_key),
        )
        .child(text(
            UiRect::new(text_left, rect.top, text_right, rect.bottom),
            lead.to_owned(),
            style,
        ));
    if let Some(detail) = detail {
        let left = text_left + lead_w + 8.0;
        if left < text_right {
            row = row.child(text(
                UiRect::new(left, rect.top, text_right, rect.bottom),
                detail,
                theme::sans(c.text_faint, theme::SMALL + 1.0),
            ));
        }
    }
    let mut note_style = theme::mono(c.text_muted, theme::SMALL);
    note_style.align = TextAlign::Right;
    let row = row.child(text(
        // Over the scrollbar's lane: it overlays the row and takes no room.
        UiRect::new(
            rect.right - note_w - 8.0,
            rect.top,
            rect.right - 8.0,
            rect.bottom,
        ),
        note,
        note_style,
    ));
    track_row(row, state, hover_key)
}

// ---- Menus -------------------------------------------------------------------
