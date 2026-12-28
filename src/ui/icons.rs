//! The icons the interface draws: Codicons and Lucide for controls, the
//! Material file icons for the tree and tabs, and Loog's own marks.

use loog_render::{Canvas, Color, Rect, Svg};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

/// Draws a control's icon centred on a point.
pub(crate) fn draw(canvas: &mut Canvas<'_>, icon: icondata::Icon, cx: f32, cy: f32, size: f32, color: Color) {
    let key = icon.data.as_ptr() as usize;
    static PARSED: LazyLock<Mutex<HashMap<usize, &'static Svg>>> = LazyLock::new(Default::default);
    let svg = *PARSED.lock().expect("icons").entry(key).or_insert_with(|| {
        let mut source = String::from("<svg");
        // Some icons give only their size.
        if icon.view_box.is_none() {
            if let (Some(width), Some(height)) = (icon.width, icon.height) {
                source.push_str(&format!(" viewBox=\"0 0 {width} {height}\""));
            }
        }
        for (name, value) in [
            ("viewBox", icon.view_box),
            ("stroke-linecap", icon.stroke_linecap),
            ("stroke-linejoin", icon.stroke_linejoin),
            ("stroke-width", icon.stroke_width),
            ("stroke", icon.stroke),
            ("fill", icon.fill),
        ] {
            if let Some(value) = value {
                source.push_str(&format!(" {name}=\"{value}\""));
            }
        }
        source.push('>');
        source.push_str(icon.data);
        source.push_str("</svg>");
        Box::leak(Box::new(Svg::parse(&source).unwrap_or_else(|_| empty())))
    });
    canvas.svg(square(cx, cy, size), svg, color);
}

fn square(cx: f32, cy: f32, size: f32) -> Rect {
    Rect::new(cx - size * 0.5, cy - size * 0.5, size, size)
}

