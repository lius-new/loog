//! The card over the code that says what is wrong at a place and what the
//! servers know about it.

use std::rc::Rc;
use std::sync::Arc;

use super::super::icons;
use super::card_text::{Said, Step};
use super::pick::{card_origin, chip_tint, count_of, symbol_at};
use super::preview::parse_markdown;
use super::reading::{Painted, Setting};
use super::refactor::Offered;
use super::*;
use crate::features::language_service::diagnostics::{Diagnostic, Severity};
use crate::features::language_service::reply;
use crate::features::keys::actions::Action;
use loog_ui::cards::{self, Part};
use loog_ui::forms::Variant;
use loog_render::{Font, Key, Modifiers};
use std::time::{Duration, Instant};
use super::controls::inks;
use crate::features::markdown::model::{ContentFormat, MarkdownDocument, NodeId, NodeKind};
use crate::ui::kit::text_top;

const WIDTH: f32 = 640.0;
const LEAST: f32 = 220.0;
const HEAD: f32 = 26.0;
const FOOT: f32 = cards::FOOT;
/// The size of the words that say less than the rest.
const SMALL: f32 = cards::SMALL;
const FIX_ROW: f32 = 24.0;
const MARK: f32 = 16.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum HoverAct {
    Definition,
    References,
    Copy,
    Link(usize),
    /// Goes to the peeked definition, or puts it away.
    Open,
    Close,
}

const SIGNATURE_W: f32 = 640.0;

fn parts_of<'a>(buttons: &[(HoverAct, &'a str, &'a str)]) -> Vec<Part<'a>> {
    buttons.iter().map(|&(_, label, key)| Part::Button { label, key }).collect()
}

fn kind_label(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "ERROR",
        Severity::Warning => "WARNING",
        Severity::Information => "INFO",
        Severity::Hint => "HINT",
    }
}

fn kind_tint(severity: Severity) -> Color {
    match severity {
        Severity::Error => c().error,
        Severity::Warning => c().warning,
        Severity::Information => c().accent,
        Severity::Hint => c().text_dim,
    }
}

/// The tool and code after a message.
fn origin_of(problem: &Diagnostic) -> String {
    match (problem.source.as_deref(), problem.code.as_deref()) {
        (Some(source), Some(code)) => format!("{source}({code})"),
        (Some(source), None) => source.to_owned(),
        (None, Some(code)) => code.to_owned(),
        (None, None) => String::new(),
    }
}

/// The name a card gives a server: of a provider's id, `extension.name.part`,
/// the name before the part.
fn server_name(id: &str) -> &str {
    id.rsplit('.').nth(1).unwrap_or(id)
}

/// The blocks of code that open `markdown`, before any words or a rule.
fn leading_blocks(markdown: &str) -> Vec<&str> {
    let mut blocks = Vec::new();
    let mut rest = markdown.trim_start();
    while let Some((body, after)) = rest.strip_prefix("```").and_then(|fenced| fenced.split_once('\n')).and_then(|(_, body)| body.split_once("```")) {
        blocks.push(body.trim());
        rest = after.trim_start();
    }
    blocks
}

/// Whether a block that another follows only says where the symbol lives, as
/// the path of a module or type above a signature does.
pub(super) fn is_container(block: &str) -> bool {
    let block = block.trim();
    !block.is_empty() && !block.contains('\n') && kind_of(&block.replace("::", " ")).is_none()
}

/// The signature `markdown` opens with: its first block of code that is not
/// just where the symbol lives, else all of it.
fn signature_of(markdown: &str) -> String {
    let signature = match leading_blocks(markdown)[..] {
        [first, second, ..] if is_container(first) => Some(second),
        [first, ..] => Some(first),
        [] => markdown.split_once("```").and_then(|(_, rest)| rest.split_once('\n')).and_then(|(_, rest)| rest.split_once("```")).map(|(code, _)| code),
    };
    signature.unwrap_or(markdown).trim().to_owned()
}
/// What a signature declares, as the chip of its kind and a word for it: the
/// first declaring keyword of the usual C-family spellings.
fn kind_of(signature: &str) -> Option<(&'static str, &'static str)> {
    // Some servers tag the kind instead of spelling a keyword.
    if signature.trim_start().starts_with("(method)") {
        return Some(("m", "METHOD"));
    }
    let words: Vec<&str> = signature.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|word| !word.is_empty()).collect();
    let has = |names: &[&str]| words.iter().any(|word| names.contains(word));
    if has(&["fn", "function", "def", "func"]) {
        return Some(if has(&["impl", "self", "this", "method"]) { ("m", "METHOD") } else { ("fn", "FUNCTION") });
    }
    words
        .iter()
        .find_map(|word| match *word {
            "struct" => Some(("S", "STRUCT")),
            "enum" => Some(("E", "ENUM")),
            "trait" | "interface" | "protocol" => Some(("I", "TRAIT")),
            "class" => Some(("C", "CLASS")),
            "mod" | "module" | "namespace" => Some(("{}", "MODULE")),
            "type" | "typedef" | "typealias" => Some(("T", "TYPE")),
            "macro_rules" | "macro" => Some(("fn", "MACRO")),
            "const" | "static" => Some(("c", "CONSTANT")),
            "let" | "var" | "val" => Some(("v", "VARIABLE")),
            _ => None,
        })
        // A field or local: `name: Type` with no declaring keyword.
        .or_else(|| signature.replace("::", "").contains(':').then_some(("f", "FIELD")))
}

