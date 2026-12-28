//! Icons from SVG files: their shapes on the file's own grid, turned into
//! coverage on the CPU at the pixel size they are drawn at.
//!
//! An icon is one colour, chosen where it is drawn: any paint but `none` takes
//! it, and opacities scale it. Strokes have round caps and joins, as the common
//! icon sets ask for. `path`, `circle`, `ellipse`, `rect`, `line`, `polyline`,
//! `polygon` and `g` are understood, with `transform`; text, pictures and
//! references are refused rather than left out quietly.

use crate::path::Path;

/// Straight pieces per curve.
const STEPS: usize = 24;
/// Rows sampled across each pixel row of a fill.
const ROWS: usize = 8;

/// `[a, b, c, d, e, f]`, as in SVG's `matrix()`.
type Matrix = [f32; 6];

const UNIT: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

#[derive(Clone, Debug)]
struct Shape {
    outline: Path,
    /// Filled, and whether by the even-odd rule.
    fill: Option<bool>,
    /// Stroke width on the grid; 0 for none.
    stroke: f32,
    fill_opacity: f32,
    stroke_opacity: f32,
    /// The colour it was given; `None` for one that takes the caller's.
    color: Option<u32>,
}

/// A parsed icon.
#[derive(Clone, Debug)]
pub struct Svg {
    key: u64,
    /// Left, top, width and height of the grid.
    view: [f32; 4],
    shapes: Vec<Shape>,
}

/// What elements hand down to those inside them.
#[derive(Clone, Copy)]
struct Style {
    fill: bool,
    stroke: bool,
    width: f32,
    even_odd: bool,
    opacity: f32,
    fill_opacity: f32,
    stroke_opacity: f32,
    transform: Matrix,
    color: Option<u32>,
}

