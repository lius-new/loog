//! Moving through a control's text by character, word, line or the whole, as
//! screen readers do. Places are byte offsets on character boundaries.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Unit {
    Character,
    Word,
    Line,
    Document,
}

fn kind(c: char) -> u8 {
    if c == '\n' {
        0
    } else if c.is_whitespace() {
        1
    } else if c.is_alphanumeric() || c == '_' {
        2
    } else {
        3
    }
}

/// Every place a unit starts, in order, and the end of the text.
pub fn starts(text: &str, unit: Unit) -> Vec<usize> {
    let mut starts = vec![0];
    let mut before = None;
    for (at, c) in text.char_indices() {
        let new = match unit {
            Unit::Character => true,
            // A word takes the blanks after it; a line break stands alone.
            Unit::Word => before.is_some_and(|b| kind(c) != 1 && (kind(c) != kind(b) || kind(b) == 0)),
            Unit::Line => before == Some('\n'),
            Unit::Document => false,
        };
        if new && at > 0 {
            starts.push(at);
        }
        before = Some(c);
    }
    if unit == Unit::Line && before == Some('\n') {
        starts.push(text.len());
    }
    if starts.last() != Some(&text.len()) {
        starts.push(text.len());
    }
    starts
}

/// The unit a place is in. At the very end it is the last one.
pub fn around(text: &str, at: usize, unit: Unit) -> (usize, usize) {
    let starts = starts(text, unit);
    let next = starts.partition_point(|&s| s <= at).min(starts.len() - 1);
    (starts[next.saturating_sub(1)], starts[next])
}

/// `count` units on from `at`, backwards if negative. Says how many it went.
pub fn step(text: &str, at: usize, unit: Unit, count: i32) -> (usize, i32) {
    let starts = starts(text, unit);
    let from = if count < 0 {
        starts.partition_point(|&s| s < at)
    } else {
        starts.partition_point(|&s| s <= at).saturating_sub(1)
    };
    let to = (from as i64 + i64::from(count)).clamp(0, starts.len() as i64 - 1) as usize;
    (starts[to], (to as i64 - from as i64) as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "let a = 1;\n  读 b\n";

    #[test]
    fn units_are_found_around_a_place() {
        let of = |at, unit| {
            let (a, b) = around(TEXT, at, unit);
            &TEXT[a..b]
        };
        assert_eq!(of(0, Unit::Word), "let ");
        assert_eq!(of(8, Unit::Word), "1");
        assert_eq!(of(2, Unit::Line), "let a = 1;\n");
        assert_eq!(of(13, Unit::Character), "读");
        assert_eq!(of(0, Unit::Document), TEXT);
        assert_eq!(around("", 0, Unit::Line), (0, 0));
    }

    #[test]
    fn stepping_stops_at_the_ends_and_counts() {
        assert_eq!(step(TEXT, 0, Unit::Line, 1), (11, 1));
        assert_eq!(step(TEXT, 14, Unit::Line, -1), (11, -1));
        assert_eq!(step(TEXT, 11, Unit::Line, -1), (0, -1));
        assert_eq!(step(TEXT, 0, Unit::Line, -1), (0, 0));
        assert_eq!(step(TEXT, 0, Unit::Line, 9), (TEXT.len(), 2));
        assert_eq!(step(TEXT, 0, Unit::Word, 2), (6, 2));
    }
}