/// The row naming a symbol: the chip of its kind, the name, the kind in words.
fn title_row(canvas: &mut Canvas<'_>, row: Rect, name: &str, kind: Option<(&str, &str)>) {
    let mut left = row.x;
    if let Some((badge, word)) = kind {
        cards::chip(canvas, Rect::new(row.x, row.y + 1.0, 20.0, 18.0), 4.0, chip_tint(badge), badge);
        left += 28.0;
        let wide = canvas.text_width(SMALL, word);
        canvas.text(row.x + row.w - wide, text_top(row, SMALL), SMALL, c().text_faint, word);
    }
    canvas.font(Font { bold: true, ..Font::MONO }, |canvas| {
        canvas.text_fit(left, text_top(row, UI_SIZE), (row.x + row.w - left - 80.0).max(0.0), UI_SIZE, c().text_bright, name);
    });
}

const PAD: f32 = 12.0;
const LINE: f32 = 18.0;
/// How long a copy button says that it copied.
const COPIED_FOR: Duration = Duration::from_millis(1400);
const FIXES: usize = 4;

/// What the card over the code is.
#[derive(Clone, Default)]
pub(crate) enum Card {
    #[default]
    Hover,
    /// The parameters of the call being typed.
    Signature(Box<SignatureView>),
    /// A definition read where one is.
    Peek(Box<PeekView>),
    /// Lines said as they are: what colours a place.
    Report(Vec<String>),
}

#[derive(Clone)]
pub(crate) struct SignatureView {
    pub(super) label: String,
    /// The active parameter, as characters of the label.
    pub(super) active: Option<std::ops::Range<usize>>,
}

#[derive(Clone)]
pub(crate) struct PeekView {
    pub(super) title: String,
    /// The number of the first line.
    pub(super) first: usize,
    pub(super) lines: Vec<String>,
}

pub(crate) struct Info {
    pub(super) pane: PaneId,
    pub(super) offset: usize,
    pub(super) problems: Vec<Diagnostic>,
    pub(super) card: Card,
    markdown: String,
    docs: Option<Rc<MarkdownDocument>>,
    /// What a server offers to do about the problems.
    pub(super) fixes: Offered,
    /// How tall what it holds was when last drawn.
    tall: f32,
    /// How much of it showed, which is as far as it scrolls short of its end.
    room: f32,
    /// The words drawn last, and what of them is selected, from where to where.
    pub(super) said: Said,
    selected: Option<(usize, usize)>,
    /// Set once the card was pressed on: the chords for text are its own.
    focused: bool,
    /// Where the card and the word it is about were drawn: the pointer on
    /// them, or between them, keeps the card.
    held: Option<(Rect, Rect)>,
    copied_at: Option<Instant>,
    pub(super) scroll: f32,
    /// The server that said what the card shows.
    pub(super) server: Option<String>,
    /// Where the links drawn last lead.
    links: Vec<String>,
    /// The wide blocks of the documentation, and how far each is scrolled
    /// sideways.
    wide: Vec<(NodeId, Rect, f32)>,
    pub(super) across: std::collections::HashMap<NodeId, f32>,
}

impl Info {
    pub(super) fn new(pane: PaneId, offset: usize, problems: Vec<Diagnostic>) -> Self {
        Self { pane, offset, problems, card: Card::Hover, markdown: String::new(), docs: None, fixes: Vec::new(), copied_at: None, held: None, said: Said::default(), selected: None, focused: false, tall: 0.0, room: 0.0, scroll: 0.0, server: None, links: Vec::new(), wide: Vec::new(), across: Default::default() }
    }

    /// Adds what a server says, as Markdown.
    pub(super) fn say(&mut self, markdown: &str) {
        if !self.markdown.is_empty() {
            self.markdown.push_str("\n\n---\n\n");
        }
        self.markdown.push_str(markdown);
        self.docs = parse_markdown(Arc::new(self.markdown.clone()), ContentFormat::Markdown).ok().map(Rc::new);
    }
}

/// The mark and colour of a kind of completion, by the protocol's number.
pub(super) fn kind_mark(kind: Option<u32>) -> (icondata::Icon, Color) {
    use crate::features::highlighting::HighlightId as H;
    let (icon, style) = match kind {
        Some(2 | 4) => (icondata::VsSymbolMethod, H::FUNCTION_METHOD),
        Some(3) => (icondata::VsSymbolMethod, H::FUNCTION),
        Some(5) => (icondata::VsSymbolField, H::PROPERTY),
        Some(6) => (icondata::VsSymbolVariable, H::PROPERTY),
        Some(7) => (icondata::VsSymbolClass, H::TYPE),
        Some(8) => (icondata::VsSymbolInterface, H::TYPE_BUILTIN),
        Some(9) => (icondata::VsSymbolNamespace, H::TYPE),
        Some(10) => (icondata::VsSymbolProperty, H::PROPERTY),
        Some(11 | 12) => (icondata::VsSymbolNumeric, H::NUMBER),
        Some(13) => (icondata::VsSymbolEnum, H::TYPE),
        Some(14) => (icondata::VsSymbolKeyword, H::KEYWORD),
        Some(15) => (icondata::VsSymbolSnippet, H::STRING),
        Some(16) => (icondata::VsSymbolColor, H::STRING),
        Some(17) => (icondata::VsSymbolFile, H::STRING),
        Some(19) => (icondata::VsFolder, H::STRING),
        Some(20) => (icondata::VsSymbolEnumMember, H::CONSTANT),
        Some(21) => (icondata::VsSymbolConstant, H::CONSTANT),
        Some(22) => (icondata::VsSymbolStructure, H::TYPE),
        Some(23) => (icondata::VsSymbolEvent, H::FUNCTION),
        Some(24) => (icondata::VsSymbolOperator, H::OPERATOR),
        Some(25) => (icondata::VsSymbolParameter, H::TYPE),
        _ => (icondata::VsSymbolString, H::STRING),
    };
    (icon, c().syntax_color(style))
}

