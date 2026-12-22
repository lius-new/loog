//! Runtime widget descriptions composed through the normal retained LGUI tree.
pub(crate) mod text_input;

use crate::domain::extension_ui::CursorStyle;
use crate::features::extensions::motion::Player;
use crate::features::extensions::ui::{
    Alignment, Attachment, Family, Kind, Node, Origin, Payload, PointerKey, PointerPhase, Relation,
    Role, Spread, Surface, TextSize, Tint, Weight,
};
use crate::ui::theme;

mod controls;
use lgui::core::*;
use lgui::prelude::panel;
use lgui::services::ServicesContextExt;
use std::sync::Arc;
pub type Sink = Arc<dyn Fn(Origin, Payload) + Send + Sync>;

/// The color of a theme role. The preview protocol's theme snapshot uses the same mapping,
/// so a worker and an extension tree see one set of colors for one role.
pub(crate) fn role_rgb(palette: &theme::Palette, role: Role) -> u32 {
    match role {
        Role::Background => palette.bg.0,
        Role::Panel => palette.sidebar.0,
        Role::Surface => palette.surface.0,
        Role::Foreground => palette.text.0,
        Role::MutedForeground => palette.text_dim.0,
        Role::Border => palette.border.0,
        Role::Hover => palette.active_line.0,
        Role::Selection => palette.selection.0,
        Role::SelectionForeground => palette.text.0,
        Role::Accent => palette.accent.0,
        Role::AccentHover => palette.accent_hover.0,
        Role::OnAccent => palette.on_accent.0,
        Role::Scrollbar => palette.scrollbar.0,
        Role::Warning => palette.warning.0,
        Role::Error => palette.error.0,
    }
}

/// A node's foreground or background: what `loog:ui/style` set, else the description's
/// own RGB. A role is resolved here, at paint time, against the displayed theme.
fn tint_of(style: Option<Tint>, plain: Option<u32>) -> Option<Color> {
    match style.or(plain.map(Tint::Rgb))? {
        Tint::Rgb(rgb) => Some(Color(rgb)),
        Tint::Role(role) => Some(Color(role_rgb(theme::c(), role))),
    }
}

/// The font a node's text is set in, from the roles an extension may choose.
#[derive(Clone, Copy)]
struct TextSpec {
    family: Family,
    size: f32,
    weight: i32,
}
impl TextSpec {
    fn of(p: &crate::features::extensions::ui::Properties) -> Self {
        Self {
            family: p.style.family.unwrap_or(Family::Mono),
            size: match p.style.size {
                Some(TextSize::Normal) => theme::UI_SIZE,
                _ => theme::SMALL,
            },
            weight: match p.style.weight {
                Some(Weight::Bold) => 700,
                Some(Weight::Semibold) => 600,
                _ => 400,
            },
        }
    }
    fn style(self, color: Color, wrap: bool) -> TextStyle {
        let families = match self.family {
            Family::Mono => theme::MONO_FAMILIES,
            Family::Sans => crate::ui::fonts::SANS_FAMILIES,
        };
        let mut style = TextStyle::new(color, self.size, self.weight).font_families(families);
        if wrap {
            style.wrap = TextWrap::Words;
        }
        style
    }
    /// The advance of `text`, in the face that will draw it.
    fn advance(self, text: &str) -> f32 {
        match self.family {
            Family::Mono => crate::ui::tabs::measure(text, self.size, self.weight),
            Family::Sans => crate::ui::tabs::measure_sans(text, self.size, self.weight),
        }
    }
}

fn align_of(value: Alignment) -> Align {
    match value {
        Alignment::Start => Align::Start,
        Alignment::Center => Align::Center,
        Alignment::End => Align::End,
        Alignment::Stretch => Align::Stretch,
    }
}
fn justify_of(value: Spread) -> Justify {
    match value {
        Spread::Start => Justify::Start,
        Spread::Center => Justify::Center,
        Spread::End => Justify::End,
        Spread::Between => Justify::SpaceBetween,
        Spread::Around => Justify::SpaceAround,
        Spread::Evenly => Justify::SpaceEvenly,
    }
}

