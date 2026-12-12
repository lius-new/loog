//! Guess how a document indents from the lines it already has.

/// Lines read from the start of a document.
pub const SAMPLE_LINES: usize = 2000;
/// Indented lines needed before the style counts as seen rather than guessed.
const MIN_INDENTED: usize = 4;
/// The widest step recognised between two indentation levels.
const MAX_STEP: usize = 8;

/// What a document's own lines say about its indentation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DetectedIndent {
    pub use_tabs: bool,
    /// The width of one level; `None` for tabs, and for spaces without a clear step.
    pub indent_size: Option<usize>,
}

/// Judge the indentation of `lines`, or `None` when too few are indented to tell.
///
/// Tabs win when most indented lines begin with one. Otherwise the width is the step
/// most often seen between a line's indentation and the one before it.
pub fn detect<'a>(lines: impl Iterator<Item = &'a str>) -> Option<DetectedIndent> {
    let (mut tabs, mut spaces) = (0usize, 0usize);
    let mut steps = [0usize; MAX_STEP + 1];
    // How often each leading width occurs, for files with a single level of indentation.
    let mut widths = [0usize; MAX_STEP + 1];
    let mut previous = 0usize;
    for line in lines.take(SAMPLE_LINES) {
        let content = line.trim_start_matches([' ', '\t']);
        if content.trim_end().is_empty() {
            continue;
        }
        let lead = &line[..line.len() - content.len()];
        if lead.starts_with('\t') {
            tabs += 1;
            previous = 0;
        } else if lead.is_empty() || lead.contains('\t') {
            previous = 0;
        } else if content.starts_with('*') && lead.len() % 2 == 1 {
            // The continuation of a block comment sits one space past its opener.
        } else {
            spaces += 1;
            let width = lead.len();
            if width <= MAX_STEP {
                widths[width] += 1;
            }
            if width > previous && width - previous <= MAX_STEP {
                steps[width - previous] += 1;
            }
            previous = width;
        }
    }
    if tabs + spaces < MIN_INDENTED {
        return None;
    }
    if tabs > spaces {
        return Some(DetectedIndent {
            use_tabs: true,
            indent_size: None,
        });
    }
    // The most common step; a tie goes to the narrower one.
    let (step, count) = most_common(&steps);
    // A file that never nests deeper (one array, one level of fields) shows no repeated
    // step, only the same width again and again; that width is the level.
    let (width, repeats) = most_common(&widths);
    let indent_size = if count >= 2 {
        Some(step)
    } else if repeats >= 2 {
        Some(width)
    } else {
        None
    };
    Some(DetectedIndent {
        use_tabs: false,
        indent_size,
    })
}

/// The index (above zero) with the highest count, and that count; a tie goes to the lower index.
fn most_common(counts: &[usize]) -> (usize, usize) {
    counts
        .iter()
        .enumerate()
        .skip(1)
        .fold(
            (0, 0),
            |best, (at, &count)| {
                if count > best.1 { (at, count) } else { best }
            },
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detect_text(text: &str) -> Option<DetectedIndent> {
        detect(text.lines())
    }

    #[test]
    fn two_and_four_space_files_report_their_step() {
        let two = "a {\n  b {\n    c\n  }\n  d\n}\n";
        assert_eq!(
            detect_text(two),
            Some(DetectedIndent {
                use_tabs: false,
                indent_size: Some(2)
            })
        );
        let four = "a {\n    b {\n        c\n    }\n    d\n}\n";
        assert_eq!(detect_text(four).unwrap().indent_size, Some(4));
    }

    #[test]
    fn tabs_win_when_most_indented_lines_start_with_one() {
        let text = "a {\n\tb {\n\t\tc\n\t}\n\td\n\t  aligned\n}\n";
        assert_eq!(
            detect_text(text),
            Some(DetectedIndent {
                use_tabs: true,
                indent_size: None
            })
        );
    }

    #[test]
    fn too_few_indented_lines_say_nothing() {
        assert_eq!(detect_text(""), None);
        assert_eq!(detect_text("a\nb\n  c\n"), None);
        assert_eq!(detect_text("a\nb\nc\nd\ne\n"), None);
    }

    #[test]
    fn block_comment_continuations_do_not_set_the_step() {
        let text =
            "/**\n * doc\n * more\n */\nfn a() {\n    b();\n    if c {\n        d();\n    }\n}\n";
        assert_eq!(detect_text(text).unwrap().indent_size, Some(4));
    }

    #[test]
    fn a_single_level_of_indentation_gives_its_width() {
        let text = "[dep]\nf = [\n    \"a\",\n    \"b\",\n    \"c\",\n    \"d\",\n]\n";
        assert_eq!(
            detect_text(text),
            Some(DetectedIndent {
                use_tabs: false,
                indent_size: Some(4)
            })
        );
    }

    #[test]
    fn spaces_without_a_repeated_step_leave_the_width_open() {
        let text = "a\n   b\nc\n     d\nc\n e\nc\n       f\n";
        assert_eq!(
            detect_text(text),
            Some(DetectedIndent {
                use_tabs: false,
                indent_size: None
            })
        );
    }
}
