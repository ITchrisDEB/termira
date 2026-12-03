//! Snapshots: serializes the screen and scrollback of a `Term` into a VT stream that any
//! emulator replays to recover the same contents (attach, disk restore).
//!
//! Limits: hyperlinks, underline colors, and OSC 133 marks are not kept; in the alternate
//! screen only the alternate screen is captured.

use std::fmt::Write as _;

use termira_term::event::EventListener;
use termira_term::grid::Dimensions;
use termira_term::index::{Column, Line};
use termira_term::term::cell::Flags;
use termira_term::term::{Config, Term, TermMode};
use termira_term::vte::ansi::{Color, NamedColor, Processor, StdSyncHandler};

/// Fixed dimensions used to build a `Term`.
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

pub fn new_term<L: EventListener>(cols: u16, rows: u16, scrollback: usize, listener: L) -> Term<L> {
    let cfg = Config { scrolling_history: scrollback, ..Config::default() };
    Term::new(cfg, &Size(cols.max(2) as usize, rows.max(1) as usize), listener)
}

/// Replays a VT stream in a terminal.
pub fn feed<L: EventListener>(term: &mut Term<L>, data: &[u8]) {
    let mut p: Processor<StdSyncHandler> = Processor::new();
    p.advance(term, data);
}

fn sgr_color(out: &mut String, c: Color, fg: bool) {
    let base = if fg { 30 } else { 40 };
    match c {
        Color::Named(n) => {
            let i = n as usize;
            match i {
                0..=7 => {
                    let _ = write!(out, ";{}", base + i);
                }
                8..=15 => {
                    let _ = write!(out, ";{}", base + 60 + (i - 8));
                }
                259..=266 => {
                    let _ = write!(out, ";{}", base + (i - 259));
                }
                _ => {
                    let _ = write!(out, ";{}", base + 9);
                }
            }
            let _ = NamedColor::Black;
        }
        Color::Indexed(i) => {
            let _ = write!(out, ";{};5;{}", base + 8, i);
        }
        Color::Spec(c) => {
            let _ = write!(out, ";{};2;{};{};{}", base + 8, c.r, c.g, c.b);
        }
    }
}

fn sgr(out: &mut String, fg: Color, bg: Color, fl: Flags) {
    out.push_str("\x1b[0");
    for (flag, code) in [
        (Flags::BOLD, 1),
        (Flags::DIM, 2),
        (Flags::ITALIC, 3),
        (Flags::UNDERLINE, 4),
        (Flags::INVERSE, 7),
        (Flags::HIDDEN, 8),
        (Flags::STRIKEOUT, 9),
        (Flags::DOUBLE_UNDERLINE, 21),
    ] {
        if fl.contains(flag) {
            let _ = write!(out, ";{code}");
        }
    }
    if fl.intersects(Flags::UNDERCURL | Flags::DOTTED_UNDERLINE | Flags::DASHED_UNDERLINE) {
        out.push_str(";4");
    }
    sgr_color(out, fg, true);
    sgr_color(out, bg, false);
    out.push('m');
}

