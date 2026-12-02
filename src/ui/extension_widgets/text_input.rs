//! Connects a focused, plugin-drawn editable control to the window's text input.
use crate::domain::extension_ui::{TextEdit, TextInputTarget};
use lgui::core::{KeyboardEvent, LogicalKey, SemanticRole, Semantics, UiElement, UiEventContext};
use lgui::prelude::{Element, UiRect};
use std::sync::{Arc, Mutex};

const MAX_TEXT_BYTES: usize = 8192;
type Dispatch = Arc<dyn Fn(TextEdit) -> bool + Send + Sync>;

/// Lives with the plugin surface, independently of its rendered frames.
#[derive(Clone, Default)]
pub(crate) struct TextInputSession(Arc<Mutex<Option<Arc<str>>>>);

impl TextInputSession {
    pub(crate) fn reset(&self) -> bool {
        self.0.lock().unwrap().take().is_some()
    }
}

#[derive(Clone)]
pub(crate) struct TextInputBinding {
    id: Arc<str>,
    label: Arc<str>,
    caret: UiRect,
    session: TextInputSession,
    dispatch: Dispatch,
}

impl TextInputBinding {
    /// The adapter maps the control's caret to logical window coordinates.
    pub(crate) fn new(
        target: &TextInputTarget,
        caret: UiRect,
        session: TextInputSession,
        dispatch: Dispatch,
    ) -> Self {
        Self {
            id: target.id.as_str().into(),
            label: target.label.as_deref().unwrap_or(&target.id).into(),
            caret,
            session,
            dispatch,
        }
    }

    pub(crate) fn describe(&self, node: UiElement) -> UiElement {
        node.semantics(Semantics::new(SemanticRole::TextInput).name(self.label.as_ref()))
            .ime_cursor_rect(self.caret)
    }

    pub(crate) fn bind(&self, element: Element) -> Element {
        let commit = self.clone();
        let preedit = self.clone();
        let end = self.clone();
        let blur = self.clone();
        element
            .on_input(move |cx, text| {
                commit.clear_composition();
                if !text.is_empty() {
                    (commit.dispatch)(TextEdit::Commit(bounded(text).to_owned()));
                }
                cx.stop_propagation();
            })
            .on_composition_update(move |cx, text, cursor| {
                if text.is_empty() {
                    preedit.cancel();
                } else {
                    let text = bounded(text);
                    let cursor = cursor.filter(|range| text.get(range.clone()).is_some());
                    if (preedit.dispatch)(TextEdit::Preedit {
                        text: text.to_owned(),
                        cursor,
                    }) {
                        *preedit.session.0.lock().unwrap() = Some(preedit.id.clone());
                    }
                }
                cx.stop_propagation();
            })
            .on_composition_end(move |cx| {
                end.cancel();
                cx.stop_propagation();
            })
            .on_blur(move |_| blur.cancel())
    }

    /// Editing shortcuts stay with the surface. Printable keys produce an input event,
    /// and keys involved in composition stay with the system input method.
    pub(crate) fn handles_key(&self, cx: &mut UiEventContext, key: &KeyboardEvent) -> bool {
        if key.is_composing || self.session.0.lock().unwrap().as_deref() == Some(self.id.as_ref()) {
            cx.prevent_default();
            cx.stop_propagation();
            return true;
        }
        if is_text_key(key) {
            cx.stop_propagation();
            return true;
        }
        false
    }

    fn clear_composition(&self) -> bool {
        let mut current = self.session.0.lock().unwrap();
        if current.as_deref() == Some(self.id.as_ref()) {
            current.take();
            true
        } else {
            false
        }
    }

    fn cancel(&self) {
        if self.clear_composition() {
            (self.dispatch)(TextEdit::Cancel);
        }
    }
}

fn is_text_key(event: &KeyboardEvent) -> bool {
    let modifiers = event.modifiers;
    if modifiers.meta() || (modifiers.ctrl() && !modifiers.alt()) {
        return false;
    }
    matches!(&event.key, LogicalKey::Character(_))
}

fn bounded(text: &str) -> &str {
    &text[..text.floor_char_boundary(MAX_TEXT_BYTES)]
}
