//! Text size (OSC 66, protocol described in the kitty documentation, "The text sizing protocol").
//! Code written for termira (MIT) from the protocol description; no kitty code (GPLv3) is copied.
//!
//! Model: a block of `s·w` columns by `s` lines is a list entry, anchored on an **absolute** line (like OSC 133
//! marks: scrolling therefore does not move it). Under the block the grid holds only spaces, except the top-left cell,
//! which carries the text (for copy and search). The renderer draws the enlarged text on top.
//!
//! Supported: `s`, `w`, `n`, `d`, `v`, `h`, line wrap, overwrite rules (top-left and the top row: the block is
//! erased; following rows: the cursor skips the block), erasures (ECH, EL, ED, ICH, DCH), IL/DL, and region scrolling.
//! **Unsupported**: drawing part of a character (`x`, `y`, `c`, `r`): the sequence is then ignored entirely;
//! grapheme segmentation for `w=0` (splitting character by character); bidirectional text around a block.

use std::ops::Range;

use crate::event::EventListener;
use crate::grid::Dimensions;
use crate::index::{Column, Line};
use crate::term::cell::Cell;
use crate::term::{Term, TermMode};
use crate::vte::ansi::Handler;

/// Maximum text size of a sequence, in bytes (the specification).
pub const MAX_TEXT: usize = 4096;

/// A block of enlarged text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SizedBlock {
    /// Absolute line (`scrolled_total` + grid line) of the top row.
    pub row: i64,
    pub col: usize,
    /// Width and height in cells (`s·w` and `s`).
    pub cols: usize,
    pub rows: usize,
    pub scale: u8,
    /// Fractional scale `n/d` (`d = 0`: none), vertical alignment (0 top, 1 bottom, 2 center) and horizontal alignment (0 left, 1 right, 2 center).
    pub n: u8,
    pub d: u8,
    pub v: u8,
    pub h: u8,
    pub text: String,
}

/// A block as seen from the display window: `line` is relative to the top of the view (it may be negative or past the bottom).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleSized {
    pub line: i32,
    pub block: SizedBlock,
}

#[derive(Debug, Default, Clone, Copy)]
struct Meta {
    s: u8,
    w: u8,
    n: u8,
    d: u8,
    v: u8,
    h: u8,
}

/// Parses `key=value:key=value`. `None`: sequence to ignore (invalid value or unsupported feature).
fn parse_meta(meta: &str) -> Option<Meta> {
    let mut m = Meta { s: 1, ..Default::default() };
    for kv in meta.split(':').filter(|s| !s.is_empty()) {
        let (k, v) = kv.split_once('=')?;
        let n: u32 = v.parse().ok()?;
        match k {
            "s" if (1..=7).contains(&n) => m.s = n as u8,
            "w" if n <= 7 => m.w = n as u8,
            "n" if n <= 15 => m.n = n as u8,
            "d" if n <= 15 => m.d = n as u8,
            "v" if n <= 2 => m.v = n as u8,
            "h" if n <= 2 => m.h = n as u8,
            // Parts of a character: unsupported, the sequence is ignored entirely.
            "x" | "y" | "c" | "r" if n == 0 => {}
            "x" | "y" | "c" | "r" => return None,
            "s" | "w" | "n" | "d" | "v" | "h" => return None,
            _ => {}
        }
    }
    // "d must be > n when it is not zero" (the specification).
    if m.d != 0 && m.d <= m.n {
        return None;
    }
    Some(m)
}

impl<T> Term<T> {
    fn abs_row(&self, line: i32) -> i64 {
        self.grid.scrolled_total as i64 + line as i64
    }

    /// Blocks of the active screen.
    pub fn sized_blocks(&self) -> &[SizedBlock] {
        &self.sized
    }

    /// Blocks that meet the current display window (`display_offset` included).
    pub fn sized_visible(&self) -> Vec<VisibleSized> {
        if self.sized.is_empty() {
            return Vec::new();
        }
        let base = self.grid.scrolled_total as i64;
        let off = self.grid.display_offset() as i64;
        let lines = self.screen_lines() as i64;
        self.sized
            .iter()
            .filter_map(|b| {
                let line = b.row - base + off;
                (line < lines && line + b.rows as i64 > 0).then(|| VisibleSized { line: line as i32, block: b.clone() })
            })
            .collect()
    }

    pub(super) fn sized_clear(&mut self) {
        self.sized.clear();
    }

    /// Drops blocks that have left the history.
    fn sized_prune(&mut self) {
        let oldest = self.grid.scrolled_total as i64 - self.history_size() as i64;
        self.sized.retain(|b| b.row + b.rows as i64 > oldest);
    }

