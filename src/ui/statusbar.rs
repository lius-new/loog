//! Status bar: cursor position, indent mode, encoding, and language badge,
//! grouped at the right edge. Panel toggles live in the title bar.
//!
//! Items are laid out from measured text widths so every gap is uniform, and
//! each text rect carries a small right margin so glyphs are never clipped by
//! the rect bounds.
//!
//! With no active file there is no cursor position or language to report, so
//! only the universal editor settings (indent mode, encoding) remain.

use crate::features::localization::{tr, tr_with};
use lgui::core::{
    Axis, CursorIcon, Dimension, DockSide, EdgeInsets, EventPolicy, FlexItem, FlexLayout, Justify,
    LayoutSpec, Overflow, Point, Position, SemanticRole, Semantics, SizeConstraints,
};
use lgui::prelude::{Element, TextStyle, UiRect, VisualStyle, panel, text};

use crate::features::language_services_menu::State as ServiceState;
use crate::ui::chrome::{StatusBinding, StatusCommand, StatusFrame};
use crate::ui::theme;

/// Padding between the bar's right edge and the last item.
const EDGE_PAD: f32 = 12.0;
/// The right padding, which also holds the notification bell (drawn over it by the shell)
/// while there is something in the history to open.
fn right_pad(bell: bool) -> f32 {
    if bell {
        EDGE_PAD + crate::ui::notifications::BELL_W
    } else {
        EDGE_PAD
    }
}
/// Uniform gap between adjacent items.
const GAP: f32 = 10.0;
/// Extra right margin inside each text rect so the last glyph is not clipped.
const TEXT_MARGIN: f32 = 6.0;
/// The room of the language services icon, and the gap after it.
const SERVICE_ICON: f32 = 12.0;
const SERVICE_ICON_ROOM: f32 = SERVICE_ICON + 6.0;

/// The problem counts' icon, and the gap between it and its number.
const PROBLEM_ICON: f32 = 14.0;
const PROBLEM_ICON_GAP: f32 = 4.0;

/// Natural width of `s` in the monospace status bar font at `weight`,
/// measured with the renderer's text system so it matches the rendered
/// pixels. Measuring with the default sans font underestimated monospace
/// labels, and a too-narrow rect wraps text such as `feat/keymap` at the `/`.
fn measure(s: &str, weight: i32) -> f32 {
    super::tabs::measure(s, theme::SMALL, weight)
}

/// The native file-status items in order.
struct Items {
    items: Vec<(String, TextStyle)>,
    cursor: Option<usize>,
    encoding: Option<usize>,
    ending: Option<usize>,
    indent: Option<usize>,
    /// The language badge, which opens the highlight panel.
    badge: Option<usize>,
    /// How the language services are doing: an icon and a phrase, which open their panel.
    service: Option<(usize, ServiceState)>,
    /// The notification bell is drawn at the right end, so the items stand clear of it.
    bell: bool,
}

impl Items {
    fn width_of(&self, index: usize) -> f32 {
        let (label, style) = &self.items[index];
        let icon = match self.service {
            Some((at, _)) if at == index => SERVICE_ICON_ROOM,
            _ => 0.0,
        };
        icon + measure(label, style.weight)
    }

    fn total(&self) -> f32 {
        (0..self.items.len()).map(|i| self.width_of(i)).sum::<f32>()
            + GAP * self.items.len().saturating_sub(1) as f32
    }

    fn left(&self, rect: UiRect) -> f32 {
        rect.right - right_pad(self.bell) - self.total()
    }
}

pub fn editing_anchor(rect: UiRect, frame: &StatusFrame, ending: bool) -> Option<UiRect> {
    let items = status_items(frame);
    let index = if ending { items.ending? } else { items.indent? };
    let x = items.left(rect) + (0..index).map(|i| items.width_of(i) + GAP).sum::<f32>();
    Some(UiRect::new(
        x,
        rect.top,
        x + items.width_of(index),
        rect.bottom,
    ))
}

/// The encoding label's measured bounds, used to anchor its menu above it.
pub fn encoding_anchor(rect: UiRect, frame: &StatusFrame) -> Option<UiRect> {
    let items = status_items(frame);
    let index = items.encoding?;
    let mut x = items.left(rect);
    for preceding in 0..index {
        x += items.width_of(preceding) + GAP;
    }
    Some(UiRect::new(
        x,
        rect.top,
        x + items.width_of(index),
        rect.bottom,
    ))
}