fn empty() -> Svg {
    Svg::parse(r#"<svg viewBox="0 0 16 16"/>"#).expect("an empty icon")
}

type Layers = Vec<(Option<u32>, Svg)>;

fn layers(source: &str) -> Layers {
    Svg::parse(source).map(|svg| svg.layers()).unwrap_or_default()
}

fn draw_layers(canvas: &mut Canvas<'_>, layers: &Layers, r: Rect, fallback: Color) {
    for (color, layer) in layers {
        canvas.svg(r, layer, color.map_or(fallback, Color::rgb));
    }
}

/// The application's mark: an indigo hook and a rose wave.
pub(crate) fn mark(canvas: &mut Canvas<'_>, r: Rect) {
    static HOOK: LazyLock<Svg> = LazyLock::new(|| stroke("M30 32V58C30 69 37 73 44 71M22 32H38"));
    static WAVE: LazyLock<Svg> = LazyLock::new(|| stroke("M44 71C50 69 52 64 54 62C58 52 66 52 72 64S88 76 94 64"));
    canvas.svg(r, &HOOK, Color::rgb(0x6366f1));
    canvas.svg(r, &WAVE, Color::rgb(0xfb7185));
}

fn stroke(path: &str) -> Svg {
    let source = format!(
        r#"<svg viewBox="14 22 88 62" fill="none" stroke="currentColor" stroke-width="8" stroke-linecap="round" stroke-linejoin="round"><path d="{path}"/></svg>"#
    );
    Svg::parse(&source).unwrap_or_else(|_| empty())
}

/// Draws the Material icon of a file, by its name.
pub(crate) fn file(canvas: &mut Canvas<'_>, name: &str, cx: f32, cy: f32, size: f32, fallback: Color) {
    static PARSED: LazyLock<Mutex<HashMap<&'static str, &'static Layers>>> = LazyLock::new(Default::default);
    let source = source_for(name);
    let parsed = *PARSED.lock().expect("icons").entry(source).or_insert_with(|| Box::leak(Box::new(layers(source))));
    draw_layers(canvas, parsed, square(cx, cy, size), fallback);
}

macro_rules! material {
    ($name:literal) => {
        include_str!(concat!("../../assets/icon-themes/material/icons/", $name, ".svg"))
    };
}

/// Exact names have priority over suffixes. Entries are lowercase because the
/// requested name is normalized once before lookup.
const EXACT_FILE_ICONS: &[(&str, &str)] = &[
    ("cargo.toml", RUST),
    ("cargo.lock", RUST),
    ("rust-toolchain", RUST),
    ("rust-toolchain.toml", RUST),
    ("go.mod", GO),
    ("go.sum", GO),
    ("go.work", GO),
    ("package.json", NPM),
    ("package-lock.json", NPM),
    ("npm-shrinkwrap.json", NPM),
    ("pnpm-lock.yaml", PNPM),
    ("pnpm-workspace.yaml", PNPM),
    ("tsconfig.json", TYPESCRIPT),
    ("jsconfig.json", JAVASCRIPT),
    ("dockerfile", DOCKER),
    ("containerfile", DOCKER),
    (".dockerignore", DOCKER),
    ("docker-compose.yml", DOCKER),
    ("docker-compose.yaml", DOCKER),
    ("compose.yml", DOCKER),
    ("compose.yaml", DOCKER),
    (".gitignore", GIT),
    (".gitattributes", GIT),
    (".gitmodules", GIT),
    (".gitkeep", GIT),
    ("makefile", MAKEFILE),
    ("gnumakefile", MAKEFILE),
    ("pom.xml", JAVA),
    ("readme", MARKDOWN),
    ("license", LICENSE),
    ("license.md", LICENSE),
    ("license.txt", LICENSE),
    ("copying", LICENSE),
    ("copying.md", LICENSE),
    ("copying.txt", LICENSE),
];

/// Suffixes may contain multiple segments. The resolver selects the longest
/// matching suffix, so a future specialized entry such as `test.ts` wins over
/// the ordinary `ts` entry without depending on table order.
const SUFFIX_FILE_ICONS: &[(&str, &str)] = &[
    ("d.ts", TYPESCRIPT),
    ("d.mts", TYPESCRIPT),
    ("d.cts", TYPESCRIPT),
    ("tar.gz", ARCHIVE),
    ("tar.bz2", ARCHIVE),
    ("tar.xz", ARCHIVE),
    ("js", JAVASCRIPT),
    ("mjs", JAVASCRIPT),
    ("cjs", JAVASCRIPT),
    ("ts", TYPESCRIPT),
    ("mts", TYPESCRIPT),
    ("cts", TYPESCRIPT),
    ("jsx", REACT),
    ("tsx", REACT),
    ("html", HTML),
    ("htm", HTML),
    ("css", CSS),
    ("scss", SASS),
    ("sass", SASS),
    ("vue", VUE),
    ("svelte", SVELTE),
    ("json", JSON),
    ("jsonc", JSON),
    ("json5", JSON),
    ("jsonl", JSON),
    ("ndjson", JSON),
    ("geojson", JSON),
    ("yaml", YAML),
    ("yml", YAML),
    ("toml", TOML),
    ("xml", XML),
    ("xsd", XML),
    ("xsl", XML),
    ("xslt", XML),
    ("plist", XML),
    ("md", MARKDOWN),
    ("markdown", MARKDOWN),
    ("mdx", MARKDOWN),
    ("rst", MARKDOWN),
    ("rs", RUST),
    ("ron", RUST),
    ("go", GO),
    ("py", PYTHON),
    ("pyw", PYTHON),
    ("pyi", PYTHON),
    ("java", JAVA),
    ("jsp", JAVA),
    ("c", C),
    ("h", C),
    ("cpp", CPP),
    ("cc", CPP),
    ("cxx", CPP),
    ("hpp", CPP),
    ("hxx", CPP),
    ("cs", CSHARP),
    ("php", PHP),
    ("phtml", PHP),
    ("rb", RUBY),
    ("ps1", POWERSHELL),
    ("psm1", POWERSHELL),
    ("psd1", POWERSHELL),
    ("sh", CONSOLE),
    ("bash", CONSOLE),
    ("zsh", CONSOLE),
    ("fish", CONSOLE),
    ("bat", CONSOLE),
    ("cmd", CONSOLE),
    ("sql", DATABASE),
    ("sqlite", DATABASE),
    ("sqlite3", DATABASE),
    ("db", DATABASE),
    ("csv", DATABASE),
    ("tsv", DATABASE),
    ("png", IMAGE),
    ("jpg", IMAGE),
    ("jpeg", IMAGE),
    ("gif", IMAGE),
    ("bmp", IMAGE),
    ("webp", IMAGE),
    ("avif", IMAGE),
    ("ico", IMAGE),
    ("svg", SVG),
    ("mp3", AUDIO),
    ("wav", AUDIO),
    ("flac", AUDIO),
    ("ogg", AUDIO),
    ("m4a", AUDIO),
    ("mp4", VIDEO),
    ("mkv", VIDEO),
    ("mov", VIDEO),
    ("avi", VIDEO),
    ("webm", VIDEO),
    ("zip", ARCHIVE),
    ("7z", ARCHIVE),
    ("rar", ARCHIVE),
    ("tar", ARCHIVE),
    ("gz", ARCHIVE),
    ("bz2", ARCHIVE),
    ("xz", ARCHIVE),
    ("tgz", ARCHIVE),
    ("pdf", PDF),
    ("doc", WORD),
    ("docx", WORD),
    ("ttf", FONT),
    ("otf", FONT),
    ("woff", FONT),
    ("woff2", FONT),
    ("wasm", BINARY),
    ("bin", BINARY),
    ("exe", BINARY),
    ("dll", BINARY),
    ("so", BINARY),
    ("dylib", BINARY),
    ("lock", LOCK),
];

fn icon_for_file(name: &str) -> &'static str {
    let normalized = name.to_ascii_lowercase();

    if let Some((_, icon)) = EXACT_FILE_ICONS
        .iter()
        .find(|(file_name, _)| *file_name == normalized)
    {
        return icon;
    }

    SUFFIX_FILE_ICONS
        .iter()
        .filter(|(suffix, _)| matches_suffix(&normalized, suffix))
        .max_by_key(|(suffix, _)| suffix.len())
        .map_or(DEFAULT_FILE_ICON, |(_, icon)| icon)
}

