//! Drawing a terminal grid: colours, cursor, selection, search, scrollbar.

use termira_config::theme::Rgb as TRgb;
use termira_config::Theme;
use termira_term::grid::Dimensions;
use termira_term::index::{Column, Line, Point};
use termira_term::search::Match;
use termira_term::term::cell::Flags;
use termira_term::term::multicursor::ExtraColor;
use termira_term::term::{Term, TermMode};
use termira_term::vte::ansi::{Color, CursorShape, NamedColor};

use crate::font::Style;
use super::{Frame, Painter, Px};

/// How a pane should be drawn.
pub struct PaneStyle<'a> {
    pub theme: &'a Theme,
    pub opacity: u8,
    /// Cells with an explicit background follow `opacity` too (`opacity_cells`).
    pub opacity_cells: bool,
    pub min_contrast: f32,
    pub bold_is_bright: bool,
    pub focused: bool,
    pub cursor_on: bool,
    pub cursor_shape: Option<CursorShape>,
    pub dim: f32,
    pub padding: i32,
    pub matches: &'a [Match],
    /// Trigger highlights: (region, foreground, background).
    pub marks: &'a [(Match, TRgb, TRgb)],
    pub current_match: Option<usize>,
    pub hints: &'a [termira_term::hints::Hint],
    pub hovered_hint: Option<usize>,
    pub flash: bool,
    pub scrollbar: bool,
    /// First visible column (no-wrap view, `toggle-horizontal-scroll`); 0 in a normal pane.
    pub hoff: usize,
    /// Background image under the default background (software rendering only).
    pub bg: Option<&'a super::BgLayer>,
}

pub fn resolve(c: Color, term_colors: &termira_term::term::color::Colors, th: &Theme, bold_bright: bool, bold: bool) -> TRgb {
    let from_rgb = |r: termira_term::vte::ansi::Rgb| TRgb(r.r, r.g, r.b);
    match c {
        Color::Spec(r) => from_rgb(r),
        Color::Indexed(i) => {
            let i = if bold_bright && bold && i < 8 { i + 8 } else { i };
            match term_colors[i as usize] {
                Some(r) => from_rgb(r),
                None => th.indexed(i),
            }
        }
        Color::Named(n) => {
            let idx = n as usize;
            if let Some(r) = term_colors[idx] {
                return from_rgb(r);
            }
            match n {
                NamedColor::Foreground | NamedColor::BrightForeground => th.foreground,
                NamedColor::Background => th.background,
                NamedColor::Cursor => th.cursor,
                NamedColor::DimForeground => th.foreground.mix(th.background, 0.4),
                _ if idx < 8 => th.indexed(if bold_bright && bold { idx as u8 + 8 } else { idx as u8 }),
                _ if idx < 16 => th.indexed(idx as u8),
                // Dim colours 259..=266
                _ => th.indexed((idx - 259) as u8).mix(th.background, 0.4),
            }
        }
    }
}

fn underline_cell(f: &mut Frame, x: i32, y: i32, w: i32, h: i32, asc: i32, flags: Flags, c: TRgb, clip: Px) {
    let thick = (h / 16).max(1);
    let uy = (y + asc + 1 + thick).min(y + h - thick);
    if flags.contains(Flags::DOUBLE_UNDERLINE) {
        f.fill(Px::new(x, uy, w, thick), c, 255);
        f.fill(Px::new(x, uy - thick * 2, w, thick), c, 255);
    } else if flags.contains(Flags::UNDERCURL) {
        for i in 0..w {
            let off = ((i as f32 / w as f32 * std::f32::consts::TAU).sin() * thick as f32 * 0.9).round() as i32;
            f.fill(Px::new(x + i, uy + off - thick / 2, 1, thick), c, 255);
        }
    } else if flags.contains(Flags::DOTTED_UNDERLINE) {
        let mut i = 0;
        while i < w {
            f.fill(Px::new(x + i, uy, thick.min(w - i), thick), c, 255);
            i += thick * 2;
        }
    } else if flags.contains(Flags::DASHED_UNDERLINE) {
        let mut i = 0;
        while i < w {
            f.fill(Px::new(x + i, uy, (thick * 3).min(w - i), thick), c, 255);
            i += thick * 5;
        }
    } else {
        f.fill(Px::new(x, uy, w, thick), c, 255);
    }
    let _ = clip;
}

