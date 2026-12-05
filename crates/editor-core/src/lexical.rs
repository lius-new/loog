//! The comment and string state shared by the lexical scans.

/// Whether the scan is inside a comment or a string.
#[derive(Default)]
pub(crate) struct Scan {
    pub(crate) quote: u8,
    pub(crate) line: bool,
    pub(crate) block: usize,
    escaped: bool,
}

impl Scan {
    /// How many bytes to skip when `c` is inside a comment or a string; `None` in code.
    pub(crate) fn inside(&mut self, c: u8, n: u8) -> Option<usize> {
        if self.line {
            if c == b'\n' {
                self.line = false;
            }
            return Some(1);
        }
        if self.block > 0 {
            if c == b'/' && n == b'*' {
                self.block += 1;
                return Some(2);
            }
            if c == b'*' && n == b'/' {
                self.block -= 1;
                return Some(2);
            }
            return Some(1);
        }
        if self.quote != 0 {
            if self.escaped {
                self.escaped = false;
            } else if c == b'\\' {
                self.escaped = true;
            } else if c == self.quote {
                self.quote = 0;
            }
            return Some(1);
        }
        None
    }
}
