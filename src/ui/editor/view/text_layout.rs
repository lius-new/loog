//! Laying a line of code out, with a cache of the layouts.

use super::*;

/// Layout uses expanded tabs, while all buffer positions remain source character indices.
#[derive(Clone)]
pub(crate) struct LineLayout {
    pub(crate) layout: std::sync::Arc<TextLayout>,
    pub(crate) source_to_display: std::sync::Arc<[usize]>,
    pub(crate) width: f32,
    pub(super) origin: (f32, f32),
    /// Where inlay hints sit in the layout: display index and length.
    pub(crate) hints: std::sync::Arc<[(usize, usize)]>,
}

impl LineLayout {
    /// The x position where the `n`th hint of the line starts.
    pub(crate) fn hint_x(&self, n: usize) -> Option<f32> {
        let (start, _) = *self.hints.get(n)?;
        self.layout
            .caret_rect(start)
            .map(|rect| rect.left + self.origin.0)
    }
}

pub(super) type LayoutKey = (u32, i32, usize, u32, usize);
pub(super) struct LayoutEntry {
    layout: LineLayout,
    used: u64,
    /// The editor render that last used this line.
    epoch: u64,
    bytes: usize,
}
#[derive(Default)]
pub(super) struct LayoutCache {
    entries: HashMap<LayoutKey, HashMap<String, LayoutEntry>>,
    len: usize,
    clock: u64,
    /// Counts editor renders, so lines of files no longer on screen can be told from lines the
    /// next frame will draw again.
    epoch: u64,
    bytes: usize,
    hits: usize,
    misses: usize,
    evictions: usize,
}
pub(super) const LAYOUT_BUDGET: usize = 8 * 1024 * 1024;
/// An entry unused for this many editor renders is dropped. Every visible line is used by each
/// render of its editor, so a few panes' worth of renders is the age of a line still on screen.
pub(super) const LAYOUT_MAX_AGE: u64 = 8;
impl LayoutCache {
    /// Start an editor render: forget the lines the last few renders did not draw. A shaped line
    /// is several KB, so keeping every line ever shown would make memory grow with each file.
    pub(super) fn advance(&mut self) {
        self.epoch += 1;
        let oldest = self.epoch.saturating_sub(LAYOUT_MAX_AGE);
        let (mut len, mut bytes, mut evicted) = (0, 0, 0);
        self.entries.retain(|_, lines| {
            lines.retain(|_, entry| {
                let keep = entry.epoch >= oldest;
                if keep {
                    len += 1;
                    bytes += entry.bytes;
                } else {
                    evicted += 1;
                }
                keep
            });
            !lines.is_empty()
        });
        self.len = len;
        self.bytes = bytes;
        self.evictions += evicted;
    }
    fn trim(&mut self) {
        while self.bytes > LAYOUT_BUDGET || self.len > 2048 {
            let Some((key, line)) = self
                .entries
                .iter()
                .flat_map(|(key, lines)| {
                    lines
                        .iter()
                        .map(move |(line, entry)| (*key, line, entry.used))
                })
                .min_by_key(|(_, _, used)| *used)
                .map(|(key, line, _)| (key, line.clone()))
            else {
                break;
            };
            let lines = self.entries.get_mut(&key).unwrap();
            self.bytes -= lines.remove(&line).unwrap().bytes;
            self.len -= 1;
            self.evictions += 1;
            if lines.is_empty() {
                self.entries.remove(&key);
            }
        }
    }
}
thread_local! { static TAB_SIZE: std::cell::Cell<usize> = const { std::cell::Cell::new(4) }; }
pub(in crate::ui::editor) struct TabScope(usize);
impl TabScope {
    pub(in crate::ui::editor) fn new(width: usize) -> Self {
        Self(TAB_SIZE.with(|s| s.replace(width.clamp(1, 16))))
    }
}
impl Drop for TabScope {
    fn drop(&mut self) {
        TAB_SIZE.with(|s| s.set(self.0));
    }
}
pub(super) fn tab_size() -> usize {
    TAB_SIZE.with(|s| s.get())
}
thread_local! {
    pub(super) static LINE_LAYOUTS: RefCell<LayoutCache> = RefCell::new(LayoutCache::default());
}
#[cfg(test)]
pub(crate) fn layout_cache_stats() -> (usize, usize, usize, usize, usize) {
    LINE_LAYOUTS.with(|cache| {
        let cache = cache.borrow();
        (
            cache.hits,
            cache.misses,
            cache.evictions,
            cache.bytes,
            cache.len,
        )
    })
}