/// Draw the terminal grid into `area`. Returns the number of columns and rows that fit.
pub fn draw_term<T: termira_term::event::EventListener>(f: &mut Frame, p: &mut Painter, term: &Term<T>, area: Px, st: &PaneStyle<'_>) {
    draw_term_core(f, p, term, area, st, None, (0, 0));
    draw_term_finish(f, term, area, st, p.cw as i32);
}

/// Vertical extent of the clip of a glyph drawn in the cell row starting at `y`: the pane clip, limited to one row above and below, so that
/// a row can only disturb its two neighbours (the damage-tracked renderer relies on this, see `damage.rs`).
fn row_clip(inner: Px, y: i32, ch: i32) -> Px {
    let y0 = inner.y.max(y - ch);
    let y1 = (inner.y + inner.h).min(y + 2 * ch);
    Px::new(inner.x, y0, inner.w, (y1 - y0).max(0))
}

/// The grid, without the overlays that cover the whole pane (dimming, bell flash, scrollbars).
/// `bands` = `Some((lo, hi))` paints only the pixel bands of rows `lo..=hi` (band 0 also owns the top padding, the last band the
/// bottom remainder), reading the cells of the rows `lo-1..=hi+1`; the rest of `f` is left untouched or garbage-written by those neighbour rows.
pub(super) fn draw_term_core<T: termira_term::event::EventListener>(f: &mut Frame, p: &mut Painter, term: &Term<T>, area: Px, st: &PaneStyle<'_>, bands: Option<(i32, i32)>, origin: (i32, i32)) {
    let th = st.theme;
    let (cw, ch, asc) = (p.cw as i32, p.ch as i32, p.ascent);
    let inner = Px::new(area.x + st.padding, area.y + st.padding, area.w - st.padding * 2, area.h - st.padding * 2);
    let default_bg = th.background;
    let rows = term.screen_lines() as i32;
    // Rows whose cells are read, and rows whose bands are painted.
    let (src_lo, src_hi, band_lo, band_hi) = match bands {
        Some((lo, hi)) => ((lo - 1).max(0), (hi + 1).min(rows - 1), lo, hi),
        None => (0, rows - 1, 0, rows - 1),
    };
    let in_src = |r: i32| r >= src_lo && r <= src_hi;
    let in_band = |r: i32| r >= band_lo && r <= band_hi;
    // `origin`: position of `area` in the window (the background image is window-sized); (0, 0) when `f` is the window itself.
    let mut band_rect = None;
    if bands.is_none() {
        f.fill(area, default_bg, st.opacity);
        if let Some(l) = st.bg {
            if origin == (0, 0) {
                // The window itself, possibly a recorded GPU frame: `blit_layer` records the image for the GPU.
                f.blit_layer(area, l, st.opacity);
            } else {
                f.blit_layer_off(area, l, st.opacity, origin.0, origin.1);
            }
        }
    } else {
        let y0 = if band_lo == 0 { area.y } else { inner.y + band_lo * ch };
        let y1 = if band_hi == rows - 1 { area.y + area.h } else { inner.y + (band_hi + 1) * ch };
        let r = Px::new(area.x, y0, area.w, y1 - y0);
        f.fill(r, default_bg, st.opacity);
        if let Some(l) = st.bg {
            f.blit_layer_off(r, l, st.opacity, origin.0, origin.1);
        }
        band_rect = Some(r);
    }

    let content = term.renderable_content();
    let offset = content.display_offset as i32;
    let sel = content.selection;
    let colors = content.colors;
    let cols = term.columns() as i32;
    let focused = st.focused;
    // No-wrap view: the grid may be wider than the pane; the cells are shifted left by `hoff` columns and the rest is cut off.
    let vis_cols = (inner.w / cw.max(1)).max(1);
    let hoff = (st.hoff as i32).min((cols - vis_cols).max(0));
    let ox = inner.x - hoff * cw;

    // Pre-filter matches/hints visible on screen.
    let first_line = Line(-offset);
    let last_line = Line(-offset + rows - 1);
    let vis_matches: Vec<(usize, &Match)> =
        st.matches.iter().enumerate().filter(|(_, m)| m.end.line >= first_line && m.start.line <= last_line).collect();

    let vis_marks: Vec<&(Match, TRgb, TRgb)> = st.marks.iter().filter(|(m, _, _)| m.end.line >= first_line && m.start.line <= last_line).collect();

    // Ligatures: rebuild the text of each visible line and run it through shaping.
    let mut row_text: Vec<String> = vec![String::new(); rows as usize];
    // (column, width in cells) of each character of `row_text`, for the visual order of bidirectional lines.
    let mut row_cols: Vec<Vec<(i32, i32)>> = vec![Vec::new(); rows as usize];
    for cell in term.renderable_content().display_iter {
        let row = cell.point.line.0 + offset;
        if row < 0 || row >= rows || !in_src(row) || cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
            continue;
        }
        row_text[row as usize].push(if cell.c == '\0' { ' ' } else { cell.c });
        row_cols[row as usize].push((cell.point.column.0 as i32, if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 }));
    }
    let bidi = bidi_placement(&row_text, &row_cols);
    let mut lig_start: std::collections::HashMap<(i32, usize), (usize, u16)> = std::collections::HashMap::new();
    let mut lig_cont: std::collections::HashSet<(i32, usize)> = std::collections::HashSet::new();
    for (r, text) in row_text.iter().enumerate() {
        for l in p.fonts.ligatures(text) {
            lig_start.insert((r as i32, l.col), (l.cells, l.gid));
            for k in 1..l.cells {
                lig_cont.insert((r as i32, l.col + k));
            }
        }
    }

    for cell in content.display_iter {
        let pt = cell.point;
        let row = pt.line.0 + offset;
        let col = pt.column.0 as i32;
        if row < 0 || row >= rows || !in_src(row) || col >= cols || col < hoff || col >= hoff + vis_cols {
            continue;
        }
        let flags = cell.flags;
        if flags.contains(Flags::WIDE_CHAR_SPACER) {
            continue;
        }
        let cells = if flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
        // Bidirectional line: the cell is drawn at its visual column, with the glyph mirrored when needed.
        let placed = bidi.get(&(row, col)).copied();
        let x = ox + placed.map_or(col, |p| p.0) * cw;
        let y = inner.y + row * ch;
        let cell_px = Px::new(x, y, cw * cells, ch);

        let bold = flags.contains(Flags::BOLD);
        let mut fg = resolve(cell.fg, colors, th, st.bold_is_bright, bold);
        let mut bg = resolve(cell.bg, colors, th, false, false);
        if flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if flags.contains(Flags::DIM) && !bold {
            fg = fg.mix(bg, 0.4);
        }
        let mut paint_bg = bg != default_bg || flags.contains(Flags::INVERSE);
        let mut bg_alpha = if bg == default_bg || st.opacity_cells { st.opacity } else { 255 };

        // Selection
        if sel.is_some_and(|s| s.contains(pt)) {
            bg = th.selection_bg;
            fg = th.selection_fg.unwrap_or(fg);
            paint_bg = true;
            bg_alpha = 255;
        }
        // Trigger highlights (under the search results).
        if let Some((_, mfg, mbg)) = vis_marks.iter().find(|(m, _, _)| m.contains(pt)) {
            bg = *mbg;
            fg = *mfg;
            paint_bg = true;
            bg_alpha = 255;
        }
        // Search matches
        for (i, m) in &vis_matches {
            if pt >= m.start && pt <= m.end {
                let current = st.current_match == Some(*i);
                bg = if current { TRgb(0xff, 0x9e, 0x3b) } else { TRgb(0xe6, 0xc5, 0x47) };
                fg = TRgb(0x10, 0x10, 0x10);
                paint_bg = true;
                bg_alpha = 255;
                break;
            }
        }
        let is_cursor = content.cursor.point == pt && content.mode.contains(TermMode::SHOW_CURSOR) && offset == 0;
        // Extra cursors (multiple-cursor protocol): screen cells, never the scrollback.
        let extra = if offset == 0 && pt.line.0 >= 0 { term.extra_cursor(pt.line.0 as usize, pt.column.0) } else { None };
        let (cell_fg, cell_bg) = (fg, bg);
        let mut extra_block = false;
        let mut extra_edge = None;
        if let (Some(code), true) = (extra, st.cursor_on) {
            let main = st.cursor_shape.unwrap_or(content.cursor.shape);
            let shape = match code {
                1 => CursorShape::Block,
                2 => CursorShape::Beam,
                3 => CursorShape::Underline,
                _ => main,
            };
            let shape = if !focused && shape == CursorShape::Block { CursorShape::HollowBlock } else { shape };
            let (text_c, cur_c) = term.extra_cursor_colors();
            let pick = |c: ExtraColor| match c {
                ExtraColor::Rgb(r, g, b) => Some(TRgb(r, g, b)),
                ExtraColor::Indexed(i) => Some(th.indexed(i)),
                _ => None,
            };
            // Reverse video (`Special`): the cursor takes the cell's text colour, the text takes its background.
            let cursor_col = if cur_c == ExtraColor::Special { cell_fg } else { pick(cur_c).unwrap_or(th.cursor) };
            if shape == CursorShape::Block {
                bg = cursor_col;
                // `Special` for the cursor: full reverse video; for the text alone: the text takes the cell background.
                fg = if cur_c == ExtraColor::Special || text_c == ExtraColor::Special { cell_bg } else { pick(text_c).unwrap_or(th.background) };
                paint_bg = true;
                bg_alpha = 255;
                extra_block = true;
            } else {
                extra_edge = Some((shape, cursor_col));
            }
        }
        let mut cursor_block = extra_block;
        if is_cursor && st.cursor_on && !extra_block {
            let shape = st.cursor_shape.unwrap_or(content.cursor.shape);
            let shape = if !focused && shape == CursorShape::Block { CursorShape::HollowBlock } else { shape };
            if shape == CursorShape::Block {
                bg = th.cursor;
                fg = th.background;
                paint_bg = true;
                bg_alpha = 255;
                cursor_block = true;
            }
        }
        if paint_bg {
            f.fill(cell_px, bg, bg_alpha);
        }
        if st.min_contrast > 1.0 && !flags.contains(Flags::HIDDEN) && !cursor_block {
            fg = fg.ensure_contrast(bg, st.min_contrast);
        }
        // Glyph
        let c = match placed {
            Some((_, true)) => termira_unicode::mirror(cell.c).unwrap_or(cell.c),
            _ => cell.c,
        };
        let lig = if is_cursor && st.cursor_on { None } else { lig_start.get(&(row, col as usize)).copied() };
        if let Some((n, gid)) = lig {
            if let Some(g) = p.cache.get_gid(&mut p.fonts, gid, p.px, n as u8) {
                let (gx, gy) = (x + g.left, y + asc - g.bottom - g.h as i32);
                f.blit(gx, gy, g.w, g.h, &g.data, fg, row_clip(inner, y, ch));
            }
        } else if lig_cont.contains(&(row, col as usize)) && !(is_cursor && st.cursor_on) {
            // cell covered by the ligature that starts further left
        } else if c != ' ' && c != '\0' && c != termira_gfx::placeholder::PLACEHOLDER && !flags.contains(Flags::HIDDEN) {
            let style = Style::new(bold, flags.contains(Flags::ITALIC));
            // Multi-character emoji cluster: a single colour glyph when the emoji font has one.
            let cluster = cell.zerowidth().filter(|_| termira_unicode::grapheme::props(c).ext_pict || ('\u{1F1E6}'..='\u{1F1FF}').contains(&c)).map(|extra| {
                let mut t = String::from(c);
                t.extend(extra.iter());
                t
            });
            let emoji = cluster.and_then(|t| p.cache.get_emoji_cluster(&mut p.fonts, &t, (p.cw * 2) as usize, p.ch as usize).cloned());
            if let Some(g) = emoji {
                f.blit_color(x, y, g.w, g.h, g.rgba.as_deref().unwrap_or(&[]), &g.data, fg, row_clip(inner, y, ch));
            } else if let Some(g) = p.cache.get(&mut p.fonts, c, style, p.px, p.cw, p.ch, cells as u8) {
                let (gx, gy) = if g.cell_aligned { (x, y) } else { (x + g.left, y + asc - g.bottom - g.h as i32) };
                if let Some(rgba) = &g.rgba {
                    f.blit_color(gx, gy, g.w, g.h, rgba, &g.data, fg, row_clip(inner, y, ch));
                } else {
                    f.blit(gx, gy, g.w, g.h, &g.data, fg, row_clip(inner, y, ch));
                }
                // Synthetic bold when no bold face exists.
                if bold && !p.fonts.has_style(Style::Bold) && !g.cell_aligned && g.rgba.is_none() {
                    f.blit(gx + 1, gy, g.w, g.h, &g.data, fg, row_clip(inner, y, ch));
                }
            }
        }
        // Marks of a grapheme cluster (combining accents, Indic vowels...): drawn on the base cell.
        // Joiners (ZWJ), variation selectors and emoji modifiers are not drawn on their own.
        if !flags.contains(Flags::HIDDEN)
            && cell.c != termira_gfx::placeholder::PLACEHOLDER
            && let Some(extra) = cell.zerowidth()
        {
            let style = Style::new(bold, flags.contains(Flags::ITALIC));
            for &m in extra.iter().filter(|m| is_overlay_mark(**m)) {
                if let Some(g) = p.cache.get(&mut p.fonts, m, style, p.px, p.cw, p.ch, 1) {
                    // Without GPOS anchors (not read), a mark whose ink starts left of the cell (SF Mono's U+0301: -2 px) would land on
                    // the previous cell: it is centred on the base instead. Marks the font already draws inside the cell are unchanged.
                    let left = if g.left < 0 { (cw * cells - g.w as i32) / 2 } else { g.left };
                    let (gx, gy) = if g.cell_aligned { (x, y) } else { (x + left, y + asc - g.bottom - g.h as i32) };
                    f.blit(gx, gy, g.w, g.h, &g.data, fg, row_clip(inner, y, ch));
                }
            }
        }
        if flags.intersects(Flags::ALL_UNDERLINES) {
            underline_cell(f, x, y, cw * cells, ch, asc, flags, fg, inner);
        }
        if flags.contains(Flags::STRIKEOUT) {
            f.fill(Px::new(x, y + ch / 2, cw * cells, (ch / 16).max(1)), fg, 255);
        }
        // Extra cursors that are not solid (bar, underline, hollow block).
        if let Some((shape, col)) = extra_edge {
            let t = ((ch as f32) / 12.0).round().max(1.0) as i32;
            match shape {
                CursorShape::Beam => f.fill(Px::new(x, y, t.max(2), ch), col, 255),
                CursorShape::Underline => f.fill(Px::new(x, y + ch - t.max(2), cw * cells, t.max(2)), col, 255),
                CursorShape::HollowBlock => f.outline(cell_px, col, 255),
                _ => {}
            }
        }
        // Non-block cursors on top.
        if is_cursor && st.cursor_on && !cursor_block {
            let shape = st.cursor_shape.unwrap_or(content.cursor.shape);
            let shape = if !focused && shape == CursorShape::Block { CursorShape::HollowBlock } else { shape };
            let t = ((ch as f32) / 12.0).round().max(1.0) as i32;
            match shape {
                CursorShape::Beam => f.fill(Px::new(x, y, t.max(2), ch), th.cursor, 255),
                CursorShape::Underline => f.fill(Px::new(x, y + ch - t.max(2), cw * cells, t.max(2)), th.cursor, 255),
                CursorShape::HollowBlock => f.outline(cell_px, th.cursor, 255),
                _ => {}
            }
        }
    }

    // VT100 double-width / double-height lines: the line drawn at normal size is stretched (see `Frame::stretch_row`).
    for r in band_lo..=band_hi {
        let line = r - offset;
        let size = term.grid()[termira_term::index::Line(line)].line_size;
        if size != 0 {
            let half = match size {
                2 => Some(0),
                3 => Some(1),
                _ => None,
            };
            let sw = (cols / 2) * cw;
            f.stretch_row(ox, inner.y + r * ch, sw, ch, (cols * cw).min(inner.w), half);
        }
    }

    // Enlarged text (OSC 66): drawn on top of the cells; in a banded repaint only the pixels of the band.
    super::sized::draw_sized_in(f, p, term, inner, th, st.opacity, th.foreground, band_rect);

    // Vi-mode cursor.
    if content.mode.contains(TermMode::VI) {
        let vp = term.vi_mode_cursor.point;
        let row = vp.line.0 + offset;
        if row >= 0 && row < rows && in_band(row) {
            f.outline(Px::new(ox + vp.column.0 as i32 * cw, inner.y + row * ch, cw, ch), TRgb(0xff, 0xff, 0xff), 255);
        }
    }

    // Hints (underline; the hovered one is highlighted).
    for (i, h) in st.hints.iter().enumerate() {
        let hovered = st.hovered_hint == Some(i);
        for line in h.start.line.0..=h.end.line.0 {
            let row = line + offset;
            if row < 0 || row >= rows || !in_band(row) {
                continue;
            }
            let c0 = if line == h.start.line.0 { h.start.column.0 as i32 } else { 0 };
            let c1 = if line == h.end.line.0 { h.end.column.0 as i32 } else { cols - 1 };
            let color = if hovered { th.foreground } else { th.foreground.mix(th.background, 0.5) };
            let y = inner.y + row * ch + ch - (ch / 14).max(1) - 1;
            f.fill(Px::new(ox + c0 * cw, y, (c1 - c0 + 1) * cw, (ch / 14).max(1)), color, 255);
        }
    }

}

