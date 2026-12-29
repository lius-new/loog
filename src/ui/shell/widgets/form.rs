//! The components a person fills in. The library keeps what is in them, so
//! what an extension gives is written there when it changes, and what the
//! person makes of it is read back and told to the extension.

use super::components::{icon, variant, Done};
use super::agent;
use super::nav;
use super::popup;
use loog_extension_host::components::{day, month, Addon as Set, Choice, Component};
use loog_render::{Canvas, Rect};
use loog_ui::core::{part, Id, Ui};
use loog_ui::forms::{self, Addon, ButtonStyle, CalendarStyle, Entry, Item, Tick};
use serde_json::{json, Value};

/// What a component was last given and last found to hold.
pub(super) struct Held {
    kind: std::mem::Discriminant<Component>,
    given: Value,
    known: Value,
    /// Told since the extension last gave a value of its own: one of these
    /// given back is an echo, which must not undo what was done since.
    told: Vec<Value>,
}

/// How many told values are remembered as possible echoes.
const ECHOES: usize = 16;

/// Writes what `component` was given into the library when that is new.
/// Returns what the person had changed it to before then.
pub(super) fn give(held: &mut Option<Held>, ui: &mut Ui, id: Id, component: &Component) -> Option<Value> {
    let given = given(component)?;
    let kind = std::mem::discriminant(component);
    match held {
        Some(held) if held.kind == kind => {
            let changed = take(held, ui, id, component);
            if held.given != given {
                if !held.told.contains(&given) {
                    write(ui, id, component, &given);
                    held.known = read(ui, id, component);
                    held.told.clear();
                }
                held.given = given;
            }
            changed
        }
        _ => {
            write(ui, id, component, &given);
            let known = read(ui, id, component);
            *held = Some(Held { kind, given, known, told: Vec::new() });
            None
        }
    }
}

/// What the person has changed `component` to since it was last looked at.
pub(super) fn take(held: &mut Held, ui: &mut Ui, id: Id, component: &Component) -> Option<Value> {
    let now = read(ui, id, component);
    if now == held.known {
        return None;
    }
    held.known = now.clone();
    if held.told.len() == ECHOES {
        held.told.remove(0);
    }
    held.told.push(now.clone());
    Some(now)
}

/// The value an extension gave, in the form it is read back in.
fn given(component: &Component) -> Option<Value> {
    use Component as C;
    Some(match component {
        C::Checkbox { checked, .. } | C::Switch { checked, .. } | C::Toggle { checked, .. } => json!(checked),
        C::RadioGroup { selected, .. } => json!(selected),
        C::ToggleGroup { selected, multiple, .. } => {
            let mut selected = selected.clone();
            selected.sort_unstable();
            selected.dedup();
            if !multiple && selected.is_empty() {
                selected.push(0);
            }
            json!(selected)
        }
        C::Slider { values, .. } => json!(values),
        C::Input { value, .. }
        | C::Textarea { value, .. }
        | C::InputGroup { value, .. }
        | C::InputOtp { value, .. }
        | C::Field { value, .. } => json!(value),
        C::Select { selected, .. } | C::NativeSelect { selected, .. } => json!(selected),
        C::Combobox { selected, .. } => {
            let mut selected = selected.clone();
            selected.sort_unstable();
            selected.dedup();
            json!(selected)
        }
        C::Calendar { selected, .. } | C::DatePicker { selected, .. } => {
            let days: Vec<String> = selected.iter().filter_map(|d| days(d)).map(forms::format_date).collect();
            json!(days)
        }
        C::Tabs { selected, .. } => json!(selected),
        C::Pagination { page, .. } => json!(page),
        C::Accordion { open, .. } => {
            let mut open = open.clone();
            open.sort_unstable();
            open.dedup();
            json!(open)
        }
        C::Collapsible { open, .. } => json!(open),
        C::Carousel { index, .. } => json!(index),
        C::Resizable { split, .. } => json!(split.round() as u32),
        C::Sidebar { selected, .. } => json!(selected),
        C::FileTree { selected, .. } => json!(selected),
        C::ModelSelector { model, effort, .. } | C::PromptInput { model, effort, .. } => json!([model, effort]),
        // None chosen to begin with.
        C::DataTable { .. } => json!([]),
        _ => return None,
    })
}

fn days(text: &str) -> Option<i32> {
    day(text).map(|(year, month, day)| forms::days(year, month, day))
}

