//! Per-line write times in the right margin, the VT320 status line, and the horizontal view helper.

use termira_config::Theme;
use termira_term::event::EventListener;
use termira_term::grid::Dimensions;
use termira_term::term::Term;

use super::{Frame, Painter, Px};

/// First visible column that keeps `cursor` in a window of `vis` columns starting at `hoff` (unchanged if it already is).
pub fn follow_cursor(hoff: usize, cursor: usize, vis: usize) -> usize {
    if cursor < hoff {
        cursor
    } else if cursor >= hoff + vis {
        cursor + 1 - vis.max(1)
    } else {
        hoff
    }
}

/// `(screen row, row id)` of the lines of the view, in the numbering of `Term::line_time`.
pub fn row_ids<T>(term: &Term<T>) -> Vec<(i32, i64)> {
    let base = term.grid().scrolled_total as i64;
    let off = term.grid().display_offset() as i64;
    (0..term.screen_lines() as i32).map(|r| (r, base + r as i64 - off)).collect()
}

/// The time each visible line was first written, right-aligned in the margin of the line.
pub fn draw_line_times<T: EventListener>(f: &mut Frame, p: &mut Painter, term: &Term<T>, content: Px, pad: i32, th: &Theme) {
    if term.mode().contains(termira_term::term::TermMode::ALT_SCREEN) {
        return;
    }
    let (cw, ch) = (p.cw as i32, p.ch as i32);
    let dim = th.foreground.mix(th.background, 0.5);
    let off = term.grid().display_offset() as i32;
    let cols = term.columns();
    for (r, id) in row_ids(term) {
        let Some(ms) = term.line_time(id) else { continue };
        let s = termira_blocks::clock::local_hms(ms);
        let w = p.text_width(&s);
        let y = content.y + pad + r * ch;
        let x = content.x + content.w - w - 12;
        if x <= content.x {
            continue;
        }
        // Never over the text: a line written up to the margin (a right-aligned prompt with its own clock, a long
        // line) keeps its text, and its time is not shown.
        let row = &term.grid()[termira_term::index::Line(r - off)];
        let used = (0..cols).rev().find(|&c| !matches!(row[termira_term::index::Column(c)].c, ' ' | '\0')).map_or(0, |c| c as i32 + 1);
        if content.x + pad + used * cw > x - 3 - cw {
            continue;
        }
        f.fill(Px::new(x - 3, y, w + 6, ch), th.background, 235);
        p.text(f, x, y + 1, &s, dim, content);
    }
}

/// VT320 host-writable status line: the row under the screen, drawn in reverse video, one character per cell.
pub fn draw_status_line(f: &mut Frame, p: &mut Painter, text: &str, content: Px, pad: i32, rows: i32, th: &Theme) {
    let (cw, ch) = (p.cw as i32, p.ch as i32);
    let y = content.y + pad + rows * ch;
    let width = (content.w - pad * 2).max(0);
    let bar = Px::new(content.x + pad, y, width, ch);
    f.fill(bar, th.foreground.mix(th.background, 0.18), 255);
    let mut buf = [0u8; 4];
    for (i, c) in text.chars().enumerate() {
        let x = bar.x + i as i32 * cw;
        if x + cw > bar.x + bar.w {
            break;
        }
        if c != ' ' {
            p.text(f, x, y + 1, c.encode_utf8(&mut buf), th.foreground, bar);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_follows_the_cursor_only_when_it_leaves_the_window() {
        assert_eq!(follow_cursor(10, 15, 80), 10);
        assert_eq!(follow_cursor(10, 5, 80), 5);
        assert_eq!(follow_cursor(0, 80, 80), 1);
        assert_eq!(follow_cursor(0, 200, 80), 121);
    }
}
