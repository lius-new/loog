//! Probe: renders highlighted sample files and a class legend for several
//! palettes into PNGs, offscreen. Opt-in; needs only LOOG_SHEET_OUT. The
//! legend needs no grammar package. Optional: LOOG_SHEET_THEMES (theme package
//! JSON files), and LOOG_SHEET_PACKS (folders with a `tree-sitter.json`) with
//! LOOG_SHEET_SAMPLES (`<grammar>-<language>.<ext>` files) to add samples parsed
//! by real packages; LOOG_SHEET_ROLES then also writes the built-in and package
//! spans of each sample as JSON for comparison.
use crate::features::highlighting::HighlightId;
use crate::features::syntax::{TokenSpan, highlight_with};
use crate::infrastructure::language_packs::Packages;
use crate::ui::theme::{self, Palette};
use lgui::application::{AppView, ApplicationContext};
use lgui::core::{PhysicalRect, UiScale};
use lgui::prelude::{Color, UiRect, VisualStyle, group, panel, text};
use lgui::renderer::{FrameInfo, FrameReason};
use lgui::session::UiSession;
use std::path::PathBuf;
use std::sync::Arc;

const SCALE: f32 = 2.0;

fn env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from)
}

fn luminance(rgb: u32) -> f32 {
    let channel = |shift: u32| {
        let value = ((rgb >> shift) & 0xff) as f32 / 255.0;
        if value <= 0.03928 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

type Line = Vec<(String, Color)>;

/// Colored runs per line, tabs expanded to four columns.
fn lines(source: &str, spans: &[TokenSpan], palette: &Palette) -> Vec<Line> {
    let mut class_at: Vec<Option<HighlightId>> = vec![None; source.len()];
    for span in spans {
        for slot in &mut class_at[span.range.clone()] {
            *slot = span.class;
        }
    }
    let mut out = Vec::new();
    let mut start = 0;
    for raw in source.split_inclusive('\n') {
        let end = start + raw.len();
        let mut line: Line = Vec::new();
        let mut column = 0;
        for (offset, ch) in raw.trim_end_matches(['\n', '\r']).char_indices() {
            let color = class_at[start + offset].map_or(palette.text, |c| palette.syntax_color(c));
            let shown = if ch == '\t' {
                let width = 4 - column % 4;
                column += width;
                " ".repeat(width)
            } else {
                column += 1;
                ch.to_string()
            };
            match line.last_mut() {
                Some((run, previous)) if *previous == color => run.push_str(&shown),
                _ => line.push((shown, color)),
            }
        }
        out.push(line);
        start = end;
    }
    out
}

fn render(
    context: &ApplicationContext,
    size: (f32, f32),
    background: Color,
    rows: Vec<(f32, f32, String, Color)>,
    path: &std::path::Path,
) {
    let viewport = UiRect::new(0.0, 0.0, size.0, size.1);
    let font = crate::ui::fonts::editor();
    let view: AppView = Arc::new(move |_| {
        let mut root = group(viewport).child(panel(viewport, VisualStyle::filled(background)));
        for (x, y, run, color) in rows.clone() {
            let width = run.chars().count() as f32 * font.char_w + 4.0;
            root = root.child(text(
                UiRect::new(x, y, x + width, y + font.line_h),
                run,
                font.style(color),
            ));
        }
        root
    });
    let scale = UiScale::new(SCALE);
    let (w, h) = ((size.0 * SCALE) as usize, (size.1 * SCALE) as usize);
    let mut session = UiSession::new();
    session.render_view(&view, viewport, scale);
    let frame = FrameInfo::new(
        PhysicalRect::new(0, 0, w as i32, h as i32),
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
    image::save_buffer(path, &pixels, w as u32, h as u32, image::ColorType::Rgba8).unwrap();
}

/// What the application's built-in highlighter makes of `source`, line by line.
fn builtin_spans(name: &str, source: &str) -> Vec<TokenSpan> {
    use crate::domain::language::{Registry, fallback::DESCRIPTIONS};
    let plain = (
        "plaintext",
        r#"{"name":"plaintext","display_name":"Plain Text","badge":"TXT","variants":[{"id":"plaintext"}]}"#,
    );
    let mut sources = vec![plain];
    sources.extend(DESCRIPTIONS.iter().copied());
    let registry = Registry::from_sources(&sources, &[]).unwrap();
    let id = registry
        .language_by_name(name)
        .unwrap_or_else(|| panic!("no description for {name}"));
    let definition = registry.definition(id);
    let text = Arc::new(source.to_owned());
    let mut spans = Vec::new();
    let mut start = 0;
    for raw in source.split_inclusive('\n') {
        let line = start..start + raw.trim_end_matches(['\n', '\r']).len();
        spans.extend(crate::features::syntax::generic::highlight(
            &text, &line, &line, definition,
        ));
        start += raw.len();
    }
    spans
}

#[test]
#[ignore = "writes palette sheets for review"]
fn syntax_palette_sheets() {
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let out = env("LOOG_SHEET_OUT").expect("LOOG_SHEET_OUT");
    std::fs::create_dir_all(&out).unwrap();

    let mut themes: Vec<(String, Palette)> = vec![("aura-dark".into(), theme::THEMES[0].palette)];
    if let Some(folder) = env("LOOG_SHEET_THEMES") {
        let mut files: Vec<_> = std::fs::read_dir(folder).unwrap().flatten().collect();
        files.sort_by_key(|entry| entry.path());
        for entry in files {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "json") {
                let parsed =
                    crate::ui::theme_package::parse(&std::fs::read_to_string(&path).unwrap())
                        .unwrap();
                themes.push((
                    path.file_stem().unwrap().to_string_lossy().into(),
                    parsed.palette,
                ));
            }
        }
    }

    // The built-in highlighter's own output (LOOG_SHEET_BUILTIN=all or a
    // comma-separated list of language names), then samples parsed by real
    // packages, when given.
    let mut jobs: Vec<(String, String, Vec<TokenSpan>)> = Vec::new();
    if let Ok(which) = std::env::var("LOOG_SHEET_BUILTIN") {
        let wanted: Vec<&str> = which.split(',').collect();
        // LOOG_SHEET_DIR: read `<name>.sample` files from there instead of the
        // compiled-in ones, to iterate on samples without recompiling.
        let dir = env("LOOG_SHEET_DIR");
        for (name, compiled) in crate::ui::syntax_sample_data::SAMPLES {
            if which == "all" || wanted.contains(name) {
                let source = dir
                    .as_ref()
                    .and_then(|d| std::fs::read_to_string(d.join(format!("{name}.sample"))).ok())
                    .unwrap_or_else(|| (*compiled).to_owned());
                let spans = builtin_spans(name, &source);
                jobs.push((format!("builtin-{name}"), source, spans));
            }
        }
    }
    if let (Some(packs), Some(samples)) = (env("LOOG_SHEET_PACKS"), env("LOOG_SHEET_SAMPLES")) {
        let packs: Vec<PathBuf> = std::fs::read_dir(packs)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        let packages = Packages::from_directories(packs);
        // The editor resolves an embedded language (`lang="scss"`) through the registry the
        // installed packages describe, so the probe installs it the same way.
        crate::domain::language::Registry::install(packages.registry().unwrap());
        let mut samples: Vec<_> = std::fs::read_dir(samples)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        samples.sort();
        // LOOG_SHEET_ROLES: also write `<language>.json` there for each sample, with
        // the built-in and the package spans side by side (`<grammar>-<language>` names).
        let roles = env("LOOG_SHEET_ROLES");
        if let Some(roles) = &roles {
            std::fs::create_dir_all(roles).unwrap();
        }
        for sample in &samples {
            let stem = sample.file_stem().unwrap().to_string_lossy().to_string();
            let mut parts = stem.split('-');
            let grammar = parts.next().unwrap().to_owned();
            let language = parts.next().unwrap_or(&grammar).to_owned();
            let source = std::fs::read_to_string(sample).unwrap();
            let spans = match highlight_with(&packages, &grammar, &source) {
                Ok(spans) => spans,
                Err(error) => {
                    // One broken package must not hide the others.
                    eprintln!("{grammar}: {error}");
                    if let Some(roles) = &roles {
                        let record = serde_json::json!({ "language": language, "grammar": grammar, "error": error.to_string() });
                        std::fs::write(roles.join(format!("{language}.json")), record.to_string())
                            .unwrap();
                    }
                    continue;
                }
            };
            if let Some(roles) = &roles {
                let list = |spans: &[TokenSpan]| -> Vec<serde_json::Value> {
                    spans
                        .iter()
                        .map(|s| {
                            serde_json::json!([
                                s.range.start,
                                s.range.end,
                                s.class.map(|c| c.name())
                            ])
                        })
                        .collect()
                };
                let record = serde_json::json!({
                    "language": language,
                    "grammar": grammar,
                    "source": source,
                    "fallback": list(&builtin_spans(&language, &source)),
                    "plugin": list(&spans),
                });
                std::fs::write(roles.join(format!("{language}.json")), record.to_string()).unwrap();
            }
            jobs.push((format!("pack-{stem}"), source, spans));
        }
    }

    let font = crate::ui::fonts::editor();
    for (theme_name, palette) in &themes {
        for (stem, source, spans) in &jobs {
            let rendered = lines(source, spans, palette);
            let mut rows = Vec::new();
            let mut widest = 0;
            for (index, line) in rendered.iter().enumerate() {
                let y = 6.0 + index as f32 * font.line_h;
                let mut x = 10.0;
                for (run, color) in line {
                    rows.push((x, y, run.clone(), *color));
                    x += run.chars().count() as f32 * font.char_w;
                }
                widest = widest.max(line.iter().map(|(r, _)| r.chars().count()).sum::<usize>());
            }
            let size = (
                20.0 + widest.max(60) as f32 * font.char_w,
                12.0 + rendered.len() as f32 * font.line_h,
            );
            render(
                &context,
                size,
                palette.bg,
                rows,
                &out.join(format!("{theme_name}--{stem}.png")),
            );
        }
        // Legend: every class, its color, hex and contrast against the background.
        let mut rows = Vec::new();
        for (index, class) in HighlightId::all().enumerate() {
            let color = palette.syntax_color(class);
            let y = 6.0 + index as f32 * font.line_h;
            rows.push((10.0, y, format!("{:<22}", class.name()), palette.text_muted));
            rows.push((
                10.0 + 23.0 * font.char_w,
                y,
                format!("sample_{}", class.name().replace('.', "_")),
                color,
            ));
            rows.push((
                10.0 + 56.0 * font.char_w,
                y,
                format!("#{:06x}", color.0),
                palette.text_dim,
            ));
            rows.push((
                10.0 + 65.0 * font.char_w,
                y,
                format!("{:.1}:1", contrast(color.0, palette.bg.0)),
                palette.text_dim,
            ));
        }
        render(
            &context,
            (
                20.0 + 73.0 * font.char_w,
                12.0 + HighlightId::COUNT as f32 * font.line_h,
            ),
            palette.bg,
            rows,
            &out.join(format!("{theme_name}--legend.png")),
        );
    }
}
