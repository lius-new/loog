//! A file-preview surface presents immutable pixels and forwards input.
use crate::domain::extension_ui::CursorStyle;
use crate::domain::preview::{Event, Frame, Viewport};
use crate::ui::extension_widgets::native_cursor;
use crate::ui::extension_widgets::text_input::TextInputBinding;
use crate::ui::theme;
use lgui::core::{
    EventPolicy, ImageFit, LogicalKey, PhysicalSize, PointerButton, SemanticRole, Semantics,
    UiElement, UiFocusHandle, UiId, UiImageSource, WheelUnit,
};
use lgui::prelude::{Element, TextAlign, UiRect, VisualStyle, text};
use std::sync::Arc;

type SendInput = Arc<dyn Fn(Event) -> bool + Send + Sync>;

/// The framebuffer the preview shows: its cache key, revision and latest frame.
pub(crate) struct Pixels<'a> {
    pub key: &'a str,
    pub revision: u64,
    pub frame: Option<&'a Frame>,
}

/// How the pointer and text selection reach the preview.
pub(crate) struct Pointing {
    pub text_input: Option<TextInputBinding>,
    pub cursor: CursorStyle,
}

pub(crate) fn render(
    rect: UiRect,
    id: UiId,
    focus: UiFocusHandle,
    viewport: Viewport,
    pixels: Pixels<'_>,
    pointing: Pointing,
    send: SendInput,
) -> Element {
    let Pixels {
        key: pixels_key,
        revision,
        frame,
    } = pixels;
    let Pointing { text_input, cursor } = pointing;
    let pixels_id = UiId::owned(format!("{}.pixels", id.as_str()));
    let root = preview_root(rect, id, focus, viewport, text_input, cursor, send);
    let Some(frame) = frame else {
        let mut style = theme::sans(theme::c().text_muted, theme::UI_SIZE);
        style.align = TextAlign::Center;
        let center = rect.top + rect.height() / 2.0;
        return root.child(text(
            UiRect::new(rect.left, center - 12.0, rect.right, center + 12.0),
            "Opening preview…",
            style,
        ));
    };
    let source = UiImageSource::pixels(
        pixels_key,
        revision,
        PhysicalSize::new(frame.viewport.width as i32, frame.viewport.height as i32),
        frame.bgra.clone(),
    )
    .expect("preview transport validated the framebuffer");
    let request = crate::ui::image_rendering::image(source)
        .cache_policy(lgui::memory::ImageCachePolicy::WhileVisible)
        .namespace("file-preview");
    root.child(Element::new(move |_| {
        UiElement::requested_image(pixels_id, rect, request, ImageFit::Fill)
    }))
}

/// The surface: pointer, wheel and key events go to the preview as input events.
fn preview_root(
    rect: UiRect,
    id: UiId,
    focus: UiFocusHandle,
    viewport: Viewport,
    text_input: Option<TextInputBinding>,
    cursor: CursorStyle,
    send: SendInput,
) -> Element {
    let input = move |point: lgui::core::Point, button, phase| Event::Pointer {
        x: (point.x - rect.left) * viewport.width as f32 / rect.width(),
        y: (point.y - rect.top) * viewport.height as f32 / rect.height(),
        button,
        phase,
        // The owner of the callback adds the modifiers it knows to be held.
        held: Default::default(),
    };
    let down = send.clone();
    let up = send.clone();
    let motion = send.clone();
    let wheel = send.clone();
    let semantics = text_input.clone();
    let text_keys = text_input.clone();
    let root = Element::new(move |cx| {
        let surface = UiElement::panel(id, rect, VisualStyle::filled(theme::c().bg))
            .semantics(Semantics::new(SemanticRole::Group).name("File preview"))
            .children(cx.children);
        match semantics {
            Some(binding) => binding.describe(surface),
            None => surface,
        }
    })
    .event_policy(EventPolicy::INTERACTIVE)
    .cursor(native_cursor(cursor))
    .on_pointer_down_with_button(move |context, pointer, button| {
        let button = match button {
            PointerButton::Left => Some("primary"),
            PointerButton::Right => Some("secondary"),
            PointerButton::Middle => Some("middle"),
            _ => None,
        };
        focus.focus();
        if down(input(pointer.point, button, "down")) {
            context.stop_propagation();
        }
    })
    .on_pointer_up(move |context, pointer| {
        if up(input(pointer.point, None, "up")) {
            context.stop_propagation();
        }
    })
    .on_pointer_move(move |_, pointer| {
        motion(input(pointer.point, None, "move"));
    })
    .on_wheel(move |context, delta| {
        let unit = if delta.unit == WheelUnit::Lines {
            36.0
        } else {
            1.0
        };
        if wheel(Event::Wheel {
            x: delta.x * unit,
            y: delta.y * unit,
            ctrl: delta.modifiers.ctrl(),
            meta: delta.modifiers.meta(),
        }) {
            context.stop_propagation();
        }
    })
    .on_key_down(move |context, input| {
        if text_keys
            .as_ref()
            .is_some_and(|binding| binding.handles_key(context, input))
            || input.is_composing
        {
            return;
        }
        let key = match &input.key {
            LogicalKey::Named(key) => format!("{key:?}"),
            LogicalKey::Character(key) => key.to_string(),
        };
        if key.len() <= 128
            && send(Event::Key {
                key,
                ctrl: input.modifiers.ctrl(),
                shift: input.modifiers.shift(),
                alt: input.modifiers.alt(),
                meta: input.modifiers.meta(),
            })
        {
            context.prevent_default();
            context.stop_propagation();
        }
    });
    let root = match text_input {
        Some(binding) => binding.bind(root),
        None => root,
    };
    root
}
