//! Damage-tracked software rendering of a pane.
//!
//! [`RowCache`] keeps the pixels of a pane (without the overlays that cover the whole pane) between frames, plus a fingerprint of every
//! grid row. On the next frame only the rows whose fingerprint changed are repainted, together with their two neighbours (a glyph never
//! reaches further than one row, see `row_clip` in `term.rs`); the rest is copied from the cache. The result is pixel-identical to
//! [`draw_term`](super::draw_term), which the tests below prove on random edits.
//!
//! Translucent panes (the fill blends over what is under them) keep, besides the composed layer, a copy of the backdrop they were drawn over: a
//! band is repainted when its fingerprint changed or when the backdrop under it differs, and it is composed in a scratch frame that starts
//! as that backdrop, so the operations on every pixel are the same, in the same order, as in a full repaint. A background image is
//! sampled at the window position (`origin`) and only the rectangle of the repainted rows is blitted. An enlarged text block (OSC 66)
//! is a unit: its parameters and text are part of the fingerprint of every row it covers, and it is drawn clipped to the repainted band.
//! Only recorded GPU frames are always drawn in full (and the cache dropped).

use termira_config::Theme;
use termira_term::grid::Dimensions;
use termira_term::index::Line;
use termira_term::term::{Term, TermMode};
use termira_term::vte::ansi::Color;

use super::term::{draw_term_core, draw_term_finish};
use super::{Frame, PaneStyle, Painter, Px};

/// Small, fast, non-cryptographic 64-bit hash (multiply and fold).
#[derive(Clone, Copy)]
struct Fp(u64);

impl Fp {
    const SEED: Fp = Fp(0x9e37_79b9_7f4a_7c15);
    #[inline]
    fn add(&mut self, v: u64) {
        self.0 = (self.0 ^ v).wrapping_mul(0x517c_c1b7_2722_0a95);
        self.0 ^= self.0 >> 29;
    }
    fn color(&mut self, c: Color) {
        match c {
            Color::Named(n) => self.add(n as u64),
            Color::Spec(r) => self.add(1 << 32 | (r.r as u64) << 16 | (r.g as u64) << 8 | r.b as u64),
            Color::Indexed(i) => self.add(2 << 32 | i as u64),
        }
    }
}

/// Persistent pixels and row fingerprints of one pane.
#[derive(Default)]
pub struct RowCache {
    /// Everything that is not a row: geometry, fonts, theme, options. A change repaints the whole pane.
    key: Option<u64>,
    theme: Option<Theme>,
    rows: Vec<u64>,
    /// The pane as `draw_term_core` leaves it, `w` x `h` pixels, origin at the top left of the pane.
    layer: Option<Frame>,
    scratch: Option<Frame>,
    /// Translucent panes: the frame pixels under the pane (pane-sized, origin at the pane's top left) as of the last frame.
    backdrop: Vec<u32>,
    /// Rows painted by the last frame (for the benchmark and the tests).
    pub last_painted: usize,
}

impl RowCache {
    /// Forget everything: the next frame repaints the whole pane.
    pub fn invalidate(&mut self) {
        self.key = None;
        self.theme = None;
        self.rows.clear();
        self.backdrop.clear();
    }
}