/// Overlays that cover the whole pane, drawn over the grid: dimming of unfocused panes, bell flash, scrollbars.
pub(super) fn draw_term_finish<T>(f: &mut Frame, term: &Term<T>, area: Px, st: &PaneStyle<'_>, cw: i32) {
    let th = st.theme;
    if st.dim > 0.0 && !st.focused {
        f.dim(area, th.background, (st.dim * 255.0) as u8);
    }
    if st.flash {
        f.fill(area, th.foreground, 70);
    }
    if st.scrollbar {
        draw_scrollbar(f, term, area, th);
    }
    let cols = term.columns() as i32;
    let vis_cols = ((area.w - st.padding * 2) / cw.max(1)).max(1);
    if cols > vis_cols {
        let hoff = (st.hoff as i32).min((cols - vis_cols).max(0));
        draw_hscrollbar(f, area, th, hoff, vis_cols, cols);
    }
}

/// Horizontal scrollbar hint of the no-wrap view: a thin track at the bottom edge, the thumb is the visible window.
pub fn draw_hscrollbar(f: &mut Frame, area: Px, th: &Theme, hoff: i32, vis: i32, cols: i32) {
    let (x, w) = hbar_thumb(area.w - 8, hoff, vis, cols);
    let y = area.y + area.h - 7;
    f.fill(Px::new(area.x, y, area.w - 8, 6), th.foreground, 18);
    f.fill(Px::new(area.x + x, y + 1, w, 4), th.foreground, 120);
}

