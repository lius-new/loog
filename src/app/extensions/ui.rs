use super::*;
use crate::domain::extension_ui::CursorStyle;
use crate::features::extensions::motion::{Animation, Ease, Motion, Prop, Smoothing, Track};
use crate::features::extensions::ui::{
    Alignment, Attachment, ButtonRole, CheckState, Control, ControlRole, Family, FlatNode, Kind,
    Listing, Origin, Payload, Properties, Relation, Role, Spread, Style, Surface, TextSize, Tint,
    Weight, Windowed,
};
use loog_extension_host::{
    UiCursor, UiEvent, UiEventPayload, UiKind, UiNode, UiParent, UiRelation, UiTarget,
};
use std::sync::Arc;

fn cursor_of(style: UiCursor) -> CursorStyle {
    match style {
        UiCursor::Default => CursorStyle::Default,
        UiCursor::Text => CursorStyle::Text,
        UiCursor::Pointer => CursorStyle::Pointer,
        UiCursor::Move => CursorStyle::Move,
        UiCursor::NotAllowed => CursorStyle::NotAllowed,
        UiCursor::Crosshair => CursorStyle::Crosshair,
        UiCursor::Wait => CursorStyle::Wait,
        UiCursor::ResizeHorizontal => CursorStyle::ResizeHorizontal,
        UiCursor::ResizeVertical => CursorStyle::ResizeVertical,
        UiCursor::ResizeDiagonalTopLeftBottomRight => CursorStyle::ResizeDiagonalTopLeftBottomRight,
        UiCursor::ResizeDiagonalTopRightBottomLeft => CursorStyle::ResizeDiagonalTopRightBottomLeft,
        UiCursor::ResizeColumn => CursorStyle::ResizeColumn,
        UiCursor::ResizeRow => CursorStyle::ResizeRow,
        UiCursor::ScrollAll => CursorStyle::ScrollAll,
    }
}

fn control_of(asked: loog_extension_host::UiControl) -> Control {
    use loog_extension_host::{ControlButton, ControlCheck, ControlRole as Asked};
    let role = match asked.role {
        Asked::Button(button) => ControlRole::Button(match button {
            ControlButton::Primary => ButtonRole::Primary,
            ControlButton::Destructive => ButtonRole::Destructive,
            ControlButton::Secondary => ButtonRole::Secondary,
            ControlButton::Compact => ButtonRole::Compact,
            ControlButton::Quiet => ButtonRole::Quiet,
        }),
        Asked::Checkbox(state) => ControlRole::Checkbox(match state {
            ControlCheck::Off => CheckState::Off,
            ControlCheck::On => CheckState::On,
            ControlCheck::Partial => CheckState::Partial,
        }),
        Asked::Switch(on) => ControlRole::Switch(on),
        Asked::Radio(on) => ControlRole::Radio(on),
        Asked::Badge => ControlRole::Badge,
        Asked::KeyCap => ControlRole::KeyCap,
        Asked::Progress(done) => ControlRole::Progress(done),
        Asked::Spinner => ControlRole::Spinner,
        Asked::Separator => ControlRole::Separator,
    };
    Control {
        role,
        enabled: asked.enabled,
    }
}

