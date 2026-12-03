//! Grapheme clusters in the grid (code written for termira, MIT license).
//!
//! A cluster (ZWJ emoji, flag, Hangul syllable, Indic conjunct, base + combining marks)
//! occupies a single "base" cell (width 1 or 2; the next cell is a spacer when the width is 2). The first
//! code point is in `Cell::c`, the rest in the cell's rare storage
//! (`Cell::zerowidth`), available as a whole through `Cell::text` / `Cell::push_text`.
//!
//! Join decision: a non-zero-width character joins the cluster of the last
//! printed cell if and only if `termira_unicode` sees no break (UAX #29, GB9 through GB13)
//! between the text already stored and that character. The cell width follows
//! `termira_unicode::cluster_width` of the complete cluster: VS16 widens a narrow base, VS15 narrows
//! a wide emoji.
//!
//! Limits: a cluster that would become wide on the last column stays width 1 (no
//! wrap to the next line); insert mode (IRM) does not shift cells when a cluster
//! widens; joining happens only if the cursor has not moved since the base was printed.

use crate::event::EventListener;
use crate::grid::{Dimensions, GridCell};
use crate::index::{Column, Line, Point};
use crate::term::cell::{Cell, Flags};
use crate::term::Term;

/// Record of the last printed cell, the base of a cluster that may still be extended.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ClusterAnchor {
    valid: bool,
    line: Line,
    /// Column of the base cell.
    col: Column,
    /// Cursor column immediately after printing.
    cur_col: Column,
    wrap: bool,
    /// Character stored in the base cell (a guard if the cell was overwritten).
    base: char,
    /// Current cluster width in cells (1 or 2).
    width: u8,
}

impl Cell {
    /// Appends the cell's full text to `out`: the base character, then the cluster's
    /// extra code points. A wide-character spacer adds nothing.
    pub fn push_text(&self, out: &mut String) {
        if self.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            return;
        }
        out.push(self.c);
        out.extend(self.zerowidth().into_iter().flatten());
    }

    /// Full text of the cell (the whole cluster); see [`Cell::push_text`].
    pub fn text(&self) -> String {
        let mut s = String::new();
        self.push_text(&mut s);
        s
    }

    /// True when the cell holds more than one code point (combining marks, ZWJ, flag, Hangul...).
    pub fn is_cluster(&self) -> bool {
        self.zerowidth().is_some_and(|z| !z.is_empty())
    }
}

impl<T: EventListener> Term<T> {
    /// Records the cell that was just printed (called by `input`).
    pub(super) fn cluster_note(&mut self, line: Line, col: Column, width: u8) {
        let base = self.grid[line][col].c;
        self.cluster = ClusterAnchor {
            valid: true,
            line,
            col,
            cur_col: self.grid.cursor.point.column,
            wrap: self.grid.cursor.input_needs_wrap,
            base,
            width,
        };
    }

    /// Anchor still valid: the cursor has not moved since printing and the base cell is intact.
    pub(super) fn cluster_anchor(&self) -> Option<ClusterAnchor> {
        let a = self.cluster;
        let cur = self.grid.cursor.point;
        if !a.valid
            || cur.line != a.line
            || cur.column != a.cur_col
            || self.grid.cursor.input_needs_wrap != a.wrap
        {
            return None;
        }
        let cell = &self.grid[a.line][a.col];
        (cell.c == a.base && !cell.flags.contains(Flags::WIDE_CHAR_SPACER)).then_some(a)
    }

    /// Tries to join `c` (non-zero width) to the cluster of the last cell.
    pub(super) fn cluster_join(&mut self, c: char) -> bool {
        // Halfwidth katakana marks: they keep their own cell (wcwidth width).
        if matches!(c, '\u{FF9E}' | '\u{FF9F}') {
            return false;
        }
        let Some(a) = self.cluster_anchor() else { return false };
        let cell = &self.grid[a.line][a.col];
        // Skin-tone modifier after a space: nothing to tint, so it displays on its own (2 cells, as ucs-detect measures).
        // After a letter it stays in the cluster, as UAX #29 requires (official GraphemeBreakTest cases).
        if ('\u{1F3FB}'..='\u{1F3FF}').contains(&c) && cell.c == ' ' && !cell.is_cluster() {
            return false;
        }
        // Fast path: two characters below U+0300 with no extension never join
        // (no Extend, ZWJ, SpacingMark, Prepend, RI, or Hangul lives there; CR and LF are controls).
        if (c as u32) < 0x300 && (cell.c as u32) < 0x300 && !cell.is_cluster() {
            return false;
        }
        let mut text = cell.text();
        text.push(c);
        if termira_unicode::grapheme::next_grapheme_len(&text) != text.len() {
            return false;
        }
        self.grid[a.line][a.col].push_zerowidth(c);
        self.damage.damage_point(Point::new(a.line.0 as usize, a.col));
        self.cluster_retarget(a, &text);
        true
    }

    /// Appends a zero-width character to the previous cell; returns true when the anchor
    /// was valid (the cluster width is then reevaluated for VS15/VS16).
    pub(super) fn cluster_push_zero(&mut self, c: char) -> bool {
        let Some(a) = self.cluster_anchor() else { return false };
        self.grid[a.line][a.col].push_zerowidth(c);
        self.damage.damage_point(Point::new(a.line.0 as usize, a.col));
        if c == '\u{FE0E}' || c == '\u{FE0F}' {
            let text = self.grid[a.line][a.col].text();
            self.cluster_retarget(a, &text);
        }
        true
    }

    /// Adjusts the base cell width to that of the cluster `text`.
    fn cluster_retarget(&mut self, a: ClusterAnchor, text: &str) {
        let want = termira_unicode::cluster_width(text).clamp(1, 2);
        let mut width = a.width;
        let columns = self.columns();
        if want == 2 && a.width == 1 && !a.wrap && a.col.0 + 1 < columns {
            // Widening: the cursor is at a.col + 1, and the spacer is written there.
            self.grid[a.line][a.col].flags.insert(Flags::WIDE_CHAR);
            self.grid.cursor.template.flags.insert(Flags::WIDE_CHAR_SPACER);
            self.write_at_cursor(' ');
            self.grid.cursor.template.flags.remove(Flags::WIDE_CHAR_SPACER);
            if self.grid.cursor.point.column + 1 < columns {
                self.grid.cursor.point.column += 1;
            } else {
                self.grid.cursor.input_needs_wrap = true;
            }
            width = 2;
        } else if want == 1 && a.width == 2 {
            // Narrowing: the spacer becomes an empty cell again and the cursor moves back.
            let template = self.grid.cursor.template.clone();
            self.grid[a.line][a.col].flags.remove(Flags::WIDE_CHAR);
            self.grid[a.line][a.col + 1].reset(&template);
            self.grid.cursor.point.column = a.col + 1;
            self.grid.cursor.input_needs_wrap = false;
            width = 1;
        }
        self.cluster = ClusterAnchor {
            width,
            cur_col: self.grid.cursor.point.column,
            wrap: self.grid.cursor.input_needs_wrap,
            ..a
        };
        self.damage_cursor();
    }
}
