//! Render measured syntax spans without running either highlighter again.
//! The exported positions use the same shaped line and caret layout as the editor.

use crate::features::highlighting::HighlightId;
use crate::ui::editor::view::{caret_x, expand_tabs, layout_line};
use crate::ui::{fonts, theme, theme_package};
use lgui::application::{AppView, ApplicationContext};
use lgui::core::{PhysicalRect, UiScale};
use lgui::prelude::{Color, UiRect, VisualStyle, group, panel, text};
use lgui::renderer::{FrameInfo, FrameReason};
use lgui::session::UiSession;
use loog_editor_core::text::TextBuffer;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

const SCALE: f32 = 2.0;
const LEFT: f32 = 10.0;
const TOP: f32 = 6.0;

#[derive(Deserialize)]
struct Request {
    cases: Vec<Case>,
    themes: Vec<String>,
}

#[derive(Deserialize)]
struct Case {
    language: String,
    id: String,
    kind: String,
    source: String,
    fallback: Fallback,
    plugin: Option<Plugin>,
}

#[derive(Deserialize)]
struct Fallback {
    spans: Vec<Span>,
}

#[derive(Deserialize)]
struct Plugin {
    status: String,
    grammar: Option<String>,
    spans: Option<Vec<Span>>,
    reason: Option<String>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct Span(usize, usize, Option<String>);

#[derive(Clone, Debug, Serialize)]
struct Cell(usize, usize, f32, f32);

#[derive(Serialize)]
struct LineGeometry {
    line: usize,
    start: usize,
    end: usize,
    y: f32,
    height: f32,
    cells: Vec<Cell>,
}

#[derive(Serialize)]
struct Geometry {
    width: u32,
    height: u32,
    lines: Vec<LineGeometry>,
}

#[derive(Serialize)]
struct Manifest {
    #[serde(rename = "schemaVersion")]
    schema_version: u32,
    cases: Vec<RenderedCase>,
}

#[derive(Serialize)]
struct RenderedCase {
    language: String,
    id: String,
    kind: String,
    geometry: Geometry,
    panels: Panels,
}

#[derive(Serialize)]
struct Panels {
    fallback: Panel,
    #[serde(skip_serializing_if = "Option::is_none")]
    plugin: Option<Panel>,
}

#[derive(Serialize)]
struct Panel {
    status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    grammar: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    images: BTreeMap<String, String>,
}

fn component(name: &str) -> bool {
    name.as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphanumeric)
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

fn palettes(names: &[String]) -> Vec<(&str, theme::Palette)> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/extensions/loog.aura/themes");
    assert!(!names.is_empty(), "no audit themes selected");
    let mut seen = HashSet::new();
    names
        .iter()
        .map(|name| {
            assert!(seen.insert(name.as_str()), "duplicate theme {name}");
            if let Some(theme) = theme::THEMES.iter().find(|theme| theme.id == name) {
                return (name.as_str(), theme.palette);
            }
            assert!(
                matches!(name.as_str(), "aura-light" | "high-contrast"),
                "unknown audit theme {name}"
            );
            let json = std::fs::read_to_string(root.join(format!("{name}.json"))).unwrap();
            (name.as_str(), theme_package::parse(&json).unwrap().palette)
        })
        .collect()
}

// Use the real editor's shaped line, including its tab expansion, character mapping,
// font fallback and grapheme carets. The pixel rectangles are derived before rendering
// any panel so even engines with different token boundaries share one coordinate space.
fn geometry(source: &str) -> Geometry {
    let buffer = TextBuffer::new(source.to_owned());
    assert_eq!(buffer.text(), source);
    let font = fonts::editor();
    let mut widest = 60.0 * font.char_w;
    let mut lines = Vec::new();
    for index in 0..buffer.line_count() {
        let range = buffer.line_range(index);
        let line = &source[range.clone()];
        let y = TOP + index as f32 * font.line_h;
        let mut cells = Vec::new();
        if !line.is_empty() {
            let layout = layout_line(line, LEFT, y, f32::MAX).expect("editor line layout");
            let mut char_index = 0;
            for (offset, grapheme) in line.grapheme_indices(true) {
                let start = caret_x(Some(&layout), char_index).expect("start grapheme caret");
                char_index += grapheme.chars().count();
                let end = caret_x(Some(&layout), char_index).expect("end grapheme caret");
                assert!(start.is_finite() && end.is_finite());
                let x = start.min(end);
                let width = (end - start).abs();
                widest = widest.max(x + width - LEFT);
                cells.push(Cell(
                    range.start + offset,
                    range.start + offset + grapheme.len(),
                    x * SCALE,
                    width * SCALE,
                ));
            }
        }
        lines.push(LineGeometry {
            line: index + 1,
            start: range.start,
            end: range.end,
            y: y * SCALE,
            height: font.line_h * SCALE,
            cells,
        });
    }
    Geometry {
        width: ((2.0 * LEFT + widest) * SCALE).ceil() as u32,
        height: ((2.0 * TOP + lines.len() as f32 * font.line_h) * SCALE).ceil() as u32,
        lines,
    }
}