fn calendar_of(id: Id, component: &Component) -> Id {
    match component {
        Component::DatePicker { .. } => part(id, 110),
        _ => id,
    }
}

fn write(ui: &mut Ui, id: Id, component: &Component, value: &Value) {
    use Component as C;
    let numbers = || value.as_array().into_iter().flatten().filter_map(Value::as_u64);
    let bits = || numbers().fold(0u32, |mask, at| mask | 1 << at);
    match component {
        C::Checkbox { .. } | C::Switch { .. } | C::Toggle { .. } => ui.set_flag(id, value == &json!(true)),
        C::RadioGroup { .. } => ui.set_number(id, value.as_u64().unwrap_or(0) as f32),
        C::ToggleGroup { multiple, .. } => {
            let stored = if *multiple { bits() } else { numbers().next().unwrap_or(0) as u32 };
            ui.set_number(id, stored as f32);
        }
        C::Slider { .. } => {
            for (at, v) in value.as_array().into_iter().flatten().enumerate() {
                ui.set_number(part(id, at), v.as_f64().unwrap_or(0.0) as f32);
            }
        }
        C::Input { .. } | C::Textarea { .. } | C::InputGroup { .. } | C::InputOtp { .. } | C::Field { .. } => {
            ui.set_text(id, value.as_str().unwrap_or_default());
        }
        C::Select { .. } | C::NativeSelect { .. } => {
            ui.set_number(part(id, 101), value.as_u64().map_or(0, |at| at + 1) as f32);
        }
        C::Combobox { multiple, .. } => {
            let stored = if *multiple { bits() } else { numbers().next().map_or(0, |at| at as u32 + 1) };
            ui.set_number(part(id, 101), stored as f32);
        }
        C::Calendar { month: shown, .. } | C::DatePicker { month: shown, .. } => {
            let calendar = calendar_of(id, component);
            let mut chosen = value.as_array().into_iter().flatten().filter_map(|d| d.as_str().and_then(days));
            for slot in [201, 202] {
                ui.set_number(part(calendar, slot), chosen.next().unwrap_or(0) as f32);
            }
            if let Some((year, month)) = month(shown) {
                ui.set_number(part(calendar, 200), (year * 12 + month as i32 - 1) as f32);
            }
        }
        C::Tabs { .. } | C::Pagination { .. } | C::Carousel { .. } => {
            ui.set_number(id, value.as_u64().unwrap_or(0) as f32);
        }
        C::Accordion { items, .. } => {
            for at in 0..items.len() {
                ui.set_flag(part(id, at), numbers().any(|open| open == at as u64));
            }
        }
        C::Collapsible { .. } => ui.set_flag(id, value == &json!(true)),
        C::Resizable { vertical, .. } => ui.set_number(id, nav::stored(*vertical, value.as_f64().unwrap_or(50.0) as f32)),
        C::Sidebar { .. } => ui.set_text(id, value.as_str().unwrap_or_default()),
        C::FileTree { .. } => ui.set_text(part(id, 1), value.as_str().unwrap_or_default()),
        C::ModelSelector { .. } | C::PromptInput { .. } => {
            for (at, group) in agent::groups(id).iter().enumerate() {
                ui.set_number(loog_ui::core::id(group), value[at].as_u64().unwrap_or(0) as f32);
            }
        }
        C::DataTable { rows, .. } => {
            for at in 0..rows.len() {
                ui.set_flag(part(id, 1000 + at), false);
            }
        }
        _ => {}
    }
}