/// Thumb of the horizontal scrollbar: (offset, width) in pixels for a track of `track` pixels.
pub fn hbar_thumb(track: i32, hoff: i32, vis: i32, cols: i32) -> (i32, i32) {
    let track = track.max(1);
    let w = ((track as f32 * vis as f32 / cols.max(1) as f32) as i32).clamp(18.min(track), track);
    let max_off = (cols - vis).max(1);
    let x = ((track - w) as f32 * hoff.clamp(0, max_off) as f32 / max_off as f32) as i32;
    (x, w)
}

/// Visual placement of lines that contain right-to-left text (Hebrew, Arabic…): for each cell
/// `(line, column)`, the display column and whether the glyph must be mirrored (parentheses in a reversed run).
/// Purely left-to-right lines are left alone. Base direction: left to right (that of a prompt).
/// Limits: no contextual Arabic shaping (letters are shown in isolation); mouse selection
/// and the cursor stay in logical order.
fn bidi_placement(rows: &[String], cols: &[Vec<(i32, i32)>]) -> std::collections::HashMap<(i32, i32), (i32, bool)> {
    use termira_unicode::{bidi_class, BidiClass};
    let mut out = std::collections::HashMap::new();
    for (r, text) in rows.iter().enumerate() {
        if !text.chars().any(|c| matches!(bidi_class(c), BidiClass::R | BidiClass::AL)) {
            continue;
        }
        let byte_to_char: std::collections::HashMap<usize, usize> = text.char_indices().enumerate().map(|(i, (b, _))| (b, i)).collect();
        let mut vx = 0;
        for (byte, level) in termira_unicode::bidi_reorder_with(text, termira_unicode::BaseDirection::Ltr) {
            let Some(&k) = byte_to_char.get(&byte) else { continue };
            let Some(&(col, w)) = cols[r].get(k) else { continue };
            out.insert((r as i32, col), (vx, level.0 % 2 == 1));
            vx += w;
        }
    }
    out
}