/// `text` broken where its words pass `width`.
fn wrapped(canvas: &mut Canvas<'_>, text: &str, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for source in text.lines() {
        let mut line = String::new();
        for word in source.split_inclusive(' ') {
            if !line.is_empty() && canvas.text_width(UI_SIZE, &line) + canvas.text_width(UI_SIZE, word) > width {
                lines.push(std::mem::take(&mut line));
            }
            line.push_str(word);
        }
        lines.push(line);
    }
    lines
}

/// Where the links of a card's documentation lead, of those a card follows.
fn destinations(document: &MarkdownDocument, painted: Painted) -> Vec<(Rect, String)> {
    painted
        .links
        .into_iter()
        .filter_map(|(r, node)| match &document.node(node)?.kind {
            NodeKind::Link { destination, .. } => Some((r, destination.clone())),
            _ => None,
        })
        .collect()
}

/// The selection over the words, thin enough to read them through.
fn mark_selected(canvas: &mut Canvas<'_>, said: &Said, selected: Option<(usize, usize)>) {
    let Some((from, to)) = selected else { return };
    for mark in said.marks(from.min(to)..from.max(to)) {
        canvas.fill(mark, c().accent.with_alpha(70));
    }
}

impl Shell {
    pub(super) fn draw_hover(&mut self, canvas: &mut Canvas<'_>) {
        self.follow_hover();
        canvas.font(Font::SANS, |canvas| self.draw_cards(canvas));
    }

    /// Whether something was copied a moment ago, to say so on its button.
    fn just_copied(&self, canvas: &mut Canvas<'_>) -> bool {
        let fresh = self.language.info.as_ref().and_then(|info| info.copied_at).is_some_and(|at| at.elapsed() < COPIED_FOR);
        if fresh {
            canvas.animate();
        }
        fresh
    }