impl Svg {
    /// Reads an SVG document.
    pub fn parse(source: &str) -> Result<Svg, String> {
        let initial = Style {
            fill: true,
            stroke: false,
            width: 1.0,
            even_odd: false,
            opacity: 1.0,
            fill_opacity: 1.0,
            stroke_opacity: 1.0,
            transform: UNIT,
            color: None,
        };
        let mut styles = vec![initial];
        let mut view = None;
        let mut shapes = Vec::new();
        // How deep inside an element whose content is not drawn.
        let mut hidden = 0usize;
        let mut rest = source;
        while let Some(at) = rest.find('<') {
            rest = &rest[at..];
            if let Some(comment) = rest.strip_prefix("<!--") {
                rest = comment.split_once("-->").ok_or("a comment does not end")?.1;
                continue;
            }
            let end = tag_end(rest).ok_or("a tag does not end")?;
            let tag = &rest[1..end];
            rest = &rest[end + 1..];
            if tag.starts_with(['?', '!']) {
                continue;
            }
            if let Some(name) = tag.strip_prefix('/') {
                let name = name.trim();
                if is_hidden(name) {
                    hidden = hidden.saturating_sub(1);
                } else if hidden == 0 && styles.len() > 1 && matches!(name, "g" | "svg" | "a") {
                    styles.pop();
                }
                continue;
            }
            let closed = tag.ends_with('/');
            let tag = tag.strip_suffix('/').unwrap_or(tag);
            let split = tag.find(char::is_whitespace).unwrap_or(tag.len());
            let (name, attributes) = (&tag[..split], attributes(&tag[split..]));
            if is_hidden(name) {
                hidden += usize::from(!closed);
                continue;
            }
            if hidden > 0 {
                continue;
            }
            let value = |key: &str| attributes.iter().rev().find(|a| a.0 == key).map(|a| a.1);
            let mut style = *styles.last().expect("the outermost style");
            for &(key, value) in &attributes {
                style.apply(key, value)?;
            }
            let number = |key: &str| value(key).and_then(length).unwrap_or(0.0);
            let outline = match name {
                "svg" => {
                    if view.is_none() {
                        let size = || Some([0.0, 0.0, value("width").and_then(length)?, value("height").and_then(length)?]);
                        let listed = value("viewBox").map(|v| numbers(v));
                        view = match listed.as_deref() {
                            Some(&[x, y, w, h]) => Some([x, y, w, h]),
                            _ => size(),
                        };
                    }
                    if !closed {
                        styles.push(style);
                    }
                    continue;
                }
                "g" | "a" => {
                    if !closed {
                        styles.push(style);
                    }
                    continue;
                }
                "path" => path_data(value("d").unwrap_or(""))?,
                "circle" => ellipse(number("cx"), number("cy"), number("r"), number("r")),
                "ellipse" => ellipse(number("cx"), number("cy"), number("rx"), number("ry")),
                "rect" => {
                    let (rx, ry) = (value("rx").and_then(length), value("ry").and_then(length));
                    let (w, h) = (number("width"), number("height"));
                    let rx = rx.or(ry).unwrap_or(0.0).min(w * 0.5);
                    let ry = ry.or(Some(rx)).unwrap_or(0.0).min(h * 0.5);
                    rect(number("x"), number("y"), w, h, rx, ry)?
                }
                "line" => Path::new().move_to(number("x1"), number("y1")).line_to(number("x2"), number("y2")),
                "polyline" | "polygon" => {
                    let all = numbers(value("points").unwrap_or(""));
                    let mut path = Path::new();
                    for (i, p) in all.chunks_exact(2).enumerate() {
                        path = if i == 0 { path.move_to(p[0], p[1]) } else { path.line_to(p[0], p[1]) };
                    }
                    if name == "polygon" { path.close() } else { path }
                }
                "title" | "desc" | "metadata" => continue,
                "text" | "image" | "use" | "foreignObject" => return Err(format!("<{name}> is not supported")),
                // Anything else, an editor's own notes among them, draws nothing.
                _ => continue,
            };
            let m = style.transform;
            let grown = (m[0] * m[3] - m[1] * m[2]).abs().sqrt();
            let parts = outline.parts.iter().map(|part| part.iter().map(|&p| apply(m, p)).collect()).collect();
            shapes.push(Shape {
                outline: Path { parts },
                fill: style.fill.then_some(style.even_odd),
                stroke: if style.stroke { style.width * grown } else { 0.0 },
                fill_opacity: style.opacity * style.fill_opacity,
                stroke_opacity: style.opacity * style.stroke_opacity,
                color: style.color,
            });
        }
        let view = view.filter(|v| v[2] > 0.0 && v[3] > 0.0).ok_or("no viewBox or size")?;
        let key = source.bytes().fold(0xcbf2_9ce4_8422_2325, |h: u64, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
        Ok(Svg { key, view, shapes })
    }

    /// The icon cut into runs of one colour, to be drawn one over the other.
    pub fn layers(&self) -> Vec<(Option<u32>, Svg)> {
        let mut layers: Vec<(Option<u32>, Svg)> = Vec::new();
        for shape in &self.shapes {
            if shape.fill.is_none() && shape.stroke <= 0.0 {
                continue;
            }
            match layers.last_mut() {
                Some((color, layer)) if *color == shape.color => layer.shapes.push(shape.clone()),
                _ => {
                    let at = layers.len() as u64 + 1;
                    let key = (self.key ^ at).wrapping_mul(0x100_0000_01b3);
                    layers.push((shape.color, Svg { key, view: self.view, shapes: vec![shape.clone()] }));
                }
            }
        }
        layers
    }

    /// Width and height of the grid the shapes are on.
    pub fn size(&self) -> (f32, f32) {
        (self.view[2], self.view[3])
    }

    /// Tells one source from another.
    pub(crate) fn key(&self) -> u64 {
        self.key
    }

    /// Every run of every shape, on the grid.
    pub fn outline(&self) -> Path {
        Path { parts: self.shapes.iter().flat_map(|s| s.outline.parts.iter().cloned()).collect() }
    }

    /// `w * h` coverage bytes, with the grid fitted inside and centred.
    pub fn coverage(&self, w: usize, h: usize) -> Vec<u8> {
        let [left, top, vw, vh] = self.view;
        let s = (w as f32 / vw).min(h as f32 / vh);
        let (dx, dy) = ((w as f32 - vw * s) * 0.5 - left * s, (h as f32 - vh * s) * 0.5 - top * s);
        let mut out = vec![0.0f32; w * h];
        let mut over = |layer: &[f32], opacity: f32| {
            for (o, &a) in out.iter_mut().zip(layer) {
                let a = a * opacity;
                *o = a + *o * (1.0 - a);
            }
        };
        for shape in &self.shapes {
            let parts: Vec<Vec<(f32, f32)>> = shape
                .outline
                .parts
                .iter()
                .map(|part| part.iter().map(|&(x, y)| (x * s + dx, y * s + dy)).collect())
                .collect();
            if let Some(even_odd) = shape.fill {
                over(&fill(&parts, even_odd, w, h), shape.fill_opacity);
            }
            if shape.stroke > 0.0 {
                over(&stroke(&parts, shape.stroke * s * 0.5, w, h), shape.stroke_opacity);
            }
        }
        out.iter().map(|&v| (v.clamp(0.0, 1.0) * 255.0).round() as u8).collect()
    }
}

/// The coverage of a pen `half` pixels to either side of the runs.
fn stroke(parts: &[Vec<(f32, f32)>], half: f32, w: usize, h: usize) -> Vec<f32> {
    let mut near = vec![f32::INFINITY; w * h];
    let reach = half + 1.0;
    for part in parts {
        // A lone point is a dot.
        let pairs = part.windows(2).map(|p| (p[0], p[1])).chain((part.len() == 1).then(|| (part[0], part[0])));
        for ((ax, ay), (bx, by)) in pairs {
            let across = |a: f32, b: f32, n: usize| {
                let from = (a.min(b) - reach).floor().max(0.0) as usize;
                let to = ((a.max(b) + reach).ceil().max(0.0) as usize).min(n);
                from..to
            };
            let (ux, uy) = (bx - ax, by - ay);
            let long = ux * ux + uy * uy;
            for y in across(ay, by, h) {
                for x in across(ax, bx, w) {
                    let (px, py) = (x as f32 + 0.5 - ax, y as f32 + 0.5 - ay);
                    let t = if long > 0.0 { ((px * ux + py * uy) / long).clamp(0.0, 1.0) } else { 0.0 };
                    let d = (px - ux * t).hypot(py - uy * t);
                    let cell = &mut near[y * w + x];
                    *cell = cell.min(d);
                }
            }
        }
    }
    // How much of a pixel at that distance the pen covers, exact for a
    // straight run and no darker where runs meet.
    near.iter().map(|&d| ((d + 0.5).min(half) - (d - 0.5).max(-half)).clamp(0.0, 1.0)).collect()
}

/// The coverage of what the runs enclose.
fn fill(parts: &[Vec<(f32, f32)>], even_odd: bool, w: usize, h: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; w * h];
    let mut cuts: Vec<(f32, i32)> = Vec::new();
    for y in 0..h {
        for row in 0..ROWS {
            let line = y as f32 + (row as f32 + 0.5) / ROWS as f32;
            cuts.clear();
            for part in parts {
                // Every run is closed for filling.
                let closing = part.last().zip(part.first()).map(|(&a, &b)| (a, b));
                for ((ax, ay), (bx, by)) in part.windows(2).map(|p| (p[0], p[1])).chain(closing) {
                    if (ay <= line) != (by <= line) {
                        cuts.push((ax + (line - ay) / (by - ay) * (bx - ax), if by > ay { 1 } else { -1 }));
                    }
                }
            }
            cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut winding = 0;
            for pair in cuts.windows(2) {
                winding += pair[0].1;
                let inside = if even_odd { winding & 1 != 0 } else { winding != 0 };
                if !inside {
                    continue;
                }
                let (from, to) = (pair[0].0.clamp(0.0, w as f32), pair[1].0.clamp(0.0, w as f32));
                for x in from.floor() as usize..(to.ceil() as usize).min(w) {
                    let covered = to.min(x as f32 + 1.0) - from.max(x as f32);
                    out[y * w + x] += covered.max(0.0) / ROWS as f32;
                }
            }
        }
    }
    out
}