/// A public placement target for any extension's transient form or panel.
/// The owner supplies its content, visibility and dismiss controls.
pub fn overlays(rect: UiRect) -> Element {
    // The layer spans the window, but only what extensions place in it should be under the
    // pointer: the cursor is resolved from the frontmost node, even one that handles no
    // events, so a hit area here would hide the cursor of everything beneath it, such as the
    // resize cursors of the drawers, panels and splits.
    Element::new(move |cx| {
        UiElement::group(cx.id, rect)
            .hit_rect(UiRect::new(rect.left, rect.top, rect.left, rect.top))
            .children(cx.children)
    })
    .key("window.overlays")
    .public_id("window.overlays")
    .layout(LayoutSpec::Flex(FlexLayout {
        axis: Axis::Vertical,
        justify: Justify::Center,
        align: Align::Center,
        gap: 12.0,
        padding: EdgeInsets::all(16.0),
        ..Default::default()
    }))
    .overflow(Overflow::Clip)
}

/// One application-wide staging tree. Generic LGUI projection resolves public
/// targets before measurement, independent of which native view declared them.
pub fn layer(rect: UiRect, nodes: Vec<Arc<Node>>, sink: Sink) -> Element {
    lgui::core::group(rect)
        .key("extension-ui-layer")
        .visibility(Visibility::Collapsed)
        .children(
            nodes
                .into_iter()
                // COMPAT(legacy-ui-mount): Old roots are rendered by the statusbar mount.
                // New roots enter this generic layer via Detached/Relative attachments.
                // Remove this exclusion with legacy root routing; no removal is scheduled.
                .filter(|node| node.attachment != Attachment::Legacy)
                .map(|node| {
                    // One stable native region per extension-supplied key. The
                    // selected content retains its private identity and event owner.
                    let shared = matches!(&node.attachment, Attachment::Shared { .. });
                    let (key, attachment) = match &node.attachment {
                        Attachment::Shared { key, placement, .. } => (
                            Arc::<str>::from(format!("shared-ui.{}:{key}", key.len())),
                            placement.as_ref().clone(),
                        ),
                        attachment => (node.origin.public_id(), attachment.clone()),
                    };
                    let widget = render(node, sink.clone());
                    let widget = if shared {
                        group(UiRect::default())
                            .public_id(key.clone())
                            .size_constraints(SizeConstraints::new(
                                Dimension::Content,
                                Dimension::Content,
                            ))
                            .flex_item(FlexItem {
                                shrink: 0.0,
                                ..Default::default()
                            })
                            .child(widget)
                    } else {
                        widget
                    };
                    Element::new(move |cx: ElementRenderCx<'_, '_, '_>| {
                        let widget = cx.compile(widget);
                        match attachment {
                            Attachment::Relative {
                                target,
                                relation,
                                order,
                            } => widget.relative_to(RelativePlacement {
                                target,
                                relation: match relation {
                                    Relation::Before => RelativeRelation::Before,
                                    Relation::After => RelativeRelation::After,
                                    Relation::Append => RelativeRelation::Append,
                                },
                                order,
                            }),
                            _ => widget,
                        }
                    })
                    .key(key.as_ref())
                }),
        )
}
pub(crate) fn native_cursor(style: CursorStyle) -> CursorIcon {
    match style {
        CursorStyle::Default => CursorIcon::Default,
        CursorStyle::Text => CursorIcon::Text,
        CursorStyle::Pointer => CursorIcon::Pointer,
        CursorStyle::Move => CursorIcon::Move,
        CursorStyle::NotAllowed => CursorIcon::NotAllowed,
        CursorStyle::Crosshair => CursorIcon::Crosshair,
        CursorStyle::Wait => CursorIcon::Wait,
        CursorStyle::ResizeHorizontal => CursorIcon::ResizeHorizontal,
        CursorStyle::ResizeVertical => CursorIcon::ResizeVertical,
        CursorStyle::ResizeDiagonalTopLeftBottomRight => {
            CursorIcon::ResizeDiagonalTopLeftBottomRight
        }
        CursorStyle::ResizeDiagonalTopRightBottomLeft => {
            CursorIcon::ResizeDiagonalTopRightBottomLeft
        }
        CursorStyle::ResizeColumn => CursorIcon::ResizeColumn,
        CursorStyle::ResizeRow => CursorIcon::ResizeRow,
        CursorStyle::ScrollAll => CursorIcon::ScrollAll,
    }
}

