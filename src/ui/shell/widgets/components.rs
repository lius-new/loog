//! The library's components, drawn where an extension asked for one
//! (`loog:ui/components`). The extension holds what they show; what the person
//! does with them goes back to it.

use super::form;
use super::agent;
use super::nav;
use super::popup;
use loog_extension_host::components::{
    Block, Component, Ground, Look as Wanted, Mark as Sign, MarkerKind, Step, Tone, Upload,
};
use loog_render::{Canvas, Image, Rect};
use loog_ui::chat;
use loog_ui::core::{part, Id, Ui};
use loog_ui::display;
use loog_ui::forms::{self, Variant};
use loog_ui::icons::Icon;

/// Something the person did: the action and, as JSON, which part.
pub(super) type Done = (&'static str, String);

pub(super) fn icon(sign: Sign) -> Icon {
    match sign {
        Sign::Info => Icon::Info,
        Sign::Alert => Icon::Alert,
        Sign::Check => Icon::Check,
        Sign::Close => Icon::Close,
        Sign::File => Icon::File,
        Sign::Folder => Icon::Folder,
        Sign::Search => Icon::Search,
        Sign::Sparkle => Icon::Sparkle,
    }
}

pub(super) fn variant(look: Wanted) -> Variant {
    match look {
        Wanted::Default => Variant::Default,
        Wanted::Outline => Variant::Outline,
        Wanted::Secondary => Variant::Secondary,
        Wanted::Destructive => Variant::Destructive,
        Wanted::Ghost => Variant::Ghost,
    }
}

fn attachment(name: &str, state: Upload, progress: u8, vertical: bool) -> chat::Attachment<'_> {
    let state = match state {
        Upload::Idle => chat::State::Idle,
        Upload::Uploading => chat::State::Uploading(progress.min(100)),
        Upload::Processing => chat::State::Processing,
        Upload::Error => chat::State::Error,
        Upload::Done => chat::State::Done,
    };
    chat::Attachment { name, image: None, state, size: Default::default(), vertical }
}