// ---- reading -------------------------------------------------------------------

fn is_hidden(name: &str) -> bool {
    matches!(name, "defs" | "clipPath" | "mask" | "symbol" | "marker" | "pattern" | "style" | "script")
}

/// Where the tag at the start of `s` closes, quoted values skipped over.
fn tag_end(s: &str) -> Option<usize> {
    let mut quote = None;
    for (i, c) in s.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '>' => return Some(i),
            _ => {}
        }
    }
    None
}

/// `name="value"` pairs, with what a `style` attribute holds after them.
fn attributes(mut s: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    while let Some((name, rest)) = s.split_once('=') {
        let rest = rest.trim_start();
        let Some(quote) = rest.chars().next().filter(|&c| c == '"' || c == '\'') else { break };
        let Some((value, after)) = rest[1..].split_once(quote) else { break };
        out.push((name.trim(), value));
        s = after;
    }
    let declared: Vec<(&str, &str)> = out
        .iter()
        .filter(|a| a.0 == "style")
        .flat_map(|a| a.1.split(';'))
        .filter_map(|d| d.split_once(':'))
        .map(|(k, v)| (k.trim(), v.trim()))
        .collect();
    out.extend(declared);
    out
}

impl Style {
    fn apply(&mut self, key: &str, value: &str) -> Result<(), String> {
        let share = || length(value).map(|v| if value.trim_end().ends_with('%') { v / 100.0 } else { v });
        match key {
            "fill" => {
                self.fill = value != "none";
                self.color = value.strip_prefix('#').filter(|hex| hex.len() == 6).and_then(|hex| u32::from_str_radix(hex, 16).ok());
            }
            "stroke" => self.stroke = value != "none",
            "stroke-width" => self.width = length(value).unwrap_or(self.width),
            "fill-rule" => self.even_odd = value == "evenodd",
            "opacity" => self.opacity *= share().unwrap_or(1.0),
            "fill-opacity" => self.fill_opacity = share().unwrap_or(1.0),
            "stroke-opacity" => self.stroke_opacity = share().unwrap_or(1.0),
            "transform" => self.transform = times(self.transform, transform(value)?),
            _ => {}
        }
        Ok(())
    }
}

