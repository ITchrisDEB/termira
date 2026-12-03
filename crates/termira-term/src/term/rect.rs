//! Rectangular area operations of the VT400 family: DECERA, DECSERA, DECFRA, DECCRA, DECCARA, DECRARA and DECSACE.
//! Code written for termira (MIT license) from the xterm description (ctlseqs). Page parameters are accepted and ignored (one page).
//! DECRQCRA (checksum report): the checksum is the 16-bit two's complement of the sum of the character codes of the area
//! (attribute bits are not added; empty cells count as spaces; the reply echoes the request id).

use crate::grid::Dimensions;
use crate::index::{Column, Line};
use crate::term::cell::{Cell, Flags};
use crate::term::{Term, TermMode};
use crate::vte::ansi::RectOp;

/// Inclusive rectangle in screen coordinates, 0-based.
#[derive(Clone, Copy)]
struct Rect {
    top: usize,
    left: usize,
    bottom: usize,
    right: usize,
}

/// The attributes DECCARA and DECRARA can touch.
const CHANGEABLE: Flags = Flags::BOLD.union(Flags::ALL_UNDERLINES).union(Flags::INVERSE);

impl<T> Term<T> {
    /// Area `top;left;bottom;right` starting at `p[at]` (1-based, 0 or missing = default). `None` when it is empty.
    fn rect_from(&self, p: &[u16], at: usize) -> Option<Rect> {
        let get = |i: usize| p.get(at + i).copied().unwrap_or(0) as usize;
        let (rows, cols) = (self.screen_lines(), self.columns());
        // With the origin mode, the coordinates are relative to the margins and the area stays inside them.
        let (rmin, rmax, cmin, cmax) = if self.mode.contains(TermMode::ORIGIN) {
            let (l, r) = if self.mode.contains(TermMode::LR_MARGINS) { (self.margins.0, self.margins.1) } else { (0, cols - 1) };
            (self.scroll_region.start.0.max(0) as usize, (self.scroll_region.end.0.max(1) as usize - 1).min(rows - 1), l, r)
        } else {
            (0, rows - 1, 0, cols - 1)
        };
        let pick = |v: usize, min: usize, max: usize, default: usize| if v == 0 { default } else { (min + v - 1).min(max) };
        let r = Rect {
            top: pick(get(0), rmin, rmax, rmin),
            left: pick(get(1), cmin, cmax, cmin),
            bottom: pick(get(2), rmin, rmax, rmax),
            right: pick(get(3), cmin, cmax, cmax),
        };
        (r.top <= r.bottom && r.left <= r.right).then_some(r)
    }

    /// Columns of `line` that belong to the area `r`, for the extent chosen by DECSACE (stream or rectangle).
    fn extent_cols(&self, r: Rect, line: usize, stream: bool) -> (usize, usize) {
        if !stream || r.top == r.bottom {
            return (r.left, r.right);
        }
        let last = self.columns() - 1;
        let first = if line == r.top { r.left } else { 0 };
        let end = if line == r.bottom { r.right } else { last };
        (first, end)
    }