/// The room a component takes in a node that names none. `drawn` is the height
/// it used when it was last drawn, for those whose height follows their words.
pub(super) fn size(canvas: &mut Canvas<'_>, component: &Component, drawn: Option<f32>) -> (f32, f32) {
    use Component as C;
    match component {
        C::Alert { .. } => (360.0, 66.0),
        C::AspectRatio { ratio, .. } => (240.0, 240.0 / ratio),
        C::Attachment { name, state, progress, vertical } => {
            chat::attachment_size(attachment(name, *state, *progress, *vertical))
        }
        C::Avatar { .. } => (40.0, 40.0),
        C::AvatarGroup { names, .. } => (40.0 + 28.0 * names.len() as f32, 36.0),
        C::Badge { text, .. } => (canvas.text_width(12.0, text) + 40.0, 22.0),
        C::Bubble { .. } => (360.0, drawn.unwrap_or(44.0)),
        C::Card { footer, .. } => (320.0, if footer.is_empty() { 120.0 } else { 154.0 }),
        C::Chart { .. } => (360.0, 200.0),
        C::CodeBlock { source, most, .. } => {
            let lines = source.lines().count();
            let shown = if *most > 0 { lines.min(*most) } else { lines };
            (420.0, drawn.unwrap_or(48.0 + 18.0 * shown as f32))
        }
        C::Empty { actions, .. } => (360.0, if actions.is_empty() { 140.0 } else { 180.0 }),
        C::Item { .. } => (360.0, 58.0),
        C::Kbd { keys } => (44.0 * keys.len() as f32, 22.0),
        C::Label { text } => (canvas.text_width(13.0, text) + 8.0, 22.0),
        C::Marker { .. } => (360.0, 28.0),
        C::Message { .. } => (360.0, drawn.unwrap_or(96.0)),
        C::Progress { .. } => (240.0, 28.0),
        C::Separator {} => (240.0, 1.0),
        C::Skeleton { .. } => (240.0, 16.0),
        C::Spinner {} => (20.0, 20.0),
        C::Table { rows, .. } => (360.0, 30.0 * (rows.len() + 2) as f32 + 26.0),
        C::Trace { lines } => (360.0, drawn.unwrap_or(30.0 * lines.len() as f32)),
        C::Typography { .. } => (360.0, drawn.unwrap_or(160.0)),
        C::Tabs { .. }
        | C::Pagination { .. }
        | C::Breadcrumb { .. }
        | C::NavigationMenu { .. }
        | C::Command { .. }
        | C::Accordion { .. }
        | C::Collapsible { .. }
        | C::Carousel { .. }
        | C::Resizable { .. }
        | C::ScrollArea { .. }
        | C::Sidebar { .. }
        | C::FadeText { .. } => nav::size(component, drawn),
        C::Dropdown { .. }
        | C::ContextMenu { .. }
        | C::Menubar { .. }
        | C::DataTable { .. }
        | C::Dialog { .. }
        | C::AlertDialog { .. }
        | C::Sheet { .. }
        | C::Drawer { .. }
        | C::Popover { .. }
        | C::HoverCard { .. }
        | C::Tooltip { .. }
        | C::Toast { .. } => popup::size(canvas, component),
        C::MessageScroller { .. }
        | C::Chat { .. }
        | C::AiMessage { .. }
        | C::Questionnaire { .. }
        | C::ChainOfThought { .. }
        | C::Checkpoint { .. }
        | C::Confirmation { .. }
        | C::Context { .. }
        | C::FileTree { .. }
        | C::InlineCitation { .. }
        | C::ModelSelector { .. }
        | C::PromptInput { .. }
        | C::Plan { .. }
        | C::Queue { .. }
        | C::Reasoning { .. }
        | C::Sources { .. }
        | C::StackTrace { .. }
        | C::Subagent { .. }
        | C::Suggestion { .. }
        | C::Task { .. }
        | C::Terminal { .. }
        | C::TestResults { .. }
        | C::Tool { .. }
        | C::Shimmer { .. }
        | C::ScrollFade { .. }
        | C::FadeBox { .. }
        | C::Direction { .. } => agent::size(component, drawn),
        _ => form::size(canvas, component),
    }
}

