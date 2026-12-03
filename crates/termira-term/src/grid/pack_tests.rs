//! Tests of history packing (code written for termira, MIT license).

use super::*;

use crate::term::cell::Cell;
use crate::vte::ansi::{Color, Rgb};

fn cell(c: char) -> Cell {
    Cell { c, ..Cell::default() }
}

fn styled_row(cols: usize, seed: usize) -> Row<Cell> {
    let mut row = Row::<Cell>::new(cols);
    let text = ["abc déf", "漢字かな", "plain text with spaces   ", "x"][seed % 4];
    for (i, ch) in text.chars().enumerate() {
        let mut c = cell(ch);
        if i % 3 == 0 {
            c.fg = Color::Indexed((seed % 200) as u8);
        }
        if i % 5 == 0 {
            c.bg = Color::Spec(Rgb { r: 1, g: seed as u8, b: 3 });
            c.flags.insert(Flags::BOLD);
        }
        row[Column(i)] = c;
    }
    row
}

#[test]
fn row_pack_roundtrip() {
    for seed in 0..8 {
        let original = styled_row(40, seed);
        let mut row = original.clone();
        let mut pool = Vec::new();
        row.try_pack(&mut pool);
        assert!(row.packed.is_some());
        assert_eq!(row.len(), 40);
        assert_eq!(row.decoded(), original);
        row.revive(&mut pool);
        assert_eq!(row, original);
    }
}

#[test]
fn row_with_extra_stays_full() {
    let mut row = styled_row(20, 0);
    row[Column(1)].push_zerowidth('\u{301}');
    row.try_pack(&mut Vec::new());
    assert!(row.packed.is_none());
}

#[test]
fn row_with_colored_tail_roundtrips() {
    let mut row = Row::<Cell>::new(10);
    let template = Cell { bg: Color::Indexed(4), ..Cell::default() };
    row.reset(&template);
    row[Column(0)] = cell('a');
    let expected = row.clone();
    row.try_pack(&mut Vec::new());
    assert!(row.packed.is_some());
    assert_eq!(row.decoded(), expected);
}

fn fill_history(total: usize) -> Grid<Cell> {
    let mut grid = Grid::<Cell>::new(5, 30, 1000);
    for n in 0..total {
        grid[Line(0)] = styled_row(30, n);
        grid.scroll_up::<Color>(&(Line(0)..Line(5)), 1);
    }
    grid
}

fn all_text(grid: &Grid<Cell>) -> String {
    let mut s = String::new();
    for l in grid.topmost_line().0..grid.screen_lines() as i32 {
        for c in 0..grid.columns() {
            let cell = &grid[Line(l)][Column(c)];
            if cell.c != ' ' && !cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                s.push(cell.c);
            }
        }
    }
    s
}

#[test]
fn history_is_packed_and_readable() {
    let total = 600;
    let grid = fill_history(total);
    assert_eq!(grid.history_size(), total);
    assert!(grid.raw.packed_count() >= total - 130);
    for k in 1..=total {
        assert_eq!(grid[Line(-(k as i32))], styled_row(30, total - k), "line -{k}");
    }
}

#[test]
fn resize_reflow_keeps_text_and_repacks() {
    let mut grid = fill_history(400);
    let before = all_text(&grid);
    grid.resize::<Color>(true, 5, 12);
    assert_eq!(all_text(&grid), before);
    assert!(grid.raw.packed_count() > 300);
    grid.resize::<Color>(true, 8, 50);
    assert_eq!(all_text(&grid), before);
    assert!(grid.raw.packed_count() > 100);
}

#[test]
fn full_history_recycles_packed_rows() {
    let mut grid = Grid::<Cell>::new(5, 30, 200);
    for n in 0..1000 {
        grid[Line(0)] = styled_row(30, n);
        grid.scroll_up::<Color>(&(Line(0)..Line(5)), 1);
    }
    assert_eq!(grid.history_size(), 200);
    for k in 1..=200 {
        assert_eq!(grid[Line(-(k as i32))], styled_row(30, 1000 - k));
    }
    // The recycled visible lines are indeed empty.
    for l in 0..5 {
        assert!(grid[Line(l)].is_clear());
    }
}