/// Zero-width mark to overlay on the base: not a joiner, variation selector, emoji modifier, or tag.
fn is_overlay_mark(c: char) -> bool {
    !matches!(c, '\u{200B}'..='\u{200F}' | '\u{2060}' | '\u{FE00}'..='\u{FE0F}' | '\u{1F3FB}'..='\u{1F3FF}' | '\u{E0000}'..='\u{E007F}' | '\u{E0100}'..='\u{E01EF}')
        && termira_term::width::char_width(c) == 0
}

pub fn draw_scrollbar<T>(f: &mut Frame, term: &Term<T>, area: Px, th: &Theme) {
    let hist = term.history_size() as f32;
    if hist <= 0.0 {
        return;
    }
    let screen = term.screen_lines() as f32;
    let total = hist + screen;
    let off = term.grid().display_offset() as f32;
    let track_h = area.h as f32;
    let thumb_h = (track_h * screen / total).max(18.0);
    let top = (track_h - thumb_h) * (1.0 - off / hist);
    let x = area.x + area.w - 7;
    f.fill(Px::new(x, area.y, 6, area.h), th.foreground, 18);
    f.fill(Px::new(x + 1, area.y + top as i32, 4, thumb_h as i32), th.foreground, 120);
}

/// Pixel -> grid cell inside a pane area.
pub fn cell_at(area: Px, padding: i32, cw: i32, ch: i32, x: f32, y: f32, cols: usize, rows: usize) -> (usize, usize, bool) {
    let fx = x - (area.x + padding) as f32;
    let fy = y - (area.y + padding) as f32;
    let col = (fx / cw as f32).floor().max(0.0) as usize;
    let row = (fy / ch as f32).floor().max(0.0) as usize;
    // Right half of the cell (selection side)
    let right = (fx.rem_euclid(cw as f32)) > cw as f32 / 2.0;
    (col.min(cols.saturating_sub(1)), row.min(rows.saturating_sub(1)), right)
}

