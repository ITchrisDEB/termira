//! Command-block gutter: one coloured bar per block (green for success, red for failure, blue for running,
//! grey otherwise), the block chosen by navigation outlined, bookmarks marked with a dot, and optionally the
//! arrival time of each block in the right margin. Blocks come from OSC 133 marks (`termira-blocks`).

use termira_blocks::{BlockBook, BlockId, BlockStatus, Blocks, Gutter};
use termira_config::theme::Rgb;
use termira_term::event::EventListener;
use termira_term::grid::Dimensions;
use termira_term::term::Term;

use super::{Frame, Painter, Px};

fn colour(g: Gutter) -> Rgb {
    match g {
        Gutter::Success => Rgb(0x4c, 0xaf, 0x50),
        Gutter::Failure => Rgb(0xe5, 0x39, 0x35),
        Gutter::Running => Rgb(0x4a, 0x90, 0xe2),
        Gutter::Neutral => Rgb(0x70, 0x70, 0x70),
    }
}

/// Draws the gutter into `strip` and, if `times`, the times into `content`. `pad` is the top inset of the content.
#[allow(clippy::too_many_arguments)]
pub fn draw_block_gutter<T: EventListener>(f: &mut Frame, p: &mut Painter, term: &Term<T>, book: &BlockBook, sel: Option<BlockId>, strip: Px, content: Px, pad: i32, times: bool, dim: Rgb) {
    let blocks = Blocks::new(term);
    let ch = p.ch as i32;
    let rows = term.screen_lines() as i64;
    let base = term.grid().scrolled_total as i64;
    let off = term.grid().display_offset() as i64;
    // Absolute line -> screen line (0 = top of the view).
    let screen = |abs: i64| abs - base + off;
    let top = content.y + pad;
    for b in blocks.all() {
        if b.partial || matches!(b.status, BlockStatus::Aborted) {
            continue;
        }
        let first = screen(b.first.row);
        let last = screen(if b.close.col > 0 { b.close.row } else { b.close.row - 1 }).max(first);
        if last < 0 || first >= rows {
            continue;
        }
        let (a, z) = (first.max(0), last.min(rows - 1));
        let r = Px::new(strip.x + 1, top + a as i32 * ch, (strip.w - 2).max(1), ((z - a + 1) as i32 * ch).max(1));
        let col = colour(b.status.gutter());
        f.fill(r, col, 255);
        if sel == Some(b.id) {
            f.outline(Px::new(strip.x, r.y - 1, strip.w, r.h + 2), Rgb(255, 255, 255), 255);
        }
        if book.is_marked(b.id) && first >= 0 {
            let d = (strip.w - 2).clamp(2, 6);
            f.fill(Px::new(strip.x + (strip.w - d) / 2, top + first as i32 * ch + (ch - d) / 2, d, d), Rgb(255, 255, 255), 255);
        }
        if times
            && first >= 0
            && first < rows
            && let Some(at) = b.prompt.or(b.input).or(b.output)
        {
            let s = termira_blocks::clock::local_hms(at.time_ms);
            let w = p.text_width(&s);
            p.text(f, content.x + content.w - w - 4, top + first as i32 * ch + 1, &s, dim, content);
        }
    }
}

/// Fate of a screen line when blocks are folded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowFold {
    /// Line shown as it is.
    Keep,
    /// First line of folded output: replaced by "▸ n lines hidden".
    Placeholder(usize),
    /// Line removed from the display.
    Hidden,
}

/// One entry per screen line, or `None` if nothing is folded in the view.
pub fn fold_rows<T: EventListener>(term: &Term<T>, book: &BlockBook) -> Option<Vec<RowFold>> {
    if !book.has_folded() {
        return None;
    }
    let blocks = Blocks::new(term);
    let map = termira_blocks::FoldMap::compute(&blocks, book);
    if map.ranges.is_empty() {
        return None;
    }
    let rows = term.screen_lines();
    let base = term.grid().scrolled_total as i64;
    let off = term.grid().display_offset() as i64;
    let mut out = vec![RowFold::Keep; rows];
    for h in &map.ranges {
        let (a, z) = (h.first_row - base + off, h.last_row - base + off);
        if z < 0 || a >= rows as i64 {
            continue;
        }
        for r in a.max(0)..=z.min(rows as i64 - 1) {
            out[r as usize] = if r == a { RowFold::Placeholder(h.count()) } else { RowFold::Hidden };
        }
    }
    // A fold that starts above the view: its first visible line becomes the marker.
    for h in &map.ranges {
        let (a, z) = (h.first_row - base + off, h.last_row - base + off);
        if a < 0 && z >= 0 && z < rows as i64 {
            out[0] = RowFold::Placeholder(h.count());
        }
    }
    out.iter().any(|r| *r != RowFold::Keep).then_some(out)
}