#[test]
fn visual_geometry_uses_grapheme_byte_offsets_and_omits_crlf() {
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let source = "a\t中e\u{301}\r\nb";
    let layout = geometry(source);
    assert_eq!(layout.lines.len(), 2);
    let cells = &layout.lines[0].cells;
    assert_eq!(
        cells
            .iter()
            .map(|cell| (cell.0, cell.1))
            .collect::<Vec<_>>(),
        vec![(0, 1), (1, 2), (2, 5), (5, 8)]
    );
    assert_eq!(layout.lines[0].end, 8);
    assert_eq!(layout.lines[1].cells[0].0, 10);
    assert!(
        cells[1].3 > cells[0].3,
        "tab should advance multiple character positions"
    );
    assert!(
        cells
            .iter()
            .all(|cell| cell.2 >= 0.0 && cell.2 + cell.3 <= layout.width as f32)
    );
    assert!(layout.lines[1].y > layout.lines[0].y);
}

#[derive(Clone)]
struct Run {
    x: f32,
    y: f32,
    right: f32,
    text: String,
    role: Option<HighlightId>,
}

fn runs(source: &str, geometry: &Geometry, spans: &[Span]) -> Vec<Run> {
    let mut previous_end = 0;
    let parsed: Vec<_> = spans
        .iter()
        .map(|Span(start, end, role)| {
            assert!(
                previous_end <= *start
                    && start < end
                    && *end <= source.len()
                    && source.is_char_boundary(*start)
                    && source.is_char_boundary(*end),
                "invalid measured span {start}..{end}"
            );
            previous_end = *end;
            let class = role.as_ref().map(|name| {
                let class = HighlightId::from_name(name).expect("measured highlight role");
                assert_eq!(class.name(), name, "noncanonical highlight role");
                class
            });
            (*start, *end, class)
        })
        .collect();
    let mut rows = Vec::<Run>::new();
    let mut index = 0;
    for line in &geometry.lines {
        let mut column = 0;
        let y = line.y / SCALE;
        for &Cell(start, end, x, width) in &line.cells {
            while parsed.get(index).is_some_and(|span| span.1 <= start) {
                index += 1;
            }
            // Like highlight_window, keep a display grapheme intact even when
            // an observed byte range ends in the middle of it.
            let role = parsed
                .get(index)
                .filter(|span| span.0 <= start)
                .and_then(|span| span.2);
            let (display, _, next_column) = expand_tabs(&source[start..end], column);
            column = next_column;
            let left = x / SCALE;
            let right = (x + width) / SCALE;
            if let Some(last) = rows.last_mut()
                && last.y == y
                && last.role == role
                && (last.right - left).abs() < 0.05
            {
                last.text.push_str(&display);
                last.right = right;
            } else {
                rows.push(Run {
                    x: left,
                    y,
                    right,
                    text: display,
                    role,
                });
            }
        }
    }
    rows
}

