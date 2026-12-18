//! Opt-in syntax role and viewport measurements, driven by the external evaluation corpus.
use crate::domain::{
    document::DocumentStamp,
    identity::FileId,
    language::{LanguageDefinition, Registry, fallback::DESCRIPTIONS},
};
use crate::features::{
    highlighting::HighlightId,
    syntax::{
        Source, TokenSpan, Window, WindowTokens,
        generic::{self, Viewports},
    },
};
use crate::infrastructure::language_packs::Packages;
use loog_editor_core::text::{EditKind, EditorMut, Selection, TextBuffer};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{path::PathBuf, time::Instant};

const VIEW_LINES: usize = 40;
const COLD_RUNS: usize = 5;
const WARM_RUNS: usize = 30;
const SIZES: [usize; 3] = [10 * 1024, 100 * 1024, 1024 * 1024];

#[derive(Deserialize)]
struct Request {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    language: String,
    id: String,
    kind: String,
    source: String,
    grammar: Option<String>,
}

fn fallback_registry() -> Registry {
    let mut sources = vec![(
        "plaintext",
        r#"{"name":"plaintext","display_name":"Plain Text","badge":"TXT","variants":[{"id":"plaintext"}]}"#,
    )];
    sources.extend_from_slice(DESCRIPTIONS);
    Registry::from_sources(&sources, &[]).unwrap()
}

fn windows(buffer: &TextBuffer, start: usize, count: usize) -> Vec<Window> {
    (start..buffer.line_count().min(start.saturating_add(count)))
        .map(|line| {
            let range = buffer.line_range(line);
            Window {
                line: range.clone(),
                range,
            }
        })
        .collect()
}

fn stamp(buffer: &TextBuffer) -> DocumentStamp {
    DocumentStamp::new(FileId::new(1), 1, 0, buffer)
}

fn fresh(buffer: &TextBuffer, definition: &LanguageDefinition) -> Vec<Vec<TokenSpan>> {
    let uncached = TextBuffer::new(buffer.text().to_owned());
    let source = Source::new(&uncached);
    windows(&uncached, 0, usize::MAX)
        .iter()
        .map(|window| generic::highlight(&source.text, &window.line, &window.range, definition))
        .collect()
}

fn span_data(spans: &[TokenSpan]) -> Vec<Value> {
    spans
        .iter()
        .map(|s| json!([s.range.start, s.range.end, s.class.map(|c| c.name())]))
        .collect()
}

fn invalid_windows(text: &str, windows: &[Window], actual: &[Vec<TokenSpan>]) -> Vec<usize> {
    windows
        .iter()
        .zip(actual)
        .enumerate()
        .filter_map(|(index, (window, spans))| {
            let mut cursor = window.range.start;
            for span in spans {
                if span.range.start != cursor
                    || span.range.end > window.range.end
                    || span.range.is_empty()
                    || !text.is_char_boundary(span.range.start)
                    || !text.is_char_boundary(span.range.end)
                {
                    return Some(index);
                }
                cursor = span.range.end;
            }
            (cursor != window.range.end).then_some(index)
        })
        .collect()
}

fn compare(expected: &[Vec<TokenSpan>], actual: &[WindowTokens]) -> Value {
    let mismatches: Vec<_> = expected
        .iter()
        .zip(actual)
        .enumerate()
        .filter_map(|(index, (expected, actual))| {
            (expected.as_slice() != actual.spans.as_ref() || !actual.complete).then_some(index)
        })
        .collect();
    assert_eq!(expected.len(), actual.len());
    json!({"windows": expected.len(), "mismatches": mismatches})
}

fn measure_case(case: &Case, definition: &LanguageDefinition) -> Value {
    let mut buffer = TextBuffer::new(case.source.clone());
    assert_eq!(buffer.text(), case.source);
    let expected = fresh(&buffer, definition);
    let rows = windows(&buffer, 0, usize::MAX);
    let invalid = invalid_windows(&case.source, &rows, &expected);
    let mut viewport = Viewports::default();
    let source = Source::new(&buffer);
    let mut reversed = viewport.highlight(
        stamp(&buffer),
        &source,
        definition,
        rows.iter().rev().cloned().collect(),
    );
    reversed.reverse();
    let reverse = compare(&expected, &reversed);
    let repeat = compare(
        &expected,
        &viewport.highlight(stamp(&buffer), &source, definition, rows),
    );

    let mut selection = Selection::default();
    EditorMut::new(&mut buffer, &mut selection, Vec::new())
        .replace(0..0, "\"", EditKind::Other)
        .unwrap();
    let edit_expected = fresh(&buffer, definition);
    let edited = viewport.highlight(
        stamp(&buffer),
        &Source::new(&buffer),
        definition,
        windows(&buffer, 0, usize::MAX),
    );
    let edit = compare(&edit_expected, &edited);
    assert!(
        EditorMut::new(&mut buffer, &mut selection, Vec::new())
            .undo()
            .is_some()
    );
    assert_eq!(buffer.text(), case.source);
    let restored = viewport.highlight(
        stamp(&buffer),
        &Source::new(&buffer),
        definition,
        windows(&buffer, 0, usize::MAX),
    );
    let undo = compare(&expected, &restored);

    json!({"spans": span_data(&expected.into_iter().flatten().collect::<Vec<_>>()),
        "invalid_windows": invalid, "stability": {"reverse": reverse, "repeat": repeat, "edit": edit, "undo": undo}})
}

fn timed(work: impl FnOnce() -> Vec<WindowTokens>) -> f64 {
    let start = Instant::now();
    let tokens = work();
    let elapsed = start.elapsed().as_secs_f64() * 1000.0;
    std::hint::black_box(tokens);
    elapsed
}

