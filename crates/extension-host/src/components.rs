//! The application's components an extension may ask a node to be drawn as
//! (`loog:ui/components`): which there are and what each is told. An extension
//! names one and describes it with a JSON object; anything not listed here, or
//! a property a component does not have, is refused.

use serde::{Deserialize, Serialize};

/// The most bytes of one component's description.
pub const MAX_PROPS: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Look {
    #[default]
    Default,
    Outline,
    Secondary,
    Destructive,
    Ghost,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mark {
    #[default]
    Info,
    Alert,
    Check,
    Close,
    File,
    Folder,
    Search,
    Sparkle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ground {
    #[default]
    Plain,
    Outline,
    Muted,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MarkerKind {
    #[default]
    Inline,
    Separator,
    Bordered,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tone {
    #[default]
    Default,
    Secondary,
    Muted,
    Tinted,
    Outline,
    Ghost,
    Destructive,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Upload {
    Idle,
    Uploading,
    Processing,
    Error,
    #[default]
    Done,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Step {
    Done,
    Running,
    Failed,
    #[default]
    Pending,
}

/// A row of a list to choose from. A heading or a separator cannot be chosen,
/// and is not counted when an option is numbered.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Choice {
    pub text: String,
    pub disabled: bool,
    pub heading: bool,
    pub separator: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Radio {
    pub text: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Toggled {
    pub text: String,
    #[serde(default)]
    pub icon: Option<Mark>,
}

/// Something set into an input group, before or after its text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Addon {
    Icon { icon: Mark },
    Text { text: String },
    Button { text: String },
    Keys { text: String },
    Spinner,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tab {
    pub text: String,
    #[serde(default)]
    pub icon: Option<Mark>,
    #[serde(default)]
    pub disabled: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Link {
    pub title: String,
    #[serde(default)]
    pub about: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NavEntry {
    pub text: String,
    /// What opens under it; without links it is one itself.
    #[serde(default)]
    pub links: Vec<Link>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub name: String,
    /// The shortcut shown beside it.
    #[serde(default)]
    pub keys: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandGroup {
    pub title: String,
    pub commands: Vec<Command>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fold {
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub disabled: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SidebarItem {
    pub name: String,
    #[serde(default)]
    pub icon: Mark,
    #[serde(default)]
    pub badge: String,
    #[serde(default)]
    pub children: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SidebarSection {
    pub title: String,
    pub items: Vec<SidebarItem>,
}

/// How a sidebar folds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Collapse {
    #[default]
    Never,
    Icons,
    Away,
}

/// A row of a menu.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Entry {
    Item {
        text: String,
        /// The shortcut shown beside it.
        #[serde(default)]
        keys: String,
        /// Ticked or not, for a row that turns something on; shown in bar menus.
        #[serde(default)]
        checked: Option<bool>,
    },
    Danger { text: String },
    Disabled { text: String },
    Label { text: String },
    Separator,
    Sub { text: String, items: Vec<Entry> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Menu {
    pub text: String,
    pub items: Vec<Entry>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataRow {
    /// The third is shown as written and sorted by `amount`.
    pub cells: [String; 3],
    #[serde(default)]
    pub amount: f32,
}

/// How far a step of some work has got.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    #[default]
    Done,
    Running,
    Error,
    Waiting,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToolState {
    /// Waits for the person to allow it.
    Asking,
    Running,
    #[default]
    Done,
    Failed,
    Denied,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Activity {
    pub title: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub status: Status,
    #[serde(default)]
    pub sources: Vec<String>,
    #[serde(default)]
    pub icon: Option<Mark>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Turn {
    pub text: String,
    /// The person's own.
    #[serde(default)]
    pub mine: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AskKind {
    #[default]
    One,
    Many,
    Text,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub title: String,
    #[serde(default)]
    pub kind: AskKind,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub optional: bool,
}

/// A file, or with `children` a folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileNode {
    pub name: String,
    #[serde(default)]
    pub children: Option<Vec<FileNode>>,
}

/// Words, or with a `url` a source cited among them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Piece {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub quote: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    #[serde(default)]
    pub title: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StackFrame {
    pub call: String,
    pub place: String,
    /// Not the person's own code.
    #[serde(default)]
    pub library: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub name: String,
    /// Empty when it passed.
    #[serde(default)]
    pub error: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Suite {
    pub file: String,
    pub tests: Vec<Case>,
}

/// Which ends of a scrolling view fade.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ends {
    #[default]
    Both,
    Start,
    End,
    None,
}

/// The files of a tree, if it is shallow and small enough to draw.
fn files(nodes: &[FileNode], depth: usize) -> Option<usize> {
    nodes.iter().try_fold(0, |total, node| match &node.children {
        Some(children) if depth < 8 => Some(total + 1 + files(children, depth + 1)?),
        Some(_) => None,
        None => Some(total + 1),
    })
}

/// Which side of the window a panel comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Edge {
    Top,
    #[default]
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToastKind {
    #[default]
    Plain,
    Success,
    Info,
    Warning,
    Error,
}

/// Whether `items` make a menu that fits: some rows, few enough, not too deep.
fn menu(items: &[Entry]) -> bool {
    fn count(items: &[Entry], depth: usize) -> Option<usize> {
        items.iter().try_fold(0, |total, item| match item {
            Entry::Sub { items, .. } if depth < 2 && !items.is_empty() => Some(total + 1 + count(items, depth + 1)?),
            Entry::Sub { .. } => None,
            _ => Some(total + 1),
        })
    }
    !items.is_empty() && count(items, 0).is_some_and(|rows| rows <= 64)
}

/// A day, written `2026-12-28`.
pub fn day(text: &str) -> Option<(i32, u32, u32)> {
    let mut parts = text.split('-');
    let year = parts.next()?.parse().ok().filter(|y| (1900..=2200).contains(y))?;
    let month = parts.next()?.parse().ok().filter(|m| (1..=12).contains(m))?;
    let day = parts.next()?.parse().ok().filter(|d| (1..=31).contains(d))?;
    parts.next().is_none().then_some((year, month, day))
}

/// A month, written `2026-12`.
pub fn month(text: &str) -> Option<(i32, u32)> {
    day(&format!("{text}-1")).map(|(year, month, _)| (year, month))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Series {
    pub name: String,
    pub values: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Block {
    Heading { level: u8, text: String },
    Paragraph { text: String },
    Lead { text: String },
    Quote { text: String },
    Bullet { text: String },
    Code { text: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reaction {
    pub emoji: String,
    pub count: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessageAction {
    pub name: String,
    #[serde(default)]
    pub icon: Mark,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraceLine {
    pub title: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub state: Step,
    #[serde(default)]
    pub more: Vec<String>,
    #[serde(default)]
    pub depth: u8,
}

fn yes() -> bool {
    true
}

/// One component and what it was told.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "name", content = "props", rename_all = "kebab-case", rename_all_fields = "kebab-case", deny_unknown_fields)]
pub enum Component {
    Alert {
        title: String,
        #[serde(default)]
        text: String,
        #[serde(default)]
        destructive: bool,
        #[serde(default)]
        action: String,
    },
    AspectRatio {
        ratio: f32,
        #[serde(default)]
        name: String,
    },
    Attachment {
        name: String,
        #[serde(default)]
        state: Upload,
        /// Percent sent, while uploading.
        #[serde(default)]
        progress: u8,
        #[serde(default)]
        vertical: bool,
    },
    Avatar {
        name: String,
        #[serde(default)]
        badge: bool,
    },
    AvatarGroup {
        names: Vec<String>,
        #[serde(default)]
        most: usize,
    },
    Badge {
        text: String,
        #[serde(default)]
        variant: Look,
        #[serde(default)]
        icon: Option<Mark>,
        #[serde(default)]
        spinner: bool,
    },
    Bubble {
        text: String,
        #[serde(default)]
        tone: Tone,
        #[serde(default)]
        mine: bool,
        #[serde(default)]
        reactions: Vec<Reaction>,
        /// Lines shown until asked for more; 0 for all.
        #[serde(default)]
        clamp: usize,
    },
    Card {
        title: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        action: String,
        #[serde(default)]
        footer: Vec<String>,
        #[serde(default)]
        small: bool,
    },
    Chart {
        labels: Vec<String>,
        series: Vec<Series>,
    },
    CodeBlock {
        #[serde(default)]
        title: String,
        source: String,
        #[serde(default)]
        first_line: usize,
        #[serde(default)]
        highlight: Vec<usize>,
        #[serde(default)]
        diff: bool,
        #[serde(default)]
        most: usize,
    },
    Empty {
        #[serde(default)]
        icon: Mark,
        title: String,
        #[serde(default)]
        text: String,
        #[serde(default)]
        actions: Vec<String>,
        #[serde(default)]
        filled: bool,
    },
    Item {
        title: String,
        #[serde(default)]
        text: String,
        #[serde(default)]
        icon: Mark,
        /// A name whose initials stand in the icon's place.
        #[serde(default)]
        avatar: String,
        #[serde(default)]
        surface: Ground,
        #[serde(default)]
        action: String,
        #[serde(default)]
        link: bool,
    },
    Kbd {
        keys: Vec<String>,
    },
    Label {
        text: String,
    },
    Marker {
        text: String,
        #[serde(default)]
        kind: MarkerKind,
        #[serde(default)]
        icon: Option<Mark>,
        #[serde(default)]
        busy: bool,
        #[serde(default)]
        pressable: bool,
    },
    Message {
        who: String,
        #[serde(default)]
        when: String,
        text: String,
        #[serde(default)]
        mine: bool,
        #[serde(default = "yes")]
        head: bool,
        #[serde(default)]
        actions: Vec<MessageAction>,
        #[serde(default)]
        status: String,
    },
    Progress {
        name: String,
        /// Percent done.
        value: f32,
    },
    Separator {},
    Skeleton {
        #[serde(default)]
        radius: f32,
    },
    Spinner {},
    Table {
        #[serde(default)]
        caption: String,
        head: Vec<String>,
        rows: Vec<Vec<String>>,
        #[serde(default)]
        footer: Option<(String, String)>,
        /// A menu on each row.
        #[serde(default)]
        actions: Vec<Entry>,
    },
    Trace {
        lines: Vec<TraceLine>,
    },
    Typography {
        blocks: Vec<Block>,
    },
    // What the person fills in. Its value is given here and, once changed,
    // told back as a `change` event.
    Button {
        text: String,
        #[serde(default)]
        variant: Look,
        #[serde(default)]
        icon: Option<Mark>,
        #[serde(default)]
        disabled: bool,
        #[serde(default)]
        loading: bool,
    },
    ButtonGroup {
        labels: Vec<String>,
        #[serde(default)]
        vertical: bool,
    },
    Checkbox {
        text: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        checked: bool,
        #[serde(default)]
        disabled: bool,
        #[serde(default)]
        invalid: bool,
        #[serde(default)]
        card: bool,
    },
    Switch {
        text: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        checked: bool,
        #[serde(default)]
        disabled: bool,
        #[serde(default)]
        invalid: bool,
        #[serde(default)]
        card: bool,
        #[serde(default)]
        small: bool,
    },
    RadioGroup {
        items: Vec<Radio>,
        #[serde(default)]
        selected: usize,
        #[serde(default)]
        disabled: bool,
        #[serde(default)]
        card: bool,
    },
    Toggle {
        name: String,
        #[serde(default)]
        text: String,
        #[serde(default)]
        checked: bool,
        #[serde(default)]
        outline: bool,
        #[serde(default)]
        icon: Option<Mark>,
        #[serde(default)]
        disabled: bool,
    },
    ToggleGroup {
        items: Vec<Toggled>,
        #[serde(default)]
        selected: Vec<usize>,
        #[serde(default)]
        multiple: bool,
        #[serde(default)]
        outline: bool,
        #[serde(default)]
        joined: bool,
        #[serde(default)]
        vertical: bool,
        #[serde(default)]
        disabled: bool,
    },
    Slider {
        name: String,
        /// One thumb, or two for a range.
        values: Vec<f32>,
        #[serde(default)]
        min: f32,
        #[serde(default = "hundred")]
        max: f32,
        #[serde(default = "one")]
        step: f32,
        #[serde(default)]
        vertical: bool,
        #[serde(default)]
        disabled: bool,
    },
    Input {
        name: String,
        #[serde(default)]
        value: String,
        #[serde(default)]
        placeholder: String,
        #[serde(default)]
        disabled: bool,
        #[serde(default)]
        invalid: bool,
        #[serde(default)]
        secret: bool,
    },
    Textarea {
        name: String,
        #[serde(default)]
        value: String,
        #[serde(default)]
        placeholder: String,
        #[serde(default)]
        disabled: bool,
        #[serde(default)]
        invalid: bool,
    },
    InputGroup {
        name: String,
        #[serde(default)]
        value: String,
        #[serde(default)]
        placeholder: String,
        #[serde(default)]
        start: Vec<Addon>,
        #[serde(default)]
        end: Vec<Addon>,
        /// A line of words above the text, and one below it.
        #[serde(default)]
        top: String,
        #[serde(default)]
        bottom: String,
    },
    InputOtp {
        name: String,
        #[serde(default)]
        value: String,
        length: usize,
        #[serde(default)]
        group: usize,
        #[serde(default)]
        digits: bool,
    },
    Select {
        name: String,
        #[serde(default)]
        placeholder: String,
        options: Vec<Choice>,
        #[serde(default)]
        selected: Option<usize>,
        #[serde(default)]
        disabled: bool,
    },
    NativeSelect {
        name: String,
        options: Vec<Choice>,
        #[serde(default)]
        selected: Option<usize>,
        #[serde(default)]
        disabled: bool,
    },
    Combobox {
        name: String,
        #[serde(default)]
        placeholder: String,
        options: Vec<Choice>,
        #[serde(default)]
        selected: Vec<usize>,
        #[serde(default)]
        multiple: bool,
    },
    Field {
        label: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        error: String,
        #[serde(default)]
        horizontal: bool,
        #[serde(default)]
        value: String,
        #[serde(default)]
        placeholder: String,
    },
    Fieldset {
        legend: String,
    },
    Calendar {
        /// The month first shown.
        month: String,
        #[serde(default)]
        selected: Vec<String>,
        #[serde(default)]
        range: bool,
        #[serde(default)]
        disabled: Vec<String>,
        #[serde(default)]
        booked: Vec<String>,
        #[serde(default)]
        dropdowns: bool,
    },
    DatePicker {
        name: String,
        month: String,
        #[serde(default)]
        selected: Vec<String>,
        #[serde(default)]
        range: bool,
        #[serde(default)]
        dropdowns: bool,
    },
    // Ways around, and boxes that hold text.
    Tabs {
        items: Vec<Tab>,
        #[serde(default)]
        selected: usize,
        #[serde(default)]
        line: bool,
        #[serde(default)]
        vertical: bool,
    },
    Pagination {
        count: usize,
        #[serde(default = "first")]
        page: usize,
        /// Previous and next only.
        #[serde(default)]
        arrows: bool,
    },
    Breadcrumb {
        steps: Vec<String>,
        #[serde(default)]
        slash: bool,
    },
    NavigationMenu {
        entries: Vec<NavEntry>,
    },
    Command {
        groups: Vec<CommandGroup>,
    },
    Accordion {
        items: Vec<Fold>,
        #[serde(default)]
        open: Vec<usize>,
        #[serde(default)]
        multiple: bool,
        #[serde(default)]
        bordered: bool,
    },
    Collapsible {
        text: String,
        lines: Vec<String>,
        #[serde(default)]
        open: bool,
    },
    Carousel {
        count: usize,
        #[serde(default)]
        index: usize,
        #[serde(default)]
        vertical: bool,
        #[serde(default)]
        wraps: bool,
    },
    Resizable {
        name: String,
        #[serde(default)]
        vertical: bool,
        #[serde(default)]
        first: String,
        #[serde(default)]
        second: String,
        /// Percent of the room the first pane has.
        #[serde(default = "half")]
        split: f32,
    },
    ScrollArea {
        name: String,
        lines: Vec<String>,
    },
    Sidebar {
        sections: Vec<SidebarSection>,
        #[serde(default)]
        selected: String,
        #[serde(default)]
        collapse: Collapse,
    },
    FadeText {
        text: String,
    },
    // What opens over the window. Each is drawn as what opens it, and `text`
    // is written on that.
    Dropdown {
        text: String,
        items: Vec<Entry>,
        /// For bars: what opens it has no border, and it opens the application's
        /// own menu.
        #[serde(default)]
        quiet: bool,
    },
    ContextMenu {
        text: String,
        items: Vec<Entry>,
    },
    Menubar {
        menus: Vec<Menu>,
    },
    DataTable {
        head: [String; 3],
        rows: Vec<DataRow>,
        #[serde(default)]
        actions: Vec<Entry>,
    },
    Dialog {
        text: String,
        title: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        lines: Vec<String>,
        #[serde(default)]
        actions: Vec<String>,
    },
    AlertDialog {
        text: String,
        title: String,
        #[serde(default)]
        description: String,
        action: String,
        #[serde(default)]
        destructive: bool,
    },
    Sheet {
        text: String,
        title: String,
        #[serde(default)]
        side: Edge,
        #[serde(default)]
        lines: Vec<String>,
        #[serde(default)]
        actions: Vec<String>,
    },
    Drawer {
        text: String,
        title: String,
        #[serde(default)]
        side: Edge,
    },
    Popover {
        text: String,
        #[serde(default)]
        lines: Vec<String>,
        #[serde(default)]
        actions: Vec<String>,
    },
    HoverCard {
        text: String,
        title: String,
        #[serde(default)]
        body: String,
    },
    Tooltip {
        text: String,
        tip: String,
        #[serde(default)]
        keys: String,
    },
    Toast {
        text: String,
        message: String,
        #[serde(default)]
        kind: ToastKind,
        /// A button on the notice itself.
        #[serde(default)]
        action: String,
    },
    // Conversations, and what an agent did in one.
    MessageScroller {
        messages: Vec<Turn>,
    },
    Chat {
        turns: Vec<Turn>,
    },
    AiMessage {
        prompt: String,
        reply: String,
    },
    Questionnaire {
        questions: Vec<Question>,
    },
    ChainOfThought {
        title: String,
        steps: Vec<Activity>,
    },
    Checkpoint {
        text: String,
    },
    Confirmation {
        title: String,
        #[serde(default)]
        detail: String,
    },
    Context {
        #[serde(default)]
        input: u32,
        #[serde(default)]
        output: u32,
        limit: u32,
    },
    FileTree {
        entries: Vec<FileNode>,
        /// The path of the file chosen.
        #[serde(default)]
        selected: String,
    },
    InlineCitation {
        pieces: Vec<Piece>,
    },
    ModelSelector {
        models: Vec<String>,
        efforts: Vec<String>,
        #[serde(default)]
        model: usize,
        #[serde(default)]
        effort: usize,
    },
    PromptInput {
        #[serde(default)]
        placeholder: String,
        #[serde(default)]
        files: Vec<String>,
        #[serde(default)]
        busy: bool,
        models: Vec<String>,
        efforts: Vec<String>,
        #[serde(default)]
        model: usize,
        #[serde(default)]
        effort: usize,
    },
    Plan {
        #[serde(default)]
        description: String,
        steps: Vec<Activity>,
    },
    Queue {
        items: Vec<Activity>,
    },
    Reasoning {
        text: String,
        #[serde(default)]
        running: bool,
        #[serde(default)]
        seconds: f32,
    },
    Sources {
        links: Vec<Source>,
    },
    StackTrace {
        summary: String,
        error: String,
        frames: Vec<StackFrame>,
    },
    Subagent {
        title: String,
        task: String,
        #[serde(default)]
        model: String,
        #[serde(default)]
        tools: Vec<String>,
        #[serde(default)]
        seconds: f32,
        #[serde(default)]
        calls: Vec<Activity>,
        #[serde(default)]
        result: String,
        #[serde(default)]
        running: bool,
    },
    Suggestion {
        prompts: Vec<String>,
    },
    Task {
        doing: String,
        did: String,
        failed: String,
        #[serde(default)]
        working: bool,
        #[serde(default)]
        steps: Vec<Activity>,
    },
    Terminal {
        command: String,
        #[serde(default)]
        output: String,
        /// None while it runs.
        #[serde(default)]
        exit: Option<i32>,
    },
    TestResults {
        suites: Vec<Suite>,
    },
    Tool {
        title: String,
        #[serde(default)]
        input: String,
        #[serde(default)]
        output: String,
        #[serde(default)]
        state: ToolState,
    },
    // Effects.
    Shimmer {
        text: String,
    },
    ScrollFade {
        lines: Vec<String>,
        #[serde(default)]
        ends: Ends,
    },
    FadeBox {
        lines: Vec<String>,
        #[serde(default)]
        still: bool,
    },
    /// A sample laid out in one reading direction or the other.
    Direction {
        #[serde(default)]
        rtl: bool,
        text: String,
        #[serde(default)]
        value: f32,
    },
}

fn first() -> usize {
    1
}

fn half() -> f32 {
    50.0
}

fn one() -> f32 {
    1.0
}

fn hundred() -> f32 {
    100.0
}

/// How many options a list of `options` can choose from.
fn choosable(options: &[Choice]) -> usize {
    options.iter().filter(|o| !o.heading && !o.separator).count()
}

impl Component {
    /// The component `name` with the properties in the JSON object `props`.
    pub fn parse(name: &str, props: &str) -> Result<Self, String> {
        if props.len() > MAX_PROPS {
            return Err(format!("the properties are longer than {MAX_PROPS} bytes"));
        }
        let props: serde_json::Value = if props.trim().is_empty() {
            serde_json::Value::Object(Default::default())
        } else {
            serde_json::from_str(props).map_err(|error| format!("the properties are not JSON: {error}"))?
        };
        if !props.is_object() {
            return Err("the properties must be a JSON object".into());
        }
        let parsed: Self = serde_json::from_value(serde_json::json!({ "name": name, "props": props }))
            .map_err(|error| format!("{name}: {error}"))?;
        parsed.check().map_err(|error| format!("{name}: {error}"))?;
        Ok(parsed)
    }

    fn check(&self) -> Result<(), &'static str> {
        match self {
            Self::AspectRatio { ratio, .. } if !(0.1..=10.0).contains(ratio) => Err("ratio must be between 0.1 and 10"),
            Self::Progress { value, .. } if !(0.0..=100.0).contains(value) => Err("value must be between 0 and 100"),
            Self::Skeleton { radius } if !(0.0..=64.0).contains(radius) => Err("radius must be between 0 and 64"),
            Self::Chart { labels, series } if labels.is_empty() || series.is_empty() => {
                Err("a chart needs labels and at least one series")
            }
            Self::Chart { labels, series }
                if series.iter().any(|s| s.values.len() != labels.len() || s.values.iter().any(|v| !v.is_finite())) =>
            {
                Err("every series needs one number for each label")
            }
            Self::Table { head, .. } if head.is_empty() => Err("a table needs a head"),
            Self::Table { head, rows, .. } if rows.iter().any(|row| row.len() != head.len()) => {
                Err("every row needs one cell for each column")
            }
            Self::ButtonGroup { labels, .. } if labels.is_empty() => Err("a button group needs labels"),
            Self::RadioGroup { items, selected, .. } if *selected >= items.len() => Err("selected must name an item"),
            Self::ToggleGroup { items, selected, .. }
                if items.is_empty() || items.len() > 32 || selected.iter().any(|at| *at >= items.len()) =>
            {
                Err("a toggle group has 1 to 32 items, and selected must name them")
            }
            Self::ToggleGroup { selected, multiple: false, .. } if selected.len() > 1 => {
                Err("only one can be selected unless multiple")
            }
            Self::Slider { values, min, max, step, .. }
                if !(1..=2).contains(&values.len())
                    || !(min.is_finite() && max.is_finite() && min < max)
                    || !(step.is_finite() && *step > 0.0)
                    || values.iter().any(|v| !(*min..=*max).contains(v)) =>
            {
                Err("a slider needs one or two values between min and max, and a step above 0")
            }
            Self::InputOtp { length, .. } if !(1..=12).contains(length) => Err("length must be between 1 and 12"),
            Self::Select { options, selected, .. } | Self::NativeSelect { options, selected, .. }
                if selected.is_some_and(|at| at >= choosable(options)) =>
            {
                Err("selected must name an option")
            }
            Self::Combobox { options, selected, multiple, .. }
                if selected.iter().any(|at| *at >= choosable(options))
                    || (!multiple && selected.len() > 1)
                    || (*multiple && choosable(options) > 32) =>
            {
                Err("selected must name options, and at most 32 can be chosen among when multiple")
            }
            Self::Calendar { month: shown, selected, range, .. } | Self::DatePicker { month: shown, selected, range, .. }
                if month(shown).is_none()
                    || selected.len() > 1 + usize::from(*range)
                    || selected.iter().any(|d| day(d).is_none()) =>
            {
                Err("month is written 2026-12, and selected holds days written 2026-12-28")
            }
            Self::Calendar { disabled, booked, .. } if disabled.iter().chain(booked).any(|d| day(d).is_none()) => {
                Err("days are written 2026-12-28")
            }
            Self::Tabs { items, selected, .. } if *selected >= items.len() || items.len() > 16 => {
                Err("tabs have 1 to 16 items, and selected must name one")
            }
            Self::Pagination { count, page, .. } if !(1..=10_000).contains(count) || !(1..=*count).contains(page) => {
                Err("count must be between 1 and 10000, and page between 1 and count")
            }
            // A step of three dots opens a menu, which cannot be given yet.
            Self::Breadcrumb { steps, .. } if steps.is_empty() || steps.iter().any(|s| s == "…") => {
                Err("a breadcrumb needs steps, none of them `…`")
            }
            Self::Accordion { items, open, multiple, .. }
                if items.is_empty()
                    || items.len() > 64
                    || open.iter().any(|at| *at >= items.len())
                    || (!multiple && open.len() > 1) =>
            {
                Err("an accordion has 1 to 64 items; open must name them, only one unless multiple")
            }
            Self::Carousel { count, index, .. } if !(1..=50).contains(count) || index >= count => {
                Err("count must be between 1 and 50, and index below it")
            }
            Self::Resizable { split, .. } if !(15.0..=85.0).contains(split) => Err("split must be between 15 and 85"),
            Self::Dropdown { items, .. } | Self::ContextMenu { items, .. } if !menu(items) => {
                Err("a menu has 1 to 64 rows, nested at most twice")
            }
            Self::Menubar { menus } if menus.is_empty() || menus.len() > 8 || !menus.iter().all(|m| menu(&m.items)) => {
                Err("a menubar has 1 to 8 menus of 1 to 64 rows each")
            }
            Self::Table { actions, .. } | Self::DataTable { actions, .. } if !actions.is_empty() && !menu(actions) => {
                Err("a menu has 1 to 64 rows, nested at most twice")
            }
            Self::DataTable { rows, .. } if rows.len() > 500 || rows.iter().any(|r| !r.amount.is_finite()) => {
                Err("a data table has at most 500 rows with finite amounts")
            }
            Self::Dialog { lines, actions, .. } | Self::Sheet { lines, actions, .. } | Self::Popover { lines, actions, .. }
                if lines.len() > 12 || actions.len() > 3 =>
            {
                Err("at most 12 lines and 3 actions")
            }
            Self::Questionnaire { questions }
                if questions.is_empty()
                    || questions.len() > 16
                    || questions.iter().any(|q| q.kind != AskKind::Text && !(1..=9).contains(&q.options.len())) =>
            {
                Err("1 to 16 questions, a choice having 1 to 9 options")
            }
            Self::ModelSelector { models, efforts, model, effort }
            | Self::PromptInput { models, efforts, model, effort, .. }
                if models.len() > 32 || efforts.len() > 32 || *model >= models.len() || *effort >= efforts.len() =>
            {
                Err("name up to 32 models and efforts, and choose one of each")
            }
            Self::FileTree { entries, .. } if files(entries, 0).is_none_or(|count| count > 500) => {
                Err("a file tree holds up to 500 entries, nested at most 8 deep")
            }
            Self::Context { limit: 0, .. } => Err("limit must be positive"),
            Self::Direction { value, .. } if !(0.0..=100.0).contains(value) => Err("value must be between 0 and 100"),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_component_is_read_from_its_name_and_properties() {
        let alert = Component::parse("alert", r#"{"title":"Saved","action":"Undo"}"#).unwrap();
        assert!(matches!(alert, Component::Alert { ref title, ref action, .. } if title == "Saved" && action == "Undo"));
        assert_eq!(Component::parse("separator", "").unwrap(), Component::Separator {});
        assert!(Component::parse("code-block", r#"{"source":"a","first-line":3}"#).is_ok());
    }

    #[test]
    fn what_no_component_has_or_no_drawing_could_use_is_refused() {
        for (name, props) in [
            ("unknown", "{}"),
            ("alert", "{}"),
            ("alert", r#"{"title":"a","colour":"red"}"#),
            ("alert", "[1]"),
            ("progress", r#"{"name":"a","value":101}"#),
            ("chart", r#"{"labels":["a"],"series":[{"name":"b","values":[1,2]}]}"#),
            ("table", r#"{"head":["a"],"rows":[["b","c"]]}"#),
            ("slider", r#"{"name":"a","values":[101]}"#),
            ("select", r#"{"name":"a","options":[{"text":"b","heading":true}],"selected":0}"#),
            ("calendar", r#"{"month":"2026-13"}"#),
        ] {
            assert!(Component::parse(name, props).is_err(), "{name} {props}");
        }
        let long = format!(r#"{{"text":"{}"}}"#, "a".repeat(MAX_PROPS));
        assert!(Component::parse("label", &long).is_err());
    }
}
