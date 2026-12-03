//! Multiple cursors (protocol described in the kitty documentation, "The multiple cursors protocol"):
//! `CSI > SHAPE ; TYPE:COORD… SP q`, queries `CSI > SP q`, `CSI > 100 SP q`, and `CSI > 101 SP q`, colors `30`/`40`.
//! Code written for termira (MIT) from the protocol description; no kitty code (GPLv3) is copied.
//! Extra cursors are cells of the screen (not of the history): they do not move with scrolling,
//! and they disappear on a screen erase (ED 2 and 3), on reset, and on a screen change.

use std::collections::BTreeMap;

use crate::event::{Event, EventListener};
use crate::grid::Dimensions;
use crate::term::Term;

/// Color of an extra cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExtraColor {
    /// Same as the primary cursor.
    #[default]
    Unset,
    /// Reverse video (reserved by the protocol).
    Special,
    Rgb(u8, u8, u8),
    Indexed(u8),
}

/// Shapes: 1 block, 2 bar, 3 underline, 29 same as the primary cursor.
pub const SHAPE_FOLLOW: u8 = 29;

/// Set of extra cursors (0-based screen cells, line then column).
#[derive(Debug, Clone, Default)]
pub struct ExtraCursors {
    cells: BTreeMap<(usize, usize), u8>,
    /// Color of the text under the cursors (`30`) and of the cursors (`40`).
    pub text: ExtraColor,
    pub cursor: ExtraColor,
}

impl ExtraCursors {
    pub fn clear(&mut self) {
        self.cells.clear();
        self.text = ExtraColor::Unset;
        self.cursor = ExtraColor::Unset;
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn shape_at(&self, row: usize, col: usize) -> Option<u8> {
        self.cells.get(&(row, col)).copied()
    }

    /// Drops cursors outside a screen of `rows` × `cols`.
    pub fn retain_within(&mut self, rows: usize, cols: usize) {
        self.cells.retain(|&(r, c), _| r < rows && c < cols);
    }
}

fn color_params(c: ExtraColor) -> String {
    match c {
        ExtraColor::Unset => "0".into(),
        ExtraColor::Special => "1".into(),
        ExtraColor::Rgb(r, g, b) => format!("2:{r}:{g}:{b}"),
        ExtraColor::Indexed(i) => format!("5:{i}"),
    }
}

fn parse_color(g: &[u16]) -> Option<ExtraColor> {
    match g.first().copied().unwrap_or(0) {
        0 => Some(ExtraColor::Unset),
        1 => Some(ExtraColor::Special),
        2 if g.len() >= 4 && g[1..4].iter().all(|&v| v <= 255) => Some(ExtraColor::Rgb(g[1] as u8, g[2] as u8, g[3] as u8)),
        5 if g.len() >= 2 && g[1] <= 255 => Some(ExtraColor::Indexed(g[1] as u8)),
        _ => None,
    }
}

impl<T: EventListener> Term<T> {
    /// Handles `CSI > … SP q`. `params`: one element per `;` parameter, each with its `:` subparameters.
    pub(crate) fn apply_multi_cursor(&mut self, params: &[Vec<u16>]) {
        let rows = self.screen_lines();
        let cols = self.columns();
        let reply = |s: &mut Self, text: String| s.event_proxy.send_event(Event::PtyWrite(text));
        // With no explicit parameter: support query.
        let bare = params.len() <= 1 && params.first().is_none_or(|p| p.first().copied().unwrap_or(0) == 0);
        if bare {
            return reply(self, "\x1b[>1;2;3;29;30;40;100;101 q".into());
        }
        let shape = params[0].first().copied().unwrap_or(0);
        let groups = &params[1..];
        match shape {
            100 => {
                let mut by_shape: BTreeMap<u8, Vec<(usize, usize)>> = BTreeMap::new();
                for (&(r, c), &s) in &self.extra.cells {
                    by_shape.entry(s).or_default().push((r, c));
                }
                let mut text = String::from("\x1b[>100");
                for (s, cells) in by_shape {
                    text.push_str(&format!(";{s}:2"));
                    for (r, c) in cells {
                        text.push_str(&format!(":{}:{}", r + 1, c + 1));
                    }
                }
                text.push_str(" q");
                reply(self, text);
            }
            101 => {
                let text = format!("\x1b[>101;30:{};40:{} q", color_params(self.extra.text), color_params(self.extra.cursor));
                reply(self, text);
            }
            30 | 40 => {
                if let Some(c) = groups.first().and_then(|g| parse_color(g)) {
                    if shape == 30 {
                        self.extra.text = c;
                    } else {
                        self.extra.cursor = c;
                    }
                    self.mark_fully_damaged();
                }
            }
            0 | 1 | 2 | 3 | 29 => {
                let shape = shape as u8;
                let mut touched = false;
                let mut set = |cells: &mut BTreeMap<(usize, usize), u8>, r: usize, c: usize| {
                    if r < rows && c < cols {
                        if shape == 0 {
                            cells.remove(&(r, c));
                        } else {
                            cells.insert((r, c), shape);
                        }
                        touched = true;
                    }
                };
                for g in groups {
                    let ty = g.first().copied().unwrap_or(0);
                    let co = g.get(1..).unwrap_or(&[]);
                    match ty {
                        0 => {
                            let p = self.grid.cursor.point;
                            set(&mut self.extra.cells, p.line.0.max(0) as usize, p.column.0);
                        }
                        2 => {
                            for pair in co.chunks_exact(2) {
                                // Origin at 1,1; 0 is not a cell.
                                if pair[0] >= 1 && pair[1] >= 1 {
                                    set(&mut self.extra.cells, pair[0] as usize - 1, pair[1] as usize - 1);
                                }
                            }
                        }
                        4 => {
                            let rects: Vec<[u16; 4]> = if co.is_empty() { vec![[1, 1, rows as u16, cols as u16]] } else { co.chunks_exact(4).map(|q| [q[0], q[1], q[2], q[3]]).collect() };
                            for [top, left, bottom, right] in rects {
                                let (top, left) = (top.max(1) as usize, left.max(1) as usize);
                                let (bottom, right) = ((bottom as usize).min(rows), (right as usize).min(cols));
                                for r in top..=bottom {
                                    for c in left..=right {
                                        set(&mut self.extra.cells, r - 1, c - 1);
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if touched {
                    self.mark_fully_damaged();
                }
            }
            _ => {}
        }
    }
}

impl<T> Term<T> {
    /// Shape of the extra cursor in the cell (screen line, column), if there is one.
    pub fn extra_cursor(&self, row: usize, col: usize) -> Option<u8> {
        self.extra.shape_at(row, col)
    }

    /// (text color, cursor color) shared by the extra cursors.
    pub fn extra_cursor_colors(&self) -> (ExtraColor, ExtraColor) {
        (self.extra.text, self.extra.cursor)
    }

    pub fn extra_cursor_count(&self) -> usize {
        self.extra.len()
    }
}