/// `m` after `n`.
fn times(m: Matrix, n: Matrix) -> Matrix {
    [
        m[0] * n[0] + m[2] * n[1],
        m[1] * n[0] + m[3] * n[1],
        m[0] * n[2] + m[2] * n[3],
        m[1] * n[2] + m[3] * n[3],
        m[0] * n[4] + m[2] * n[5] + m[4],
        m[1] * n[4] + m[3] * n[5] + m[5],
    ]
}

fn apply(m: Matrix, (x, y): (f32, f32)) -> (f32, f32) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

fn transform(s: &str) -> Result<Matrix, String> {
    let mut out = UNIT;
    let mut rest = s;
    while let Some((name, after)) = rest.split_once('(') {
        let (inside, after) = after.split_once(')').ok_or("a transform does not end")?;
        let v = numbers(inside);
        let at = |i: usize| v.get(i).copied().unwrap_or(0.0);
        let next = match name.trim_start_matches([' ', ',']).trim() {
            "matrix" if v.len() == 6 => [v[0], v[1], v[2], v[3], v[4], v[5]],
            "translate" => [1.0, 0.0, 0.0, 1.0, at(0), at(1)],
            "scale" => [at(0), 0.0, 0.0, v.get(1).copied().unwrap_or(at(0)), 0.0, 0.0],
            "rotate" => {
                let (sin, cos) = at(0).to_radians().sin_cos();
                let turn = [cos, sin, -sin, cos, 0.0, 0.0];
                let there = [1.0, 0.0, 0.0, 1.0, at(1), at(2)];
                let back = [1.0, 0.0, 0.0, 1.0, -at(1), -at(2)];
                times(there, times(turn, back))
            }
            "skewX" => [1.0, 0.0, at(0).to_radians().tan(), 1.0, 0.0, 0.0],
            "skewY" => [1.0, at(0).to_radians().tan(), 0.0, 1.0, 0.0, 0.0],
            other => return Err(format!("unknown transform {other}")),
        };
        out = times(out, next);
        rest = after;
    }
    Ok(out)
}