    fn draw_cards(&mut self, canvas: &mut Canvas<'_>) {
        let Some(info) = &self.language.info else { return };
        let (pane, offset) = (info.pane, info.offset);
        match &info.card {
            Card::Signature(view) => {
                let view = view.clone();
                return self.draw_signature(canvas, pane, offset, &view);
            }
            Card::Peek(view) => {
                let view = view.clone();
                return self.draw_peek(canvas, &view);
            }
            Card::Report(lines) => {
                let lines = lines.clone();
                return self.draw_report(canvas, pane, offset, &lines);
            }
            Card::Hover => {}
        }
        if info.problems.is_empty() && info.docs.is_none() {
            return;
        }
        let mut problems = info.problems.clone();
        problems.sort_by_key(|problem| problem.severity);
        let docs = info.docs.clone();
        let server = info.server.clone();
        let fixes: Vec<String> = info.fixes.iter().take(FIXES).map(|(_, fix)| fix.title.clone()).collect();
        // Held to the end of what there is, which a narrower card may move.
        let (known, scroll) = (info.tall, info.scroll.min((info.tall - info.room).max(0.0)));
        // Words alone declare nothing: a kind and a signature are read from code.
        let code_said = docs.is_some() && info.markdown.contains("```");
        let kind = code_said.then(|| kind_of(&signature_of(&info.markdown))).flatten();
        let info_lines: Vec<String> = info.markdown.lines().filter(|line| !line.starts_with("```")).map(str::to_owned).collect();
        let copied = self.just_copied(canvas);
        let Some((x, y)) = self.point_of(pane, offset) else { return };
        // Every card is laid out alike: headed by the symbol it is at, or
        // where there is none by the kinds of what is wrong there.
        let name = match self.workspace.editor(pane) {
            Some(editor) => symbol_at(editor.buffer().text(), offset).1.to_owned(),
            None => String::new(),
        };
        let mut kinds: Vec<Severity> = problems.iter().map(|problem| problem.severity).collect();
        kinds.dedup();
        let mark = if name.is_empty() && kinds.len() < 2 { 0.0 } else { MARK };
        let head = if !name.is_empty() || !problems.is_empty() { HEAD } else { 0.0 };
        let copy = match (copied, code_said, problems.is_empty()) {
            (true, ..) => tr("Copied"),
            (_, true, _) => tr("Copy signature"),
            (_, _, false) => tr("Copy message"),
            _ => tr("Copy"),
        };
        let buttons: Vec<(HoverAct, &str, &str)> = if !name.is_empty() {
            vec![
                (HoverAct::Definition, tr("Go to definition"), "Ctrl+click"),
                (HoverAct::References, tr("References"), ""),
                (HoverAct::Copy, copy, ""),
            ]
        } else {
            vec![(HoverAct::Copy, copy, "")]
        };
        let note = server.map(|id| server_name(&id).to_owned()).unwrap_or_else(|| {
            let mut sources: Vec<&str> = problems.iter().filter_map(|problem| problem.source.as_deref()).collect();
            sources.dedup();
            sources.join(", ")
        });
        let foot = if buttons.is_empty() { 0.0 } else { FOOT };
        let footer = cards::bar_width(canvas, &parts_of(&buttons), &note);
        let widest = problems
            .iter()
            .flat_map(|problem| problem.message.lines().map(|line| (line, origin_of(problem))))
            .map(|(line, origin)| canvas.text_width(UI_SIZE, line) + canvas.text_width(UI_SIZE, &origin) + mark + 12.0)
            .fold(footer - PAD * 2.0, f32::max);
        // The documentation is as wide as its longest line, up to the most a
        // card takes.
        let said = if docs.is_some() {
            info_lines.iter().map(|line| canvas.text_width(UI_SIZE, line).max(canvas.font(Font::MONO, |canvas| canvas.text_width(UI_SIZE, line))) + 20.0).fold(0.0_f32, f32::max)
        } else {
            0.0
        };
        let widest = widest.max(said) + PAD * 2.0;
        let width = widest.clamp(LEAST, WIDTH).min(self.window.0 - 8.0);
        let inner = width - PAD * 2.0;
        let fix_block = if fixes.is_empty() { 0.0 } else { fixes.len() as f32 * FIX_ROW + 9.0 };
        let screen = Rect::new(0.0, TITLE_H, self.window.0, (self.window.1 - TITLE_H - STATUS_H).max(0.0));
        let chrome = head + fix_block + foot + PAD;
        let height = (chrome + known.max(LINE)).min((screen.h * 0.7).max(chrome + LINE));
        let anchor = Rect::new(x, y, 1.0, self.code.line_height);
        let (left, top) = card_origin(anchor, screen, width, height);
        let area = Rect::new(left, top, width, height);
        cards::card(canvas, &self.controls.ui, area);
        self.controls.block(area);
        self.hits.push(area, Hit::Hover);
        let word = self.word_rect(pane, offset).unwrap_or(anchor);
        if let Some(info) = &mut self.language.info {
            info.held = Some((area, word));
        }

        if head > 0.0 {
            let row = Rect::new(left + PAD, top + 6.0, inner, 20.0);
            if name.is_empty() {
                let mut at = row.x;
                for kind in &kinds {
                    let count = problems.iter().filter(|problem| problem.severity == *kind).count();
                    let label = match problems.len() {
                        1 => kind_label(*kind).to_owned(),
                        _ => format!("{} {count}", kind_label(*kind)),
                    };
                    let wide = cards::chip_width(canvas, &label);
                    cards::chip(canvas, Rect::new(at, row.y, wide, 18.0), 4.0, kind_tint(*kind), &label);
                    at += wide + 6.0;
                }
                if problems.len() > 1 {
                    let total = count_of(problems.len(), "problem", "problems");
                    let wide = canvas.text_width(SMALL, &total);
                    canvas.text(row.x + row.w - wide, text_top(row, SMALL), SMALL, c().text_faint, &total);
                }
            } else {
                title_row(canvas, row, &name, kind);
            }
        }

        let body = Rect::new(left, top + head + PAD * 0.5, width, (height - chrome).max(0.0));
        let mut tall = 0.0;
        let mut links: Vec<(Rect, String)> = Vec::new();
        let mut wide = Vec::new();
        let mut said = Said { area: body, ..Said::default() };
        let selected = self.language.info.as_ref().and_then(|info| info.selected);
        canvas.clip(body, |canvas| {
            let from = body.y - scroll;
            let mut at = from;
            for (index, problem) in problems.iter().enumerate() {
                if index > 0 {
                    canvas.fill(Rect::new(left + PAD, at + 4.0, inner, 1.0), c().border);
                    at += 9.0;
                }
                if mark > 0.0 {
                    canvas.round(Rect::new(left + PAD, at + (LINE - 8.0) * 0.5, 8.0, 8.0), 2.0, kind_tint(problem.severity));
                }
                let text_left = left + PAD + mark;
                let room = inner - mark;
                let mut lines = wrapped(canvas, &problem.message, room);
                let origin = origin_of(problem);
                let origin_width = canvas.text_width(UI_SIZE, &origin);
                let fits = lines.last().is_some_and(|last| canvas.text_width(UI_SIZE, last) + origin_width + 12.0 <= room);
                if !origin.is_empty() && !fits {
                    lines.push(String::new());
                }
                let last = lines.len().saturating_sub(1);
                for (number, line) in lines.iter().enumerate() {
                    let row = Rect::new(text_left, at, room, LINE);
                    canvas.text(row.x, text_top(row, UI_SIZE), UI_SIZE, c().text_bright, line);
                    let shown = canvas.visible(row);
                    let mut measure = |start: &str| canvas.text_width(UI_SIZE, start);
                    said.push(row, line, shown.then_some(&mut measure as &mut dyn FnMut(&str) -> f32));
                    if number == last && !origin.is_empty() {
                        // The code links to what documents it, where the server says.
                        let link = problem.documentation_url.as_ref().filter(|url| url.starts_with("http://") || url.starts_with("https://"));
                        let ink = if link.is_some() { c().accent } else { c().text_faint };
                        let spot = Rect::new(row.x + room - origin_width, at, origin_width, LINE);
                        canvas.text(spot.x, text_top(spot, UI_SIZE), UI_SIZE, ink, &origin);
                        links.extend(link.map(|url| (spot, url.clone())));
                    }
                    at += LINE;
                }
                said.line();
            }
            if let Some(document) = &docs {
                if !problems.is_empty() {
                    canvas.fill(Rect::new(left + PAD, at + 4.0, inner, 1.0), c().border);
                    at += 10.0;
                }
                let (high, found, blocks) = self.card_markdown(canvas, document, (left + PAD, at, inner), Setting { body: UI_SIZE, leading: LINE }, Some(&mut said));
                at += high;
                links.extend(destinations(document, found));
                wide = blocks;
            }
            tall = at - from;
            mark_selected(canvas, &said, selected);
        });
        self.card_bars(canvas, body, wide);
        if let Some(info) = &mut self.language.info {
            info.said = said;
        }
        let mut urls = Vec::new();
        for (spot, url) in links {
            if spot.y >= body.y && spot.y + spot.h <= body.y + body.h {
                self.hits.push(spot, Hit::HoverAct(HoverAct::Link(urls.len())));
                urls.push(url);
            }
        }
        if tall > body.h {
            let next = loog_ui::display::scroll_bar(canvas, &mut self.controls.ui, loog_ui::core::id("hover-bar"), body, tall, scroll.min(tall - body.h), false);
            if let Some(info) = &mut self.language.info {
                info.scroll = next;
            }
        }

        let mut down = top + height - foot - fix_block;
        if !fixes.is_empty() {
            canvas.fill(Rect::new(left + 1.0, down, width - 2.0, 1.0), c().border);
            down += 5.0;
            for (index, title) in fixes.iter().enumerate() {
                let row = Rect::new(left + 7.0, down, width - 14.0, FIX_ROW);
                let look = loog_ui::kit::hot_row(&mut self.controls.ui, loog_ui::core::part(loog_ui::core::id("quick-fix"), index), title, row);
                loog_ui::kit::row_fill(canvas, &self.controls.ui, row, 5.0, look, None);
                canvas.text_fit(row.x + 8.0, text_top(row, UI_SIZE), row.w - 16.0, UI_SIZE, c().accent, title);
                self.hits.push(row, Hit::QuickFix(index));
                down += FIX_ROW;
            }
        }
        if foot > 0.0 {
            self.card_footer(canvas, area, &buttons, &note);
        }
        if let Some(info) = &mut self.language.info {
            info.links = urls;
            info.room = body.h;
            if (info.tall - tall).abs() > 0.5 {
                info.tall = tall;
                canvas.animate();
            }
        }
    }

