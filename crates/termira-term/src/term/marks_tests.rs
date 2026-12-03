// Code written for termira (MIT license): tests of OSC 133 marks (column, time, reflow).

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
fn marques_avec_colonne_et_heure() {
    let mut t = Term::new(Config::default(), &Sz(20, 6), VoidListener);
    feed(&mut t, "\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07");
    assert_eq!(t.marks.len(), 3);
    assert_eq!((t.marks[1].kind, t.marks[1].col), (b'B', 2));
    assert!(t.marks[0].time_ms > 0 && t.marks[0].time_ms <= t.marks[2].time_ms);
}

#[test]
fn marques_suivent_le_reflow() {
    let mut t = Term::new(Config::default(), &Sz(20, 6), VoidListener);
    feed(&mut t, "\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07");
    feed(&mut t, "0123456789012345678901234567890123456789\r\n\x1b]133;D;0\x07");
    assert_eq!(t.marks[3].row - t.marks[2].row, 2);
    t.resize(Sz(10, 6));
    assert_eq!((t.marks[2].col, t.marks[3].col), (0, 0));
    assert_eq!(t.marks[3].row - t.marks[2].row, 4);
    t.resize(Sz(40, 6));
    assert_eq!(t.marks[3].row - t.marks[2].row, 1);
    assert_eq!(t.marks.len(), 4);
}
