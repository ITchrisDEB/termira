//! VT320 status line: DECSSDT (`CSI Ps $ ~`) and DECSASD (`CSI Ps $ }`). Reference: VT320 Programmer Reference Manual, chapter 5.

use termira_conformance::T;

#[test]
fn the_host_writable_status_line_takes_the_output_of_decsasd() {
    let mut t = T::new(20, 5);
    t.feed("screen\x1b[2$~\x1b[1$}\x1b[2Kbuild 42%\x1b[0$}");
    assert_eq!(t.row(0), "screen");
    assert_eq!(t.cursor(), (0, 6), "the main cursor did not move");
    assert_eq!(t.term.status_line().unwrap().trim_end(), "build 42%");
}

#[test]
fn the_status_row_stays_inside_its_width_and_overwrites() {
    let mut t = T::new(10, 3);
    t.feed("\x1b[2$~\x1b[1$}0123456789ABC\r__\x1b[0$}");
    // No wrap on the status row: the last column is overwritten.
    assert_eq!(t.term.status_line().unwrap(), "__2345678C");
    assert_eq!(t.row(0), "");
}

#[test]
fn decssdt_zero_hides_the_line_and_returns_to_the_screen() {
    let mut t = T::new(20, 3);
    t.feed("\x1b[2$~\x1b[1$}status\x1b[0$~back");
    assert_eq!(t.term.status_line(), None);
    assert_eq!(t.row(0), "back");
}

#[test]
fn the_indicator_line_is_not_writable() {
    let mut t = T::new(20, 3);
    t.feed("\x1b[1$~\x1b[1$}abc");
    assert_eq!(t.row(0), "abc");
    assert_eq!(t.term.status_kind(), 1);
}

#[test]
fn a_full_reset_removes_the_status_line() {
    let mut t = T::new(20, 3);
    t.feed("\x1b[2$~\x1b[1$}x\x1bcy");
    assert_eq!(t.term.status_kind(), 0);
    assert_eq!(t.row(0), "y");
}