/// The state of a node's composited layer: the host plays the `Motion` of the node.
#[derive(Clone, Default)]
struct LayerMotion(Player);
impl CompositingLayerAnimation for LayerMotion {
    fn advance(&mut self, elapsed_ms: f32) -> bool {
        self.0.advance(elapsed_ms)
    }
    fn compositing_layer_spec(&self) -> CompositingLayerSpec {
        let [
            rotation,
            scale_x,
            scale_y,
            translate_x,
            translate_y,
            opacity,
        ] = self.0.values();
        CompositingLayerSpec::new().opacity(opacity).transform(
            LayerTransform::identity()
                .rotation_degrees(rotation)
                .scale_xy(scale_x, scale_y)
                .translation(translate_x, translate_y),
        )
    }
    fn wants_frame(&self) -> bool {
        self.0.busy()
    }
}
#[derive(Clone)]
struct Props {
    node: Arc<Node>,
    sink: Sink,
}
/// Something at or under `node` is moved by the extension.
fn moves(node: &Node) -> bool {
    node.motion.revision != 0 || node.children.iter().any(|child| moves(child))
}
impl PartialEq for Props {
    fn eq(&self, other: &Self) -> bool {
        // A skipped subtree is not visited, and the layer of a moving node loses its
        // clock when it is not visited while what is around it is rebuilt, so the turn
        // would start over at every change of its neighbours. Such nodes are visited.
        self.node == other.node && !moves(&self.node)
    }
}
fn current(input: &(String, lgui::TextInputModel), external: &str) -> lgui::TextInputModel {
    if input.0 != external && input.1.text != external {
        lgui::TextInputModel::new(external)
    } else {
        input.1.clone()
    }
}
fn clipped(mut text: String) -> String {
    if text.len() > 4096 {
        let mut end = 4096;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}
pub fn render(node: Arc<Node>, sink: Sink) -> Element {
    let key = node.origin.public_id();
    component(Props { node, sink }, |cx, props| {
        let node = props.node.clone();
        let p = &node.properties;
        let external = p.text.clone().unwrap_or_default();
        let initial = external.clone();
        let input = cx.state_with(move || (initial.clone(), lgui::TextInputModel::new(initial)));
        let height = p.height.unwrap_or(28.0);
        let spec = TextSpec::of(p);
        let wrap_text = p.style.wrap_text == Some(true);
        // Auto-sized text occupies its shaped advance. Paragraph paint bounds get
        // separate slack below, so avoiding line wrapping does not add layout gaps.
        let auto_text =
            p.kind == Kind::Text && p.width.is_none() && !external.is_empty() && !wrap_text;
        let compact_button = p.kind == Kind::Button && node.children.is_empty() && p.padding == 0.0;
        let width = match p.control {
            Some(control) => Some(
                p.width
                    .unwrap_or_else(|| controls::size(control.role, &external).0),
            ),
            None => node_width(p, &external, compact_button, spec),
        };
        let height = match p.control {
            Some(control) => p
                .height
                .unwrap_or_else(|| controls::size(control.role, &external).1),
            None => height,
        };
        let rect = UiRect::new(0.0, 0.0, width.unwrap_or(0.0), height);
        let color = tint_of(p.style.foreground, p.foreground).unwrap_or(theme::c().text);
        // Named families: without them the box is measured in one font and painted in
        // another, and a block sized by its text cuts the text off. Status text is mono
        // unless the extension chose a role.
        let style = spec.style(color, wrap_text);
        let panel_style = tint_of(p.style.background, p.background)
            .map(VisualStyle::filled)
            .unwrap_or_default();
        let mut element = match p.kind {
            _ if p.control.is_some() => controls::element(&node, &props.sink, rect),
            Kind::Text if auto_text => {
                let paint_width = width.unwrap() + crate::ui::tabs::TEXT_MARGIN;
                group(rect).child(
                    text(
                        UiRect::new(0.0, 0.0, paint_width, height),
                        external.clone(),
                        style,
                    )
                    .size_constraints(SizeConstraints::new(
                        Dimension::Points(paint_width),
                        Dimension::Points(height),
                    )),
                )
            }
            Kind::Text => text(rect, external.clone(), style),
            Kind::Button if compact_button => {
                compact_button_element(rect, height, panel_style, style, p, &external)
            }
            Kind::Icon => {
                let icon = p.icon.clone().unwrap_or_else(|| Arc::from(""));
                Element::new(move |cx: ElementRenderCx<'_, '_, '_>| {
                    UiElement::icon(cx.id, rect, icon).icon_style(IconStyle::new(color))
                })
            }
            Kind::TextInput => text_input_element(
                input,
                &props.sink,
                &node,
                &external,
                rect,
                panel_style,
                style,
            ),
            Kind::Block | Kind::Row | Kind::Column if p.list.windowed.is_some() => {
                list_element(node.clone(), props.sink.clone(), rect, panel_style)
            }
            Kind::Block | Kind::Row | Kind::Column if p.list.scroll.is_some() => scroll_element(
                &node,
                &props.sink,
                rect,
                p.list.scroll.unwrap_or(0.0),
                panel_style,
            ),
            Kind::Block | Kind::Row | Kind::Column if p.list.canvas.is_some() => {
                canvas_element(&node, &props.sink, rect, p.list.canvas.clone().unwrap())
            }
            _ => container_element(&node, &props.sink, rect, panel_style, style, &external),
        };
        if p.control.is_none() && matches!(p.kind, Kind::Block | Kind::Button) {
            let sink = props.sink.clone();
            let origin = node.origin.clone();
            element = element.on_event(UiEventKind::Click, move |cx, _| {
                cx.stop_propagation();
                sink(origin.clone(), Payload::Click);
            });
            if p.kind == Kind::Button {
                element = element
                    .interaction(InteractionRole::Button)
                    .cursor(CursorIcon::Pointer);
            }
        }
        if let Some(style) = p.cursor {
            element = element.cursor(native_cursor(style));
        }
        if p.control.is_none() && p.kind != Kind::TextInput {
            element = element.semantics(node_semantics(p));
        }
        place_node(element, &node, rect, width, height)
    })
    .key(key.as_ref())
}

