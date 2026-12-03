//! Find in scrollback: plain text or regular expression, optionally case-insensitive.
//! Every match is returned so the UI can highlight all of them at once (a long-standing
//! Terminator request: issues #4, #545, #792, #872).

use crate::grid::Dimensions;
use crate::index::{Column, Line, Point};
use crate::minire::Regex;
use crate::term::Term;
use crate::term::cell::Flags;

#[derive(Debug, Clone, Copy, Default)]
pub struct SearchOptions {
    pub case_sensitive: bool,
    pub regex: bool,
}

/// Inclusive match range in grid coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    pub start: Point,
    pub end: Point,
}

impl Match {
    pub fn contains(&self, p: Point) -> bool {
        p >= self.start && p <= self.end
    }
}

pub const MAX_MATCHES: usize = 20_000;

/// A logical line: rows joined across soft wraps, with the grid point of every character.
pub struct Logical {
    pub chars: Vec<char>,
    pub points: Vec<Point>,
}

/// Build the logical lines of the given grid line range (inclusive).
pub fn logical_lines<T>(term: &Term<T>, first: Line, last: Line) -> Vec<Logical> {
    let cols = term.columns();
    let mut out = Vec::new();
    let mut cur = Logical { chars: vec![], points: vec![] };
    let mut l = first;
    while l <= last {
        let row = &term.grid()[l];
        let mut end = cols;
        // Trim trailing blanks unless the row soft-wraps into the next.
        let wraps = cols > 0 && row[Column(cols - 1)].flags.contains(Flags::WRAPLINE);
        if !wraps {
            while end > 0 && row[Column(end - 1)].c == ' ' && !row[Column(end - 1)].flags.contains(Flags::WIDE_CHAR_SPACER) {
                end -= 1;
            }
        }
        for c in 0..end {
            let cell = &row[Column(c)];
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            cur.chars.push(if cell.c == '\0' { ' ' } else { cell.c });
            cur.points.push(Point::new(l, Column(c)));
        }
        if !wraps {
            out.push(std::mem::replace(&mut cur, Logical { chars: vec![], points: vec![] }));
        }
        l += 1;
    }
    if !cur.chars.is_empty() {
        out.push(cur);
    }
    out
}

/// All matches in the whole scrollback, in reading order.
pub fn find_all<T>(term: &Term<T>, query: &str, opts: SearchOptions) -> Result<Vec<Match>, crate::minire::Error> {
    if query.is_empty() {
        return Ok(vec![]);
    }
    let pat = if opts.regex { query.to_string() } else { Regex::escape(query) };
    let pat = if opts.case_sensitive { pat } else { format!("(?i){pat}") };
    let re = Regex::new(&pat)?;
    let mut out = Vec::new();
    for lg in logical_lines(term, term.topmost_line(), term.bottommost_line()) {
        for (s, e) in re.find_all(&lg.chars) {
            if e == s {
                continue;
            }
            out.push(Match { start: lg.points[s], end: lg.points[e - 1] });
            if out.len() >= MAX_MATCHES {
                return Ok(out);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::VoidListener;
    use crate::term::Config;
    use crate::vte::ansi::{Processor, StdSyncHandler};

    struct Sz(usize, usize);
    impl Dimensions for Sz {
        fn total_lines(&self) -> usize {
            self.1
        }
        fn screen_lines(&self) -> usize {
            self.1
        }
        fn columns(&self) -> usize {
            self.0
        }
    }

    fn term_with(text: &str, cols: usize, rows: usize) -> Term<VoidListener> {
        let mut t = Term::new(Config::default(), &Sz(cols, rows), VoidListener);
        let mut p: Processor<StdSyncHandler> = Processor::new();
        p.advance(&mut t, text.as_bytes());
        t
    }

    #[test]
    fn finds_all_occurrences() {
        let t = term_with("foo bar\r\nbar foo foo\r\n", 20, 5);
        let m = find_all(&t, "foo", SearchOptions::default()).unwrap();
        assert_eq!(m.len(), 3);
        assert_eq!(m[0].start.column.0, 0);
        assert_eq!(m[1].start.line.0, 1);
    }

    #[test]
    fn case_and_regex() {
        let t = term_with("Hello hello HELLO 42\r\n", 40, 3);
        assert_eq!(find_all(&t, "hello", SearchOptions::default()).unwrap().len(), 3);
        assert_eq!(find_all(&t, "hello", SearchOptions { case_sensitive: true, regex: false }).unwrap().len(), 1);
        assert_eq!(find_all(&t, r"\d+", SearchOptions { case_sensitive: true, regex: true }).unwrap().len(), 1);
        assert!(find_all(&t, "(", SearchOptions { case_sensitive: true, regex: true }).is_err());
    }

    #[test]
    fn matches_across_soft_wrap() {
        let t = term_with("abcdefghij", 5, 4); // wraps after "abcde"
        let m = find_all(&t, "defg", SearchOptions::default()).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].start.line.0, 0);
        assert_eq!(m[0].end.line.0, 1);
    }

    #[test]
    fn literal_special_characters() {
        let t = term_with("a.b*c (x)\r\n", 30, 3);
        assert_eq!(find_all(&t, "a.b*c", SearchOptions::default()).unwrap().len(), 1);
        assert_eq!(find_all(&t, "(x)", SearchOptions::default()).unwrap().len(), 1);
    }
}