fn matches_suffix(name: &str, suffix: &str) -> bool {
    name == suffix
        || name
            .strip_suffix(suffix)
            .is_some_and(|prefix| prefix.ends_with('.'))
}

/// The source of a file's icon.
fn source_for(name: &str) -> &'static str {
    match icon_for_file(name) {
        RUST => material!("rust"),
        GO => material!("go"),
        JAVASCRIPT => material!("javascript"),
        TYPESCRIPT => material!("typescript"),
        REACT => material!("react"),
        HTML => material!("html"),
        CSS => material!("css"),
        SASS => material!("sass"),
        VUE => material!("vue"),
        SVELTE => material!("svelte"),
        JSON => material!("json"),
        YAML => material!("yaml"),
        TOML => material!("toml"),
        XML => material!("xml"),
        MARKDOWN => material!("markdown"),
        PYTHON => material!("python"),
        JAVA => material!("java"),
        C => material!("c"),
        CPP => material!("cpp"),
        CSHARP => material!("csharp"),
        PHP => material!("php"),
        RUBY => material!("ruby"),
        POWERSHELL => material!("powershell"),
        CONSOLE => material!("console"),
        DOCKER => material!("docker"),
        GIT => material!("git"),
        DATABASE => material!("database"),
        IMAGE => material!("image"),
        SVG => material!("svg"),
        AUDIO => material!("audio"),
        VIDEO => material!("video"),
        ARCHIVE => material!("zip"),
        PDF => material!("pdf"),
        WORD => material!("word"),
        FONT => material!("font"),
        BINARY => material!("hex"),
        LOCK => material!("lock"),
        LICENSE => material!("license"),
        NPM => material!("npm"),
        PNPM => material!("pnpm"),
        MAKEFILE => material!("makefile"),
        _ => material!("document"),
    }
}

const DEFAULT_FILE_ICON: &str = "file-type-document";
const RUST: &str = "file-type-rust";
const GO: &str = "file-type-go";
const JAVASCRIPT: &str = "file-type-javascript";
const TYPESCRIPT: &str = "file-type-typescript";
const REACT: &str = "file-type-react";
const HTML: &str = "file-type-html";
const CSS: &str = "file-type-css";
const SASS: &str = "file-type-sass";
const VUE: &str = "file-type-vue";
const SVELTE: &str = "file-type-svelte";
const JSON: &str = "file-type-json";
const YAML: &str = "file-type-yaml";
const TOML: &str = "file-type-toml";
const XML: &str = "file-type-xml";
const MARKDOWN: &str = "file-type-markdown";
const PYTHON: &str = "file-type-python";
const JAVA: &str = "file-type-java";
const C: &str = "file-type-c";
const CPP: &str = "file-type-cpp";
const CSHARP: &str = "file-type-csharp";
const PHP: &str = "file-type-php";
const RUBY: &str = "file-type-ruby";
const POWERSHELL: &str = "file-type-powershell";
const CONSOLE: &str = "file-type-console";
const DOCKER: &str = "file-type-docker";
const GIT: &str = "file-type-git";
const DATABASE: &str = "file-type-database";
const IMAGE: &str = "file-type-image";
const SVG: &str = "file-type-svg";
const AUDIO: &str = "file-type-audio";
const VIDEO: &str = "file-type-video";
const ARCHIVE: &str = "file-type-archive";
const PDF: &str = "file-type-pdf";
const WORD: &str = "file-type-word";
const FONT: &str = "file-type-font";
const BINARY: &str = "file-type-binary";
const LOCK: &str = "file-type-lock";
const LICENSE: &str = "file-type-license";
const NPM: &str = "file-type-npm";
const PNPM: &str = "file-type-pnpm";
const MAKEFILE: &str = "file-type-makefile";