/// Removes hidden lines from the image: the following lines move up, the bottom is cleared. `region` covers the
/// gutter and the content, `top` is the y coordinate of the first screen line.
#[allow(clippy::too_many_arguments)]
pub fn compact_folds(f: &mut Frame, p: &mut Painter, rows: &[RowFold], region: Px, strip_w: i32, top: i32, bg: Rgb, opacity: u8, fg: Rgb) {
    let ch = p.ch as i32;
    let x0 = region.x.max(0) as usize;
    let x1 = ((region.x + region.w).max(0) as usize).min(f.w);
    if x1 <= x0 {
        return;
    }
    let mut dest = top;
    for (i, kind) in rows.iter().enumerate() {
        if *kind == RowFold::Hidden {
            continue;
        }
        let src = top + i as i32 * ch;
        if src != dest {
            for dy in 0..ch {
                let (sy, dy2) = ((src + dy) as usize, (dest + dy) as usize);
                if sy >= f.h || dy2 >= f.h {
                    continue;
                }
                f.pix.copy_within(sy * f.w + x0..sy * f.w + x1, dy2 * f.w + x0);
            }
        }
        if let RowFold::Placeholder(n) = kind {
            // The gutter bar stays: only the text part is cleared.
            let r = Px::new(region.x + strip_w, dest, region.w - strip_w, ch);
            f.fill(r, bg, opacity);
            let text = if *n == 1 { "▸ 1 line hidden".to_string() } else { format!("▸ {n} lines hidden") };
            p.text(f, r.x + p.cw as i32 * 2, dest + 1, &text, fg, r);
        }
        dest += ch;
    }
    let end = top + rows.len() as i32 * ch;
    if dest < end {
        f.fill(Px::new(region.x, dest, region.w, end - dest), bg, opacity);
    }
}

/// Real screen line that corresponds to the displayed line `visual` (hidden lines do not count).
pub fn real_row(rows: &[RowFold], visual: usize) -> usize {
    let mut seen = 0;
    for (i, k) in rows.iter().enumerate() {
        if *k == RowFold::Hidden {
            continue;
        }
        if seen == visual {
            return i;
        }
        seen += 1;
    }
    rows.len().saturating_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use termira_term::event::VoidListener;
    use termira_term::term::Config;
    use termira_term::vte::ansi::{Processor, StdSyncHandler};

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

    /// Three commands: succeeded, failed, running. The gutter must have green, red and blue, each in its place.
    #[test]
    fn gutter_shows_success_failure_and_running() {
        let Ok(mut p) = Painter::new("monospace", 12.0, 11.0, 1.0, 1.0) else { return };
        let mut t = Term::new(Config::default(), &Sz(40, 12), VoidListener);
        let mut pr: Processor<StdSyncHandler> = Processor::new();
        let feed = |t: &mut Term<VoidListener>, pr: &mut Processor<StdSyncHandler>, s: &str| pr.advance(t, s.as_bytes());
        // A prompt, B input, C output, D end with a code
        feed(&mut t, &mut pr, "\x1b]133;A\x07$ ok\x1b]133;B\x07\x1b]133;C\x07\r\noutput1\r\n\x1b]133;D;0\x07");
        feed(&mut t, &mut pr, "\x1b]133;A\x07$ ko\x1b]133;B\x07\x1b]133;C\x07\r\nerror\r\n\x1b]133;D;1\x07");
        feed(&mut t, &mut pr, "\x1b]133;A\x07$ long\x1b]133;B\x07\x1b]133;C\x07\r\nrunning\r\n");
        let strip = Px::new(0, 0, 6, (p.ch * 12) as i32);
        let content = Px::new(6, 0, (p.cw * 40) as i32, strip.h);
        let mut f = Frame::new((strip.w + content.w) as usize, strip.h as usize);
        f.fill(Px::new(0, 0, f.w as i32, f.h as i32), Rgb(0, 0, 0), 255);
        draw_block_gutter(&mut f, &mut p, &t, &BlockBook::new(), None, strip, content, 0, false, Rgb(128, 128, 128));
        // colours met in the middle of the strip, top to bottom
        let mut seen: Vec<u32> = Vec::new();
        for y in 0..f.h {
            let px = f.pix[y * f.w + 3];
            if seen.last() != Some(&px) {
                seen.push(px);
            }
        }
        let rgb = |c: Rgb| 0xff00_0000 | (u32::from(c.0) << 16) | (u32::from(c.1) << 8) | u32::from(c.2);
        for want in [colour(Gutter::Success), colour(Gutter::Failure), colour(Gutter::Running)] {
            assert!(seen.contains(&rgb(want)), "colour {want:?} missing: {seen:x?}");
        }
        let pos = |c: Rgb| seen.iter().position(|x| *x == rgb(c)).unwrap();
        assert!(pos(colour(Gutter::Success)) < pos(colour(Gutter::Failure)) && pos(colour(Gutter::Failure)) < pos(colour(Gutter::Running)));
        if let Ok(path) = std::env::var("TERMIRA_TEST_PPM") {
            std::fs::write(path, f.to_ppm()).unwrap();
        }
    }

    /// Folding output replaces it with a marker and moves what follows up; the mouse finds the real line again.
    #[test]
    fn folded_output_is_replaced_by_a_placeholder() {
        let mut t = Term::new(Config::default(), &Sz(40, 12), VoidListener);
        let mut pr: Processor<StdSyncHandler> = Processor::new();
        let text = "\x1b]133;A\x07$ ls\x1b]133;B\x07\x1b]133;C\x07\r\na\r\nb\r\nc\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ next\x1b]133;B\x07";
        pr.advance(&mut t, text.as_bytes());
        let mut book = BlockBook::new();
        assert!(fold_rows(&t, &book).is_none(), "nothing is folded at the start");
        let id = Blocks::new(&t).commands().next().unwrap().id;
        book.set_folded(id, true);
        let rows = fold_rows(&t, &book).expect("fold");
        assert_eq!(&rows[..6], &[RowFold::Keep, RowFold::Placeholder(3), RowFold::Hidden, RowFold::Hidden, RowFold::Keep, RowFold::Keep]);
        // displayed lines 0, 1, 2 -> real lines 0, 1, 4 (the hidden output is skipped)
        assert_eq!((real_row(&rows, 0), real_row(&rows, 1), real_row(&rows, 2)), (0, 1, 4));
        book.set_folded(id, false);
        assert!(fold_rows(&t, &book).is_none());
    }
}
