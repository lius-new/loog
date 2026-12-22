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
done by that standard yet.

## Status

| Mark | Meaning |
| --- | --- |
| ✅ | Shared component in use |
| 🟡 | Shared in part: some views still draw their own, or behaviour is missing |
| 🔁 | No shared component: each view draws its own |
| ⬜ | Does not exist |

"Ext." says whether an extension node can use it today.

## Form controls

| Component | lgui | Loog | Ext. | State and gap |
| --- | --- | --- | --- | --- |
| Button | `button` | `components/button` | yes | ✅ No Enter/Space activation |
| Checkbox | `checkbox` | `components/toggle` | yes | ✅ No Space activation |
| Switch | `switch` (unused) | `components/toggle` | yes | 🟡 paint and semantics; the settings row takes the click |
| Toggle | — | `button` `Quiet`, active icon buttons | partly | ✅ an active one reports itself selected |
| Toggle Group | — | search options, scope and category switches | no | 🟡 rows of toggle buttons; no group node or arrow keys |
| Button Group | — | commit button and its options | no | 🔁 |
| Radio Group | — | — | single choice | 🟡 `components/toggle::radio`, for extensions; no group node or arrow keys |
| Input | `text_input` | `components/input`, `search_field` | yes | 🟡 Some views wrap their own field |
| Textarea | `multiline_input` (unused) | `components/multiline` | no | 🟡 |
| Input Group | — | search field with options | no | 🔁 |
| Label, Field | — | settings rows, filter headings | no | 🔁 |
| Select | `select` (unused) | settings draws its own lists | no | 🟡 the closed control is announced as a combo box; the list is still settings' own |
| Native Select | — | — | — | not planned |
| Combobox | — | branch, encoding and language pickers | no | 🔁 |
| Slider | `slider` (unused) | — | no | 🟡 No look, no user yet |
| Input OTP, Calendar, Date Picker | — | — | — | no user |

## Overlays

| Component | lgui | Loog | Ext. | State and gap |
| --- | --- | --- | --- | --- |
| Dialog, Alert Dialog | — | `components::dialog` | no | 🟡 scrim, card, title and key trapping are shared by seven dialogs; the buttons have no Tab order, so Enter and Esc stay keymap actions |
| Popover | overlay primitive | `ui/popover.rs` | no | ✅ one card with placement, outside press and Escape |
| Dropdown Menu, Context Menu | — | `components::menu` (surface and rows), `action_menu` (anchored lists and cascades) | no | 🟡 all menus share rows or `action_menu`; the two looks differ, and only `action_menu` and terminal popups take arrow keys or Escape on their own |
| Command | — | `ui/palette.rs` | commands only | 🟡 One surface, not a component |
| Tooltip | — | `components::display::tooltip`, `components/tab_tooltip` (delay) | no | 🟡 editor and terminal tab tips share it; the explorer path tip paints its own for its render phase; no tooltip role in lgui |
| Hover Card | — | editor and Git hover cards | no | 🔁 their content and placement rules differ; not extracted |
| Toast | — | `ui/toast.rs`, notifications | notify | ✅ |
| Sheet, Drawer | — | — | no | ⬜ |

## Data display

| Component | lgui | Loog | Ext. | State and gap |
| --- | --- | --- | --- | --- |
| Item (list row) | `virtual_list` | `components::item` (fill and semantics) | rows | 🟡 explorer, outline and Git rows share it; no arrow-key focus in lgui, and explorer rows answer press and release, so a screen reader cannot open them |
| Table, Data Table | — | — | no | ⬜ |
| Accordion, Collapsible | — | `drawer::section_bar`, folder rows | no | 🟡 open state is announced; not one component |
| Tabs | `tabs` (unused) | editor, terminal, detail and panel tabs | no | 🟡 all are announced as tabs; drawing stays per strip because their drag behaviour differs |
| Breadcrumb | — | title bar path | no | 🔁 |
| Badge | `badge` | `components::display::chip` | yes | 🟡 root badges use it; highlight and title bar tags still draw their own |
| Kbd | — | `components::display::key_cap` | yes | 🟡 the palette uses it; keymap and welcome show shortcuts as text |
| Avatar | — | `components::display::avatar` | no | 🟡 palette tiles use it; title bar, menu and welcome tiles are bound to hover or a canvas node |
| Card | — | `theme::bordered` | colours only | 🔁 no shared padding or title |
| Code Block | — | Markdown reader | no | 🔁 |
| Chart | — | — | canvas | ⬜ |
| Typography | `text` | theme text styles | style roles | ✅ |
| Carousel, Aspect Ratio, Attachment | — | — | — | no user |

## Feedback

| Component | lgui | Loog | Ext. | State and gap |
| --- | --- | --- | --- | --- |
| Spinner | — | `components/loading_indicator` | yes | ✅ |
| Progress | `progress_ring` | `components/progress_ring` | yes | 🟡 ring for the application, bar for extensions |
| Skeleton | — | — | no | ⬜ |
| Empty | — | `components::display::empty` | no | 🟡 one-line empty states in menus, palette and Git use it; full-page ones keep their own layout |
| Alert | — | banners and notes per view | no | 🔁 no two alike yet |

## Layout

| Component | lgui | Loog | Ext. | State and gap |
| --- | --- | --- | --- | --- |
| Separator | `divider` | `components/divider` | yes | ✅ |
| Scroll Area | `scroll_view`, `scrollbar` | `components/scrollbar`; several view scrollbars | yes | 🟡 |
| Resizable | `split`, `resize_handle` | `components/resize_handle`, pane sashes | no | 🟡 |
| Sidebar, Navigation Menu, Menubar, Pagination | — | application shell | — | not planned |
| Direction | — | — | — | right-to-left not supported |

Left out: Bubble, Message, Message Scroller, Questionnaire, Marker, Trace and the
"AI Elements" group.

## Order

1. **Dialog.** Eight views repeat the same keyboard and focus behaviour.
2. **List item.** The most repeated shape; adds keyboard and semantics to rows.
3. **Menu.** One component for dropdown and context menus.
4. **Tooltip, Badge, Kbd, Empty.** Small, and extensions need them.
5. **Tabs, Select, Combobox.** Larger; lgui's unused `tabs` and `select` need
   checking against the app first.
6. **Extension roles.** Add each finished component to WIT as a role, starting
   with Checkbox.

## Extension roles

`loog:ui/controls` draws an owned node as a button, checkbox, switch, radio,
badge, key cap, progress bar, spinner or separator, with the application's
components. Tables, charts, sheets and drawers have no role: nothing in the
application defines how they look or behave yet.