#[derive(Clone)]
struct ListProps {
    node: Arc<Node>,
    sink: Sink,
}
impl PartialEq for ListProps {
    fn eq(&self, other: &Self) -> bool {
        self.node == other.node
    }
}

/// A windowed list: the host owns the scroll offset, the visible range and the selection
/// highlight; the extension owns the row subtrees it was told are visible. A row that the
/// extension has not made yet is empty space, and a node that is no row is not drawn.
fn list_element(node: Arc<Node>, sink: Sink, rect: UiRect, panel_style: VisualStyle) -> Element {
    let key = format!("{}.rows", node.origin.public_id());
    component(ListProps { node, sink }, move |cx, props| {
        let node = props.node.clone();
        let Some(spec) = node.properties.list.windowed else {
            return panel(rect, panel_style);
        };
        let offset = cx.state(0.0f32);
        let (reader, writer) = (offset.clone(), offset.clone());
        let value = lgui::WidgetValue::new(move || reader.get(), move |next| writer.set(next));
        let heights = Arc::new(lgui::RowHeights::uniform(
            spec.count as usize,
            spec.row_height,
        ));
        let max = (heights.total() - rect.height()).max(0.0);
        let visible = heights.visible_range(offset.get().clamp(0.0, max), rect.height(), 1);
        let (first, last) = (visible.start as u32, visible.end as u32);
        let (range_sink, origin) = (props.sink.clone(), node.origin.clone());
        cx.use_effect((first, last), move || {
            range_sink(origin, Payload::Range(first, last));
        });
        let rows: std::collections::BTreeMap<u32, Arc<Node>> = node
            .children
            .iter()
            .filter_map(|child| Some((child.properties.list.row?, child.clone())))
            .collect();
        let highlight = tint_of(Some(Tint::Role(Role::Selection)), None);
        let (sink, owner) = (props.sink.clone(), node.origin.clone());
        let list = lgui::virtual_list(rect, heights, value, move |index, row_rect| {
            let index = index as u32;
            let mut cell = group(row_rect);
            if spec.selected == Some(index)
                && let Some(color) = highlight
            {
                cell = panel(row_rect, VisualStyle::filled(color));
            }
            // Without a layout a child keeps its own origin; the row lays it out at the
            // row's corner.
            cell = cell.layout(LayoutSpec::Flex(FlexLayout::default()));
            if let Some(child) = rows.get(&index) {
                cell = cell.child(render(child.clone(), sink.clone()));
            }
            let (click_sink, origin) = (sink.clone(), owner.clone());
            let selected = spec.selected == Some(index);
            // On pointer down, which a row's own content does not stop, unlike its click.
            // The first press selects; a press on the selected row activates it.
            cell.on_pointer_down_with_button(move |_, _, button| {
                if button == PointerButton::Left {
                    click_sink(
                        origin.clone(),
                        if selected {
                            Payload::Activated(index)
                        } else {
                            Payload::Selected(index)
                        },
                    );
                }
            })
            .key(format!("row.{index}"))
        });
        panel(rect, panel_style).child(list)
    })
    .key(key)
}