fn render(
    context: &ApplicationContext,
    geometry: &Geometry,
    palette: theme::Palette,
    rows: Arc<Vec<Run>>,
    path: &Path,
) {
    let viewport = UiRect::new(
        0.0,
        0.0,
        geometry.width as f32 / SCALE,
        geometry.height as f32 / SCALE,
    );
    let font = fonts::editor();
    let view: AppView = Arc::new(move |_| {
        let mut root = group(viewport).child(panel(viewport, VisualStyle::filled(palette.bg)));
        for run in rows.iter() {
            if run.text.bytes().all(|byte| byte == b' ') {
                continue;
            }
            let color: Color = run
                .role
                .map_or(palette.text, |role| palette.syntax_color(role));
            root = root.child(text(
                UiRect::new(
                    run.x,
                    run.y,
                    run.right.max(run.x) + 4.0,
                    run.y + font.line_h,
                ),
                run.text.clone(),
                font.style(color),
            ));
        }
        root
    });
    let scale = UiScale::new(SCALE);
    let mut session = UiSession::new();
    session.render_view(&view, viewport, scale);
    let frame = FrameInfo::new(
        PhysicalRect::new(0, 0, geometry.width as i32, geometry.height as i32),
        &[],
        scale,
        FrameReason::SceneChange,
        true,
    );
    let mut surface = crate::ui::test_support::TestSurface::new(32 * 1024 * 1024);
    lgui::assets::backend::with_render_resources(context, lgui::RenderResources::new(), || {
        surface.draw(&session.tree().scene().project_to_physical(scale), &frame)
    })
    .unwrap();
    let mut pixels = surface.pixels().to_vec();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    image::save_buffer(
        path,
        &pixels,
        geometry.width,
        geometry.height,
        image::ColorType::Rgba8,
    )
    .unwrap();
}

fn images(
    context: &ApplicationContext,
    case: &Case,
    geometry: &Geometry,
    spans: &[Span],
    engine: &str,
    palettes: &[(&str, theme::Palette)],
    output: &Path,
) -> BTreeMap<String, String> {
    let rows = Arc::new(runs(&case.source, geometry, spans));
    let mut images = BTreeMap::new();
    for (name, palette) in palettes {
        let relative = format!(
            "images/{}--{}--{engine}--{name}.png",
            case.language, case.id
        );
        render(
            context,
            geometry,
            *palette,
            rows.clone(),
            &output.join(&relative),
        );
        images.insert((*name).to_owned(), relative);
    }
    images
}

#[test]
#[ignore = "renders existing evaluation spans and exports pixel geometry for visual review"]
fn export() {
    let input = PathBuf::from(
        std::env::var_os("LOOG_SYNTAX_VISUAL_INPUT").expect("LOOG_SYNTAX_VISUAL_INPUT"),
    );
    let output = PathBuf::from(
        std::env::var_os("LOOG_SYNTAX_VISUAL_OUTPUT").expect("LOOG_SYNTAX_VISUAL_OUTPUT"),
    );
    let request: Request = serde_json::from_str(&std::fs::read_to_string(input).unwrap()).unwrap();
    std::fs::create_dir_all(output.join("images")).unwrap();
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let palettes = palettes(&request.themes);
    let mut cases = Vec::new();
    let mut seen = HashSet::new();
    for case in &request.cases {
        assert!(
            component(&case.language) && component(&case.id),
            "invalid audit case name"
        );
        assert_ne!(case.kind, "stress", "stress cases are not visual samples");
        assert!(
            seen.insert((&case.language, &case.id)),
            "duplicate audit case"
        );
        let geometry = geometry(&case.source);
        let fallback = Panel {
            status: "ok".into(),
            grammar: None,
            reason: None,
            error: None,
            images: images(
                &context,
                case,
                &geometry,
                &case.fallback.spans,
                "fallback",
                &palettes,
                &output,
            ),
        };
        let plugin = case.plugin.as_ref().map(|plugin| {
            let rendered = match plugin.status.as_str() {
                "ok" => images(
                    &context,
                    case,
                    &geometry,
                    plugin.spans.as_deref().expect("successful plugin spans"),
                    "plugin",
                    &palettes,
                    &output,
                ),
                "unavailable" | "error" => BTreeMap::new(),
                status => panic!("unknown plugin status {status}"),
            };
            Panel {
                status: plugin.status.clone(),
                grammar: plugin.grammar.clone(),
                reason: plugin.reason.clone(),
                error: plugin.error.clone(),
                images: rendered,
            }
        });
        cases.push(RenderedCase {
            language: case.language.clone(),
            id: case.id.clone(),
            kind: case.kind.clone(),
            geometry,
            panels: Panels { fallback, plugin },
        });
    }
    std::fs::write(
        output.join("render-manifest.json"),
        serde_json::to_vec(&Manifest {
            schema_version: 1,
            cases,
        })
        .unwrap(),
    )
    .unwrap();
}
