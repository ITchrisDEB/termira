// Code written for termira (MIT license): VT320 status line (DECSSDT, DECSASD).
//
// DECSSDT 2 gives the terminal a host-writable status line: one extra row under the screen that the host fills
// while DECSASD 1 directs the output to it. Only printable characters, CR, BS, cursor movement along the row and
// EL/ECH act there; every other control is ignored. The main display (cursor, modes, content) is untouched.
// DECSSDT 0 or 1 hides the line and sends the output back to the main display. Limits: wide characters take one
// cell, attributes and colours are not kept (the line is drawn in a fixed style), and there is no indicator line.

use crate::vte::ansi::LineClearMode;

#[derive(Debug, Default)]
pub(super) struct StatusLine {
    /// 0 none, 1 indicator (not drawn), 2 host-writable.
    kind: u8,
    active: bool,
    cells: Vec<char>,
    col: usize,
}

impl StatusLine {
    pub fn set_kind(&mut self, kind: u8) {
        if kind != self.kind {
            self.cells.clear();
            self.col = 0;
        }
        self.kind = kind;
        if kind != 2 {
            self.active = false;
        }
    }

    /// DECSASD: only possible while the line is host-writable.
    pub fn select(&mut self, status: bool) {
        self.active = status && self.kind == 2;
    }

    pub fn active(&self) -> bool {
        self.active
    }

    pub fn col(&self) -> usize {
        self.col
    }

    pub fn kind(&self) -> u8 {
        self.kind
    }

    fn fit(&mut self, columns: usize) {
        self.cells.resize(columns, ' ');
        self.col = self.col.min(columns.saturating_sub(1));
    }

    pub fn goto(&mut self, col: usize, columns: usize) {
        self.col = col.min(columns.saturating_sub(1));
    }

    pub fn put(&mut self, c: char, columns: usize) {
        if c.is_control() || crate::width::width_opt(c) != Some(1) && crate::width::width_opt(c) != Some(2) {
            return;
        }
        self.fit(columns);
        if self.col >= columns {
            return;
        }
        self.cells[self.col] = c;
        self.col = (self.col + 1).min(columns.saturating_sub(1));
    }

    pub fn erase(&mut self, count: usize, columns: usize) {
        self.fit(columns);
        for c in self.cells.iter_mut().skip(self.col).take(count.max(1)) {
            *c = ' ';
        }
    }

    pub fn clear_line(&mut self, mode: LineClearMode, columns: usize) {
        self.fit(columns);
        let (from, to) = match mode {
            LineClearMode::Right => (self.col, columns),
            LineClearMode::Left => (0, (self.col + 1).min(columns)),
            LineClearMode::All => (0, columns),
        };
        for c in &mut self.cells[from..to] {
            *c = ' ';
        }
    }

    pub fn text(&self, columns: usize) -> String {
        let mut s: String = self.cells.iter().take(columns).collect();
        while s.len() < columns {
            s.push(' ');
        }
        s
    }
}

impl<T> super::Term<T> {
    /// Status line type set by DECSSDT: 0 none, 1 indicator, 2 host-writable.
    pub fn status_kind(&self) -> u8 {
        self.status.kind()
    }

    /// Text of the host-writable status line (one char per column), when there is one.
    pub fn status_line(&self) -> Option<String> {
        use crate::grid::Dimensions;
        (self.status.kind() == 2).then(|| self.status.text(self.columns()))
    }
}
