//! One page per component, in the order shadcn/ui lists them: its components,
//! then its AI Elements, then its utilities.

pub mod chat;
mod desktop;
mod display;
mod elements;
mod forms;
mod icons;
mod overlays;
mod utils;

use loog_render::{Canvas, Rect};
use loog_ui::Ui;

pub use desktop::{heard as desktop_heard, say as desktop_say};
pub use elements::{heard as attach_heard, ATTACH};

pub struct Page {
    pub name: &'static str,
    /// The heading the sidebar puts above it, if it starts a group.
    pub heading: &'static str,
    pub draw: fn(&mut Canvas<'_>, &mut Ui, Rect),
}

const fn page(name: &'static str, draw: fn(&mut Canvas<'_>, &mut Ui, Rect)) -> Page {
    Page { name, heading: "", draw }
}

impl Page {
    const fn under(mut self, heading: &'static str) -> Page {
        self.heading = heading;
        self
    }
}

pub const ALL: &[Page] = &[
    page("Accordion", display::accordion),
    page("Alert", display::alert),
    page("Alert Dialog", overlays::alert_dialog),
    page("Aspect Ratio", display::aspect_ratio),
    page("Attachment", chat::attachment),
    page("Avatar", display::avatar),
    page("Badge", display::badge),
    page("Breadcrumb", overlays::breadcrumb),
    page("Bubble", chat::bubble),
    page("Button", forms::button),
    page("Button Group", forms::button_group),
    page("Calendar", forms::calendar),
    page("Card", display::card),
    page("Carousel", display::carousel),
    page("Chart", display::chart),
    page("Checkbox", forms::checkbox),
    page("Code Block", chat::code_block),
    page("Collapsible", display::collapsible),
    page("Combobox", forms::combobox),
    page("Command", overlays::command),
    page("Context Menu", overlays::context_menu),
    page("Data Table", display::data_table),
    page("Date Picker", forms::date_picker),
    page("Dialog", overlays::dialog),
    page("Direction", display::direction),
    page("Drawer", overlays::drawer),
    page("Dropdown Menu", overlays::dropdown_menu),
    page("Empty", display::empty),
    page("Field", forms::field),
    page("Hover Card", overlays::hover_card),
    page("Input", forms::input),
    page("Input Group", forms::input_group),
    page("Input OTP", forms::input_otp),
    page("Item", display::item),
    page("Kbd", display::kbd),
    page("Label", forms::label),
    page("Marker", chat::marker),
    page("Menubar", overlays::menubar),
    page("Message", chat::message),
    page("Message Scroller", chat::message_scroller),
    page("Native Select", forms::native_select),
    page("Navigation Menu", overlays::navigation_menu),
    page("Pagination", overlays::pagination),
    page("Popover", overlays::popover),
    page("Progress", display::progress),
    page("Questionnaire", chat::questionnaire),
    page("Radio Group", forms::radio_group),
    page("Resizable", display::resizable),
    page("Scroll Area", display::scroll_area),
    page("Select", forms::select),
    page("Separator", display::separator),
    page("Sheet", overlays::sheet),
    page("Sidebar", overlays::sidebar),
    page("Skeleton", display::skeleton),
    page("Slider", forms::slider),
    page("Spinner", display::spinner),
    page("Switch", forms::switch),
    page("Table", display::table),
    page("Tabs", overlays::tabs),
    page("Textarea", forms::textarea),
    page("Toast", overlays::toast),
    page("Toggle", forms::toggle),
    page("Toggle Group", forms::toggle_group),
    page("Tooltip", overlays::tooltip),
    page("Trace", chat::trace),
    page("Typography", display::typography),
    page("Chain of Thought", elements::chain_of_thought).under("AI Elements"),
    page("Chat", elements::chat),
    page("Checkpoint", elements::checkpoint),
    page("Confirmation", elements::confirmation),
    page("Context", elements::context),
    page("File Tree", elements::file_tree),
    page("Inline Citation", elements::inline_citation),
    page("AI Message", elements::message),
    page("Model Selector", elements::model_selector),
    page("Plan", elements::plan),
    page("Prompt Input", elements::prompt_input),
    page("Queue", elements::queue),
    page("Reasoning", elements::reasoning),
    page("Sources", elements::sources),
    page("Stack Trace", elements::stack_trace),
    page("Subagent", elements::subagent),
    page("Suggestion", elements::suggestion),
    page("Task", elements::task),
    page("Terminal", elements::terminal),
    page("Test Results", elements::test_results),
    page("Tool", elements::tool),
    page("scroll-fade", utils::scroll_fade).under("Utilities"),
    page("fade-box", utils::fade_box),
    page("shimmer", utils::shimmer),
    // Not a component: what a desktop application gets from the system.
    page(icons::NAME, icons::page).under("系统"),
    page(desktop::NAME, desktop::page),
];