/// VT stream of the current state, with at most `max_lines` lines (history included).
pub fn render<L: EventListener>(term: &Term<L>, max_lines: usize, title: Option<&str>) -> Vec<u8> {
    let rows = term.screen_lines();
    let cols = term.columns();
    let mode = *term.mode();
    let alt = mode.contains(TermMode::ALT_SCREEN);
    let grid = term.grid();
    let bottom = rows as i32 - 1;
    let want = max_lines.max(rows).min(rows + term.history_size_lines());
    let top = bottom - want as i32 + 1;

    let mut out = String::with_capacity(want * (cols + 4));
    if alt {
        out.push_str("\x1b[?1049h");
    }
    out.push_str("\x1b[0m\x1b[H");
    if let Some(t) = title {
        let clean: String = t.chars().filter(|c| !c.is_control()).collect();
        let _ = write!(out, "\x1b]2;{clean}\x07");
    }
    let (mut cfg, mut cbg, mut cfl) = (Color::Named(NamedColor::Foreground), Color::Named(NamedColor::Background), Flags::empty());
    let blank = |c: &termira_term::term::cell::Cell| {
        c.c == ' ' && c.bg == Color::Named(NamedColor::Background) && !c.flags.intersects(Flags::INVERSE | Flags::ALL_UNDERLINES | Flags::STRIKEOUT)
    };
    for l in top..=bottom {
        let row = &grid[Line(l)];
        let wrapped = row[Column(cols - 1)].flags.contains(Flags::WRAPLINE);
        let mut end = cols;
        if !wrapped {
            while end > 0 && blank(&row[Column(end - 1)]) {
                end -= 1;
            }
        }
        for x in 0..end {
            let c = &row[Column(x)];
            if c.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let fl = c.flags & !(Flags::WRAPLINE | Flags::WIDE_CHAR);
            let fl = fl & (Flags::BOLD | Flags::DIM | Flags::ITALIC | Flags::ALL_UNDERLINES | Flags::INVERSE | Flags::HIDDEN | Flags::STRIKEOUT);
            if (c.fg, c.bg, fl) != (cfg, cbg, cfl) {
                sgr(&mut out, c.fg, c.bg, fl);
                (cfg, cbg, cfl) = (c.fg, c.bg, fl);
            }
            out.push(if c.c == '\0' { ' ' } else { c.c });
            if let Some(z) = c.zerowidth() {
                out.extend(z.iter());
            }
        }
        if l < bottom && !wrapped {
            out.push_str("\x1b[0m\r\n");
            (cfg, cbg, cfl) = (Color::Named(NamedColor::Foreground), Color::Named(NamedColor::Background), Flags::empty());
        }
    }
    out.push_str("\x1b[0m");
    let cur = grid.cursor.point;
    let _ = write!(out, "\x1b[{};{}H", (cur.line.0.clamp(0, bottom) + 1), cur.column.0.min(cols - 1) + 1);
    for (flag, seq) in [
        (TermMode::APP_CURSOR, "\x1b[?1h"),
        (TermMode::BRACKETED_PASTE, "\x1b[?2004h"),
        (TermMode::MOUSE_REPORT_CLICK, "\x1b[?1000h"),
        (TermMode::MOUSE_DRAG, "\x1b[?1002h"),
        (TermMode::MOUSE_MOTION, "\x1b[?1003h"),
        (TermMode::SGR_MOUSE, "\x1b[?1006h"),
        (TermMode::FOCUS_IN_OUT, "\x1b[?1004h"),
        (TermMode::APP_KEYPAD, "\x1b="),
    ] {
        if mode.contains(flag) {
            out.push_str(seq);
        }
    }
    if !mode.contains(TermMode::SHOW_CURSOR) {
        out.push_str("\x1b[?25l");
    }
    out.into_bytes()
}

/// Number of history lines, without depending on a grid detail.
pub trait HistoryLines {
    fn history_size_lines(&self) -> usize;
}

impl<L: EventListener> HistoryLines for Term<L> {
    fn history_size_lines(&self) -> usize {
        self.total_lines().saturating_sub(self.screen_lines())
    }
}

/// Plain text of the whole history and the screen (tests, read-only).
pub fn plain_text<L: EventListener>(term: &Term<L>) -> String {
    use termira_term::index::Point;
    let s = term.bounds_to_string(Point::new(term.topmost_line(), Column(0)), Point::new(term.bottommost_line(), term.last_column()));
    s.lines().map(|l| l.trim_end()).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use termira_term::event::VoidListener;

    #[test]
    fn aller_retour_historique_et_ecran() {
        let mut a = new_term(20, 4, 1000, VoidListener);
        let mut txt = String::new();
        for i in 0..30 {
            txt.push_str(&format!("ligne {i}\r\n"));
        }
        txt.push_str("\x1b[31mrouge\x1b[0m fin");
        feed(&mut a, txt.as_bytes());
        let snap = render(&a, 10_000, Some("titre"));
        let mut b = new_term(20, 4, 1000, VoidListener);
        feed(&mut b, &snap);
        assert_eq!(plain_text(&a), plain_text(&b));
        assert!(plain_text(&b).contains("ligne 0"));
        assert_eq!(a.grid().cursor.point, b.grid().cursor.point);
        // Line limit: the screen stays complete.
        let short = render(&a, 5, None);
        let mut c = new_term(20, 4, 1000, VoidListener);
        feed(&mut c, &short);
        assert!(!plain_text(&c).contains("ligne 0"));
        assert!(plain_text(&c).contains("rouge fin"));
    }
}