    fn draw_report(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, offset: usize, lines: &[String]) {
        let Some((x, y)) = self.point_of(pane, offset) else { return };
        let screen = Rect::new(0.0, TITLE_H, self.window.0, (self.window.1 - TITLE_H - STATUS_H).max(0.0));
        let shown = lines.len().min(14);
        let widest = lines.iter().map(|line| canvas.text_width(UI_SIZE, line)).fold(LEAST, f32::max);
        let width = (widest + PAD * 2.0).min(WIDTH).min(self.window.0 - 8.0);
        let height = shown as f32 * LINE + PAD;
        let (left, top) = card_origin(Rect::new(x, y, 1.0, self.code.line_height), screen, width, height);
        let area = Rect::new(left, top, width, height);
        cards::card(canvas, &self.controls.ui, area);
        self.controls.block(area);
        self.hits.push(area, Hit::Hover);
        for (index, line) in lines.iter().take(shown).enumerate() {
            let row = Rect::new(left + PAD, top + PAD * 0.5 + index as f32 * LINE, width - PAD * 2.0, LINE);
            canvas.text_fit(row.x, text_top(row, UI_SIZE), row.w, UI_SIZE, c().text, line);
        }
    }

    /// The bars of the documentation's wide blocks, within `body`.
    fn card_bars(&mut self, canvas: &mut Canvas<'_>, body: Rect, wide: Vec<(NodeId, Rect, f32)>) {
        for &(node, r, extent) in &wide {
            if r.y + r.h <= body.y || r.y >= body.y + body.h {
                continue;
            }
            let Some(info) = &self.language.info else { return };
            let offset = info.across.get(&node).copied().unwrap_or(0.0);
            let id = loog_ui::core::part(loog_ui::core::id("hover-wide"), node.0 + 1);
            let mut next = offset;
            canvas.clip(body, |canvas| next = loog_ui::display::scroll_bar(canvas, &mut self.controls.ui, id, r, extent, offset, true));
            if let Some(info) = &mut self.language.info {
                if next != offset {
                    info.across.insert(node, next);
                }
            }
        }
        if let Some(info) = &mut self.language.info {
            info.wide = wide;
        }
    }

    /// Scrolls the wide block of the card under the pointer sideways.
    pub(super) fn scroll_hover_across(&mut self, x: f32, y: f32, delta: f32) -> bool {
        let Some(info) = &mut self.language.info else { return false };
        let Some(&(node, r, extent)) = info.wide.iter().find(|(_, r, _)| r.contains(x, y)) else { return false };
        let offset = info.across.entry(node).or_default();
        *offset = (*offset + delta * LINE * 3.0).clamp(0.0, (extent - r.w).max(0.0));
        true
    }

    /// The buttons along the foot of a card, and the server's name at its end.
    fn card_footer(&mut self, canvas: &mut Canvas<'_>, card: Rect, buttons: &[(HoverAct, &str, &str)], note: &str) {
        let placed = cards::bar(canvas, &mut self.controls.ui, &inks(), card, &parts_of(buttons), note);
        for (r, (act, _, _)) in placed.iter().zip(buttons) {
            self.hits.push(*r, Hit::HoverAct(*act));
        }
    }

