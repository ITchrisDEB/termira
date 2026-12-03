//! Reading primary-grid text by stable row identifiers.
//!
//! The primary grid is read directly (`Term::primary_grid`): the alternate screen therefore disturbs
//! neither the text nor the identifiers, and rows already scrolled out of the scrollback are reported, not invented.

use crate::model::Pt;
use termira_term::grid::Dimensions;
use termira_term::index::{Column, Line};
use termira_term::term::cell::Flags;
use termira_term::term::Term;

/// A logical line (physical rows joined by WRAPLINE) with the identifier of its first row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextLine {
    pub row: i64,
    pub text: String,
}

/// Text extracted from a range.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Extract {
    pub lines: Vec<TextLine>,
    /// The requested start has scrolled out of the scrollback: the text is incomplete.
    pub truncated: bool,
}

impl Extract {
    pub fn text(&self) -> String {
        let mut s = String::new();
        for (i, l) in self.lines.iter().enumerate() {
            if i > 0 {
                s.push('\n');
            }
            s.push_str(&l.text);
        }
        s
    }
}

/// Bounds (row identifiers) currently available on the primary grid.
pub fn available_rows<T>(term: &Term<T>) -> (i64, i64) {
    let g = term.primary_grid();
    let base = g.scrolled_total as i64;
    (base + g.topmost_line().0 as i64, base + g.bottommost_line().0 as i64)
}

/// Cursor position on the primary grid.
pub fn live_point<T>(term: &Term<T>) -> Pt {
    let g = term.primary_grid();
    Pt { row: g.scrolled_total as i64 + g.cursor.point.line.0 as i64, col: g.cursor.point.column.0 }
}

/// Extracts the text from `start` (inclusive) to `end_excl` (exclusive), columns included. Trailing
/// empty rows are removed, and so is trailing whitespace.
pub fn extract<T>(term: &Term<T>, start: Pt, end_excl: Pt) -> Extract {
    let g = term.primary_grid();
    let cols = g.columns();
    let (top, bottom) = available_rows(term);
    let mut out = Extract::default();
    if cols == 0 || end_excl <= start {
        return out;
    }
    // Dernier point inclus.
    let (last_row, last_col) = if end_excl.col == 0 { (end_excl.row - 1, cols - 1) } else { (end_excl.row, end_excl.col - 1) };
    let mut first = start;
    if first.row < top {
        out.truncated = true;
        first = Pt { row: top, col: 0 };
    }
    let last_row = last_row.min(bottom);
    if first.row > last_row {
        return out;
    }
    let base = g.scrolled_total as i64;
    let mut cur: Option<TextLine> = None;
    for row in first.row..=last_row {
        let line = Line((row - base) as i32);
        let from = if row == first.row { first.col.min(cols - 1) } else { 0 };
        let to = if row == last_row { last_col.min(cols - 1) } else { cols - 1 };
        let mut s = String::new();
        for c in from..=to {
            let cell = &g[line][Column(c)];
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            s.push(cell.c);
            for z in cell.zerowidth().into_iter().flatten() {
                s.push(*z);
            }
        }
        let wrapped = g[line][Column(cols - 1)].flags.contains(Flags::WRAPLINE) && row != last_row;
        let entry = cur.get_or_insert(TextLine { row, text: String::new() });
        if wrapped {
            entry.text.push_str(&s);
        } else {
            entry.text.push_str(s.trim_end());
            out.lines.push(cur.take().unwrap());
        }
    }
    if let Some(mut l) = cur.take() {
        l.text = l.text.trim_end().to_string();
        out.lines.push(l);
    }
    while out.lines.last().is_some_and(|l| l.text.is_empty()) {
        out.lines.pop();
    }
    out
}