/// Reads numbers and flags the way path data packs them.
struct Scan<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Scan<'a> {
    fn new(s: &'a str) -> Scan<'a> {
        Scan { bytes: s.as_bytes(), at: 0 }
    }

    fn peek(&mut self) -> Option<u8> {
        while self.bytes.get(self.at).is_some_and(|&b| b.is_ascii_whitespace() || b == b',') {
            self.at += 1;
        }
        self.bytes.get(self.at).copied()
    }

    fn digits(&mut self) {
        while self.bytes.get(self.at).is_some_and(u8::is_ascii_digit) {
            self.at += 1;
        }
    }

    fn number(&mut self) -> Option<f32> {
        self.peek()?;
        let from = self.at;
        let is = |s: &Scan<'_>, b: u8| s.bytes.get(s.at) == Some(&b);
        if is(self, b'-') || is(self, b'+') {
            self.at += 1;
        }
        self.digits();
        if is(self, b'.') {
            self.at += 1;
            self.digits();
        }
        if is(self, b'e') || is(self, b'E') {
            let sign = usize::from(matches!(self.bytes.get(self.at + 1), Some(b'-' | b'+')));
            if self.bytes.get(self.at + 1 + sign).is_some_and(u8::is_ascii_digit) {
                self.at += 1 + sign;
                self.digits();
            }
        }
        let text = std::str::from_utf8(&self.bytes[from..self.at]).ok()?;
        let value = text.parse::<f32>().ok().filter(|v| v.is_finite());
        if value.is_none() {
            self.at = from;
        }
        value
    }

    /// An arc's flag may sit against what follows it.
    fn flag(&mut self) -> Option<bool> {
        let b = self.peek().filter(|&b| b == b'0' || b == b'1')?;
        self.at += 1;
        Some(b == b'1')
    }
}

fn numbers(s: &str) -> Vec<f32> {
    let mut scan = Scan::new(s);
    std::iter::from_fn(move || scan.number()).collect()
}

/// A length, whatever unit follows it.
fn length(s: &str) -> Option<f32> {
    Scan::new(s).number()
}

struct Pen {
    path: Path,
    at: (f32, f32),
    start: (f32, f32),
    /// The last control point, for the curves that mirror it.
    cubic: Option<(f32, f32)>,
    quad: Option<(f32, f32)>,
    /// The next piece starts a new run.
    lifted: bool,
}

impl Pen {
    fn to(&mut self, p: (f32, f32)) {
        if self.lifted {
            self.path = std::mem::take(&mut self.path).move_to(self.at.0, self.at.1);
            self.lifted = false;
        }
        self.path = std::mem::take(&mut self.path).line_to(p.0, p.1);
        self.at = p;
    }

    fn curve(&mut self, a: (f32, f32), b: (f32, f32), to: (f32, f32)) {
        let from = self.at;
        for i in 1..=STEPS {
            let t = i as f32 / STEPS as f32;
            let u = 1.0 - t;
            let k = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            self.to((
                k[0] * from.0 + k[1] * a.0 + k[2] * b.0 + k[3] * to.0,
                k[0] * from.1 + k[1] * a.1 + k[2] * b.1 + k[3] * to.1,
            ));
        }
    }

    /// An elliptical arc given by its ends, as SVG does.
    fn arc(&mut self, rx: f32, ry: f32, turn: f32, large: bool, sweep: bool, to: (f32, f32)) {
        let from = self.at;
        let (mut rx, mut ry) = (rx.abs(), ry.abs());
        if rx == 0.0 || ry == 0.0 || from == to {
            return self.to(to);
        }
        let (sin, cos) = turn.to_radians().sin_cos();
        let (hx, hy) = ((from.0 - to.0) * 0.5, (from.1 - to.1) * 0.5);
        let (x, y) = (cos * hx + sin * hy, -sin * hx + cos * hy);
        // Radii too short to reach are grown until they just do.
        let short = (x * x) / (rx * rx) + (y * y) / (ry * ry);
        if short > 1.0 {
            (rx, ry) = (rx * short.sqrt(), ry * short.sqrt());
        }
        let below = rx * rx * y * y + ry * ry * x * x;
        let side = if large == sweep { -1.0 } else { 1.0 };
        let k = side * ((rx * rx * ry * ry - below) / below).max(0.0).sqrt();
        let (cx, cy) = (k * rx * y / ry, -k * ry * x / rx);
        let centre = (cos * cx - sin * cy + (from.0 + to.0) * 0.5, sin * cx + cos * cy + (from.1 + to.1) * 0.5);
        let first = ((y - cy) / ry).atan2((x - cx) / rx);
        let last = ((-y - cy) / ry).atan2((-x - cx) / rx);
        let full = std::f32::consts::TAU;
        let mut over = (last - first) % full;
        if sweep && over < 0.0 {
            over += full;
        } else if !sweep && over > 0.0 {
            over -= full;
        }
        let steps = ((over.abs() / full * 72.0).ceil() as usize).max(1);
        for i in 1..steps {
            let (s, c) = (first + over * i as f32 / steps as f32).sin_cos();
            self.to((centre.0 + rx * c * cos - ry * s * sin, centre.1 + rx * c * sin + ry * s * cos));
        }
        self.to(to);
    }
}