fn global_key<T: termira_term::event::EventListener>(f: &Frame, term: &Term<T>, p: &Painter, area: Px, st: &PaneStyle<'_>) -> u64 {
    let content = term.renderable_content();
    let mut h = Fp::SEED;
    for v in [
        area.w as u64,
        area.h as u64,
        st.padding as u64,
        p.cw as u64,
        p.ch as u64,
        p.ascent as u64,
        p.px.to_bits() as u64,
        p.line_height.to_bits() as u64,
        p.cache.generation,
        st.min_contrast.to_bits() as u64,
        st.bold_is_bright as u64,
        st.focused as u64,
        st.opacity as u64,
        st.opacity_cells as u64,
        st.bg.map_or(0, |l| l.id),
        st.cursor_on as u64,
        st.hoff as u64,
        content.display_offset as u64,
        term.screen_lines() as u64,
        term.columns() as u64,
        content.mode.bits() as u64,
        content.cursor.shape as u64,
        st.cursor_shape.map_or(99, |s| s as u64),
    ] {
        h.add(v);
    }
    if st.opacity < 255 || st.bg.is_some() {
        // Backdrop and window-sized image depend on where the pane is and on the frame.
        for v in [area.x as u64, area.y as u64, f.w as u64, f.h as u64] {
            h.add(v);
        }
    }
    for b in p.fonts.family.bytes() {
        h.add(b as u64);
    }
    let (t, c) = term.extra_cursor_colors();
    for b in format!("{t:?}{c:?}").bytes() {
        h.add(b as u64);
    }
    for i in 0..termira_term::term::color::COUNT {
        match content.colors[i] {
            Some(r) => h.add(1 << 32 | (r.r as u64) << 16 | (r.g as u64) << 8 | r.b as u64),
            None => h.add(0),
        }
    }
    h.0
}

/// One fingerprint per viewport row: the cells and everything drawn over them in that row.
fn row_fingerprints<T: termira_term::event::EventListener>(term: &Term<T>, st: &PaneStyle<'_>) -> Vec<u64> {
    let content = term.renderable_content();
    let offset = content.display_offset as i32;
    let rows = term.screen_lines() as i32;
    let mut fp = vec![Fp::SEED; rows as usize];
    for cell in content.display_iter {
        let row = cell.point.line.0 + offset;
        if row < 0 || row >= rows {
            continue;
        }
        let h = &mut fp[row as usize];
        h.add(cell.c as u64 | (cell.flags.bits() as u64) << 32);
        h.color(cell.fg);
        h.color(cell.bg);
        if let Some(z) = cell.zerowidth() {
            for c in z {
                h.add(*c as u64 | 1 << 40);
            }
        }
        if offset == 0
            && cell.point.line.0 >= 0
            && let Some(code) = term.extra_cursor(cell.point.line.0 as usize, cell.point.column.0)
        {
            h.add(0xe000 | (cell.point.column.0 as u64) << 16 | (code as u64) << 8);
        }
    }
    // Enlarged text: each block is a unit, hashed into every row it covers.
    for vb in term.sized_visible() {
        let b = &vb.block;
        let mut u = Fp::SEED;
        for v in [vb.line as i64 as u64, b.col as u64, b.cols as u64, b.rows as u64, b.scale as u64, b.n as u64, b.d as u64, b.v as u64, b.h as u64] {
            u.add(v);
        }
        for c in b.text.chars() {
            u.add(c as u64);
        }
        for r in vb.line.max(0)..(vb.line + b.rows as i32).min(rows) {
            fp[r as usize].add(0x5126_0000 ^ u.0);
        }
    }
    for r in 0..rows {
        let line = r - offset;
        let h = &mut fp[r as usize];
        h.add(term.grid()[Line(line)].line_size as u64 | 1 << 50);
        if let Some(s) = content.selection
            && s.start.line.0 <= line
            && s.end.line.0 >= line
        {
            h.add(0x5e1 ^ (s.start.line.0 as u64) << 8 ^ (s.start.column.0 as u64) << 24 ^ (s.end.line.0 as u64) << 32 ^ (s.end.column.0 as u64) << 48 ^ s.is_block as u64);
        }
        if offset == 0 && content.cursor.point.line.0 == line && content.mode.contains(TermMode::SHOW_CURSOR) {
            h.add(0xc0 | (content.cursor.point.column.0 as u64) << 16);
        }
        if content.mode.contains(TermMode::VI) && term.vi_mode_cursor.point.line.0 == line {
            h.add(0x71 | (term.vi_mode_cursor.point.column.0 as u64) << 16);
        }
        for (i, m) in st.matches.iter().enumerate() {
            if m.start.line.0 <= line && m.end.line.0 >= line {
                h.add(0xaa ^ (m.start.column.0 as u64) << 8 ^ (m.end.column.0 as u64) << 24 ^ (m.start.line.0 as u64) << 40 ^ (m.end.line.0 as u64) << 52 ^ (st.current_match == Some(i)) as u64);
            }
        }
        for (m, fg, bg) in st.marks {
            if m.start.line.0 <= line && m.end.line.0 >= line {
                h.add(0xbb ^ (m.start.column.0 as u64) << 8 ^ (m.end.column.0 as u64) << 24 ^ (m.start.line.0 as u64) << 40 ^ (m.end.line.0 as u64) << 52);
                h.add((fg.0 as u64) << 16 | (fg.1 as u64) << 8 | fg.2 as u64);
                h.add((bg.0 as u64) << 16 | (bg.1 as u64) << 8 | bg.2 as u64);
            }
        }
        for (i, hint) in st.hints.iter().enumerate() {
            if hint.start.line.0 <= line && hint.end.line.0 >= line {
                h.add(0xcc ^ (hint.start.column.0 as u64) << 8 ^ (hint.end.column.0 as u64) << 24 ^ (hint.start.line.0 as u64) << 40 ^ (hint.end.line.0 as u64) << 52 ^ ((st.hovered_hint == Some(i)) as u64) << 63);
            }
        }
    }
    fp.into_iter().map(|h| h.0).collect()
}