/// Draws `component` in `r`. Returns what was done with it, and the height it
/// used when that follows its words.
pub(super) fn draw(
    canvas: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    r: Rect,
    component: &Component,
) -> (Option<Done>, Option<f32>) {
    use Component as C;
    let mut done = None;
    let mut used = None;
    let plain = |action| Some((action, "null".to_owned()));
    let nth = |action, index: usize| Some((action, index.to_string()));
    match component {
        C::Alert { title, text, destructive, action } => {
            if display::alert(canvas, ui, id, r, title, text, *destructive, action) {
                done = plain("action");
            }
        }
        C::AspectRatio { ratio, name } => {
            let shade = Image::rgba(1, 1, || vec![128, 128, 128, 72]);
            // As wide as the node allows without growing taller than it.
            display::aspect_ratio(canvas, ui, id, r.x, r.y, r.w.min(r.h * ratio), *ratio, &shade, name);
        }
        C::Attachment { name, state, progress, vertical } => {
            let shown = attachment(name, *state, *progress, *vertical);
            let (open, remove) = chat::attachment(canvas, ui, id, r.x, r.y, shown);
            done = if remove { plain("remove") } else if open { plain("open") } else { None };
        }
        C::Avatar { name, badge } => {
            let shown = display::Avatar { name, image: None, size: r.w.min(r.h), badge: *badge };
            display::avatar(canvas, ui, id, r.x, r.y, shown);
        }
        C::AvatarGroup { names, most } => {
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let most = if *most == 0 { names.len() } else { *most };
            display::avatar_group(canvas, ui, id, r.x, r.y, &names, most);
        }
        C::Badge { text, variant: look, icon: sign, spinner } => {
            let shown = display::Badge {
                variant: variant(*look),
                icon: sign.map(icon),
                spinner: *spinner,
                most: Some(r.w),
                ..Default::default()
            };
            display::badge(canvas, ui, id, r.x, r.y, text, shown);
        }
        C::Bubble { text, tone, mine, reactions, clamp } => {
            let tone = match tone {
                Tone::Default => chat::Tone::Default,
                Tone::Secondary => chat::Tone::Secondary,
                Tone::Muted => chat::Tone::Muted,
                Tone::Tinted => chat::Tone::Tinted,
                Tone::Outline => chat::Tone::Outline,
                Tone::Ghost => chat::Tone::Ghost,
                Tone::Destructive => chat::Tone::Destructive,
            };
            let reactions: Vec<(&str, u32)> = reactions.iter().map(|r| (r.emoji.as_str(), r.count)).collect();
            let shown = chat::Bubble { text, tone, mine: *mine, reactions: &reactions, clamp: *clamp };
            used = Some(chat::bubble(canvas, ui, id, r, shown));
        }
        C::Card { title, description, action, footer, small } => {
            let words: Vec<&str> = footer.iter().map(String::as_str).collect();
            display::card(canvas, ui, id, r, title, description, action, &words, *small);
            if ui.fired(part(id, 1)) {
                done = plain("action");
            }
            if let Some(index) = (0..words.len()).find(|i| ui.fired(part(id, 10 + i))) {
                done = nth("footer", index);
            }
        }
        C::Chart { labels, series } => {
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            let series: Vec<(&str, &[f32])> = series.iter().map(|s| (s.name.as_str(), s.values.as_slice())).collect();
            display::chart(canvas, ui, id, r, &labels, &series);
        }
        C::CodeBlock { title, source, first_line, highlight, diff, most } => {
            let shown = chat::Code {
                title,
                source,
                first_line: *first_line,
                highlight,
                diff: *diff,
                most: *most,
            };
            used = Some(chat::code_block(canvas, ui, id, r, shown));
        }
        C::Empty { icon: sign, title, text, actions, filled } => {
            let words: Vec<&str> = actions.iter().map(String::as_str).collect();
            if let Some(index) = display::empty(canvas, ui, id, r, icon(*sign), title, text, &words, *filled) {
                done = nth("action", index);
            }
        }
        C::Item { title, text, icon: sign, avatar, surface, action, link } => {
            let media = if avatar.is_empty() {
                display::Media::Icon(icon(*sign))
            } else {
                display::Media::Avatar(avatar)
            };
            let surface = match surface {
                Ground::Plain => display::Surface::Plain,
                Ground::Outline => display::Surface::Outline,
                Ground::Muted => display::Surface::Muted,
            };
            if display::item(canvas, ui, id, r, media, title, text, surface, action, *link) {
                done = plain("press");
            }
        }
        C::Kbd { keys } => {
            let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
            display::kbd_group(canvas, ui, id, r.x, r.y, &keys);
        }
        C::Label { text } => forms::field_label(canvas, ui, r, text, id),
        C::Marker { text, kind, icon: sign, busy, pressable } => {
            let kind = match kind {
                MarkerKind::Inline => chat::Marker::Inline,
                MarkerKind::Separator => chat::Marker::Separator,
                MarkerKind::Bordered => chat::Marker::Bordered,
            };
            if chat::marker(canvas, ui, id, r, text, kind, sign.map(icon), *busy, *pressable) {
                done = plain("press");
            }
        }
        C::Message { who, when, text, mine, head, actions, status } => {
            let actions: Vec<(&str, Icon)> = actions.iter().map(|a| (a.name.as_str(), icon(a.icon))).collect();
            let shown = chat::Message { who, when, text, mine: *mine, head: *head, actions: &actions, status };
            let (height, pressed) = chat::message(canvas, ui, id, r, shown);
            used = Some(height);
            done = pressed.and_then(|index| nth("action", index));
        }
        C::Progress { name, value } => display::progress(canvas, ui, id, r, name, *value),
        C::Separator {} => display::separator(canvas, ui, id, r),
        C::Skeleton { radius } => display::skeleton(canvas, ui, id, r, *radius),
        C::Spinner {} => display::spinner(canvas, ui, id, r.x, r.y, r.w.min(r.h)),
        C::Table { caption, head, rows, footer, actions } => {
            let head: Vec<&str> = head.iter().map(String::as_str).collect();
            let cells: Vec<Vec<&str>> = rows.iter().map(|row| row.iter().map(String::as_str).collect()).collect();
            let rows: Vec<&[&str]> = cells.iter().map(Vec::as_slice).collect();
            let footer = footer.as_ref().map_or(("", ""), |(a, b)| (a.as_str(), b.as_str()));
            popup::with_menu(actions, |menu| {
                display::table(canvas, ui, id, r, caption, &head, &rows, footer, menu);
            });
            done = (0..rows.len()).find_map(|row| {
                let label = popup::chosen(ui, part(part(id, 500 + row), 100))?;
                Some(("press", serde_json::json!([row, label]).to_string()))
            });
        }
        C::Trace { lines } => {
            let more: Vec<Vec<&str>> = lines.iter().map(|l| l.more.iter().map(String::as_str).collect()).collect();
            let lines: Vec<chat::Line<'_>> = lines
                .iter()
                .zip(&more)
                .map(|(line, more)| chat::Line {
                    title: &line.title,
                    detail: &line.detail,
                    state: match line.state {
                        Step::Done => chat::Step::Done,
                        Step::Running => chat::Step::Running,
                        Step::Failed => chat::Step::Failed,
                        Step::Pending => chat::Step::Pending,
                    },
                    more,
                    depth: line.depth.min(6),
                })
                .collect();
            used = Some(chat::trace(canvas, ui, id, r, &lines));
        }
        C::Typography { blocks } => {
            let blocks: Vec<display::Block<'_>> = blocks
                .iter()
                .map(|block| match block {
                    Block::Heading { level, text } => display::Block::Heading(*level, text),
                    Block::Paragraph { text } => display::Block::Paragraph(text),
                    Block::Lead { text } => display::Block::Lead(text),
                    Block::Quote { text } => display::Block::Quote(text),
                    Block::Bullet { text } => display::Block::Bullet(text),
                    Block::Code { text } => display::Block::Code(text),
                })
                .collect();
            used = Some(display::typography(canvas, ui, id, r, &blocks));
        }
        C::Tabs { .. }
        | C::Pagination { .. }
        | C::Breadcrumb { .. }
        | C::NavigationMenu { .. }
        | C::Command { .. }
        | C::Accordion { .. }
        | C::Collapsible { .. }
        | C::Carousel { .. }
        | C::Resizable { .. }
        | C::ScrollArea { .. }
        | C::Sidebar { .. }
        | C::FadeText { .. } => (done, used) = nav::draw(canvas, ui, id, r, component),
        C::Dropdown { .. }
        | C::ContextMenu { .. }
        | C::Menubar { .. }
        | C::DataTable { .. }
        | C::Dialog { .. }
        | C::AlertDialog { .. }
        | C::Sheet { .. }
        | C::Drawer { .. }
        | C::Popover { .. }
        | C::HoverCard { .. }
        | C::Tooltip { .. }
        | C::Toast { .. } => done = popup::draw(canvas, ui, id, r, component),
        C::MessageScroller { .. }
        | C::Chat { .. }
        | C::AiMessage { .. }
        | C::Questionnaire { .. }
        | C::ChainOfThought { .. }
        | C::Checkpoint { .. }
        | C::Confirmation { .. }
        | C::Context { .. }
        | C::FileTree { .. }
        | C::InlineCitation { .. }
        | C::ModelSelector { .. }
        | C::PromptInput { .. }
        | C::Plan { .. }
        | C::Queue { .. }
        | C::Reasoning { .. }
        | C::Sources { .. }
        | C::StackTrace { .. }
        | C::Subagent { .. }
        | C::Suggestion { .. }
        | C::Task { .. }
        | C::Terminal { .. }
        | C::TestResults { .. }
        | C::Tool { .. }
        | C::Shimmer { .. }
        | C::ScrollFade { .. }
        | C::FadeBox { .. }
        | C::Direction { .. } => (done, used) = agent::draw(canvas, ui, id, r, component),
        _ => done = form::draw(canvas, ui, id, r, component),
    }
    (done, used)
}