    /// The signature of the call being typed, the parameter at the caret lit.
    fn draw_signature(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, offset: usize, view: &SignatureView) {
        const WELL: f32 = 34.0;
        const TITLE: f32 = 28.0;
        const DOCS_GAP: f32 = 10.0;
        let Some(info) = &self.language.info else { return };
        let (docs, server, known, scroll) = (info.docs.clone(), info.server.as_deref().map(server_name).unwrap_or_default().to_owned(), info.tall, info.scroll);
        let info_selected = info.selected;
        let copied = self.just_copied(canvas);
        let Some((x, y)) = self.point_of(pane, offset) else { return };
        let head = view.label.split('(').next().unwrap_or_default().trim();
        let name = head.rsplit('.').next().unwrap_or(head);
        let buttons = [
            (HoverAct::Definition, tr("Go to definition"), "Ctrl+click"),
            (HoverAct::References, tr("References"), ""),
            (HoverAct::Copy, if copied { tr("Copied") } else { tr("Copy signature") }, ""),
        ];
        let footer = cards::bar_width(canvas, &parts_of(&buttons), &server);
        let label_wide = canvas.font(Font::MONO, |canvas| canvas.text_width(UI_SIZE, &view.label));
        let wanted = (label_wide + 16.0 + PAD * 2.0).max(footer);
        let wanted = if docs.is_some() { wanted.max(480.0) } else { wanted };
        let width = wanted.clamp(LEAST, SIGNATURE_W).min(self.window.0 - 8.0);
        let inner = width - PAD * 2.0;
        let chrome = PAD + TITLE + WELL + FOOT + 4.0;
        let docs_h = if docs.is_some() { known.max(LINE) + DOCS_GAP } else { 0.0 };
        let screen = Rect::new(0.0, TITLE_H, self.window.0, (self.window.1 - TITLE_H - STATUS_H).max(0.0));
        let height = (chrome + docs_h).min((screen.h * 0.7).max(chrome));
        let (left, top) = card_origin(Rect::new(x, y, 1.0, self.code.line_height), screen, width, height);
        let area = Rect::new(left, top, width, height);
        cards::card(canvas, &self.controls.ui, area);
        self.controls.block(area);
        self.hits.push(area, Hit::Hover);

        let mut down = top + PAD;
        let kind = kind_of(&view.label).filter(|(badge, _)| *badge != "f").unwrap_or(("fn", "FUNCTION"));
        title_row(canvas, Rect::new(left + PAD, down, inner, 20.0), name, Some(kind));
        down += TITLE;

        // The signature in its well; a long one is moved so the parameter shows.
        let well = Rect::new(left + PAD, down, inner, WELL);
        canvas.outline(well, 5.0, 1.0, c().bg, c().border);
        let chars: Vec<char> = view.label.chars().collect();
        let (from, to) = view.active.as_ref().map_or((chars.len(), chars.len()), |r| (r.start.min(chars.len()), r.end.min(chars.len())));
        let (from, to) = (from.min(to), to);
        let pieces = [chars[..from].iter().collect::<String>(), chars[from..to].iter().collect(), chars[to..].iter().collect()];
        let strong = Font { bold: true, ..Font::MONO };
        let widths: Vec<f32> = pieces
            .iter()
            .enumerate()
            .map(|(index, piece)| canvas.font(if index == 1 { strong } else { Font::MONO }, |canvas| canvas.text_width(UI_SIZE, piece)))
            .collect();
        let text = Rect::new(well.x + 8.0, well.y, well.w - 16.0, well.h);
        let shift = (widths[0] + widths[1] - text.w).max(0.0).min(widths[0]);
        let mut said = Said { area: Rect::new(left, well.y, width, (top + height - FOOT - well.y).max(0.0)), ..Said::default() };
        let selected = info_selected;
        canvas.clip(text, |canvas| {
            let mut at = text.x - shift;
            for (index, piece) in pieces.iter().enumerate() {
                let (font, ink) = if index == 1 { (strong, c().accent) } else { (Font::MONO, c().text) };
                let top = text_top(text, UI_SIZE);
                canvas.font(font, |canvas| {
                    canvas.text(at, top, UI_SIZE, ink, piece);
                    let mut measure = |start: &str| canvas.text_width(UI_SIZE, start);
                    said.push(Rect::new(at, text.y, widths[index], text.h), piece, Some(&mut measure));
                });
                at += widths[index];
            }
            mark_selected(canvas, &said, selected);
        });
        said.line();
        let labelled = said.text.len();
        down += WELL + DOCS_GAP;

        let mut tall = 0.0;
        let mut urls = Vec::new();
        let body = Rect::new(left, down, width, (top + height - FOOT - down).max(0.0));
        if let Some(document) = &docs {
            let mut links = Vec::new();
            let mut wide = Vec::new();
            canvas.clip(body, |canvas| {
                let (high, found, blocks) = self.card_markdown(canvas, document, (left + PAD, body.y - scroll, inner), Setting { body: UI_SIZE, leading: LINE }, Some(&mut said));
                (tall, links, wide) = (high, destinations(document, found), blocks);
                // The signature's own words are marked in its well.
                mark_selected(canvas, &said, selected.map(|(from, to)| (from.max(labelled), to.max(labelled))));
            });
            self.card_bars(canvas, body, wide);
            for (spot, url) in links {
                if spot.y >= body.y && spot.y + spot.h <= body.y + body.h {
                    self.hits.push(spot, Hit::HoverAct(HoverAct::Link(urls.len())));
                    urls.push(url);
                }
            }
        }
        self.card_footer(canvas, area, &buttons, &server);
        if let Some(info) = &mut self.language.info {
            info.said = said;
            info.links = urls;
            info.room = body.h;
            if (info.tall - tall).abs() > 0.5 {
                info.tall = tall;
                canvas.animate();
            }
        }
    }

