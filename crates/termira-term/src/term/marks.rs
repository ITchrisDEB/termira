// Code written for termira (MIT license): tracking of OSC 133 marks across reflow.
//
// A mark is anchored at `scrolled_total + Line`. A resize with reflow (or a change in the number
// of lines) moves the content without updating `scrolled_total` consistently: each mark is therefore
// anchored to a logical position (the n-th logical line from the top of the history, cell offset
// within that line) before the resize, then `row` and `col` are recomputed afterwards. Limit: if
// the history is truncated during reflow, the logical indices shift; marks that fall out of the
// buffer are removed.

use super::{Term, TermMode};
use crate::grid::Dimensions;
use crate::index::{Column, Line};
use crate::term::cell::Flags;

/// Logical position of a mark: (logical line, cell offset).
pub(super) type Anchor = Option<(usize, usize)>;

impl<T> Term<T> {
    /// Line where the prompt being edited starts (mark `A`), when the shell is waiting for a command: the last mark is `A` or `B`.
    /// `None` when a command is running (last mark `C`), or without shell integration, or on the alternate screen.
    fn prompt_start_line(&self) -> Option<Line> {
        if self.mode.contains(TermMode::ALT_SCREEN) {
            return None;
        }
        let last = self.marks.last()?;
        if !matches!(last.kind, b'A' | b'B') {
            return None;
        }
        let a = self.marks.iter().rev().find(|m| m.kind == b'A')?;
        let line = a.row - self.grid.scrolled_total as i64;
        // Only when the prompt is entirely on screen: the cursor cannot move back into the history.
        let cursor = self.grid.cursor.point.line.0 as i64;
        (line >= 0 && line <= cursor).then(|| Line(line as i32))
    }

    /// Before a width change: clears the prompt being edited (from its first line through the end of the screen). The shell redraws it
    /// at the new width on SIGWINCH; otherwise reflow keeps the old prompt lines, split, and leaves copies on screen (kitty and Ghostty
    /// behavior). The cursor stays on its line: zsh goes back to the prompt start by moving up as many lines as it had printed, from
    /// where the cursor is. Moving the cursor to the prompt start first made a two-line prompt go one line too high and overwrite the
    /// previous command's output, one more line at every resize, until the whole command block was gone.
    pub(super) fn clear_prompt_before_reflow(&mut self) {
        let Some(start) = self.prompt_start_line() else { return };
        let template = self.grid.cursor.template.clone();
        // Through the end of the screen (ED 0): zsh redraws from the prompt start and clears below.
        let end = Line(self.grid.screen_lines() as i32 - 1);
        let mut l = start;
        while l <= end {
            self.grid[l].reset(&template);
            l += 1;
        }
        self.grid.cursor.point.column = Column(0);
        self.grid.cursor.input_needs_wrap = false;
        self.lf_since_prompt_mark = false;
        // Mark `B` (start of input) pointed into the cleared text: the shell emits it again when redrawing its prompt. The `A` mark stays:
        // it sits on the start line where the prompt is redrawn (a redrawn `A` on that row replaces it, see `shell_mark`).
        while self.marks.last().is_some_and(|m| m.kind == b'B') {
            self.marks.pop();
        }
    }

    /// Erases from absolute row `old_a` through the end of the screen and puts the cursor at its first column (see `shell_mark`).
    pub(super) fn recover_misplaced_redraw(&mut self, old_a: i64) {
        let start = Line((old_a - self.grid.scrolled_total as i64) as i32);
        let template = self.grid.cursor.template.clone();
        let end = Line(self.grid.screen_lines() as i32 - 1);
        let mut l = start;
        while l <= end {
            self.grid[l].reset(&template);
            l += 1;
        }
        self.grid.cursor.point.line = start;
        self.grid.cursor.point.column = Column(0);
        self.grid.cursor.input_needs_wrap = false;
    }

    /// Primary grid (the one that holds the marks), even when the alternate screen is active.
    pub fn primary_grid(&self) -> &crate::grid::Grid<crate::term::cell::Cell> {
        if self.mode.contains(TermMode::ALT_SCREEN) { &self.inactive_grid } else { &self.grid }
    }

    /// Computes the logical anchor of each mark, before a resize.
    pub(super) fn marks_anchor(&self) -> Vec<Anchor> {
        if self.marks.is_empty() {
            return Vec::new();
        }
        let g = self.primary_grid();
        let cols = g.columns();
        let top = g.topmost_line().0;
        let bottom = g.bottommost_line().0;
        let base = g.scrolled_total as i64;
        let mut out = vec![None; self.marks.len()];
        let mut by_row: std::collections::HashMap<i64, Vec<usize>> = std::collections::HashMap::new();
        for (i, m) in self.marks.iter().enumerate() {
            by_row.entry(m.row).or_default().push(i);
        }
        // Physical line -> (logical line, offset at the start of the line).
        let mut logical = 0usize;
        let mut offset = 0usize;
        for l in top..=bottom {
            let id = base + l as i64;
            if let Some(ix) = by_row.get(&id) {
                for &i in ix {
                    out[i] = Some((logical, offset + self.marks[i].col));
                }
            }
            let wrapped = cols > 0 && g[Line(l)][Column(cols - 1)].flags.contains(Flags::WRAPLINE);
            if wrapped {
                offset += cols;
            } else {
                logical += 1;
                offset = 0;
            }
        }
        out
    }

    /// Reapplies the anchors after a resize; drops marks that were lost.
    pub(super) fn marks_restore(&mut self, anchors: Vec<Anchor>) {
        if anchors.is_empty() {
            return;
        }
        let rows = {
            let g = self.primary_grid();
            let cols = g.columns().max(1);
            let top = g.topmost_line().0;
            let bottom = g.bottommost_line().0;
            let base = g.scrolled_total as i64;
            // Start (physical line) of each logical line.
            let mut starts: Vec<i32> = Vec::new();
            let mut new_logical = true;
            for l in top..=bottom {
                if new_logical {
                    starts.push(l);
                }
                new_logical = !g[Line(l)][Column(cols - 1)].flags.contains(Flags::WRAPLINE);
            }
            let rows: Vec<Option<(i64, usize)>> = anchors
                .iter()
                .map(|a| {
                    let (lg, off) = (*a)?;
                    let s = *starts.get(lg)?;
                    let line = s + (off / cols) as i32;
                    if line > bottom {
                        return None;
                    }
                    Some((base + line as i64, off % cols))
                })
                .collect();
            rows
        };
        let old = std::mem::take(&mut self.marks);
        self.marks = old
            .into_iter()
            .zip(rows)
            .filter_map(|(mut m, r)| {
                let (row, col) = r?;
                m.row = row;
                m.col = col;
                Some(m)
            })
            .collect();
    }
}