/// A scroll area: the host clips the children, scrolls them by wheel or thumb and keeps
/// the offset. The children sit in a column as tall as the extension said the content is.
fn scroll_element(
    node: &Node,
    sink: &Sink,
    rect: UiRect,
    content_height: f32,
    panel_style: VisualStyle,
) -> Element {
    let p = &node.properties;
    let content = UiRect::new(0.0, 0.0, rect.width(), content_height.max(0.0));
    let inner = panel(content, panel_style)
        .layout(LayoutSpec::Flex(FlexLayout {
            axis: Axis::Vertical,
            gap: p.gap,
            padding: EdgeInsets::all(p.padding),
            ..FlexLayout::default()
        }))
        .children(
            node.children
                .iter()
                .map(|child| render(child.clone(), sink.clone())),
        );
    lgui::scroll_view(rect, (rect.width(), content.height()))
        .vertical()
        .thumb_color(theme::c().scrollbar)
        .child(inner)
        .into()
}

/// A canvas: pixels the extension drew, scaled to fill the node, and the pointer over them
/// reported in pixels of the surface. The extension owns what the pixels show.
fn canvas_element(node: &Node, sink: &Sink, rect: UiRect, surface: Surface) -> Element {
    let origin = node.origin.clone();
    let pixels_key = format!("{}.canvas", origin.public_id());
    let sink = sink.clone();
    local_space_component(rect, move |_, local| {
        let scale = move |point: Point| {
            (
                point.x * surface.width as f32 / local.width().max(1.0),
                point.y * surface.height as f32 / local.height().max(1.0),
            )
        };
        let pointer = {
            let (sink, origin) = (sink.clone(), origin.clone());
            move |point: Point, phase, button| {
                let (x, y) = scale(point);
                sink(
                    origin.clone(),
                    Payload::Pointer {
                        x,
                        y,
                        phase,
                        button,
                    },
                );
            }
        };
        let (down, up, motion) = (pointer.clone(), pointer.clone(), pointer);
        let (wheel_sink, wheel_origin) = (sink.clone(), origin.clone());
        let image = surface.bgra.clone().map(|bgra| {
            let source = UiImageSource::pixels(
                pixels_key.as_str(),
                surface.revision,
                PhysicalSize::new(surface.width as i32, surface.height as i32),
                bgra,
            )
            .expect("the host validated the frame size");
            let request = crate::ui::image_rendering::image(source)
                .cache_policy(lgui::memory::ImageCachePolicy::WhileVisible)
                .namespace("extension-canvas");
            let id = UiId::owned(format!("{pixels_key}.pixels"));
            Element::new(move |_| {
                UiElement::requested_image(id.clone(), local, request.clone(), ImageFit::Fill)
            })
        });
        let mut root = panel(local, VisualStyle::default())
            .event_policy(EventPolicy::INTERACTIVE)
            .on_pointer_down_with_button(move |context, pointer, button| {
                let button = match button {
                    PointerButton::Left => Some(PointerKey::Primary),
                    PointerButton::Right => Some(PointerKey::Secondary),
                    PointerButton::Middle => Some(PointerKey::Middle),
                    _ => None,
                };
                down(pointer.point, PointerPhase::Down, button);
                context.stop_propagation();
            })
            .on_pointer_up(move |context, pointer| {
                up(pointer.point, PointerPhase::Up, None);
                context.stop_propagation();
            })
            .on_pointer_move(move |_, pointer| motion(pointer.point, PointerPhase::Move, None))
            .on_wheel(move |context, delta| {
                let unit = if delta.unit == WheelUnit::Lines {
                    36.0
                } else {
                    1.0
                };
                wheel_sink(
                    wheel_origin.clone(),
                    Payload::Wheel(delta.x * unit, delta.y * unit),
                );
                context.stop_propagation();
            });
        if let Some(image) = image {
            root = root.child(image);
        }
        root
    })
}
/// A button sized by its content: a filled hover highlight with an icon or a label.
fn compact_button_element(
    rect: UiRect,
    height: f32,
    panel_style: VisualStyle,
    style: TextStyle,
    p: &crate::features::extensions::ui::Properties,
    external: &str,
) -> Element {
    // An icon button shows its icon instead of the text.
    let label = if p.icon.is_some() {
        String::new()
    } else {
        external.to_owned()
    };
    let mut button = lgui::widgets::button(
        rect,
        label,
        lgui::widgets::ButtonStyle {
            panel: panel_style,
            text: style.centered(),
            hover_outset: (0.0, 0.0),
        },
    )
    .hover_panel(VisualStyle::filled(theme::c().active_line).radius(4.0));
    if let Some(icon) = p.icon.clone() {
        let size = 12.0_f32.min(rect.width()).min(height);
        let left = (rect.width() - size) / 2.0;
        let top = (height - size) / 2.0;
        let icon_rect = UiRect::new(left, top, left + size, top + size);
        let tint = tint_of(p.style.foreground, p.foreground).unwrap_or(theme::c().text_muted);
        button = button.child(Element::new(move |cx| {
            UiElement::icon(cx.id, icon_rect, icon.clone()).icon_style(IconStyle::new(tint))
        }));
    }
    Element::from(button)
}