pub fn render(rect: UiRect, state: StatusBinding) -> Element {
    render_with(rect, state, None)
}

/// The bar with `leading` at its left end, drawn from the origin of its own rect: the manage
/// button and the repository's controls.
pub fn render_with(rect: UiRect, state: StatusBinding, leading: Option<Element>) -> Element {
    let s = state.frame();
    let items = status_items(&s);
    let height = rect.height().max(0.0);
    let row = |width| UiRect::new(0.0, 0.0, width, height);
    let vim_width = s.vim.as_ref().map_or(0.0, |(mode, status)| {
        let labels = vim_status_items(*mode, status.clone());
        labels
            .iter()
            .map(|(label, style)| measure(label, style.weight) + TEXT_MARGIN)
            .sum::<f32>()
            + GAP * labels.len().saturating_sub(1) as f32
    });
    let problems = s.problems.map(problem_entries);
    let has_problems = problems.is_some();
    let problems_width = problems.as_ref().map_or(0.0, |entries| {
        entries
            .iter()
            .map(|entry| problem_width(entry.2))
            .sum::<f32>()
            + GAP * (entries.len() - 1) as f32
    });
    let available = (rect.width()
        - EDGE_PAD
        - right_pad(s.notification_bell)
        - vim_width
        - if vim_width > 0.0 { GAP } else { 0.0 }
        - problems_width
        - if problems_width > 0.0 { GAP } else { 0.0 })
    .max(0.0);
    let mut settings = settings_group(&items, height, available, &row);
    for index in 0..items.items.len() {
        let width = items.width_of(index);
        let (label, style) = items.items[index].clone();
        if let Some((at, service)) = items.service
            && at == index
        {
            settings = settings.child(
                start(
                    index,
                    width,
                    height,
                    service_entry(height, width, label, style, service, state.clone()),
                )
                .flex_item(FlexItem {
                    shrink: 0.0,
                    ..Default::default()
                }),
            );
            continue;
        }
        let slot = item_slot(&items, index, width, label, style, &state, &row);
        settings = settings.child(start(index, width, height, slot).flex_item(FlexItem {
            shrink: 0.0,
            ..Default::default()
        }));
    }
    let vim_nodes = vim_nodes(s.vim, &row);
    let problem_group = problem_group(height, problems_width, problems, &state, &row);
    let vim = lgui::core::described(row(0.0), "statusbar.vim", vim_nodes)
        .layout(LayoutSpec::Flex(FlexLayout {
            gap: GAP,
            ..Default::default()
        }))
        .size_constraints(SizeConstraints::new(
            Dimension::Content,
            Dimension::Points(height),
        ))
        .dock(DockSide::Left);
    let mount = extension_mount(s.extension_widgets, &state, &row);
    panel(rect, VisualStyle::filled(theme::c().sidebar))
        .key("statusbar")
        .public_id("statusbar")
        .child(
            lgui::core::group(rect)
                .overflow(Overflow::Clip)
                .layout(LayoutSpec::Dock {
                    padding: EdgeInsets {
                        left: EDGE_PAD,
                        right: right_pad(s.notification_bell),
                        top: 0.0,
                        bottom: 0.0,
                    },
                    gap: Dimension::Points(GAP),
                })
                .child(settings)
                .children(leading.map(|leading| leading.dock(DockSide::Left)))
                .children(has_problems.then_some(problem_group))
                .child(vim)
                .child(mount),
        )
        .child(crate::ui::components::divider::top(rect))
}

/// The right side's container, holding the start anchor when it has no items.
fn settings_group(
    items: &Items,
    height: f32,
    available: f32,
    row: &dyn Fn(f32) -> UiRect,
) -> Element {
    let mut settings = lgui::core::group(row(items.total()))
        .layout(LayoutSpec::Flex(FlexLayout {
            gap: GAP,
            ..Default::default()
        }))
        .size_constraints(
            SizeConstraints::new(Dimension::Content, Dimension::Points(height))
                .max_size(lgui::core::Size::new(available, height)),
        )
        .overflow(Overflow::Clip)
        .dock(DockSide::Right)
        .public_id("statusbar.right");
    if items.items.is_empty() {
        // Keep the placement target without consuming a flex gap next to a contribution.
        settings = settings.child(
            lgui::core::group(row(0.0))
                .public_id("statusbar.start")
                .position(Position::Absolute(Point::default())),
        );
    }
    settings
}