    /// Replaces the visible cells of a block with spaces (current background), except when `keep` is true for the top cell.
    fn sized_blank(&mut self, b: &SizedBlock) {
        let bg = self.grid.cursor.template.bg;
        let base = self.grid.scrolled_total as i64;
        let cols = self.columns();
        let lines = self.screen_lines() as i64;
        for r in 0..b.rows as i64 {
            let line = b.row - base + r;
            if !(0..lines).contains(&line) {
                continue;
            }
            for c in b.col..(b.col + b.cols).min(cols) {
                self.grid[Line(line as i32)][Column(c)] = bg.into();
            }
        }
        self.mark_fully_damaged();
    }

    /// Erases blocks that meet the rectangle `lines` (grid lines) × `cols` (columns).
    pub(super) fn sized_erase_rect(&mut self, lines: Range<i32>, cols: Range<usize>) {
        if self.sized.is_empty() {
            return;
        }
        let base = self.grid.scrolled_total as i64;
        let hit = |b: &SizedBlock| {
            let (top, bottom) = (b.row - base, b.row - base + b.rows as i64);
            top < lines.end as i64 && bottom > lines.start as i64 && b.col < cols.end && b.col + b.cols > cols.start
        };
        let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.sized).into_iter().partition(hit);
        self.sized = kept;
        for b in gone {
            self.sized_blank(&b);
        }
    }

    /// A scrolling region moves by `delta` lines (`> 0`: downward). Blocks entirely inside the region follow it;
    /// those that overlap it or leave it are erased (IL/DL: "cut characters must be erased").
    pub(super) fn sized_shift(&mut self, region: Range<Line>, delta: i32) {
        if self.sized.is_empty() || delta == 0 {
            return;
        }
        let base = self.grid.scrolled_total as i64;
        let (start, end) = (region.start.0 as i64, region.end.0 as i64);
        let mut gone = Vec::new();
        let mut kept = Vec::new();
        for mut b in std::mem::take(&mut self.sized) {
            let (top, bottom) = (b.row - base, b.row - base + b.rows as i64);
            if bottom <= start || top >= end {
                kept.push(b); // outside the region: unchanged
                continue;
            }
            let new_top = top + delta as i64;
            if top >= start && bottom <= end && new_top >= start && new_top + b.rows as i64 <= end {
                b.row += delta as i64;
                kept.push(b);
            } else if top >= start && bottom <= end && delta > 0 && end >= self.screen_lines() as i64 && new_top < end {
                // Moves partly off the screen: kept, displayed in part (like a character that scrolls).
                b.row += delta as i64;
                kept.push(b);
            } else {
                gone.push(b);
            }
        }
        self.sized = kept;
        // The cells have already moved with the content: only destroyed blocks leave their text at the top left, to be removed.
        for b in gone {
            let _ = b; // the top cell followed the content and will be cleared or overwritten by the scroll operation itself
        }
    }

    /// Swaps the block lists with those of the other screen.
    pub(super) fn sized_swap_screens(&mut self) {
        std::mem::swap(&mut self.sized, &mut self.sized_inactive);
    }

    /// Drops blocks that no longer fit after a resize.
    pub(super) fn sized_resize(&mut self, lines: usize, cols: usize) {
        self.sized.retain(|b| b.rows <= lines && b.col + b.cols <= cols);
        self.sized_inactive.retain(|b| b.rows <= lines && b.col + b.cols <= cols);
    }

    /// Block that contains the cell (grid line, column), if there is one.
    fn sized_at(&self, line: i32, col: usize) -> Option<usize> {
        let row = self.abs_row(line);
        self.sized.iter().position(|b| row >= b.row && row < b.row + b.rows as i64 && col >= b.col && col < b.col + b.cols)
    }
}

impl<T: EventListener> Term<T> {
    /// Overwrite rules before writing a character of `width` cells at the cursor (specification, "Wrapping and overwriting").
    pub(super) fn sized_prepare_write(&mut self, width: usize) {
        for _ in 0..64 {
            let p = self.grid.cursor.point;
            let Some(i) = self.sized_at(p.line.0, p.column.0) else { break };
            let b = self.sized[i].clone();
            if self.abs_row(p.line.0) == b.row {
                // Top-left cell (the whole block is erased) or elsewhere on the top row (replaced by spaces).
                self.sized.remove(i);
                self.sized_blank(&b);
            } else {
                // A following row: the cursor skips the block's cells on this row, regardless of DECAWM.
                let target = b.col + b.cols;
                if target >= self.columns() {
                    if self.mode.contains(TermMode::LINE_WRAP) {
                        self.wrapline();
                    } else {
                        break;
                    }
                } else {
                    self.grid.cursor.point.column = Column(target);
                }
            }
        }
        // A wide character that spills onto the next cell: the same rule for the top row.
        if width == 2 {
            let p = self.grid.cursor.point;
            if let Some(i) = self.sized_at(p.line.0, p.column.0 + 1) {
                let b = self.sized[i].clone();
                if self.abs_row(p.line.0) == b.row {
                    self.sized.remove(i);
                    self.sized_blank(&b);
                }
            }
        }
    }