    /// A definition read along the bottom, without going to it.
    fn draw_peek(&mut self, canvas: &mut Canvas<'_>, view: &PeekView) {
        let row = self.code.line_height;
        let screen = Rect::new(0.0, TITLE_H, self.window.0, (self.window.1 - TITLE_H - STATUS_H).max(0.0));
        let height = ((view.lines.len() + 1) as f32 * row + 16.0).min(screen.h * 0.65);
        let area = Rect::new(screen.x + 4.0, screen.y + screen.h - height - 4.0, screen.w - 8.0, height);
        canvas.outline(area, 4.0, 1.0, c().surface, c().border);
        self.controls.block(area);
        self.hits.push(area, Hit::Hover);
        let head = Rect::new(area.x + 8.0, area.y + 4.0, area.w - 100.0, row);
        canvas.text_fit(head.x, text_top(head, SMALL), head.w, SMALL, c().text_soft, &view.title);
        let open = Rect::new(area.x + area.w - 84.0, head.y, 48.0, row);
        let close = Rect::new(area.x + area.w - 30.0, head.y, 24.0, row);
        self.control(canvas, open, tr("Open"), Variant::Link, Hit::HoverAct(HoverAct::Open));
        let look = loog_ui::kit::hot_row(&mut self.controls.ui, loog_ui::core::id("peek-close"), "", close);
        loog_ui::kit::row_fill(canvas, &self.controls.ui, close, 4.0, look, None);
        icons::draw(canvas, icondata::VsClose, close.x + 12.0, close.y + close.h * 0.5, 13.0, c().accent);
        self.hits.push(close, Hit::HoverAct(HoverAct::Close));
        let code = Rect::new(area.x + 8.0, area.y + row + 8.0, area.w - 16.0, (area.h - row - 12.0).max(0.0));
        canvas.clip(code, |canvas| {
            for (index, line) in view.lines.iter().enumerate() {
                let r = Rect::new(code.x, code.y + index as f32 * row, code.w, row);
                if index == 0 {
                    canvas.fill(r, c().active_line);
                }
                let line = format!("{:>4}  {line}", view.first + index);
                canvas.font(Font::MONO, |canvas| canvas.text_fit(r.x, text_top(r, UI_SIZE), r.w, UI_SIZE, c().text_bright, &line));
            }
        });
    }

    pub(super) fn hover_act(&mut self, act: HoverAct) {
        let Some(info) = &self.language.info else { return };
        let (pane, offset) = (info.pane, info.offset);
        if act == HoverAct::Copy {
            if let Card::Signature(view) = &info.card {
                self.copied = Some(view.label.clone());
                self.mark_copied();
                return;
            }
        }
        match act {
            HoverAct::Open => self.open_peek(),
            HoverAct::Close => self.close_info(),
            HoverAct::Link(index) => {
                if let Some(url) = info.links.get(index).filter(|url| url.starts_with("http://") || url.starts_with("https://")) {
                    if let Err(error) = crate::infrastructure::update::open_page(url) {
                        self.tell(crate::domain::notification_center::Severity::Error, error.to_string());
                    }
                }
            }
            HoverAct::Copy => {
                let messages = || info.problems.iter().map(|problem| problem.message.trim()).collect::<Vec<_>>().join("\n");
                let text = if info.docs.is_some() && info.markdown.contains("```") {
                    signature_of(&info.markdown)
                } else if !info.problems.is_empty() {
                    messages()
                } else {
                    info.markdown.trim().to_owned()
                };
                self.copied = Some(text);
                self.mark_copied();
            }
            HoverAct::Definition | HoverAct::References => {
                self.language.info = None;
                if let Some(mut editor) = self.workspace.editor_mut(pane) {
                    editor.set_selection(loog_editor_core::text::Selection::caret(offset));
                }
                self.focus = Focus::Text;
                let action = match act {
                    HoverAct::Definition => Action::GoToDefinition,
                    _ => Action::FindAllReferences,
                };
                self.run(Command::Do(action));
            }
        }
    }

    fn mark_copied(&mut self) {
        if let Some(info) = &mut self.language.info {
            info.copied_at = Some(Instant::now());
        }
    }

    /// Where the word at `offset` is drawn.
    fn word_rect(&mut self, pane: PaneId, offset: usize) -> Option<Rect> {
        let (start, end) = {
            let text = self.workspace.editor(pane)?.buffer().text();
            let (start, name) = symbol_at(text, offset);
            (start, start + name.len())
        };
        let (x, y) = self.point_of(pane, start)?;
        let (to, _) = self.point_of(pane, end)?;
        Some(Rect::new(x, y, (to - x).max(1.0), self.code.line_height))
    }

    /// Whether `offset` of `pane` is still what the card is about: the same
    /// word, or the same underline.
    pub(super) fn card_is_about(&self, pane: PaneId, offset: usize) -> bool {
        let Some(info) = self.language.info.as_ref().filter(|info| info.pane == pane) else { return false };
        if info.offset == offset || info.problems.iter().any(|problem| problem.range.contains(&offset)) {
            return true;
        }
        let Some(editor) = self.workspace.editor(pane) else { return false };
        let text = editor.buffer().text();
        let (start, name) = symbol_at(text, info.offset);
        !name.is_empty() && (start..=start + name.len()).contains(&offset)
    }