/// Draw the pane like [`draw_term`](super::draw_term), repainting only the rows that changed since the previous call with the same `cache`.
/// Returns the number of rows repainted (the pane's row count when everything was redrawn).
pub fn draw_term_cached<T: termira_term::event::EventListener>(f: &mut Frame, p: &mut Painter, term: &Term<T>, area: Px, st: &PaneStyle<'_>, cache: &mut RowCache) -> usize {
    let rows = term.screen_lines();
    let cacheable = !f.recording && area.w > 0 && area.h > 0 && rows > 0;
    if !cacheable {
        cache.invalidate();
        super::draw_term(f, p, term, area, st);
        cache.last_painted = rows;
        return rows;
    }
    let (w, h) = (area.w as usize, area.h as usize);
    let key = global_key(f, term, p, area, st);
    let fps = row_fingerprints(term, st);
    let layer = cache.layer.get_or_insert_with(|| Frame::new(w, h));
    layer.resize(w, h);
    let scratch = cache.scratch.get_or_insert_with(|| Frame::new(w, h));
    scratch.resize(w, h);
    let full = cache.key != Some(key) || cache.theme.as_ref() != Some(st.theme) || cache.rows.len() != rows;
    let mut need = vec![full; rows];
    if !full {
        for r in 0..rows {
            if cache.rows[r] != fps[r] {
                for n in need.iter_mut().take((r + 2).min(rows)).skip(r.saturating_sub(1)) {
                    *n = true;
                }
            }
        }
    }
    let local = Px::new(0, 0, area.w, area.h);
    let inner_y = st.padding;
    let ch = p.ch as i32;
    // Pixel rows (pane coordinates) owned by a grid row: the first also owns the top padding, the last the bottom remainder.
    let band = |r: usize| -> (usize, usize) {
        let y0 = if r == 0 { 0 } else { inner_y + r as i32 * ch };
        let y1 = if r == rows - 1 { area.h } else { inner_y + (r as i32 + 1) * ch };
        ((y0.max(0) as usize).min(h), (y1.max(0) as usize).min(h))
    };
    // Part of pane row `y` that lies in the frame: (pane x range, index of its first pixel in the frame).
    let on_frame = |y: usize| -> Option<(usize, usize, usize)> {
        let fy = area.y + y as i32;
        let (x0, x1) = ((-area.x).max(0) as usize, ((f.w as i32 - area.x).max(0) as usize).min(w));
        (fy >= 0 && (fy as usize) < f.h && x0 < x1).then(|| (x0, x1, fy as usize * f.w + (area.x + x0 as i32) as usize))
    };
    // A translucent pane depends on what is under it: a band whose backdrop changed is repainted.
    let translucent = st.opacity < 255;
    if translucent {
        cache.backdrop.resize(w * h, 0);
        for (r, dirty) in need.iter_mut().enumerate().take(rows) {
            let (y0, y1) = band(r);
            for y in y0..y1 {
                let Some((x0, x1, d)) = on_frame(y) else { continue };
                let (cur, old) = (&f.pix[d..d + (x1 - x0)], &mut cache.backdrop[y * w + x0..y * w + x1]);
                if cur != old {
                    old.copy_from_slice(cur);
                    *dirty = true;
                }
            }
        }
    }
    let mut painted = 0;
    let mut r = 0;
    while r < rows {
        if !need[r] {
            r += 1;
            continue;
        }
        let lo = r;
        while r < rows && need[r] {
            r += 1;
        }
        let hi = r - 1;
        painted += hi - lo + 1;
        let (y0, y1) = (band(lo).0, band(hi).1);
        if translucent {
            // The band starts as the backdrop, as the frame does in a full repaint.
            for y in y0..y1 {
                if let Some((x0, x1, d)) = on_frame(y) {
                    scratch.pix[y * w + x0..y * w + x1].copy_from_slice(&f.pix[d..d + (x1 - x0)]);
                }
            }
        }
        draw_term_core(scratch, p, term, local, st, Some((lo as i32, hi as i32)), (area.x, area.y));
        layer.pix[y0 * w..y1 * w].copy_from_slice(&scratch.pix[y0 * w..y1 * w]);
    }
    cache.key = Some(key);
    cache.theme = Some(st.theme.clone());
    cache.rows = fps;
    cache.last_painted = painted;
    // Layer to frame (opaque: a plain copy), then the overlays that cover the whole pane.
    for y in 0..h {
        if let Some((x0, x1, d)) = on_frame(y) {
            f.pix[d..d + (x1 - x0)].copy_from_slice(&layer.pix[y * w + x0..y * w + x1]);
        }
    }
    draw_term_finish(f, term, area, st, p.cw as i32);
    painted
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

    fn style(th: &Theme) -> PaneStyle<'_> {
        PaneStyle {
            theme: th, opacity: 255, opacity_cells: false, min_contrast: 1.0, bold_is_bright: false, focused: true, cursor_on: true, cursor_shape: None,
            dim: 0.0, padding: 3, matches: &[], marks: &[], current_match: None, hints: &[], hovered_hint: None, flash: false, scrollbar: false, hoff: 0, bg: None,
        }
    }

    /// Tiny deterministic generator (xorshift), so that the "random" edits are the same on every run.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % n
        }
    }

    /// Frame drawn in full on a dirty frame, compared with the cached drawing on an equally dirty frame.
    fn same_pixels(p: &mut Painter, t: &Term<VoidListener>, area: Px, st: &PaneStyle<'_>, cache: &mut RowCache) -> usize {
        same_pixels_seed(p, t, area, st, cache, 1)
    }

    /// Like `same_pixels`; `seed` changes the content of the frame under the pane (what a translucent pane lets through).
    fn same_pixels_seed(p: &mut Painter, t: &Term<VoidListener>, area: Px, st: &PaneStyle<'_>, cache: &mut RowCache, seed: u32) -> usize {
        let (fw, fh) = (area.w as usize + 20, area.h as usize + 20);
        let mut full = Frame::new(fw, fh);
        let mut cached = Frame::new(fw, fh);
        for (i, px) in full.pix.iter_mut().enumerate() {
            *px = 0xff00_0000 | (i as u32).wrapping_mul(2654435761).wrapping_add(seed.wrapping_mul(40503)) & 0xffffff;
        }
        cached.pix.copy_from_slice(&full.pix);
        let area = Px::new(area.x + 7, area.y + 5, area.w, area.h);
        super::super::draw_term(&mut full, p, t, area, st);
        let n = draw_term_cached(&mut cached, p, t, area, st, cache);
        assert!(full.pix == cached.pix, "the cached frame differs from the full repaint");
        n
    }

    #[test]
    fn cached_drawing_is_pixel_identical_to_a_full_repaint() {
        let Ok(mut p) = Painter::new("monospace", 12.0, 11.0, 1.0, 1.0) else { return };
        let (cols, rows) = (40usize, 16usize);
        let mut t = Term::new(Config::default(), &Sz(cols, rows), VoidListener);
        let mut pr: Processor<StdSyncHandler> = Processor::new();
        let th = termira_config::theme::builtin("default-dark").unwrap();
        let area = Px::new(0, 0, (p.cw as usize * cols) as i32 + 6, (p.ch as usize * rows) as i32 + 6);
        let st = style(&th);
        let mut cache = RowCache::default();
        let mut rng = Rng(0x1234_5678_9abc_def1);
        let samples = ["gjpqy|Ég", "WWWWWWW", "\x1b[7mrev\x1b[0m", "\x1b[1;4;38;5;196mbold\x1b[0m", "日本語", "\x1b[48;5;22m   \x1b[0m", "e\u{301}", "->=>!=", "\x1b[9mstrike\x1b[0m", "\x1b[4:3mcurl\x1b[0m"];
        same_pixels(&mut p, &t, area, &st, &mut cache);
        let mut repainted_less = 0;
        for step in 0..120 {
            let row = rng.next(rows as u64) + 1;
            let col = rng.next(cols as u64 - 8) + 1;
            let s = samples[rng.next(samples.len() as u64) as usize].replace("\\x1b", "\x1b");
            let cmd = format!("\x1b[{row};{col}H{s}");
            pr.advance(&mut t, cmd.as_bytes());
            if step % 17 == 5 {
                pr.advance(&mut t, b"\x1b#6"); // double-width line
            }
            if step % 23 == 7 {
                pr.advance(&mut t, b"\x1b[3;1H\x1bM"); // reverse index: scrolls
            }
            let n = same_pixels(&mut p, &t, area, &st, &mut cache);
            if n < rows {
                repainted_less += 1;
            }
        }
        assert!(repainted_less > 100, "the cache must skip rows most of the time: {repainted_less}/120");
    }

    #[test]
    fn overlays_options_and_scrolling_stay_identical() {
        let Ok(mut p) = Painter::new("monospace", 12.0, 11.0, 1.0, 1.0) else { return };
        let (cols, rows) = (30usize, 10usize);
        let mut t = Term::new(Config::default(), &Sz(cols, rows), VoidListener);
        let mut pr: Processor<StdSyncHandler> = Processor::new();
        for i in 0..40 {
            pr.advance(&mut t, format!("line {i} gjpqy hello\r\n").as_bytes());
        }
        let th = termira_config::theme::builtin("default-dark").unwrap();
        let area = Px::new(0, 0, (p.cw as usize * cols) as i32 + 6, (p.ch as usize * rows) as i32 + 6);
        let mut cache = RowCache::default();
        let st = style(&th);
        same_pixels(&mut p, &t, area, &st, &mut cache);
        let n = same_pixels(&mut p, &t, area, &st, &mut cache);
        assert_eq!(n, 0, "an unchanged pane repaints nothing");
        // Cursor blink, focus, dimming, flash, scrollbar: whole-pane options.
        let mut st2 = style(&th);
        st2.cursor_on = false;
        same_pixels(&mut p, &t, area, &st2, &mut cache);
        st2.focused = false;
        st2.dim = 0.4;
        st2.flash = true;
        st2.scrollbar = true;
        same_pixels(&mut p, &t, area, &st2, &mut cache);
        // Scrolling back in the history.
        t.scroll_display(termira_term::grid::Scroll::Delta(5));
        same_pixels(&mut p, &t, area, &st, &mut cache);
        t.scroll_display(termira_term::grid::Scroll::Delta(1));
        same_pixels(&mut p, &t, area, &st, &mut cache);
        // Theme change.
        let other = termira_config::theme::builtin("default-light").unwrap_or_else(|| th.clone());
        same_pixels(&mut p, &t, area, &style(&other), &mut cache);
        // Translucent panes: still identical (the first frame with a new opacity repaints everything).
        let mut st3 = style(&th);
        st3.opacity = 200;
        let n = same_pixels(&mut p, &t, area, &st3, &mut cache);
        assert_eq!(n, rows);
    }

    #[test]
    fn a_translucent_pane_is_incremental_and_follows_its_backdrop() {
        let Ok(mut p) = Painter::new("monospace", 12.0, 11.0, 1.0, 1.0) else { return };
        let (cols, rows) = (40usize, 16usize);
        let mut t = Term::new(Config::default(), &Sz(cols, rows), VoidListener);
        let mut pr: Processor<StdSyncHandler> = Processor::new();
        let th = termira_config::theme::builtin("default-dark").unwrap();
        let area = Px::new(0, 0, (p.cw as usize * cols) as i32 + 6, (p.ch as usize * rows) as i32 + 6);
        let mut st = style(&th);
        st.opacity = 190;
        let mut cache = RowCache::default();
        let mut rng = Rng(0xfeed_f00d_1234_5678);
        same_pixels_seed(&mut p, &t, area, &st, &mut cache, 1);
        assert_eq!(same_pixels_seed(&mut p, &t, area, &st, &mut cache, 1), 0, "same backdrop, same text: nothing to repaint");
        let mut skipped = 0;
        for step in 0..60 {
            let cmd = format!("\x1b[{};{}Hgjpqy{}", rng.next(rows as u64) + 1, rng.next(cols as u64 - 8) + 1, step);
            pr.advance(&mut t, cmd.as_bytes());
            let n = same_pixels_seed(&mut p, &t, area, &st, &mut cache, 1);
            if n < rows {
                skipped += 1;
            }
        }
        assert!(skipped > 50, "a translucent pane must skip rows too: {skipped}/60");
        // Another frame under the pane: everything it shows through changes.
        assert_eq!(same_pixels_seed(&mut p, &t, area, &st, &mut cache, 2), rows);
        assert_eq!(same_pixels_seed(&mut p, &t, area, &st, &mut cache, 2), 0);
        // A scroll and a different opacity.
        pr.advance(&mut t, b"\x1b[3;1H\x1bM");
        same_pixels_seed(&mut p, &t, area, &st, &mut cache, 2);
        st.opacity = 120;
        same_pixels_seed(&mut p, &t, area, &st, &mut cache, 2);
    }

    #[test]
    fn a_pane_with_a_background_image_is_incremental_and_identical() {
        let Ok(mut p) = Painter::new("monospace", 12.0, 11.0, 1.0, 1.0) else { return };
        let (cols, rows) = (40usize, 16usize);
        let mut t = Term::new(Config::default(), &Sz(cols, rows), VoidListener);
        let mut pr: Processor<StdSyncHandler> = Processor::new();
        let th = termira_config::theme::builtin("default-dark").unwrap();
        let area = Px::new(0, 0, (p.cw as usize * cols) as i32 + 6, (p.ch as usize * rows) as i32 + 6);
        let (iw, ih) = (area.w as usize + 20, area.h as usize + 20);
        let rgb: Vec<u8> = (0..iw * ih).flat_map(|i| [(i % iw) as u8, (i / iw) as u8, ((i % iw) ^ (i / iw)) as u8]).collect();
        let layer = super::super::BgLayer::new(iw, ih, rgb);
        let mut cache = RowCache::default();
        let mut rng = Rng(0x0bad_cafe_dead_beef);
        for opacity in [255u8, 170] {
            let mut st = style(&th);
            st.bg = Some(&layer);
            st.opacity = opacity;
            same_pixels(&mut p, &t, area, &st, &mut cache);
            assert_eq!(same_pixels(&mut p, &t, area, &st, &mut cache), 0, "unchanged: nothing to repaint (opacity {opacity})");
            let mut skipped = 0;
            for step in 0..40 {
                let cmd = format!("\x1b[{};{}Hgjpqy{}", rng.next(rows as u64) + 1, rng.next(cols as u64 - 8) + 1, step);
                pr.advance(&mut t, cmd.as_bytes());
                if step % 11 == 4 {
                    pr.advance(&mut t, b"\x1b[2;1H\x1bM");
                }
                if same_pixels(&mut p, &t, area, &st, &mut cache) < rows {
                    skipped += 1;
                }
            }
            assert!(skipped > 30, "rows must be skipped with a background image too: {skipped}/40 (opacity {opacity})");
        }
    }

    #[test]
    fn enlarged_text_is_incremental_and_identical() {
        let Ok(mut p) = Painter::new("monospace", 12.0, 11.0, 1.0, 1.0) else { return };
        let (cols, rows) = (40usize, 16usize);
        let mut t = Term::new(Config::default(), &Sz(cols, rows), VoidListener);
        let mut pr: Processor<StdSyncHandler> = Processor::new();
        let th = termira_config::theme::builtin("default-dark").unwrap();
        let area = Px::new(0, 0, (p.cw as usize * cols) as i32 + 6, (p.ch as usize * rows) as i32 + 6);
        let st = style(&th);
        let mut cache = RowCache::default();
        same_pixels(&mut p, &t, area, &st, &mut cache);
        pr.advance(&mut t, b"\x1b[4;5H\x1b]66;s=2;Big\x07\x1b[9;2Hplain\x1b[11;3H\x1b]66;s=3;W\x07");
        let n = same_pixels(&mut p, &t, area, &st, &mut cache);
        assert!(n >= 1);
        assert_eq!(same_pixels(&mut p, &t, area, &st, &mut cache), 0, "unchanged enlarged text: nothing to repaint");
        // Editing a row away from the blocks repaints only a few rows (not the whole pane).
        pr.advance(&mut t, b"\x1b[15;1Hhello");
        let n = same_pixels(&mut p, &t, area, &st, &mut cache);
        // The old and the new cursor rows (with their neighbours) are repainted too.
        assert!(n <= rows / 2, "repainted {n} rows");
        // Editing under a block, replacing it, scrolling and clearing.
        pr.advance(&mut t, b"\x1b[5;5Hxx");
        same_pixels(&mut p, &t, area, &st, &mut cache);
        pr.advance(&mut t, b"\x1b[4;5H\x1b]66;s=2;Cat\x07");
        same_pixels(&mut p, &t, area, &st, &mut cache);
        pr.advance(&mut t, b"\x1b[2;1H\x1bM\x1b[2;1H\x1bM");
        same_pixels(&mut p, &t, area, &st, &mut cache);
        pr.advance(&mut t, b"\x1b[2J");
        same_pixels(&mut p, &t, area, &st, &mut cache);
    }

    #[test]
    fn matches_marks_hints_and_selection_follow() {
        let Ok(mut p) = Painter::new("monospace", 12.0, 11.0, 1.0, 1.0) else { return };
        let (cols, rows) = (30usize, 8usize);
        let mut t = Term::new(Config::default(), &Sz(cols, rows), VoidListener);
        let mut pr: Processor<StdSyncHandler> = Processor::new();
        pr.advance(&mut t, b"alpha beta\r\ngamma delta\r\nepsilon https://x.org\r\n");
        let th = termira_config::theme::builtin("default-dark").unwrap();
        let area = Px::new(0, 0, (p.cw as usize * cols) as i32 + 6, (p.ch as usize * rows) as i32 + 6);
        let mut cache = RowCache::default();
        let pt = |l: i32, c: usize| termira_term::index::Point::new(Line(l), termira_term::index::Column(c));
        let m = termira_term::search::Match { start: pt(1, 0), end: pt(1, 4) };
        let ms = [m];
        let mut st = style(&th);
        same_pixels(&mut p, &t, area, &st, &mut cache);
        st.matches = &ms;
        st.current_match = Some(0);
        let n = same_pixels(&mut p, &t, area, &st, &mut cache);
        assert!(n <= 3, "only the row of the match and its neighbours: {n}");
        let marks = [(termira_term::search::Match { start: pt(0, 0), end: pt(0, 2) }, termira_config::theme::Rgb(255, 0, 0), termira_config::theme::Rgb(0, 0, 255))];
        st.marks = &marks;
        same_pixels(&mut p, &t, area, &st, &mut cache);
        st.matches = &[];
        same_pixels(&mut p, &t, area, &st, &mut cache);
    }

    /// Timing of the cached renderer against a full repaint (200x50 screen, `docs/PERF.md`).
    /// `cargo test --release -p termira damage_frame_time -- --nocapture`
    #[test]
    fn damage_frame_time() {
        let Ok(mut p) = Painter::new("monospace", 12.0, 11.0, 1.0, 1.0) else { return };
        let (cols, rows) = (200usize, 50usize);
        let mut t = Term::new(Config::default(), &Sz(cols, rows), VoidListener);
        let mut pr: Processor<StdSyncHandler> = Processor::new();
        let mut text = String::new();
        for r in 0..rows {
            text.push_str(&format!("\x1b[{};1H", r + 1));
            for c in 0..cols {
                text.push_str(&format!("\x1b[38;5;{}m{}", (r * 7 + c) % 256, (b'a' + ((r + c) % 26) as u8) as char));
            }
        }
        pr.advance(&mut t, text.as_bytes());
        let th = termira_config::theme::builtin("default-dark").unwrap();
        let area = Px::new(0, 0, (p.cw as usize * cols) as i32, (p.ch as usize * rows) as i32);
        let mut f = Frame::new(area.w as usize, area.h as usize);
        let mut st = style(&th);
        st.padding = 0;
        st.cursor_on = false;
        super::super::draw_term(&mut f, &mut p, &t, area, &st);
        let n = 60u32;
        let start = std::time::Instant::now();
        for _ in 0..n {
            super::super::draw_term(&mut f, &mut p, &t, area, &st);
        }
        let full = start.elapsed() / n;
        let mut cache = RowCache::default();
        draw_term_cached(&mut f, &mut p, &t, area, &st, &mut cache);
        let start = std::time::Instant::now();
        for _ in 0..n {
            draw_term_cached(&mut f, &mut p, &t, area, &st, &mut cache);
        }
        let idle = start.elapsed() / n;
        // One line typed per frame (the common case).
        let start = std::time::Instant::now();
        for i in 0..n {
            pr.advance(&mut t, format!("\x1b[25;{}Hx", 1 + i % 150).as_bytes());
            draw_term_cached(&mut f, &mut p, &t, area, &st, &mut cache);
        }
        let typing = start.elapsed() / n;
        // Scrolling: every row changes.
        let start = std::time::Instant::now();
        for _ in 0..n {
            pr.advance(&mut t, b"\x1b[50;1H\n");
            draw_term_cached(&mut f, &mut p, &t, area, &st, &mut cache);
        }
        let scroll = start.elapsed() / n;
        eprintln!("full repaint {full:?}, cached unchanged {idle:?}, cached one row typed {typing:?}, cached scrolling {scroll:?}");
    }
}
