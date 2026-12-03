// Code written for termira (MIT license): tests of the per-line write times.

use crate::event::VoidListener;
use crate::grid::Dimensions;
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

#[test]
fn written_lines_have_a_time_and_blank_ones_do_not() {
    let mut t = Term::new(Config::default(), &Sz(20, 6), VoidListener);
    feed(&mut t, "one\r\ntwo\r\n\r\nfour");
    let t0 = t.line_time(0).expect("line 0 written");
    assert!(t0 > 1_600_000_000_000);
    assert!(t.line_time(1).is_some());
    assert_eq!(t.line_time(2), None, "an empty line was never written");
    assert!(t.line_time(3).is_some());
    assert_eq!(t.line_time(4), None);
    assert!(t.line_time(0) <= t.line_time(3));
}

#[test]
fn the_time_is_the_first_write_and_follows_the_scrolling() {
    let mut t = Term::new(Config::default(), &Sz(20, 3), VoidListener);
    t.stamp_at(0, 111);
    t.stamp_at(1, 222);
    t.stamp_at(0, 999);
    assert_eq!(t.line_time(0), Some(111));
    assert_eq!(t.line_time(1), Some(222));
    // The lines scroll: the ids stay attached to the text.
    feed(&mut t, "a\r\nb\r\nc\r\nd\r\ne\r\n");
    assert_eq!(t.line_time(0), Some(111));
    assert!(t.line_time(4).is_some(), "the line `e` is row 4");
}

#[test]
fn the_alternate_screen_is_not_stamped() {
    let mut t = Term::new(Config::default(), &Sz(20, 3), VoidListener);
    feed(&mut t, "\x1b[?1049hfull screen app");
    assert_eq!(t.line_time(0), None);
    feed(&mut t, "\x1b[?1049l");
    feed(&mut t, "back");
    assert!(t.line_time(0).is_some());
}

#[test]
fn a_long_line_that_wraps_stamps_each_row() {
    let mut t = Term::new(Config::default(), &Sz(5, 4), VoidListener);
    feed(&mut t, "0123456789ab");
    assert!(t.line_time(0).is_some() && t.line_time(1).is_some() && t.line_time(2).is_some());
}