/// A text input whose text and selection are reported to the extension.
fn text_input_element(
    input: lgui::prelude::State<(String, lgui::TextInputModel)>,
    sink: &Sink,
    node: &Node,
    external: &str,
    rect: UiRect,
    panel_style: VisualStyle,
    style: TextStyle,
) -> Element {
    let read = input.clone();
    let expected = external.to_owned();
    let write = input;
    let previous = external.to_owned();
    let sink = sink.clone();
    let origin = node.origin.clone();
    let value = lgui::WidgetValue::new(
        move || current(&read.get(), &expected),
        move |mut model: lgui::TextInputModel| {
            let before = current(&write.get(), &previous);
            model.text = clipped(model.text);
            model.select(
                model.anchor.min(model.text.len()),
                model.cursor.min(model.text.len()),
            );
            write.set((previous.clone(), model.clone()));
            if before.text != model.text {
                sink(origin.clone(), Payload::Input(model.text.clone()));
            }
            if before.selection() != model.selection() {
                sink(origin.clone(), Payload::Selection(model.selection()));
            }
            if before.focused != model.focused {
                sink(origin.clone(), Payload::Focus(model.focused));
            }
        },
    );
    let label = node.properties.label.clone().unwrap_or_default();
    Element::new(move |cx: ElementRenderCx<'_, '_, '_>| {
        let clipboard = cx
            .try_use_context::<lgui::application::ApplicationContext>()
            .map(|app| app.clipboard());
        let read = clipboard.clone();
        let clipboard = lgui::TextClipboard {
            read: read.map(|port| {
                Arc::new(move || port.read_text().ok().flatten().unwrap_or_default())
                    as Arc<dyn Fn() -> String + Send + Sync>
            }),
            write: clipboard.map(|port| {
                Arc::new(move |text: String| {
                    let _ = port.write_text(&text);
                }) as Arc<dyn Fn(String) + Send + Sync>
            }),
        };
        cx.compile(
            lgui::text_input(rect, value)
                // The caret animation uses the rendering scope's own ID.
                .id(cx.scope.id("text-input"))
                .label(label)
                .clipboard(clipboard)
                .style(panel_style, style)
                .into(),
        )
    })
}

/// The accessibility description of a node.
fn node_semantics(p: &crate::features::extensions::ui::Properties) -> Semantics {
    let role = match p.kind {
        Kind::Text => SemanticRole::Text,
        Kind::Icon => SemanticRole::Image,
        Kind::Button => SemanticRole::Button,
        _ => SemanticRole::Group,
    };
    let mut semantics = Semantics::new(role);
    if p.kind == Kind::Button {
        semantics = semantics.action(SemanticAction::Click);
    }
    if let Some(label) = p
        .label
        .clone()
        .or_else(|| (p.kind == Kind::Text).then(|| p.text.clone()).flatten())
    {
        semantics = semantics.name(label);
    }
    semantics
}