/// What the extension set through `loog:ui/style`, in the model the renderer reads.
fn style_of(asked: &loog_extension_host::UiStyle) -> Style {
    use loog_extension_host::{
        StyleAlign, StyleColor, StyleColorRole as R, StyleFamily, StyleJustify, StyleTextSize,
        StyleWeight,
    };
    let align = |value: StyleAlign| match value {
        StyleAlign::Start => Alignment::Start,
        StyleAlign::Center => Alignment::Center,
        StyleAlign::End => Alignment::End,
        StyleAlign::Stretch => Alignment::Stretch,
    };
    let tint = |value: &StyleColor| match value {
        StyleColor::Rgb(rgb) => Tint::Rgb(*rgb),
        StyleColor::Role(role) => Tint::Role(match role {
            R::Background => Role::Background,
            R::Panel => Role::Panel,
            R::Surface => Role::Surface,
            R::Foreground => Role::Foreground,
            R::MutedForeground => Role::MutedForeground,
            R::Border => Role::Border,
            R::Hover => Role::Hover,
            R::Selection => Role::Selection,
            R::SelectionForeground => Role::SelectionForeground,
            R::Accent => Role::Accent,
            R::AccentHover => Role::AccentHover,
            R::OnAccent => Role::OnAccent,
            R::Scrollbar => Role::Scrollbar,
            R::Warning => Role::Warning,
            R::Error => Role::Error,
        }),
    };
    Style {
        grow: asked.layout.grow,
        shrink: asked.layout.shrink,
        align_self: asked.layout.align_self.map(align),
        align_items: asked.layout.align_items.map(align),
        justify: asked.layout.justify.map(|value| match value {
            StyleJustify::Start => Spread::Start,
            StyleJustify::Center => Spread::Center,
            StyleJustify::End => Spread::End,
            StyleJustify::SpaceBetween => Spread::Between,
            StyleJustify::SpaceAround => Spread::Around,
            StyleJustify::SpaceEvenly => Spread::Evenly,
        }),
        wrap_children: asked.layout.wrap,
        family: asked.text.family.map(|value| match value {
            StyleFamily::Mono => Family::Mono,
            StyleFamily::Sans => Family::Sans,
        }),
        size: asked.text.size.map(|value| match value {
            StyleTextSize::Small => TextSize::Small,
            StyleTextSize::Normal => TextSize::Normal,
        }),
        weight: asked.text.weight.map(|value| match value {
            StyleWeight::Regular => Weight::Regular,
            StyleWeight::Semibold => Weight::Semibold,
            StyleWeight::Bold => Weight::Bold,
        }),
        wrap_text: asked.text.wrap,
        foreground: asked.colors.foreground.as_ref().map(tint),
        background: asked.colors.background.as_ref().map(tint),
    }
}

/// What the extension asked for one node, in the model the renderer plays.
fn motion_of(asked: &loog_extension_host::UiMotion) -> Motion {
    use loog_extension_host::{MotionDirection, MotionEasing, MotionProperty};
    let prop = |property: MotionProperty| match property {
        MotionProperty::Rotation => Prop::Rotation,
        MotionProperty::ScaleX => Prop::ScaleX,
        MotionProperty::ScaleY => Prop::ScaleY,
        MotionProperty::TranslateX => Prop::TranslateX,
        MotionProperty::TranslateY => Prop::TranslateY,
        MotionProperty::Opacity => Prop::Opacity,
    };
    let ease = |easing: &MotionEasing| match easing {
        MotionEasing::Linear => Ease::Linear,
        MotionEasing::CubicBezier((x1, y1, x2, y2)) => Ease::Bezier(*x1, *y1, *x2, *y2),
    };
    let mut motion = Motion {
        revision: asked.revision,
        started_at: asked.started_at,
        ..Default::default()
    };
    for (property, value) in &asked.resting {
        motion.resting[prop(*property).index()] = Some(*value);
    }
    for smoothing in &asked.smoothing {
        motion.smoothing[prop(smoothing.property).index()] = Some(Smoothing {
            duration_ms: smoothing.duration_ms,
            ease: ease(&smoothing.easing),
        });
    }
    motion.animation = asked.animation.as_ref().map(|(revision, animation)| {
        (
            *revision,
            Arc::new(Animation {
                tracks: animation
                    .tracks
                    .iter()
                    .map(|track| Track {
                        prop: prop(track.property),
                        keys: track
                            .keyframes
                            .iter()
                            .map(|key| (key.offset, key.value))
                            .collect(),
                        ease: ease(&track.easing),
                    })
                    .collect(),
                duration_ms: animation.duration_ms,
                delay_ms: animation.delay_ms,
                iterations: animation.iterations,
                alternate: matches!(animation.direction, MotionDirection::Alternate),
                hold: animation.hold,
            }),
        )
    });
    motion
}