/// The first item is wrapped, so a widget can be placed before the first item of the right
/// side whatever that item is. An empty side gets an empty anchor.
fn start(index: usize, width: f32, height: f32, element: Element) -> Element {
    if index != 0 {
        return element;
    }
    lgui::core::group(UiRect::new(0.0, 0.0, width, height))
        .public_id("statusbar.start")
        // What is placed beside the first item keeps the bar's own gap.
        .layout(LayoutSpec::Flex(FlexLayout {
            gap: GAP,
            ..Default::default()
        }))
        .size_constraints(SizeConstraints::new(
            Dimension::Content,
            Dimension::Points(height),
        ))
        .child(element)
}

/// One right-side item: its text, as a button when it has a command.
fn item_slot(
    items: &Items,
    index: usize,
    width: f32,
    label: String,
    style: TextStyle,
    state: &StatusBinding,
    row: &dyn Fn(f32) -> UiRect,
) -> Element {
    let mut slot =
        lgui::core::group(row(width)).child(text(row(width + TEXT_MARGIN), label, style));
    if items.cursor == Some(index) {
        slot = slot.public_id("statusbar.cursor-position");
    }
    let command = if items.encoding == Some(index) {
        Some((
            "statusbar.encoding",
            tr("Change file encoding"),
            StatusCommand::Encoding,
        ))
    } else if items.badge == Some(index) {
        Some((
            "statusbar.highlighting",
            tr("Highlighting"),
            StatusCommand::HighlightMenu,
        ))
    } else if items.ending == Some(index) {
        Some((
            "statusbar.line-ending",
            tr("Change line ending"),
            StatusCommand::LineEnding,
        ))
    } else if items.indent == Some(index) {
        Some((
            "statusbar.indentation",
            tr("Change indentation"),
            StatusCommand::Indent,
        ))
    } else {
        None
    };
    if let Some((id, name, command)) = command {
        use lgui::core::{
            InteractionRole, NodeDescription, NodeProperties, SemanticAction, UiEventPayload,
            UiNodeKind,
        };
        let (label, style) = items.items[index].clone();
        let mut properties = NodeProperties::new(UiNodeKind::Group, row(width));
        properties.public_id = Some(id.into());
        properties.interaction = InteractionRole::Button;
        properties.semantics = Some(
            Semantics::new(SemanticRole::Button)
                .name(name)
                .value(label.clone())
                .action(SemanticAction::Click),
        );
        let mut label_properties = NodeProperties::new(UiNodeKind::Text, row(width + TEXT_MARGIN));
        label_properties.text = Some(label);
        label_properties.text_style = Some(style);
        let description = NodeDescription::new("item", properties)
            .child(NodeDescription::new("label", label_properties));
        let state = state.clone();
        slot = lgui::core::described_with_events(
            row(width),
            format!("statusbar.item.{index}"),
            vec![description],
            Some(std::sync::Arc::new(move |event| {
                if event.node.as_ref() == id && matches!(event.payload, UiEventPayload::Click) {
                    state.run(command.clone());
                }
            })),
        )
        .cursor(lgui::core::CursorIcon::Pointer);
    }
    slot
}

/// The Vim mode and pending keys as described text nodes.
fn vim_nodes(
    vim: Option<(loog_editor_core::vim::Mode, loog_editor_core::vim::Status)>,
    row: &dyn Fn(f32) -> UiRect,
) -> Vec<lgui::core::NodeDescription> {
    let mut vim_nodes = Vec::new();
    if let Some((mode, status)) = vim {
        for (index, (label, style)) in vim_status_items(mode, status).into_iter().enumerate() {
            let width = measure(&label, style.weight) + TEXT_MARGIN;
            let mut properties =
                lgui::core::NodeProperties::new(lgui::core::UiNodeKind::Text, row(width));
            properties.text = Some(label);
            properties.text_style = Some(style);
            vim_nodes.push(lgui::core::NodeDescription::new(
                format!("item.{index}"),
                properties,
            ));
        }
    }
    vim_nodes
}

/// The problem counters on the left.
/// The name, shortcut key, count, icon and color of each problem severity.
type ProblemEntries = [(
    &'static str,
    &'static str,
    usize,
    &'static str,
    lgui::prelude::Color,
); 3];