#[cfg(test)]
pub(crate) fn clear_layout_cache() {
    LINE_LAYOUTS.with(|cache| *cache.borrow_mut() = LayoutCache::default());
}
/// Expand tabs at four-column stops for editor and diff display.
pub(crate) fn expand_tabs(line: &str, initial_column: usize) -> (String, Vec<usize>, usize) {
    if line.bytes().all(|byte| (b' '..=b'~').contains(&byte)) {
        return (
            line.to_owned(),
            (0..=line.len()).collect(),
            initial_column + line.len(),
        );
    }
    if line
        .bytes()
        .all(|byte| byte == b'\t' || (b' '..=b'~').contains(&byte))
    {
        let tab = tab_size();
        let mut result = String::with_capacity(line.len());
        let mut mapping = Vec::with_capacity(line.len() + 1);
        let mut column = initial_column;
        mapping.push(0);
        for byte in line.bytes() {
            if byte == b'\t' {
                let spaces = tab - column % tab;
                result.extend(std::iter::repeat_n(' ', spaces));
                column += spaces;
            } else {
                result.push(char::from(byte));
                column += 1;
            }
            mapping.push(result.len());
        }
        return (result, mapping, column);
    }
    let mut result = String::new();
    let mut mapping = vec![0];
    let mut column = initial_column;
    let mut display_chars = 0;
    for grapheme in line.graphemes(true) {
        if grapheme == "\t" {
            let spaces = tab_size() - column % tab_size();
            result.extend(std::iter::repeat_n(' ', spaces));
            column += spaces;
            display_chars += spaces;
            mapping.push(display_chars);
        } else {
            for ch in grapheme.chars() {
                result.push(ch);
                display_chars += 1;
                mapping.push(display_chars);
            }
            column += UnicodeWidthStr::width(grapheme);
        }
    }
    (result, mapping, column)
}
pub(crate) fn layout_line(line: &str, left: f32, top: f32, right: f32) -> Option<LineLayout> {
    layout_line_at_column(line, left, top, right, 0)
}

pub(crate) fn layout_line_at_column(
    line: &str,
    left: f32,
    top: f32,
    right: f32,
    column: usize,
) -> Option<LineLayout> {
    layout_line_hinted(line, &[], left, top, right, column)
}

/// Like `layout_line_at_column`, with inlay hints (character index in `line`, text)
/// laid out in the line: what follows each hint moves right by its width.
pub(crate) fn layout_line_hinted(
    line: &str,
    hints: &[(usize, &str)],
    left: f32,
    top: f32,
    _right: f32,
    column: usize,
) -> Option<LineLayout> {
    let decorated = (!hints.is_empty()).then(|| crate::ui::editor::hints::decorate(line, hints));
    // A line with hints is a different line: the cache tells them apart.
    let cache_text: std::borrow::Cow<str> = match &decorated {
        None => std::borrow::Cow::Borrowed(line),
        Some(made) => {
            let signature: String = hints
                .iter()
                .map(|(at, text)| format!("{at}:{};", text.chars().count()))
                .collect();
            std::borrow::Cow::Owned(format!("\u{1}{signature}\u{1}{}", made.text))
        }
    };
    let line = cache_text.as_ref();
    let font = fonts::editor();
    let key = (
        font.size.to_bits(),
        font.weight,
        font.families.as_ptr() as usize,
        font.line_h.to_bits(),
        tab_size() * 32 + column % tab_size(),
    );
    if let Some(mut layout) = cached_layout(key, line) {
        layout.origin = (left, top);
        return Some(layout);
    }
    let (display, source_to_display, hint_ranges) = match &decorated {
        None => {
            let (display, mapping, _) = expand_tabs(line, column);
            (display, mapping, Vec::new())
        }
        Some(made) => {
            let (display, mapping, _) = expand_tabs(&made.text, column);
            let source: Vec<usize> = made.positions.iter().map(|at| mapping[*at]).collect();
            let ranges = made
                .hints
                .iter()
                .map(|(start, length)| (mapping[*start], mapping[start + length] - mapping[*start]))
                .collect();
            (display, source, ranges)
        }
    };
    let bounds = UiRect::new(0.0, 0.0, 16_777_216.0, font.line_h);
    let mut request = TextLayoutRequest::single_line(&display, bounds, font.size, font.weight);
    request.font_families = font.families;
    let layout = text::layout(&request).map(|layout| LineLayout {
        width: layout.width,
        layout: std::sync::Arc::new(layout),
        source_to_display: source_to_display.into(),
        origin: (0.0, 0.0),
        hints: hint_ranges.into(),
    });
    if line.len() <= 8192
        && let Some(layout) = &layout
    {
        store_layout(key, line, layout);
    }
    layout.map(|mut layout| {
        layout.origin = (left, top);
        layout
    })
}

/// The laid-out `line`, when the cache has it from an earlier frame.
pub(super) fn cached_layout(key: LayoutKey, line: &str) -> Option<LineLayout> {
    LINE_LAYOUTS.with(|cache| {
        let mut cache = cache.borrow_mut();
        cache.clock += 1;
        let used = cache.clock;
        let epoch = cache.epoch;
        let found = cache
            .entries
            .get_mut(&key)
            .and_then(|entries| entries.get_mut(line))
            .map(|entry| {
                entry.used = used;
                entry.epoch = epoch;
                entry.layout.clone()
            });
        if found.is_some() {
            cache.hits += 1;
        } else {
            cache.misses += 1;
        }
        found
    })
}

pub(super) fn store_layout(key: LayoutKey, line: &str, layout: &LineLayout) {
    LINE_LAYOUTS.with(|cache| {
        let mut cache = cache.borrow_mut();
        cache.clock += 1;
        let used = cache.clock;
        let epoch = cache.epoch;
        let bytes = line.len()
            + layout.source_to_display.len()
                * (std::mem::size_of::<usize>() + 2 * std::mem::size_of::<UiRect>())
            + std::mem::size_of_val(layout.layout.clusters())
            + std::mem::size_of_val(layout.layout.lines())
            + std::mem::size_of::<LayoutEntry>();
        cache.entries.entry(key).or_default().insert(
            line.to_owned(),
            LayoutEntry {
                layout: layout.clone(),
                used,
                epoch,
                bytes,
            },
        );
        cache.len += 1;
        cache.bytes += bytes;
        cache.trim();
    });
}