    /// `OSC 66 ; meta ; text`: displays enlarged `text`.
    pub(crate) fn apply_sized_text(&mut self, meta: &str, text: &str) {
        if text.len() > MAX_TEXT {
            return;
        }
        let Some(m) = parse_meta(meta) else { return };
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        if text.is_empty() {
            return;
        }
        // Ordinary text (no scale, no imposed width): the normal path, as without the protocol.
        if m.s == 1 && m.w == 0 && m.d == 0 {
            for c in text.chars() {
                self.input(c);
            }
            return;
        }
        // Split into blocks: a single block when `w` is given, otherwise one per ordinary text cell.
        let mut pieces: Vec<(String, usize)> = Vec::new();
        if m.w > 0 {
            pieces.push((text, m.w as usize));
        } else {
            for c in text.chars() {
                match crate::width::width_opt(c) {
                    Some(0) => {
                        if let Some((t, _)) = pieces.last_mut() {
                            t.push(c);
                        }
                    }
                    Some(w) => pieces.push((c.to_string(), w)),
                    None => {}
                }
            }
        }
        for (t, w) in pieces {
            self.place_sized(m, t, w);
        }
    }

    fn place_sized(&mut self, m: Meta, text: String, w: usize) {
        let (cols, rows) = (m.s as usize * w, m.s as usize);
        // Too large for the screen: the character is ignored.
        if cols > self.columns() || rows > self.screen_lines() {
            return;
        }
        // Line wrap if needed, then skip existing blocks under the cursor (following rows), until stable.
        for _ in 0..16 {
            if self.grid.cursor.input_needs_wrap {
                self.wrapline();
            }
            if self.grid.cursor.point.column.0 + cols > self.columns() {
                if self.mode.contains(TermMode::LINE_WRAP) {
                    self.wrapline();
                } else {
                    self.grid.cursor.point.column = Column(self.columns() - cols);
                }
            }
            let before = self.grid.cursor.point;
            self.sized_prepare_write(1);
            if self.grid.cursor.point == before && !self.grid.cursor.input_needs_wrap {
                break;
            }
        }
        // Whatever happens in the loop (block skips, repeated wraps), the block must fit in the width.
        let max_col = self.columns() - cols;
        if self.grid.cursor.point.column.0 > max_col {
            self.grid.cursor.point.column = Column(max_col);
        }
        // Height: if the block extends past the bottom of the screen, the screen scrolls by the shortfall.
        let lines = self.screen_lines() as i32;
        let short = self.grid.cursor.point.line.0 + rows as i32 - lines;
        if short > 0 {
            self.scroll_up_relative(Line(0), short as usize);
            self.grid.cursor.point.line -= short;
        }
        let (line, col) = (self.grid.cursor.point.line.0, self.grid.cursor.point.column.0);
        // Overwrites whatever is underneath.
        self.sized_erase_rect(line..line + rows as i32, col..col + cols);
        let mut b = SizedBlock { row: self.abs_row(line), col, cols, rows, scale: m.s, n: m.n, d: m.d, v: m.v, h: m.h, text };
        let bg = self.grid.cursor.template.bg;
        for r in 0..rows {
            for c in col..col + cols {
                self.grid[Line(line + r as i32)][Column(c)] = bg.into();
            }
        }
        // The text lives in the top-left cell (copy, search); the renderer redraws it at the requested size.
        let mut chars = b.text.chars();
        if let Some(first) = chars.next() {
            let mut cell: Cell = self.grid.cursor.template.clone();
            cell.c = first;
            cell.flags.remove(crate::term::cell::Flags::WIDE_CHAR | crate::term::cell::Flags::WIDE_CHAR_SPACER);
            for ch in chars {
                cell.push_zerowidth(ch);
            }
            self.grid[Line(line)][Column(col)] = cell;
        }
        b.row = self.abs_row(line);
        self.sized.push(b);
        self.sized_prune();
        // The cursor advances by `s·w` cells on its row.
        let next = col + cols;
        if next < self.columns() {
            self.grid.cursor.point.column = Column(next);
        } else {
            self.grid.cursor.point.column = Column(self.columns() - 1);
            self.grid.cursor.input_needs_wrap = true;
        }
        self.mark_fully_damaged();
    }
}