fn read(ui: &mut Ui, id: Id, component: &Component) -> Value {
    use Component as C;
    let of = |mask: u32| (0..32).filter(|at| mask & (1 << at) != 0).collect::<Vec<u32>>();
    match component {
        C::Checkbox { .. } | C::Switch { .. } | C::Toggle { .. } => json!(ui.flag(id)),
        C::RadioGroup { .. } => json!(ui.number(id) as u32),
        C::ToggleGroup { multiple, .. } => {
            let stored = ui.number(id) as u32;
            json!(if *multiple { of(stored) } else { vec![stored] })
        }
        C::Slider { values, .. } => {
            let now: Vec<f32> = (0..values.len()).map(|at| ui.number(part(id, at))).collect();
            json!(now)
        }
        C::Input { .. } | C::Textarea { .. } | C::InputGroup { .. } | C::InputOtp { .. } | C::Field { .. } => {
            json!(ui.text(id))
        }
        C::Select { .. } | C::NativeSelect { .. } => {
            json!((ui.number(part(id, 101)) as u32).checked_sub(1))
        }
        C::Combobox { multiple, .. } => {
            let stored = ui.number(part(id, 101)) as u32;
            json!(if *multiple { of(stored) } else { stored.checked_sub(1).into_iter().collect() })
        }
        C::Calendar { .. } | C::DatePicker { .. } => {
            let (from, to) = forms::chosen(ui, calendar_of(id, component));
            let days: Vec<String> = from.into_iter().chain(to).map(forms::format_date).collect();
            json!(days)
        }
        C::Tabs { .. } | C::Carousel { .. } => json!(ui.number(id) as u32),
        C::Pagination { .. } => json!((ui.number(id) as u32).max(1)),
        C::Accordion { items, .. } => {
            let open: Vec<usize> = (0..items.len()).filter(|at| ui.flag(part(id, *at))).collect();
            json!(open)
        }
        C::Collapsible { .. } => json!(ui.flag(id)),
        C::Resizable { vertical, .. } => {
            let stored = ui.number_or(id, 50.0);
            json!(nav::stored(*vertical, stored).round() as u32)
        }
        C::Sidebar { .. } => json!(ui.text(id)),
        C::FileTree { .. } => json!(ui.text(part(id, 1))),
        C::ModelSelector { .. } | C::PromptInput { .. } => {
            json!(agent::groups(id).map(|group| ui.number(loog_ui::core::id(&group)) as usize))
        }
        C::DataTable { rows, .. } => {
            let chosen: Vec<usize> = (0..rows.len()).filter(|at| ui.flag(part(id, 1000 + at))).collect();
            json!(chosen)
        }
        _ => Value::Null,
    }
}

fn items(options: &[Choice]) -> Vec<Item<'_>> {
    options
        .iter()
        .map(|o| match () {
            _ if o.separator => Item::Separator,
            _ if o.heading => Item::Heading(&o.text),
            _ if o.disabled => Item::Disabled(&o.text),
            _ => Item::Option(&o.text),
        })
        .collect()
}

/// The popups a component opens, for the window to give them its events.
pub(super) fn lists(id: Id, component: &Component) -> Vec<Id> {
    use Component as C;
    // The month and year lists of a calendar.
    let dropdowns = |calendar| [part(calendar, 205), part(calendar, 206)];
    match component {
        C::Select { .. } | C::NativeSelect { .. } | C::Combobox { .. } => vec![id],
        C::Calendar { .. } => dropdowns(id).to_vec(),
        C::DatePicker { .. } => [id].into_iter().chain(dropdowns(part(id, 110))).collect(),
        C::NavigationMenu { entries } => (0..entries.len()).map(|at| part(id, at)).collect(),
        C::ModelSelector { .. } => vec![part(id, 1), part(id, 2)],
        C::PromptInput { .. } => vec![part(part(id, 3), 1), part(part(id, 3), 2)],
        _ if popup::opens(component).is_some() => popup::opens(component).map_or_else(Vec::new, |opens| opens(id)),
        _ => Vec::new(),
    }
}

/// The things set into an input group. Its buttons are added to `buttons`.
fn addons<'a>(id: Id, set: &'a [Set], buttons: &mut Vec<Id>) -> Vec<Addon<'a>> {
    set.iter()
        .map(|addon| match addon {
            Set::Icon { icon: sign } => Addon::Icon(icon(*sign)),
            Set::Text { text } => Addon::Text(text),
            Set::Keys { text } => Addon::Keys(text),
            Set::Spinner => Addon::Spinner,
            Set::Button { text } => {
                let button = part(id, 20 + buttons.len());
                buttons.push(button);
                Addon::Button(button, text)
            }
        })
        .collect()
}

fn button_style(component: &Component) -> ButtonStyle {
    match component {
        Component::Button { variant: look, icon: sign, disabled, loading, .. } => ButtonStyle {
            variant: variant(*look),
            icon: sign.map(icon),
            disabled: *disabled,
            loading: *loading,
            ..Default::default()
        },
        _ => ButtonStyle::default(),
    }
}

fn tick<'a>(description: &'a str, disabled: bool, invalid: bool, card: bool, small: bool) -> Tick<'a> {
    Tick { description, disabled, invalid, card, small }
}

