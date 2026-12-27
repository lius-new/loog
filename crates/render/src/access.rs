//! What an application tells assistive technology about its controls.

use crate::style::Rect;
use std::fmt::Write;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Button,
    Checkbox,
    Radio,
    Switch,
    Slider,
    TextField,
    Text,
    Link,
    Tab,
    MenuItem,
    ListItem,
    ComboBox,
    ProgressBar,
    Image,
    Separator,
    Group,
    Dialog,
}

#[derive(Clone, PartialEq, Debug)]
pub struct AccessNode {
    pub id: u64,
    pub role: Role,
    pub name: String,
    /// Text in a field, or the position of a slider.
    pub value: Option<String>,
    /// For what can be ticked, switched or pressed in.
    pub checked: Option<bool>,
    /// For what opens and closes.
    pub expanded: Option<bool>,
    pub selected: bool,
    pub disabled: bool,
    pub focused: bool,
    /// Logical pixels.
    pub rect: Rect,
}

impl Role {
    /// The ARIA name of the role; `text` for plain text.
    pub fn aria(self) -> &'static str {
        match self {
            Role::Button => "button",
            Role::Checkbox => "checkbox",
            Role::Radio => "radio",
            Role::Switch => "switch",
            Role::Slider => "slider",
            Role::TextField => "textbox",
            Role::Text => "text",
            Role::Link => "link",
            Role::Tab => "tab",
            Role::MenuItem => "menuitem",
            Role::ListItem => "listitem",
            Role::ComboBox => "combobox",
            Role::ProgressBar => "progressbar",
            Role::Image => "img",
            Role::Separator => "separator",
            Role::Group => "group",
            Role::Dialog => "dialog",
        }
    }
}

fn quote(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// The description as JSON, for a host written in another language. Ids are
/// strings: they use all 64 bits.
pub fn to_json(nodes: &[AccessNode]) -> String {
    let mut out = String::from("[");
    let flag = |v: Option<bool>| v.map_or("null", |v| if v { "true" } else { "false" });
    for (i, n) in nodes.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "{{\"id\":\"{}\",\"role\":\"{}\",\"name\":", n.id, n.role.aria());
        quote(&mut out, &n.name);
        out.push_str(",\"value\":");
        match &n.value {
            Some(v) => quote(&mut out, v),
            None => out.push_str("null"),
        }
        let r = n.rect;
        let _ = write!(
            out,
            ",\"checked\":{},\"expanded\":{},\"selected\":{},\"disabled\":{},\"focused\":{},\"rect\":[{},{},{},{}]}}",
            flag(n.checked), flag(n.expanded), n.selected, n.disabled, n.focused, r.x, r.y, r.w, r.h
        );
    }
    out.push(']');
    out
}

/// What assistive technology asks a control to do.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Action {
    Invoke,
    Focus,
    SetValue(String),
}