fn problem_group(
    height: f32,
    width: f32,
    problems: Option<ProblemEntries>,
    state: &StatusBinding,
    row: &dyn Fn(f32) -> UiRect,
) -> Element {
    let mut problem_group = lgui::core::group(row(width))
        .public_id("statusbar.problems")
        .layout(LayoutSpec::Flex(FlexLayout {
            gap: GAP,
            ..Default::default()
        }))
        .size_constraints(SizeConstraints::new(
            Dimension::Content,
            Dimension::Points(height),
        ))
        .dock(DockSide::Left);
    for (name, key, count, icon, color) in problems.into_iter().flatten() {
        problem_group = problem_group.child(
            problem_entry(height, name, key, count, icon, color, state.clone()).flex_item(
                FlexItem {
                    shrink: 0.0,
                    ..Default::default()
                },
            ),
        );
    }
    problem_group
}

/// The legacy extension mount.
fn extension_mount(
    widgets: Vec<std::sync::Arc<crate::features::extensions::ui::Node>>,
    state: &StatusBinding,
    row: &dyn Fn(f32) -> UiRect,
) -> Element {
    // COMPAT(legacy-ui-mount): Render existing extensions using statusbar.extensions.
    // New extensions place their roots through the generic layer and public targets.
    // Remove this mount and its Legacy filter when legacy mount support ends;
    // no removal version has been scheduled.

    lgui::core::group(row(0.0))
        .public_id("statusbar.extensions")
        .layout(LayoutSpec::Flex(FlexLayout {
            axis: Axis::Horizontal,
            justify: Justify::End,
            ..Default::default()
        }))
        .dock(DockSide::Fill)
        .overflow(Overflow::Clip)
        .children(
            widgets
                .into_iter()
                .filter(|node| {
                    node.attachment == crate::features::extensions::ui::Attachment::Legacy
                })
                .map(|node| {
                    let state = state.clone();
                    crate::ui::extension_widgets::render(
                        node,
                        std::sync::Arc::new(move |origin, payload| {
                            state.run(StatusCommand::ExtensionWidget { origin, payload })
                        }),
                    )
                }),
        )
}

/// The words' look for each state of the language services.
fn service_style(state: ServiceState) -> TextStyle {
    let palette = theme::c();
    match state {
        ServiceState::Failed => theme::mono_bold(palette.error, theme::SMALL),
        ServiceState::Starting | ServiceState::Working => {
            theme::mono(palette.text_muted, theme::SMALL)
        }
        ServiceState::Ready => theme::mono(palette.text_dim, theme::SMALL),
        ServiceState::Idle | ServiceState::Stopped => theme::mono(palette.text_faint, theme::SMALL),
    }
}

fn status_items(s: &StatusFrame) -> Items {
    let mut items = Vec::new();
    let mut cursor = None;
    let mut encoding = None;
    let mut ending = None;
    let mut indent = None;
    let mut badge = None;
    let mut service = None;
    // The first item: how the language services do for this file, in words every
    // service shares.
    if let Some(state) = s.language_services {
        let style = service_style(state);
        service = Some((items.len(), state));
        items.push((
            tr_with("Language Services: {state}", &[("state", state.label())]),
            style,
        ));
    }
    if !s.pending.is_empty() {
        items.push((
            format!(
                "{} …",
                crate::features::keymap::keystroke::Keystroke::sequence_label(&s.pending)
            ),
            theme::mono_bold(theme::c().accent, theme::SMALL),
        ));
    }
    for note in &s.language {
        let style = match note.level {
            crate::ui::chrome::NoteLevel::Quiet => theme::mono(theme::c().text_dim, theme::SMALL),
            crate::ui::chrome::NoteLevel::Warning => {
                theme::mono_bold(theme::c().warning, theme::SMALL)
            }
            crate::ui::chrome::NoteLevel::Error => theme::mono_bold(theme::c().error, theme::SMALL),
        };
        items.push((note.text.clone(), style));
    }
    if let Some(file) = &s.file {
        if file.read_only {
            items.push((
                tr("Read-Only").into(),
                theme::mono_bold(theme::c().accent, theme::SMALL),
            ));
        }
        if file.missing {
            items.push((
                tr("Deleted on Disk — Save Recreates").into(),
                theme::mono_bold(theme::c().error, theme::SMALL),
            ));
        } else if file.conflict {
            items.push((
                tr("Changed on Disk").into(),
                theme::mono_bold(theme::c().warning, theme::SMALL),
            ));
        }
        if let Some((line, col)) = file.cursor {
            cursor = Some(items.len());
            items.push((
                tr_with(
                    "Ln {line}, Col {column}",
                    &[
                        ("line", &(line + 1).to_string()),
                        ("column", &(col + 1).to_string()),
                    ],
                ),
                theme::mono(theme::c().text_muted, theme::SMALL),
            ));
            indent = Some(items.len());
            items.push((
                file.indent.clone(),
                theme::mono(theme::c().text_dim, theme::SMALL),
            ));
            ending = Some(items.len());
            items.push((
                file.line_ending.clone(),
                theme::mono(theme::c().text_dim, theme::SMALL),
            ));
            encoding = Some(items.len());
            items.push((
                file.encoding.clone(),
                theme::mono(theme::c().text_dim, theme::SMALL),
            ));
        } else if file.is_diff {
            items.push((
                tr("Text Diff").into(),
                theme::mono(theme::c().text_dim, theme::SMALL),
            ));
        }
        if file.show_language_badge {
            badge = Some(items.len());
            items.push((
                file.lang.badge().into(),
                theme::mono_bold(file.lang.badge_color(), theme::SMALL),
            ));
        }
    } else {
        items.push((
            tr("Spaces: 2").into(),
            theme::mono(theme::c().text_dim, theme::SMALL),
        ));
        items.push((
            "UTF-8".into(),
            theme::mono(theme::c().text_dim, theme::SMALL),
        ));
    }
    Items {
        items,
        cursor,
        encoding,
        ending,
        indent,
        badge,
        service,
        bell: s.notification_bell,
    }
}