pub(super) fn size(canvas: &mut Canvas<'_>, component: &Component) -> (f32, f32) {
    use Component as C;
    let wide = |canvas: &mut Canvas<'_>, text: &str| canvas.text_width(13.0, text) + 32.0;
    let stacked = |count: usize, height: f32| count as f32 * (height + 8.0);
    match component {
        C::Button { text, .. } => (forms::button_width(canvas, text, button_style(component)), 32.0),
        C::ButtonGroup { labels, vertical } => {
            let widths: Vec<f32> = labels.iter().map(|l| wide(canvas, l)).collect();
            if *vertical {
                (widths.iter().copied().fold(0.0, f32::max), 36.0 * labels.len() as f32)
            } else {
                (widths.iter().sum(), 36.0)
            }
        }
        C::Checkbox { description, card, .. } | C::Switch { description, card, .. } => {
            (280.0, forms::tick_height(tick(description, false, false, *card, false)))
        }
        C::RadioGroup { items, card, .. } => {
            let height = items.iter().map(|i| forms::tick_height(tick(&i.description, false, false, *card, false)) + 8.0);
            (280.0, height.sum())
        }
        C::Toggle { text, .. } => (wide(canvas, text).max(36.0), 36.0),
        C::ToggleGroup { items, vertical, .. } => {
            if *vertical {
                (160.0, stacked(items.len(), 36.0))
            } else {
                (items.iter().map(|i| wide(canvas, &i.text).max(40.0)).sum(), 36.0)
            }
        }
        C::Slider { vertical, .. } => {
            if *vertical {
                (24.0, 160.0)
            } else {
                (240.0, 24.0)
            }
        }
        C::Input { .. } => (280.0, 36.0),
        C::Textarea { .. } => (280.0, 80.0),
        C::InputGroup { top, bottom, .. } => {
            let extra = [top, bottom].iter().filter(|t| !t.is_empty()).count() as f32;
            (320.0, 40.0 + 22.0 * extra)
        }
        C::InputOtp { length, group, .. } => {
            let groups = length.div_ceil(if *group == 0 { *length } else { *group });
            (*length as f32 * 44.0 - 8.0 + 16.0 * (groups - 1) as f32, 40.0)
        }
        C::Select { .. } | C::NativeSelect { .. } | C::Combobox { .. } | C::DatePicker { .. } => (240.0, 36.0),
        C::Field { description, error, .. } => {
            let notes = [description, error].iter().filter(|t| !t.is_empty()).count() as f32;
            (320.0, 66.0 + 20.0 * notes)
        }
        C::Fieldset { .. } => (320.0, 40.0),
        C::Calendar { .. } => forms::CALENDAR,
        _ => (240.0, 32.0),
    }
}