/// The width a node asks for: its own, or what its text or icon needs.
fn node_width(
    p: &crate::features::extensions::ui::Properties,
    external: &str,
    compact_button: bool,
    spec: TextSpec,
) -> Option<f32> {
    p.width.or(match p.kind {
        Kind::TextInput => Some(120.0),
        Kind::Icon => Some(16.0),
        Kind::Text if !external.is_empty() => Some(spec.advance(external)),
        Kind::Button if compact_button && p.icon.is_some() => Some(22.0),
        Kind::Button if compact_button && !external.is_empty() => {
            Some(spec.advance(external) + 12.0)
        }
        _ => None,
    })
}

/// Gives `element` its size, flex behavior and visibility, wrapping it in a
/// composited layer when the extension animates the node.
fn place_node(
    element: Element,
    node: &Node,
    rect: UiRect,
    width: Option<f32>,
    height: f32,
) -> Element {
    let p = &node.properties;
    // A node sized by its content keeps that size: when the bar is short of room
    // the block that fits its text is not squeezed until the text is cut off.
    let content_sized = p.width.is_none();
    let style = &p.style;
    // A node that grows, or wraps its text, has no height of its own unless it was given
    // one: the parent's free space or the wrapped text decides.
    let height_from_layout = p.height.is_none()
        && (style.grow.is_some_and(|grow| grow > 0.0) || style.wrap_text == Some(true));
    let sizing = SizeConstraints::new(
        width.map(Dimension::Points).unwrap_or(Dimension::Content),
        if height_from_layout {
            Dimension::Content
        } else {
            Dimension::Points(height)
        },
    );
    let flex = FlexItem {
        grow: style.grow.unwrap_or(0.0),
        // Icons occupy a smaller box than the surrounding status text row.
        align_self: style
            .align_self
            .map(align_of)
            .or((p.kind == Kind::Icon).then_some(Align::Center)),
        shrink: style
            .shrink
            .unwrap_or(if content_sized { 0.0 } else { 1.0 }),
        ..FlexItem::default()
    };
    let visibility = if p.visible {
        Visibility::Visible
    } else {
        Visibility::Collapsed
    };
    if node.motion.revision == 0 {
        return element
            .public_id(node.origin.public_id())
            .size_constraints(sizing)
            .flex_item(flex)
            .visibility(visibility)
            .overflow(Overflow::Clip);
    }
    // A node the extension moves, turns, scales or fades is a composited layer: the
    // host plays what was asked on the retained content, with no frame going back to
    // the extension and nothing laid out again. The layer takes the node's place in the
    // layout and the node sits in it unchanged.
    let motion = node.motion.clone();
    // Keyed by the node, so the state of the layer, which holds the clock, survives
    // every rebuild of what is around it.
    animated_compositing_layer(rect, move |layer: &mut LayerMotion| layer.0.apply(&motion))
        .key(format!("{}/motion", node.origin.public_id()))
        .public_id(node.origin.public_id())
        .size_constraints(sizing)
        .flex_item(flex)
        .visibility(visibility)
        .child(element.size_constraints(sizing).overflow(Overflow::Clip))
}

/// A block, row or column: a flex container with the node's text and children.
fn container_element(
    node: &Node,
    sink: &Sink,
    rect: UiRect,
    panel_style: VisualStyle,
    style: TextStyle,
    external: &str,
) -> Element {
    let p = &node.properties;
    let height = p.height.unwrap_or(28.0);
    let base = FlexLayout::default();
    let mut group = panel(rect, panel_style).layout(LayoutSpec::Flex(FlexLayout {
        axis: if p.kind == Kind::Column {
            Axis::Vertical
        } else {
            Axis::Horizontal
        },
        gap: p.gap,
        padding: EdgeInsets::all(p.padding),
        align: p.style.align_items.map_or(base.align, align_of),
        justify: p.style.justify.map_or(base.justify, justify_of),
        wrap: p.style.wrap_children.unwrap_or(base.wrap),
    }));
    if !external.is_empty() {
        group = group.child(
            text(
                UiRect::new(0.0, 0.0, 0.0, height),
                external.to_owned(),
                style,
            )
            .size_constraints(SizeConstraints::new(
                Dimension::Content,
                Dimension::Points(height),
            )),
        );
    }
    group.children(
        node.children
            .iter()
            .map(|child| render(child.clone(), sink.clone())),
    )
}

#[cfg(test)]
mod tests;