/// The `d` attribute of a path.
fn path_data(d: &str) -> Result<Path, String> {
    let mut scan = Scan::new(d);
    let mut pen = Pen { path: Path::new(), at: (0.0, 0.0), start: (0.0, 0.0), cubic: None, quad: None, lifted: true };
    let mut last = 0u8;
    while let Some(next) = scan.peek() {
        let command = if next.is_ascii_alphabetic() {
            scan.at += 1;
            next
        } else {
            // Numbers alone repeat the command; after a move they draw lines.
            match last {
                b'M' => b'L',
                b'm' => b'l',
                0 | b'Z' | b'z' => return Err(format!("path data starts wrongly: {d}")),
                same => same,
            }
        };
        last = command;
        let relative = command.is_ascii_lowercase();
        let origin = if relative { pen.at } else { (0.0, 0.0) };
        let number = |scan: &mut Scan<'_>| scan.number().ok_or_else(|| format!("path data ends early: {d}"));
        let point = |scan: &mut Scan<'_>| -> Result<(f32, f32), String> {
            let (x, y) = (number(scan)?, number(scan)?);
            Ok((origin.0 + x, origin.1 + y))
        };
        let mirrored = |c: Option<(f32, f32)>, at: (f32, f32)| c.map_or(at, |c| (2.0 * at.0 - c.0, 2.0 * at.1 - c.1));
        let (mut cubic, mut quad) = (None, None);
        match command.to_ascii_uppercase() {
            b'M' => {
                pen.at = point(&mut scan)?;
                pen.start = pen.at;
                pen.lifted = true;
            }
            b'L' => {
                let p = point(&mut scan)?;
                pen.to(p);
            }
            b'H' => {
                let x = origin.0 + number(&mut scan)?;
                pen.to((x, pen.at.1));
            }
            b'V' => {
                let y = origin.1 + number(&mut scan)?;
                pen.to((pen.at.0, y));
            }
            b'C' | b'S' => {
                let a = if command.to_ascii_uppercase() == b'C' { point(&mut scan)? } else { mirrored(pen.cubic, pen.at) };
                let (b, to) = (point(&mut scan)?, point(&mut scan)?);
                pen.curve(a, b, to);
                cubic = Some(b);
            }
            b'Q' | b'T' => {
                let c = if command.to_ascii_uppercase() == b'Q' { point(&mut scan)? } else { mirrored(pen.quad, pen.at) };
                let to = point(&mut scan)?;
                let from = pen.at;
                let third = |a: f32, b: f32| a + (b - a) * 2.0 / 3.0;
                pen.curve((third(from.0, c.0), third(from.1, c.1)), (third(to.0, c.0), third(to.1, c.1)), to);
                quad = Some(c);
            }
            b'A' => {
                let (rx, ry, turn) = (number(&mut scan)?, number(&mut scan)?, number(&mut scan)?);
                let large = scan.flag().ok_or_else(|| format!("an arc wants 0 or 1: {d}"))?;
                let sweep = scan.flag().ok_or_else(|| format!("an arc wants 0 or 1: {d}"))?;
                let to = point(&mut scan)?;
                pen.arc(rx, ry, turn, large, sweep, to);
            }
            b'Z' => {
                if !pen.lifted {
                    let start = pen.start;
                    pen.to(start);
                }
                pen.at = pen.start;
                pen.lifted = true;
            }
            other => return Err(format!("unknown path command {}", char::from(other))),
        }
        (pen.cubic, pen.quad) = (cubic, quad);
    }
    Ok(pen.path)
}

fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32) -> Path {
    if rx <= 0.0 || ry <= 0.0 {
        return Path::new();
    }
    let points = (0..=72)
        .map(|i| {
            let (s, c) = (i as f32 * std::f32::consts::TAU / 72.0).sin_cos();
            (cx + rx * c, cy + ry * s)
        })
        .collect();
    Path { parts: vec![points] }
}