impl ExtensionService {
    pub(super) fn ui_changed(
        &mut self,
        app: &mut AppState,
        id: &str,
        generation: u64,
        nodes: Vec<UiNode>,
    ) -> Vec<Effect> {
        if !self
            .packages
            .get(id)
            .is_some_and(|p| p.lifecycle.accepts(generation))
        {
            return vec![];
        }
        let public_ids: std::collections::HashMap<_, _> = nodes
            .iter()
            .map(|node| {
                (
                    node.node,
                    Origin {
                        owner: id.into(),
                        session: self.ui_session,
                        generation,
                        node: node.node,
                        id: node.description.id.clone().into(),
                    }
                    .public_id(),
                )
            })
            .collect();
        let nodes: Vec<FlatNode> = nodes
            .into_iter()
            .map(|node| flat_node(node, &public_ids))
            .collect();
        let events = app
            .extension_widgets
            .replace(self.ui_session, id.into(), generation, nodes);
        let mut effects = vec![];
        for (origin, payload) in events {
            effects.extend(self.queue_ui_event(origin, payload));
        }
        effects
    }
    pub fn ui_event(&mut self, app: &AppState, origin: Origin, payload: Payload) -> Vec<Effect> {
        if origin.session != self.ui_session || !app.extension_widgets.owns(&origin) {
            return vec![];
        }
        self.queue_ui_event(origin, payload)
    }
    fn queue_ui_event(&mut self, origin: Origin, payload: Payload) -> Vec<Effect> {
        if !self
            .packages
            .get(origin.owner.as_ref())
            .is_some_and(|p| p.lifecycle.accepts(origin.generation))
        {
            return vec![];
        }
        if let Payload::Component { action, value } = &payload {
            return vec![Effect::Submit(Job::Component {
                id: origin.owner.to_string(),
                generation: origin.generation,
                node: origin.node,
                action: (*action).to_owned(),
                value: value.clone(),
            })];
        }
        let rows = match payload {
            Payload::Range(first, last) => Some(RowsInput::Range { first, last }),
            Payload::Selected(index) => Some(RowsInput::Selected { index }),
            Payload::Activated(index) => Some(RowsInput::Activated { index }),
            _ => None,
        };
        if let Some(event) = rows {
            // Rows are read by polling, and the host coalesces ranges; no queue here.
            return vec![Effect::Submit(Job::Rows {
                id: origin.owner.to_string(),
                generation: origin.generation,
                node: origin.node,
                event,
            })];
        }
        let canvas = match payload {
            Payload::Pointer {
                x,
                y,
                phase,
                button,
            } => Some(CanvasInput::Pointer {
                x,
                y,
                phase,
                button,
            }),
            Payload::Wheel(x, y) => Some(CanvasInput::Wheel { x, y }),
            _ => None,
        };
        if let Some(event) = canvas {
            return vec![Effect::Submit(Job::Canvas {
                id: origin.owner.to_string(),
                generation: origin.generation,
                node: origin.node,
                event,
            })];
        }
        let payload = match payload {
            Payload::Click => UiEventPayload::Click,
            Payload::Input(text) if text.len() <= 4096 => UiEventPayload::Input(text),
            Payload::Input(_) => return vec![],
            Payload::Selection(range) => {
                UiEventPayload::Selection(loog_extension_host::ByteRange {
                    start: range.start as u64,
                    end: range.end as u64,
                })
            }
            Payload::Visibility(visible) => UiEventPayload::Visibility(visible),
            Payload::Focus(focused) => UiEventPayload::Focus(focused),
            Payload::Range(..)
            | Payload::Selected(_)
            | Payload::Activated(_)
            | Payload::Pointer { .. }
            | Payload::Wheel(..)
            | Payload::Component { .. } => return vec![],
        };
        let entry = self
            .ui_events
            .entry(origin.owner.to_string())
            .or_insert_with(|| (origin.generation, Arc::default()));
        if entry.0 != origin.generation {
            *entry = (origin.generation, Arc::default());
        }
        let mut queue = entry.1.lock().unwrap();
        let notify = queue.is_empty();
        // Continuous state events are coalesced. Clicks remain ordered; the
        // bounded queue also covers a guest temporarily slower than UI input.
        if !matches!(payload, UiEventPayload::Click) {
            let kind = std::mem::discriminant(&payload);
            queue.retain(|event| {
                event.node != origin.node || std::mem::discriminant(&event.payload) != kind
            });
        }
        if queue.len() >= 512 {
            queue.remove(0);
        }
        queue.push(UiEvent {
            node: origin.node,
            id: origin.public_id().to_string(),
            payload,
        });
        drop(queue);
        if notify {
            vec![Effect::Submit(Job::UiEvents {
                id: origin.owner.to_string(),
                generation: origin.generation,
                events: entry.1.clone(),
            })]
        } else {
            vec![]
        }
    }
}