fn repeated_source(sample: &str, size: usize) -> String {
    let unit = format!("{}\n", sample.trim_end_matches(['\r', '\n']));
    unit.repeat(size.div_ceil(unit.len()))
}

fn benchmark(sample: &str, definition: &LanguageDefinition) -> Vec<Value> {
    SIZES.iter().map(|&size| {
        let text = repeated_source(sample, size);
        let buffer = TextBuffer::new(text);
        let source = Source::new(&buffer);
        let first = windows(&buffer, 0, VIEW_LINES);
        let last = windows(&buffer, buffer.line_count().saturating_sub(VIEW_LINES + 1), VIEW_LINES);
        let stamp = stamp(&buffer);
        let mut cold = Vec::new();
        let mut far = Vec::new();
        // Every cold trial starts with no cached viewport tokens or scan states.
        for _ in 0..COLD_RUNS {
            let mut viewport = Viewports::default();
            cold.push(timed(|| viewport.highlight(stamp, &source, definition, first.clone())));
            let mut viewport = Viewports::default();
            far.push(timed(|| viewport.highlight(stamp, &source, definition, last.clone())));
        }
        let mut viewport = Viewports::default();
        viewport.highlight(stamp, &source, definition, first.clone());
        let warm: Vec<_> = (0..WARM_RUNS).map(|_| timed(|| viewport.highlight(stamp, &source, definition, first.clone()))).collect();
        json!({"target_bytes": size, "actual_bytes": buffer.text().len(), "lines": buffer.line_count(),
            "viewport_lines": first.len(), "cold_ms": cold, "warm_ms": warm, "cold_far_ms": far})
    }).collect()
}

fn plugin_result(case: &Case, packages: &Packages, registry: &Registry) -> Value {
    let grammar = case.grammar.clone().or_else(|| {
        registry.language_by_name(&case.language).and_then(|id| {
            registry
                .default_resolved(id)
                .grammar()
                .map(|name| name.to_string())
        })
    });
    let Some(grammar) = grammar else {
        return json!({"status": "unavailable", "reason": "no installed grammar for language"});
    };
    let start = Instant::now();
    match crate::features::syntax::highlight_with(packages, &grammar, &case.source) {
        Ok(spans) => {
            json!({"status": "ok", "grammar": grammar, "elapsed_ms": start.elapsed().as_secs_f64() * 1000.0,
            "spans": span_data(&spans)})
        }
        Err(error) => json!({"status": "error", "grammar": grammar, "error": error}),
    }
}

fn theme_colors(palette: &crate::ui::theme::Palette) -> Value {
    let color = |value: u32| format!("#{:06x}", value & 0x00ff_ffff);
    let roles: serde_json::Map<_, _> = HighlightId::all()
        .map(|role| {
            (
                role.name().to_owned(),
                json!(color(palette.syntax_color(role).0)),
            )
        })
        .collect();
    json!({"background": color(palette.bg.0), "plain": color(palette.text.0), "roles": roles})
}

#[test]
#[ignore = "exports independently annotated syntax evaluation measurements"]
fn export() {
    let input =
        PathBuf::from(std::env::var_os("LOOG_SYNTAX_EVAL_INPUT").expect("LOOG_SYNTAX_EVAL_INPUT"));
    let output = PathBuf::from(
        std::env::var_os("LOOG_SYNTAX_EVAL_OUTPUT").expect("LOOG_SYNTAX_EVAL_OUTPUT"),
    );
    let request: Request = serde_json::from_str(&std::fs::read_to_string(input).unwrap()).unwrap();
    let fallback = fallback_registry();
    let packages = std::env::var_os("LOOG_SYNTAX_EVAL_PACKS").map(|root| {
        let mut directories: Vec<_> = std::fs::read_dir(root)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.is_dir())
            .collect();
        directories.sort();
        Packages::from_directories(directories)
    });
    let plugin_registry = packages.as_ref().map(|packages| {
        let registry = packages.registry().unwrap();
        // Injection language lookup uses the installed package registry.
        Registry::install(packages.registry().unwrap());
        registry
    });
    let mut results = Vec::new();
    for case in &request.cases {
        let definition = fallback.definition(fallback.language_by_name(&case.language).unwrap());
        let mut record = json!({"language": case.language, "id": case.id, "kind": case.kind,
            "fallback": measure_case(case, definition)});
        if case.kind == "rich" {
            record["performance"] = json!(benchmark(&case.source, definition));
        }
        if let (Some(packages), Some(registry)) = (&packages, &plugin_registry) {
            record["plugin"] = plugin_result(case, packages, registry);
        }
        results.push(record);
    }
    let default_theme = &crate::ui::theme::THEMES[0];
    let theme_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/extensions/loog.aura/themes");
    let mut themes = serde_json::Map::new();
    themes.insert(
        default_theme.id.to_owned(),
        theme_colors(&default_theme.palette),
    );
    for name in ["aura-light", "high-contrast"] {
        let source = std::fs::read_to_string(theme_root.join(format!("{name}.json"))).unwrap();
        let parsed = crate::ui::theme_package::parse(&source).unwrap();
        themes.insert(name.to_owned(), theme_colors(&parsed.palette));
    }
    let result = json!({"schema_version": 1, "cold_runs": COLD_RUNS, "warm_runs": WARM_RUNS,
        "viewport_lines": VIEW_LINES, "cases": results, "themes": themes});
    std::fs::write(output, serde_json::to_vec(&result).unwrap()).unwrap();
}
