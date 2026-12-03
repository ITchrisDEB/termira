//! Harness for the VT conformance suite.
//!
//! The tests in this crate are original: they are written from the published specifications
//! (ECMA-48, DEC STD 070, xterm ctlseqs) and are not ported from esctest (GPL) or vttest.
//! The harness wraps a [`Term`] and a [`Processor`] and records the events they emit
//! (replies to the PTY, title, clipboard, color requests).

pub mod fuzz;

use std::sync::{Arc, Mutex};

use termira_term::event::{Event, EventListener, WindowSize};
use termira_term::grid::Dimensions;
use termira_term::index::{Column, Line, Point};
use termira_term::term::cell::{Cell, Flags};
use termira_term::term::{Config, Term, TermMode};
use termira_term::vte::ansi::{Processor, Rgb, StdSyncHandler};

/// Screen size used to build a terminal.
pub struct Size(pub usize, pub usize);

impl Dimensions for Size {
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

/// Shared event collector.
#[derive(Clone, Default)]
pub struct Recorder(pub Arc<Mutex<Vec<Event>>>);

impl EventListener for Recorder {
    fn send_event(&self, event: Event) {
        self.0.lock().unwrap().push(event);
    }
}

/// Terminal under test.
pub struct T {
    pub term: Term<Recorder>,
    pub proc: Processor<StdSyncHandler>,
    pub events: Recorder,
}

impl T {
    /// Terminal `cols` x `rows` with the default configuration.
    pub fn new(cols: usize, rows: usize) -> T {
        Self::with_config(cols, rows, Config::default())
    }

    pub fn with_config(cols: usize, rows: usize, config: Config) -> T {
        let events = Recorder::default();
        let term = Term::new(config, &Size(cols, rows), events.clone());
        T { term, proc: Processor::new(), events }
    }

    /// Sends text (including sequences) to the terminal.
    pub fn feed(&mut self, s: &str) -> &mut T {
        self.proc.advance(&mut self.term, s.as_bytes());
        self
    }

    pub fn feed_bytes(&mut self, b: &[u8]) -> &mut T {
        self.proc.advance(&mut self.term, b);
        self
    }

    /// Cell (row, column), 0-based.
    pub fn cell(&self, row: usize, col: usize) -> &Cell {
        &self.term.grid()[Point::new(Line(row as i32), Column(col))]
    }

    /// Text of the row, trailing spaces removed; right halves of wide characters omitted,
    /// combining characters included.
    pub fn row(&self, row: usize) -> String {
        let mut s = String::new();
        for c in 0..self.term.columns() {
            let cell = self.cell(row, c);
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            s.push(cell.c);
            if let Some(z) = cell.zerowidth() {
                s.extend(z.iter());
            }
        }
        s.trim_end().to_string()
    }

    /// Raw row (one cell = one character), without stripping spaces.
    pub fn raw_row(&self, row: usize) -> String {
        (0..self.term.columns()).map(|c| self.cell(row, c).c).collect()
    }

    /// Every row of the screen (trailing spaces removed).
    pub fn rows(&self) -> Vec<String> {
        (0..self.term.screen_lines()).map(|r| self.row(r)).collect()
    }

    /// Cursor position (row, column), 0-based.
    pub fn cursor(&self) -> (usize, usize) {
        let p = self.term.grid().cursor.point;
        (p.line.0 as usize, p.column.0)
    }

    pub fn mode(&self) -> TermMode {
        *self.term.mode()
    }

    /// Replies written to the PTY since the last call (clears the events).
    /// Color requests are resolved with [`color_for`].
    pub fn reply(&mut self) -> String {
        let evs = std::mem::take(&mut *self.events.0.lock().unwrap());
        let mut out = String::new();
        let (cols, rows) = (self.term.columns() as u16, self.term.screen_lines() as u16);
        for e in evs {
            match e {
                Event::PtyWrite(s) => out.push_str(&s),
                Event::ColorRequest(i, f) => out.push_str(&f(color_for(i))),
                Event::TextAreaSizeRequest(f) => {
                    out.push_str(&f(WindowSize { num_lines: rows, num_cols: cols, cell_width: 10, cell_height: 20 }))
                }
                Event::ClipboardLoad(_, f) => out.push_str(&f("contents")),
                _ => {}
            }
        }
        out
    }

    /// Raw events (cleared).
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut *self.events.0.lock().unwrap())
    }
}

/// Color supplied by the fake front end for OSC 4/10/11/12 requests.
pub fn color_for(index: usize) -> Rgb {
    Rgb { r: (index & 0xff) as u8, g: 0x80, b: 0xff }
}