    pub(super) fn apply_rect_op(&mut self, op: RectOp, p: &[u16]) {
        let bg = self.grid.cursor.template.bg;
        match op {
            RectOp::Erase | RectOp::SelectiveErase => {
                let Some(r) = self.rect_from(p, 0) else { return };
                for line in r.top..=r.bottom {
                    for c in r.left..=r.right {
                        let cell = &mut self.grid[Line(line as i32)][Column(c)];
                        if op == RectOp::SelectiveErase && cell.flags.contains(Flags::PROTECTED) {
                            continue;
                        }
                        *cell = bg.into();
                    }
                    self.heal_wide_row(Line(line as i32));
                }
            },
            RectOp::Fill => {
                let ch = p.first().copied().unwrap_or(0);
                // Printable characters only: 32..=126 and 160..=255.
                let Some(ch) = char::from_u32(ch as u32).filter(|_| (32..=126).contains(&ch) || (160..=255).contains(&ch)) else { return };
                let Some(r) = self.rect_from(p, 1) else { return };
                let mut cell: Cell = self.grid.cursor.template.clone();
                cell.c = ch;
                cell.flags.remove(Flags::WRAPLINE | Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER);
                for line in r.top..=r.bottom {
                    for c in r.left..=r.right {
                        self.grid[Line(line as i32)][Column(c)] = cell.clone();
                    }
                    self.heal_wide_row(Line(line as i32));
                }
            },
            RectOp::Copy => {
                // Pts;Pls;Pbs;Prs;Pps;Ptd;Pld;Ppd
                let Some(src) = self.rect_from(p, 0) else { return };
                let origin = self.mode.contains(TermMode::ORIGIN);
                let (rows, cols) = (self.screen_lines(), self.columns());
                let get = |i: usize| p.get(i).copied().unwrap_or(0) as usize;
                let (dt, dl) = (get(5).max(1) - 1, get(6).max(1) - 1);
                let (dt, dl) = if origin {
                    (self.scroll_region.start.0.max(0) as usize + dt, if self.mode.contains(TermMode::LR_MARGINS) { self.margins.0 } else { 0 } + dl)
                } else {
                    (dt, dl)
                };
                let (h, w) = (src.bottom - src.top + 1, src.right - src.left + 1);
                // Copy through a buffer: the areas may overlap.
                let mut buf: Vec<Cell> = Vec::with_capacity(h * w);
                for line in src.top..=src.bottom {
                    for c in src.left..=src.right {
                        buf.push(self.grid[Line(line as i32)][Column(c)].clone());
                    }
                }
                for i in 0..h {
                    for j in 0..w {
                        let (y, x) = (dt + i, dl + j);
                        if y >= rows || x >= cols {
                            continue;
                        }
                        self.grid[Line(y as i32)][Column(x)] = buf[i * w + j].clone();
                    }
                    if dt + i < rows {
                        self.heal_wide_row(Line((dt + i) as i32));
                    }
                }
            },
            RectOp::ChangeAttrs | RectOp::ReverseAttrs => {
                let Some(r) = self.rect_from(p, 0) else { return };
                let stream = !self.mode.contains(TermMode::RECT_EXTENT);
                let reverse = op == RectOp::ReverseAttrs;
                // The attribute list: SGR codes after the four coordinates (none = all four attributes for DECRARA).
                let codes: Vec<u16> = p.iter().skip(4).copied().collect();
                let (mut set, mut clear) = (Flags::empty(), Flags::empty());
                for code in if codes.is_empty() { vec![0] } else { codes } {
                    let bits = match code {
                        0 => CHANGEABLE,
                        1 | 22 => Flags::BOLD,
                        4 | 24 => Flags::ALL_UNDERLINES,
                        7 | 27 => Flags::INVERSE,
                        _ => continue,
                    };
                    // DECRARA only reverses 0, 1, 4 and 7; DECCARA sets 1, 4, 7 and clears 0, 22, 24, 27.
                    if reverse {
                        if matches!(code, 0 | 1 | 4 | 7) {
                            set |= bits;
                        }
                    } else if matches!(code, 1 | 4 | 7) {
                        let on = if code == 4 { Flags::UNDERLINE } else { bits };
                        set |= on;
                        clear.remove(bits);
                    } else {
                        clear |= if bits.contains(Flags::BOLD) { bits | Flags::DIM } else { bits };
                        set.remove(bits);
                    }
                }
                for line in r.top..=r.bottom {
                    let (from, to) = self.extent_cols(r, line, stream);
                    for c in from..=to {
                        let f = &mut self.grid[Line(line as i32)][Column(c)].flags;
                        if reverse {
                            if set.contains(Flags::BOLD) {
                                f.toggle(Flags::BOLD);
                            }
                            if set.contains(Flags::ALL_UNDERLINES) {
                                if f.intersects(Flags::ALL_UNDERLINES) {
                                    f.remove(Flags::ALL_UNDERLINES);
                                } else {
                                    f.insert(Flags::UNDERLINE);
                                }
                            }
                            if set.contains(Flags::INVERSE) {
                                f.toggle(Flags::INVERSE);
                            }
                        } else {
                            f.remove(clear);
                            f.insert(set);
                        }
                    }
                }
            },
        }
        self.mark_fully_damaged();
    }

    pub(super) fn apply_rect_extent(&mut self, rectangle: bool) {
        self.mode.set(TermMode::RECT_EXTENT, rectangle);
    }
}

impl<T: crate::event::EventListener> Term<T> {
    /// DECRQCRA: `p` = Pid;Pp;Pt;Pl;Pb;Pr. Replies `DCS Pid ! ~ xxxx ST` (0000 for an empty area).
    pub(super) fn report_area_checksum(&mut self, p: &[u16]) {
        let id = p.first().copied().unwrap_or(0);
        let mut sum: u16 = 0;
        if let Some(r) = self.rect_from(p, 2) {
            for line in r.top..=r.bottom {
                for col in r.left..=r.right {
                    let c = self.grid[Line(line as i32)][Column(col)].c;
                    let c = if c == '\0' { ' ' } else { c };
                    sum = sum.wrapping_add(c as u32 as u16);
                }
            }
            sum = sum.wrapping_neg();
        }
        let text = format!("\x1bP{id}!~{sum:04X}\x1b\\");
        self.event_proxy.send_event(crate::event::Event::PtyWrite(text));
    }
}
