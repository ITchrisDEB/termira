//! Left and right margins (DECLRMM, mode 69, and DECSLRM `CSI Pl ; Pr s`): writing, line wrap, carriage return,
//! character insertion and deletion, scrolling, and line insertion and deletion are limited to the margin columns.
//! Code written for termira (MIT license) from the xterm description (ctlseqs); the vertical margins are those of DECSTBM.

use std::cmp;

use crate::term::cell::Cell;
use crate::grid::Dimensions;
use crate::index::{Column, Line};
use crate::term::{Term, TermMode};

impl<T> Term<T> {
    /// The left and right margins are active and narrower than the screen.
    pub(super) fn lr_partial(&self) -> bool {
        self.mode.contains(TermMode::LR_MARGINS) && (self.margins.0 > 0 || self.margins.1 + 1 < self.columns())
    }

    pub(super) fn margin_left(&self) -> usize {
        if self.mode.contains(TermMode::LR_MARGINS) { self.margins.0 } else { 0 }
    }

    /// Last column (inclusive) the cursor may write: the right margin when it is between the margins, otherwise the screen edge.
    pub(super) fn write_limit(&self) -> usize {
        let mut last = self.columns() - 1;
        // Double-width or double-height line: only half the columns.
        if self.grid[self.grid.cursor.point.line].line_size != 0 {
            last = (self.columns() / 2).max(1) - 1;
        }
        if self.mode.contains(TermMode::LR_MARGINS) {
            let c = self.grid.cursor.point.column.0;
            if c >= self.margins.0 && c <= self.margins.1 {
                return self.margins.1.min(last);
            }
        }
        last
    }

    /// Column the cursor returns to on carriage return or line wrap: the left margin when the cursor is to its right, otherwise 0.
    pub(super) fn home_column(&self) -> usize {
        if self.mode.contains(TermMode::LR_MARGINS) && self.grid.cursor.point.column.0 >= self.margins.0 {
            self.margins.0
        } else {
            0
        }
    }

    /// The cursor is between the left and right margins (always true without DECLRMM).
    pub(super) fn cursor_inside_margins(&self) -> bool {
        !self.mode.contains(TermMode::LR_MARGINS) || (self.grid.cursor.point.column.0 >= self.margins.0 && self.grid.cursor.point.column.0 <= self.margins.1)
    }

    pub(super) fn reset_margins(&mut self) {
        self.margins = (0, self.columns().saturating_sub(1));
    }

    /// Scrolls the margin columns of lines `origin..region end`: upward (`up`) or downward, by `lines` lines.
    pub(super) fn scroll_columns(&mut self, origin: Line, lines: usize, up: bool) {
        let (left, right) = (self.margins.0, self.margins.1.min(self.columns() - 1));
        let end = self.scroll_region.end.0;
        let first = origin.0;
        let span = (end - first).max(0) as usize;
        let lines = cmp::min(lines, span);
        if lines == 0 {
            return;
        }
        let bg = self.grid.cursor.template.bg;
        let rows: Vec<i32> = (first..end).collect();
        let copy = |term: &mut Self, from: i32, to: i32| {
            for c in left..=right {
                let cell: Cell = term.grid[Line(from)][Column(c)].clone();
                term.grid[Line(to)][Column(c)] = cell;
            }
        };
        let blank = |term: &mut Self, row: i32| {
            for c in left..=right {
                term.grid[Line(row)][Column(c)] = bg.into();
            }
        };
        if up {
            for (i, &row) in rows.iter().enumerate() {
                if i + lines < rows.len() {
                    copy(self, rows[i + lines], row);
                } else {
                    blank(self, row);
                }
            }
        } else {
            for (i, &row) in rows.iter().enumerate().rev() {
                if i >= lines {
                    copy(self, rows[i - lines], row);
                } else {
                    blank(self, row);
                }
            }
        }
        self.selection = None;
        self.mark_fully_damaged();
    }

    /// DECSLRM: `Some((left, right))` in 1-based coordinates with mode 69; with no parameter: reset to full width (mode 69) or
    /// save the cursor (SCOSC, mode 69 inactive). The cursor returns to the top left, as with DECSTBM.
    pub(super) fn apply_decslrm(&mut self, params: Option<(usize, usize)>) -> bool {
        if !self.mode.contains(TermMode::LR_MARGINS) {
            // Outside DECLRMM: `CSI s` with no parameter is SCOSC (the caller handles it); with parameters it is ignored.
            return false;
        }
        let cols = self.columns();
        match params {
            None => self.reset_margins(),
            Some((l, r)) => {
                let left = l.max(1) - 1;
                let right = if r == 0 { cols - 1 } else { cmp::min(r, cols) - 1 };
                if left >= right {
                    return true; // invalid margins: ignored
                }
                self.margins = (left, right);
            }
        }
        self.grid.cursor.point.column = Column(self.margins.0);
        self.grid.cursor.point.line = if self.mode.contains(TermMode::ORIGIN) { self.scroll_region.start } else { Line(0) };
        self.grid.cursor.input_needs_wrap = false;
        true
    }
}