// Material Design Icons (Pictogrammers), Apache-2.0: a quarter arc that turns while a service
// prepares or works, and a circle with a mark for each other state.
const LOADING_ICON: &str = "svg-path:24x24:M12,4V2A10,10 0 0,0 2,12H4A8,8 0 0,1 12,4Z";
const READY_ICON: &str = "svg-path:24x24:M12 2C6.5 2 2 6.5 2 12S6.5 22 12 22 22 17.5 22 12 17.5 2 12 2M10 17L5 12L6.41 10.59L10 14.17L17.59 6.58L19 8L10 17Z";
pub(crate) const ERROR_ICON: &str = "svg-path:24x24:M13,13H11V7H13M13,17H11V15H13M12,2A10,10 0 0,0 2,12A10,10 0 0,0 12,22A10,10 0 0,0 22,12A10,10 0 0,0 12,2Z";
const STOPPED_ICON: &str = "svg-path:24x24:M12,2A10,10 0 0,0 2,12A10,10 0 0,0 12,22A10,10 0 0,0 22,12A10,10 0 0,0 12,2M12,4C16.41,4 20,7.59 20,12C20,16.41 16.41,20 12,20C7.59,20 4,16.41 4,12C4,7.59 7.59,4 12,4M9,9V15H15V9";

/// The icon of a state that is not turning.
fn service_icon(state: ServiceState) -> &'static str {
    match state {
        ServiceState::Ready => READY_ICON,
        ServiceState::Failed => ERROR_ICON,
        ServiceState::Idle | ServiceState::Stopped => STOPPED_ICON,
        ServiceState::Starting | ServiceState::Working => LOADING_ICON,
    }
}

/// The color of a service state's icon.
fn service_color(state: ServiceState) -> lgui::prelude::Color {
    let palette = theme::c();
    match state {
        ServiceState::Ready => palette.git.added,
        ServiceState::Working => palette.accent,
        ServiceState::Starting => palette.warning,
        ServiceState::Failed => palette.error,
        ServiceState::Idle | ServiceState::Stopped => palette.text_faint,
    }
}

/// The language services item: the state's icon, its words, and a click that opens the panel.
fn service_entry(
    height: f32,
    width: f32,
    label: String,
    style: TextStyle,
    state: ServiceState,
    binding: StatusBinding,
) -> Element {
    let color = service_color(state);
    let middle = height / 2.0;
    let box_ = UiRect::new(
        0.0,
        middle - SERVICE_ICON / 2.0,
        SERVICE_ICON,
        middle + SERVICE_ICON / 2.0,
    );
    let icon = if matches!(state, ServiceState::Starting | ServiceState::Working) {
        crate::ui::components::loading_indicator::render_icon(
            box_,
            color,
            "statusbar-language-services".into(),
            LOADING_ICON,
        )
    } else {
        crate::ui::tabs::icon(
            lgui::core::UiId::new("statusbar-language-services-icon"),
            service_icon(state),
            box_,
            color,
        )
    };
    panel(UiRect::new(0.0, 0.0, width, height), VisualStyle::default())
        .public_id("statusbar.language-services")
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .semantics(
            Semantics::new(SemanticRole::Button)
                .name(tr("Language services"))
                .value(label.clone()),
        )
        .on_click(move || binding.run(StatusCommand::LanguageServices))
        .child(icon)
        .child(text(
            UiRect::new(SERVICE_ICON_ROOM, 0.0, width + TEXT_MARGIN, height),
            label,
            style,
        ))
}