fn rect(x: f32, y: f32, w: f32, h: f32, rx: f32, ry: f32) -> Result<Path, String> {
    if w <= 0.0 || h <= 0.0 {
        return Ok(Path::new());
    }
    if rx <= 0.0 || ry <= 0.0 {
        return path_data(&format!("M{x} {y}h{w}v{h}h{}z", -w));
    }
    let (sx, sy) = (w - 2.0 * rx, h - 2.0 * ry);
    path_data(&format!(
        "M{} {y}h{sx}a{rx} {ry} 0 0 1 {rx} {ry}v{sy}a{rx} {ry} 0 0 1 {} {ry}h{}a{rx} {ry} 0 0 1 {} {}v{}a{rx} {ry} 0 0 1 {rx} {}z",
        x + rx,
        -rx,
        -sx,
        -rx,
        -ry,
        -sy,
        -ry,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn svg(body: &str) -> Svg {
        Svg::parse(&format!(r#"<svg viewBox="0 0 8 8">{body}</svg>"#)).expect("an icon")
    }

    #[test]
    fn a_filled_square_covers_its_pixels_and_no_more() {
        let c = svg(r#"<path d="M2 2h4v4H2z"/>"#).coverage(8, 8);
        let at = |x: usize, y: usize| c[y * 8 + x];
        assert_eq!((at(2, 2), at(5, 5), at(1, 2), at(6, 5), at(3, 1)), (255, 255, 0, 0, 0));
        // Half a pixel over is half covered.
        let c = svg(r#"<rect x="2.5" y="2" width="3" height="4"/>"#).coverage(8, 8);
        assert_eq!((c[2 * 8 + 2], c[2 * 8 + 3]), (128, 255));
    }

    #[test]
    fn a_stroke_is_as_wide_as_asked_and_no_darker_where_it_meets() {
        let c = svg(r#"<g fill="none" stroke="currentColor"><path d="M1 3.5H7M4 1v6"/></g>"#).coverage(8, 8);
        let at = |x: usize, y: usize| c[y * 8 + x];
        assert_eq!((at(2, 3), at(2, 2), at(2, 4)), (255, 0, 0));
        // The upright sits between two columns: half in each.
        assert_eq!((at(3, 1), at(4, 1)), (128, 128));
    }

    #[test]
    fn the_rule_decides_whether_a_ring_has_a_hole() {
        let ring = |rule: &str| svg(&format!(r#"<path fill-rule="{rule}" d="M0 0h8v8H0zM2 2h4v4H2z"/>"#)).coverage(8, 8)[4 * 8 + 4];
        assert_eq!((ring("evenodd"), ring("nonzero")), (0, 255));
    }

    #[test]
    fn packed_path_data_is_read() {
        // Flags run into each other and into the number after them.
        let p = path_data("M2 4a2 2 0 014 0").expect("a path");
        assert_eq!(p.parts[0].first(), Some(&(2.0, 4.0)));
        assert_eq!(p.parts[0].last(), Some(&(6.0, 4.0)));
        assert!(p.parts[0].iter().all(|&(x, y)| ((x - 4.0).hypot(y - 4.0) - 2.0).abs() < 1e-3 && y <= 4.001));
        let p = path_data("M1-1.5.5 2l1e1 0z").expect("a path");
        assert_eq!(p.parts[0], [(1.0, -1.5), (0.5, 2.0), (10.5, 2.0), (1.0, -1.5)]);
        assert!(path_data("M1 1 q").is_err());
        assert!(path_data("5 5").is_err());
    }

    #[test]
    fn transforms_move_shapes_and_text_is_refused() {
        let moved = svg(r#"<g transform="translate(2 0) scale(2)"><line x1="0" y1="1" x2="1" y2="1" style="stroke: red"/></g>"#);
        assert_eq!(moved.outline().parts[0], [(2.0, 2.0), (4.0, 2.0)]);
        assert!(Svg::parse(r#"<svg viewBox="0 0 8 8"><text>a</text></svg>"#).is_err());
        assert!(Svg::parse("<svg></svg>").is_err(), "no size");
        // What only defines is not drawn.
        assert!(svg(r#"<defs><path d="M0 0h8v8z"/></defs>"#).outline().parts.is_empty());
    }
}
