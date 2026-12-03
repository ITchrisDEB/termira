// Code written for termira (MIT license): tests of the VT320 status line (DECSSDT, DECSASD).

use crate::event::VoidListener;
use crate::grid::Dimensions;
use crate::index::{Column, Line, Point};
use crate::term::{Config, Term};
use crate::vte::ansi::{Processor, StdSyncHandler};

struct Sz(usize, usize);
impl Dimensions for Sz {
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

fn feed(t: &mut Term<VoidListener>, s: &str) {
    let mut p: Processor<StdSyncHandler> = Processor::new();
    p.advance(t, s.as_bytes());
}

fn term() -> Term<VoidListener> {
    Term::new(Config::default(), &Sz(20, 4), VoidListener)
}

fn row0(t: &Term<VoidListener>) -> String {
    (0..20).map(|c| t.grid()[Point::new(Line(0), Column(c))].c).collect::<String>().trim_end().to_string()
}

#[test]
fn erase_after_a_narrowing_resize_does_not_panic() {
    let mut t = term();
    feed(&mut t, "\x1b[2$~\x1b[1$}\x1b[15Gabc");
    t.resize(Sz(5, 4));
    feed(&mut t, "\x1b[K\x1b[1K\x1b[0$}");
    assert_eq!(t.status_line().unwrap().len(), 5);
}

#[test]
fn no_status_line_by_default() {
    let t = term();
    assert_eq!((t.status_kind(), t.status_line()), (0, None));
}

#[test]
fn host_writable_line_receives_the_output_and_the_screen_is_untouched() {
    let mut t = term();
    feed(&mut t, "main");
    feed(&mut t, "\x1b[2$~\x1b[1$}\x1b[2J\x1b[Hhello status\x1b[0$}");
    assert_eq!(t.status_kind(), 2);
    assert_eq!(t.status_line().unwrap().trim_end(), "hello status");
    assert_eq!(t.status_line().unwrap().len(), 20);
    assert_eq!(row0(&t), "main", "the main display keeps its text");
    // The output goes back to the main display, after the cursor it had.
    feed(&mut t, "!");
    assert_eq!(row0(&t), "main!");
}

#[test]
fn cr_backspace_and_erase_work_on_the_status_row() {
    let mut t = term();
    feed(&mut t, "\x1b[2$~\x1b[1$}abcdef\rXY\x08\x08Z\x1b[2C\x1b[K\x1b[0$}");
    assert_eq!(t.status_line().unwrap().trim_end(), "ZYc");
    feed(&mut t, "\x1b[1$}\x1b[2K\x1b[0$}");
    assert_eq!(t.status_line().unwrap().trim_end(), "");
}

#[test]
fn line_feeds_and_text_do_not_scroll_the_screen_while_directed_to_the_status_line() {
    let mut t = term();
    feed(&mut t, "\x1b[2$~\x1b[1$}one\r\ntwo\ttab\x1b[0$}");
    assert_eq!(row0(&t), "");
    assert_eq!(t.grid().cursor.point.line.0, 0);
}

#[test]
fn directing_without_a_host_writable_line_is_ignored() {
    let mut t = term();
    feed(&mut t, "\x1b[1$}text");
    assert_eq!(row0(&t), "text");
    feed(&mut t, "\x1b[1$~\x1b[1$}more");
    assert_eq!(row0(&t), "textmore");
    assert_eq!(t.status_line(), None);
}

#[test]
fn removing_the_line_returns_to_the_main_display_and_a_reset_clears_it() {
    let mut t = term();
    feed(&mut t, "\x1b[2$~\x1b[1$}status\x1b[0$~x");
    assert_eq!(t.status_kind(), 0);
    assert_eq!(row0(&t), "x");
    feed(&mut t, "\x1b[2$~\x1b[1$}again\x1bc");
    assert_eq!((t.status_kind(), t.status_line()), (0, None));
}