/// Convert a viewport row to a grid point.
pub fn point_of(term_offset: usize, row: usize, col: usize) -> Point {
    Point::new(Line(row as i32 - term_offset as i32), Column(col))
}

#[cfg(test)]
mod hscroll_tests {
    use super::hbar_thumb;

    #[test]
    fn the_thumb_is_the_visible_share_of_the_width_and_reaches_both_ends() {
        let (x, w) = hbar_thumb(400, 0, 80, 240);
        assert_eq!((x, w), (0, 133));
        let (x, w) = hbar_thumb(400, 160, 80, 240);
        assert_eq!(x + w, 400);
        let (x, _) = hbar_thumb(400, 80, 80, 240);
        assert!(x > 0 && x < 267);
    }

    #[test]
    fn a_tiny_window_keeps_a_grabbable_thumb() {
        let (_, w) = hbar_thumb(300, 0, 20, 2000);
        assert_eq!(w, 18);
    }
}

#[cfg(test)]
mod bidi_tests {
    use super::bidi_placement;

    fn cols(n: usize) -> Vec<(i32, i32)> {
        (0..n as i32).map(|c| (c, 1)).collect()
    }

    #[test]
    fn hebrew_run_is_reversed_in_place_and_latin_stays() {
        // "אבג x": the three Hebrew letters are shown right to left in their three columns
        let m = bidi_placement(&["אבג x".to_string()], &[cols(5)]);
        let at = |c: i32| m.get(&(0, c)).map(|p| p.0);
        assert_eq!((at(0), at(1), at(2)), (Some(2), Some(1), Some(0)));
        assert_eq!((at(3), at(4)), (Some(3), Some(4)));
    }

    #[test]
    fn left_to_right_rows_are_not_touched() {
        let m = bidi_placement(&["hello world".to_string()], &[cols(11)]);
        assert!(m.is_empty());
    }

    #[test]
    fn brackets_in_a_reversed_run_are_mirrored() {
        let m = bidi_placement(&["(אב)".to_string()], &[cols(4)]);
        // the parenthesised run in Hebrew text: the parentheses are mirrored when they are at an odd level
        assert_eq!(m.len(), 4);
        assert!(m.values().any(|p| p.1), "at least one mirrored or reversed glyph: {m:?}");
    }
}