/// Draws `component` in `r`. Returns what was pressed, if anything.
pub(super) fn draw(canvas: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, component: &Component) -> Option<Done> {
    use Component as C;
    let plain = |action| Some((action, "null".to_owned()));
    let nth = |action, index: usize| Some((action, index.to_string()));
    match component {
        C::Button { text, .. } => {
            let style = button_style(component);
            let width = forms::button_width(canvas, text, style).min(r.w);
            if forms::button(canvas, ui, id, Rect::new(r.x, r.y, width, r.h.min(32.0)), text, style) {
                return plain("press");
            }
        }
        C::ButtonGroup { labels, vertical } => {
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            return forms::button_group(canvas, ui, id, r, &labels, *vertical).and_then(|at| nth("press", at));
        }
        C::Checkbox { text, description, disabled, invalid, card, .. } => {
            forms::checkbox(canvas, ui, id, r, text, tick(description, *disabled, *invalid, *card, false));
        }
        C::Switch { text, description, disabled, invalid, card, small, .. } => {
            forms::switch(canvas, ui, id, r, text, tick(description, *disabled, *invalid, *card, *small));
        }
        C::RadioGroup { items, disabled, card, .. } => {
            let items: Vec<(&str, &str)> = items.iter().map(|i| (i.text.as_str(), i.description.as_str())).collect();
            forms::radio_group(canvas, ui, id, r, &items, tick("", *disabled, false, *card, false));
        }
        C::Toggle { name, text, outline, icon: sign, disabled, .. } => {
            let style = forms::ToggleStyle {
                outline: *outline,
                size: Default::default(),
                icon: sign.map(icon),
                disabled: *disabled,
            };
            let width = size(canvas, component).0.min(r.w);
            forms::toggle(canvas, ui, id, Rect::new(r.x, r.y, width, r.h.min(36.0)), name, text, style);
        }
        C::ToggleGroup { items, multiple, outline, joined, vertical, disabled, .. } => {
            let items: Vec<_> = items.iter().map(|i| (i.text.as_str(), i.icon.map(icon))).collect();
            let group = forms::Group {
                multiple: *multiple,
                outline: *outline,
                joined: *joined,
                vertical: *vertical,
                disabled: *disabled,
            };
            forms::toggle_group(canvas, ui, id, r, &items, group);
        }
        C::Slider { name, values, min, max, step, vertical, disabled } => {
            let ids: Vec<Id> = (0..values.len()).map(|at| part(id, at)).collect();
            let range = forms::Range { min: *min, max: *max, step: *step, vertical: *vertical, disabled: *disabled };
            // Room for the thumbs at both ends.
            forms::slider(canvas, ui, &ids, name, r.inset(10.0_f32.min(r.w * 0.5).min(r.h * 0.5)), range);
        }
        C::Input { name, placeholder, disabled, invalid, secret, .. } => {
            let entry = Entry {
                name,
                placeholder,
                disabled: *disabled,
                invalid: *invalid,
                secret: *secret,
                ..Default::default()
            };
            forms::input(canvas, ui, id, r, entry);
        }
        C::Textarea { name, placeholder, disabled, invalid, .. } => {
            let entry = Entry { name, placeholder, disabled: *disabled, invalid: *invalid, ..Default::default() };
            forms::textarea(canvas, ui, id, r, entry);
        }
        C::InputGroup { name, placeholder, start, end, top, bottom, .. } => {
            let mut buttons = Vec::new();
            let (start, end) = (addons(id, start, &mut buttons), addons(id, end, &mut buttons));
            let entry = Entry { name, placeholder, ..Default::default() };
            forms::input_group(canvas, ui, id, r, entry, &start, &end, (top, bottom));
            // Numbered in the order they were given, those before the text first.
            return buttons.iter().position(|b| ui.fired(*b)).and_then(|at| nth("press", at));
        }
        C::InputOtp { name, length, group, digits, .. } => {
            let filter = if *digits { loog_ui::core::Filter::Digits } else { Default::default() };
            let group = if *group == 0 { *length } else { *group };
            forms::input_otp(canvas, ui, id, r, *length, group, Entry { name, filter, ..Default::default() });
        }
        C::Select { name, placeholder, options, disabled, .. } => {
            let entry = Entry { disabled: *disabled, ..Default::default() };
            forms::select(canvas, ui, id, r, name, placeholder, &items(options), entry);
        }
        C::NativeSelect { name, options, disabled, .. } => {
            let entry = Entry { disabled: *disabled, ..Default::default() };
            forms::native_select(canvas, ui, id, r, name, &items(options), entry);
        }
        C::Combobox { name, placeholder, options, multiple, .. } => {
            forms::combobox(canvas, ui, id, r, name, placeholder, &items(options), *multiple, Entry::default());
        }
        C::Field { label, description, error, horizontal, placeholder, .. } => {
            let entry = Entry { name: label, placeholder, invalid: !error.is_empty(), ..Default::default() };
            forms::field(canvas, ui, r, id, label, description, error, *horizontal, |canvas, ui, at| {
                forms::input(canvas, ui, id, at, entry);
            });
        }
        C::Fieldset { legend } => {
            forms::fieldset(canvas, ui, id, r, legend);
        }
        C::Calendar { month: shown, range, disabled, booked, dropdowns, .. } => {
            let disabled: Vec<i32> = disabled.iter().filter_map(|d| days(d)).collect();
            let booked: Vec<i32> = booked.iter().filter_map(|d| days(d)).collect();
            let style = CalendarStyle {
                start: month(shown).unwrap_or_default(),
                range: *range,
                disabled: &disabled,
                booked: &booked,
                dropdowns: *dropdowns,
            };
            forms::calendar(canvas, ui, id, r, style);
        }
        C::DatePicker { name, month: shown, range, dropdowns, .. } => {
            let style = CalendarStyle {
                start: month(shown).unwrap_or_default(),
                range: *range,
                disabled: &[],
                booked: &[],
                dropdowns: *dropdowns,
            };
            forms::date_picker(canvas, ui, id, r, name, style);
        }
        _ => {}
    }
    None
}
