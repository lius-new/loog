# UI components

A checklist of shared UI components, using the
[shadcn/ui component list](https://ui.shadcn.com/docs/components) as the
reference set. The list is a yardstick for coverage, not a specification: names,
looks and APIs follow Loog, and web-only or chat-only entries are left out.

## Layering

- **Behaviour** (input, keyboard, focus, state, accessibility) lives in
  `lgui-widgets`.
- **Looks** (colours, type, shape) live in `src/ui/components`.
- Application views and the extension node renderer use the same components.
- WIT exposes roles only. It never exposes a finished layout or a position.

A component is **done** when application views no longer draw their own, it has
keyboard and screen-reader behaviour, and extensions can ask for it. No entry is
claimed as done by that standard yet.

All 60 entries now have a component. `components/gallery_tests.rs` lays every one
out offscreen, and writes them as three sheets for review when `LOOG_GALLERY_OUT`
names a directory:

```text
cargo test -p loog --bin Loog components::gallery_tests
```

## Status

| Mark | Meaning |
| --- | --- |
| ✅ | Shared component that application views use |
| 🟡 | Used by some views; others still draw their own, or behaviour is missing |
| 🔁 | Component exists, but application views still draw their own |
| 🧩 | Component exists; nothing in the application uses it yet |

"Ext." says whether an extension node can use it today. Paths are under
`src/ui/components` unless they start with `ui/`.

The components marked 🧩 or 🔁 take their state from the caller and report what
was chosen. Their keyboard handling and roles are written but have only been laid
out and unit tested, not used in the running application.

## Form controls

| Component | Component in | Ext. | State and gap |
| --- | --- | --- | --- |
| Button | `button` | yes | ✅ |
| Checkbox | `toggle` | yes | ✅ |
| Switch | `toggle` | yes | 🟡 paint and semantics; the settings row takes the click |
| Toggle | `form::toggle_button`, `button` | partly | 🟡 active buttons report themselves selected |
| Toggle Group | `form::toggle_group` | no | 🔁 search options and scope switches |
| Button Group | `form::button_group` | no | 🔁 commit button and its options |
| Radio Group | `form::radio_group`, `toggle::radio` | single choice | 🧩 |
| Input | `input`, `search_field` | yes | 🟡 some views wrap their own field |
| Textarea | `multiline` | no | 🟡 |
| Input Group | `form::input_group` | no | 🔁 search field with options |
| Label | `form::label` | no | 🔁 settings rows, filter headings |
| Field | `form::field` | no | 🔁 |
| Select | `form::select` over lgui `select` | no | 🔁 settings draws its own lists |
| Native Select | `form::native_select` | no | 🧩 steps through the options; there is no platform popup |
| Combobox | `form::combobox` | no | 🔁 branch, encoding and language pickers |
| Slider | `form::slider` over lgui `slider` | no | 🧩 |
| Input OTP | `form::input_otp` | no | 🧩 digits only |
| Calendar | `form::calendar` | no | 🧩 Gregorian, weeks start on Monday; no arrow keys between days |
| Date Picker | `form::date_picker` | no | 🧩 |

## Overlays

| Component | Component in | Ext. | State and gap |
| --- | --- | --- | --- |
| Dialog | `dialog` | no | 🟡 shared by seven dialogs; buttons have no Tab order |
| Alert Dialog | `overlay::alert_dialog` | no | 🔁 the confirm dialogs compose `dialog` themselves |
| Popover | `ui/popover.rs` | no | ✅ |
| Dropdown Menu | `menu`, `ui/action_menu.rs` | no | 🟡 the two looks differ |
| Context Menu | `menu`, `ui/action_menu.rs` | no | 🟡 only `action_menu` and terminal popups take arrow keys |
| Command | `overlay::command` | commands only | 🔁 the palette draws its own |
| Tooltip | `display::tooltip`, `tab_tooltip` | no | 🟡 no tooltip role in lgui |
| Hover Card | `overlay::hover_card` | no | 🔁 editor and Git hover cards |
| Toast | `ui/toast.rs` | notify | ✅ |
| Sheet | `overlay::sheet` | no | 🧩 |
| Drawer | `overlay::drawer` | no | 🧩 the bottom panel (`ui/drawer.rs`) is docked, not this |

## Data display

| Component | Component in | Ext. | State and gap |
| --- | --- | --- | --- |
| Item | `item` | rows | 🟡 no arrow-key focus |
| Table | `data::table` | no | 🧩 no virtualisation |
| Data Table | `data::data_table` | no | 🧩 sorts and pages rows held in memory; no filtering |
| Accordion | `data::accordion` | no | 🔁 |
| Collapsible | `data::collapsible` | no | 🔁 section bars and folder rows |
| Tabs | `data::tabs` | no | 🔁 application strips keep their drag behaviour |
| Breadcrumb | `data::breadcrumb` | no | 🔁 title bar path |
| Badge | `display::chip` | yes | 🟡 highlight and title bar tags draw their own |
| Kbd | `display::key_cap` | yes | 🟡 keymap and welcome show shortcuts as text |
| Avatar | `display::avatar` | no | 🟡 |
| Card | `data::card` | colours only | 🔁 |
| Code Block | `data::code_block` | no | 🔁 the Markdown reader; no highlighting here |
| Chart | `data::chart` | canvas | 🧩 bars, one series |
| Typography | `data::typography` | style roles | 🟡 views use theme text styles directly |
| Carousel | `data::carousel` | no | 🧩 no swipe or animation |
| Aspect Ratio | `data::aspect_ratio` | no | 🧩 |
| Attachment | `data::attachment` | no | 🧩 |

## Feedback

| Component | Component in | Ext. | State and gap |
| --- | --- | --- | --- |
| Spinner | `loading_indicator` | yes | ✅ |
| Progress | `progress_ring`, `display::progress` | yes | 🟡 ring for the application, bar for extensions |
| Skeleton | `feedback::skeleton` | no | 🧩 |
| Empty | `display::empty` | no | 🟡 full-page empty states keep their own layout |
| Alert | `feedback::alert` | no | 🔁 banners and notes per view |

## Layout

| Component | Component in | Ext. | State and gap |
| --- | --- | --- | --- |
| Separator | `divider` | yes | ✅ |
| Scroll Area | `navigation::scroll_area`, `scrollbar` | yes | 🟡 the area's thumb does not drag |
| Resizable | `navigation::resizable`, `resize_handle` | no | 🟡 pane sashes are separate |
| Sidebar | `navigation::sidebar` | no | 🔁 the application shell |
| Navigation Menu | `navigation::navigation_menu` | no | 🧩 |
| Menubar | `navigation::menubar` | no | 🧩 |
| Pagination | `navigation::pagination` | no | 🧩 |
| Direction | `navigation::Direction` | no | 🧩 mirrors rects only; text is not right-to-left |

Left out: Bubble, Message, Message Scroller, Questionnaire, Marker, Trace and the
"AI Elements" group.

## Next

1. Move application views onto the 🔁 components, one kind at a time.
2. Check keyboard behaviour of the new components in the running application.
3. Add extension roles for the components that have proven themselves.

## Extension roles

`loog:ui/controls` draws an owned node as a button, checkbox, switch, radio,
badge, key cap, progress bar, spinner or separator, with the application's
components. The other components have no role yet: they are not used by the
application, so their behaviour is not settled.
