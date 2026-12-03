//! IME support: preedit state and the placement maths for the preedit string and the candidate window.
//!
//! winit delivers `Ime::Enabled`, `Ime::Preedit(text, cursor_range)`, `Ime::Commit` and `Ime::Disabled`.
//! The candidate window is placed by `Window::set_ime_cursor_area(position, size)`: the platform keeps
//! the candidate list clear of that rectangle, so it is the cell of the terminal cursor (under the
//! preedit text while one is being composed).

use termira_term::width::str_width;

/// Preedit string being composed and the byte range winit reports for the IME's own cursor.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Preedit {
    pub text: String,
    pub cursor: Option<(usize, usize)>,
}

impl Preedit {
    /// `Ime::Preedit("", _)` ends the composition.
    pub fn new(text: String, cursor: Option<(usize, usize)>) -> Option<Preedit> {
        (!text.is_empty()).then_some(Preedit { text, cursor })
    }

    /// Width in cells.
    pub fn cells(&self) -> usize {
        str_width(&self.text)
    }

    /// Cell offset of the IME cursor inside the preedit (the end when none is reported).
    /// A range that is not on char boundaries is clamped to the string.
    pub fn cursor_cell(&self) -> usize {
        match self.cursor {
            Some((start, _)) => {
                let mut s = start.min(self.text.len());
                while !self.text.is_char_boundary(s) {
                    s -= 1;
                }
                str_width(&self.text[..s])
            }
            None => self.cells(),
        }
    }
}

/// Geometry of the terminal grid in pixels, as needed by the placement maths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridBox {
    /// Top-left of the first cell (pane content plus padding).
    pub x: i32,
    pub y: i32,
    pub cell_w: i32,
    pub cell_h: i32,
    pub columns: usize,
}

/// First column of the preedit: it starts at the cursor, but is pushed left so that it fits in the
/// line (and starts at column 0 if it is wider than the line).
pub fn preedit_start_col(cursor_col: usize, preedit_cells: usize, columns: usize) -> usize {
    cursor_col.min(columns.saturating_sub(preedit_cells))
}

/// Rectangle `(x, y, w, h)` in pixels passed to `set_ime_cursor_area`: the cell under the IME cursor,
/// or the whole preedit run when composing, so that the candidate window opens just below it.
pub fn cursor_area(g: GridBox, cursor_col: usize, cursor_row: usize, preedit: Option<&Preedit>) -> (i32, i32, i32, i32) {
    let (col, cells) = match preedit {
        Some(p) => (preedit_start_col(cursor_col, p.cells(), g.columns), p.cells().max(1)),
        None => (cursor_col.min(g.columns.saturating_sub(1)), 1),
    };
    (g.x + col as i32 * g.cell_w, g.y + cursor_row as i32 * g.cell_h, cells as i32 * g.cell_w, g.cell_h)
}

#[cfg(test)]
mod tests {
    use super::*;

    const G: GridBox = GridBox { x: 10, y: 20, cell_w: 8, cell_h: 16, columns: 80 };

    #[test]
    fn empty_preedit_ends_composition() {
        assert_eq!(Preedit::new(String::new(), None), None);
        assert!(Preedit::new("a".into(), Some((0, 1))).is_some());
    }

    #[test]
    fn area_without_preedit_is_the_cursor_cell() {
        assert_eq!(cursor_area(G, 3, 2, None), (10 + 24, 20 + 32, 8, 16));
    }

    #[test]
    fn area_covers_wide_preedit() {
        let p = Preedit::new("日本".into(), Some((3, 3))).unwrap();
        assert_eq!(p.cells(), 4);
        assert_eq!(cursor_area(G, 5, 0, Some(&p)), (10 + 40, 20, 32, 16));
    }

    #[test]
    fn preedit_is_pushed_left_at_the_right_edge() {
        let p = Preedit::new("日本語".into(), None).unwrap();
        assert_eq!(preedit_start_col(78, p.cells(), 80), 74);
        assert_eq!(cursor_area(G, 78, 0, Some(&p)).0, 10 + 74 * 8);
    }

    #[test]
    fn preedit_wider_than_line_starts_at_zero() {
        assert_eq!(preedit_start_col(5, 100, 80), 0);
    }

    #[test]
    fn cursor_cell_follows_byte_range() {
        let p = Preedit::new("日本".into(), Some((3, 3))).unwrap();
        assert_eq!(p.cursor_cell(), 2);
        assert_eq!(Preedit::new("ab".into(), None).unwrap().cursor_cell(), 2);
        // Not on a char boundary: clamped back.
        assert_eq!(Preedit::new("日".into(), Some((1, 1))).unwrap().cursor_cell(), 0);
        assert_eq!(Preedit::new("ab".into(), Some((9, 9))).unwrap().cursor_cell(), 2);
    }

    #[test]
    fn cursor_column_is_clamped_to_the_grid() {
        assert_eq!(cursor_area(G, 200, 0, None).0, 10 + 79 * 8);
    }
}