/// Errors, warnings and information, left to right: name, node id, count, icon
/// key and color. A severity with none found is drawn quietly.
fn problem_entries(counts: crate::ui::chrome::ProblemCounts) -> ProblemEntries {
    let palette = theme::c();
    let tint = |count: usize, color| if count > 0 { color } else { palette.text_faint };
    [
        (
            tr("Errors"),
            "statusbar-problems-errors",
            counts.errors,
            "problem-error",
            tint(counts.errors, palette.error_text),
        ),
        (
            tr("Warnings"),
            "statusbar-problems-warnings",
            counts.warnings,
            "warning",
            tint(counts.warnings, palette.warning),
        ),
        (
            tr("Information"),
            "statusbar-problems-infos",
            counts.infos,
            "info",
            tint(counts.infos, palette.accent),
        ),
    ]
}

fn problem_width(count: usize) -> f32 {
    PROBLEM_ICON + PROBLEM_ICON_GAP + measure(&count.to_string(), 400)
}

/// One severity: its icon and number, which show or hide the Problems panel.
fn problem_entry(
    height: f32,
    name: &'static str,
    key: &'static str,
    count: usize,
    icon: &'static str,
    color: lgui::prelude::Color,
    binding: StatusBinding,
) -> Element {
    use lgui::core::{IconStyle, UiElement};
    let width = problem_width(count);
    let middle = height / 2.0;
    let icon_box = UiRect::new(
        0.0,
        middle - PROBLEM_ICON / 2.0,
        PROBLEM_ICON,
        middle + PROBLEM_ICON / 2.0,
    );
    let value = count.to_string();
    panel(UiRect::new(0.0, 0.0, width, height), VisualStyle::default())
        .key(key)
        .public_id(key)
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .semantics(Semantics::new(SemanticRole::Button).name(format!("{name}: {count}")))
        .on_click(move || binding.run(StatusCommand::Problems))
        .child(
            Element::new(move |cx| {
                UiElement::icon(cx.id, icon_box, icon).icon_style(IconStyle::new(color))
            })
            .key(format!("{key}-icon")),
        )
        .child(text(
            UiRect::new(
                PROBLEM_ICON + PROBLEM_ICON_GAP,
                0.0,
                width + TEXT_MARGIN,
                height,
            ),
            value,
            theme::mono(color, theme::SMALL),
        ))
}

/// Vim's mode, then its command line, message or pending keys, and macro
/// recording, left to right.
fn vim_status_items(
    mode: loog_editor_core::vim::Mode,
    status: loog_editor_core::vim::Status,
) -> Vec<(String, TextStyle)> {
    use loog_editor_core::vim::Mode;
    let mode_color = match mode {
        Mode::Normal => theme::c().text_muted,
        Mode::Insert => theme::c().accent,
        Mode::Replace => theme::c().error,
        Mode::Visual(_) => theme::c().warning,
    };
    let mut items = vec![(
        format!("-- {} --", status.mode),
        theme::mono_bold(mode_color, theme::SMALL),
    )];
    if let Some(line) = status.command_line {
        items.push((line, theme::mono(theme::c().text_bright, theme::SMALL)));
    } else if let Some(message) = status.message {
        let color = if message.error {
            theme::c().error
        } else {
            theme::c().text_soft
        };
        items.push((message.text, theme::mono(color, theme::SMALL)));
    }
    if !status.pending.is_empty() {
        items.push((
            status.pending,
            theme::mono_bold(theme::c().accent, theme::SMALL),
        ));
    }
    if let Some(register) = status.recording {
        items.push((
            format!("recording @{register}"),
            theme::mono(theme::c().warning, theme::SMALL),
        ));
    }
    items
}

#[cfg(test)]
fn vim_items(vim: &loog_editor_core::vim::Vim) -> Vec<(String, TextStyle)> {
    vim_status_items(vim.mode(), vim.status())
}

#[cfg(test)]
mod tests;