/// The flat form of one widget node: where it attaches, its properties and motion.
fn flat_node(node: UiNode, public_ids: &std::collections::HashMap<u64, Arc<str>>) -> FlatNode {
    let p = node.description;
    let attachment = match node.placement {
        Some(placement) => {
            let target = match placement.target {
                UiTarget::PublicId(target) => Some(target.into()),
                UiTarget::Node(target) => public_ids.get(&target).cloned(),
            };
            target.map_or(Attachment::Detached, |target| Attachment::Relative {
                target,
                relation: match placement.relation {
                    UiRelation::Before => Relation::Before,
                    UiRelation::After => Relation::After,
                    UiRelation::Append => Relation::Append,
                },
                order: placement.order,
            })
        }
        None if matches!(&node.parent, UiParent::Mount(name) if name == "ui.detached") => {
            Attachment::Detached
        }
        // COMPAT(legacy-ui-mount): Old statusbar roots have no placement metadata.
        // New roots use Detached/Relative; owned children still take this branch.
        // Remove the legacy root fallback when mount support ends, preserving
        // owned-child handling. No removal version has been scheduled.
        None => Attachment::Legacy,
    };
    let attachment = if let Some(shared) = node.shared {
        Attachment::Shared {
            key: shared.key.into(),
            contexts: shared.contexts,
            priority: shared.priority,
            placement: Box::new(attachment),
        }
    } else {
        attachment
    };
    FlatNode {
        node: node.node,
        attachment,
        parent: match node.parent {
            UiParent::Node(id) => Some(id),
            UiParent::Mount(_) => None,
        },
        properties: Properties {
            id: p.id.into(),
            kind: match p.kind {
                UiKind::Block => Kind::Block,
                UiKind::Text => Kind::Text,
                UiKind::Icon => Kind::Icon,
                UiKind::Button => Kind::Button,
                UiKind::Row => Kind::Row,
                UiKind::Column => Kind::Column,
                UiKind::TextInput => Kind::TextInput,
            },
            text: p.text,
            icon: p.icon.map(Into::into),
            foreground: p.foreground,
            background: p.background,
            width: p.width,
            height: p.height,
            padding: p.padding,
            gap: p.gap,
            visible: p.visible,
            label: p.label,
            cursor: node.cursor.map(cursor_of),
            style: node.style.as_ref().map(style_of).unwrap_or_default(),
            control: node.control.map(control_of),
            component: node.component,
            list: Listing {
                windowed: node.rows.map(|rows| Windowed {
                    count: rows.count,
                    row_height: rows.row_height,
                    selected: rows.selected,
                }),
                row: node.row,
                scroll: node.scroll.map(|scroll| scroll.content_height),
                canvas: node.canvas.map(|canvas| Surface {
                    width: canvas.width,
                    height: canvas.height,
                    revision: canvas.revision,
                    bgra: canvas.frame,
                }),
            },
        },
        motion: motion_of(&node.motion),
    }
}