    /// Whether the pointer is on the card, or crossing to it from its word.
    pub(super) fn over_card(&self, x: f32, y: f32) -> bool {
        let Some((card, word)) = self.language.info.as_ref().and_then(|info| info.held) else { return false };
        if card.contains(x, y) {
            return true;
        }
        let (top, bottom) = if card.y >= word.y + word.h {
            (word.y + word.h, card.y)
        } else {
            (card.y + card.h, word.y)
        };
        let left = card.x.min(word.x);
        let right = (card.x + card.w).max(word.x + word.w);
        x >= left && x <= right && y >= top && y <= bottom
    }

    /// Whether the pointer is over words of the card.
    pub(super) fn over_card_words(&self) -> bool {
        let (x, y) = self.pointer;
        self.language.info.as_ref().is_some_and(|info| info.said.area.contains(x, y))
    }

    /// A press on the card: it takes the keys, and on its words starts a
    /// selection by character, word or line.
    pub(super) fn press_card(&mut self, x: f32, y: f32, extend: bool, clicks: u8) {
        if !self.over_card_words() {
            if let Some(info) = &mut self.language.info {
                info.focused = true;
            }
            return;
        }
        let Some(info) = &mut self.language.info else { return };
        info.focused = true;
        let at = info.said.offset_at(x, y);
        let taken = match clicks {
            1 => (info.selected.filter(|_| extend).map_or(at, |selected| selected.0), at),
            2 => {
                let word = info.said.word(at);
                (word.start, word.end)
            }
            _ => {
                let line = info.said.line_around(at);
                (line.start, line.end)
            }
        };
        info.selected = Some(taken);
        if clicks == 1 {
            self.drag = Some(Drag::CardText);
        }
    }

    /// Draws the selection out to the pointer, scrolling where it leaves the
    /// words.
    pub(super) fn drag_card(&mut self, x: f32, y: f32) {
        let Some(area) = self.language.info.as_ref().map(|info| info.said.area) else { return };
        if y < area.y {
            self.scroll_hover(-0.34);
        } else if y > area.y + area.h {
            self.scroll_hover(0.34);
        }
        let Some(info) = &mut self.language.info else { return };
        let at = info.said.offset_at(x, y.clamp(area.y, area.y + area.h - 1.0));
        if let Some(selected) = &mut info.selected {
            selected.1 = at;
        }
    }

    pub(super) fn leave_card(&mut self) {
        if let Some(info) = &mut self.language.info {
            info.focused = false;
            info.selected = None;
        }
    }

    /// What is selected in the card that has the keys.
    pub(super) fn card_selection(&self) -> Option<String> {
        let info = self.language.info.as_ref().filter(|info| info.focused)?;
        let (from, to) = info.selected?;
        info.said.text.get(from.min(to)..from.max(to)).filter(|text| !text.is_empty()).map(|text| text.trim_end_matches('\n').to_owned())
    }

    pub(super) fn select_card(&mut self) {
        if let Some(info) = &mut self.language.info {
            info.focused = true;
            info.selected = Some((0, info.said.text.len()));
        }
    }

    /// Select all and the arrows with Shift, in the card that has the keys.
    pub(super) fn card_text_key(&mut self, key: Key, mods: Modifiers) -> bool {
        let Some(info) = self.language.info.as_mut().filter(|info| info.focused) else { return false };
        if mods.ctrl && !mods.shift && matches!(key, Key::Char('a' | 'A')) {
            self.select_card();
            return true;
        }
        let (forward, by) = match key {
            Key::Left | Key::Right => (key == Key::Right, if mods.ctrl { Step::Word } else { Step::Character }),
            Key::Up | Key::Down => (key == Key::Down, Step::Row),
            _ => return false,
        };
        let Some(selected) = info.selected.as_mut().filter(|_| mods.shift) else { return false };
        selected.1 = info.said.step(selected.1, forward, by);
        true
    }

    /// The menu of the card's words.
    pub(super) fn card_menu(&mut self, x: f32, y: f32) {
        if let Some(info) = &mut self.language.info {
            info.focused = true;
        }
        let rows = vec![
            MenuItem::new(tr("Copy"), Command::Copy(false)).enabled(self.card_selection().is_some()),
            MenuItem::new(tr("Select All"), Command::SelectCard),
        ];
        self.popup = Some(super::menus::context_menu(x, y, rows));
    }

    /// Scrolls the card under the pointer.
    pub(super) fn scroll_hover(&mut self, down: f32) {
        if let Some(info) = &mut self.language.info {
            let most = (info.tall - info.room).max(0.0);
            info.scroll = (info.scroll + down * LINE * 3.0).clamp(0.0, most);
        }
    }

    pub(super) fn choose_fix(&mut self, index: usize) {
        let Some(info) = self.language.info.take() else { return };
        self.offered = info.fixes;
        self.choose_action(index);
    }

    /// Takes in the fixes a server answered with for the card.
    pub(super) fn poll_fixes(&mut self) -> bool {
        let Some(question) = &self.language.fixing else { return false };
        let progress = question.handle.poll();
        if !progress.finished {
            return false;
        }
        let Some(question) = self.language.fixing.take() else { return false };
        if self.still(&question).is_none() {
            return false;
        }
        let Some(info) = self.language.info.as_mut().filter(|info| info.problems.first().is_some_and(|problem| problem.range.start == question.offset)) else {
            return false;
        };
        info.fixes = progress
            .usable(crate::features::providers::Feature::CodeAction)
            .iter()
            .flat_map(|part| {
                reply::code_actions(&part.value, part.encoding)
                    .into_iter()
                    .filter(|action| action.disabled.is_none())
                    .map(|action| (part.instance, action))
            })
            .collect();
        !info.fixes.is_empty()
    }

}
