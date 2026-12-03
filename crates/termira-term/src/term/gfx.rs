//! Bridge between the terminal and `termira-gfx`: graphics sequences (Kitty APC, Sixel DCS, OSC 1337),
//! replies toward the PTY, the cursor after an image, and a read API for rendering.

use std::mem;

use termira_gfx::graphics::RenderItem;
use termira_gfx::placeholder::{decode, diacritic_index, PhCell, Raw, PLACEHOLDER};
use termira_gfx::{Geometry, Graphics, GraphicsSink, Limits};

use crate::event::{Event, EventListener};
use crate::grid::Dimensions;
use crate::term::Term;
use crate::vte::ansi::Handler;

/// Assumed cell size until the application has called
/// [`Term::set_cell_pixel_size`].
pub(super) const DEFAULT_CELL: (u32, u32) = (8, 16);

/// View of the terminal for `termira-gfx` while a command runs.
struct TermSink<'a, T: EventListener> {
    term: &'a mut Term<T>,
}

impl<T: EventListener> GraphicsSink for TermSink<'_, T> {
    fn geometry(&self) -> Geometry {
        self.term.gfx_geometry(false)
    }

    fn reply(&mut self, bytes: &[u8]) {
        let text = String::from_utf8_lossy(bytes).into_owned();
        self.term.event_proxy.send_event(Event::PtyWrite(text));
    }

    fn advance_cursor(&mut self, cols: u32, rows: u32, newline: bool) {
        let t = &mut *self.term;
        // Bounds the work: a huge image must not stall the terminal.
        let max = (t.screen_lines() as u32).saturating_mul(2);
        for _ in 1..rows.min(max) {
            Handler::linefeed(t);
        }
        if newline {
            Handler::linefeed(t);
            Handler::carriage_return(t);
        } else {
            let col = t.grid.cursor.point.column.0 as u64 + cols as u64;
            if col >= t.columns() as u64 {
                Handler::linefeed(t);
                Handler::carriage_return(t);
            } else {
                Handler::goto_col(t, col as usize);
            }
        }
    }

    fn changed(&mut self) {
        self.term.mark_fully_damaged();
    }
}

impl<T: EventListener> Term<T> {
    /// Geometry seen by `termira-gfx`. `viewport`: top of the scrolled view (for rendering) rather than
    /// of the live screen (for commands).
    fn gfx_geometry(&self, viewport: bool) -> Geometry {
        let total = self.grid.scrolled_total as i64;
        let top = if viewport { total - self.grid.display_offset() as i64 } else { total };
        Geometry {
            cols: self.columns() as u32,
            rows: self.screen_lines() as u32,
            cell_w: self.cell_px.0,
            cell_h: self.cell_px.1,
            cursor_col: self.grid.cursor.point.column.0 as u32,
            cursor_row: total + self.grid.cursor.point.line.0 as i64,
            top_row: top,
        }
    }

    fn gfx_new(&self) -> Box<Graphics> {
        Box::new(Graphics::new(self.gfx_limits.clone()))
    }

    /// Runs `f` with the graphics taken out of the terminal (avoids a double borrow).
    fn with_gfx(&mut self, f: impl FnOnce(&mut Graphics, &mut dyn GraphicsSink)) {
        let mut g = self.gfx.take().unwrap_or_else(|| self.gfx_new());
        f(&mut g, &mut TermSink { term: self });
        let oldest = self.grid.scrolled_total as i64 - self.grid.history_size() as i64;
        g.drop_history_before(oldest);
        self.gfx = Some(g);
    }

    pub(super) fn gfx_apc_start(&mut self) {
        let mut g = self.gfx.take().unwrap_or_else(|| self.gfx_new());
        g.apc_start();
        self.gfx = Some(g);
    }

    pub(super) fn gfx_apc_put(&mut self, byte: u8) {
        if let Some(g) = self.gfx.as_mut() {
            g.apc_put(&[byte]);
        }
    }

    pub(super) fn gfx_apc_end(&mut self, cancelled: bool) {
        if cancelled {
            if let Some(g) = self.gfx.as_mut() {
                g.apc_cancel();
            }
        } else if self.gfx.is_some() {
            self.with_gfx(|g, s| g.apc_end(s));
        }
    }

    pub(super) fn gfx_dcs_hook(&mut self, params: &[u16], intermediates: &[u8], action: char) {
        // Only Sixel (`q`) matters here: avoid allocating for the other DCS.
        if action == 'q' && intermediates.is_empty() {
            let mut g = self.gfx.take().unwrap_or_else(|| self.gfx_new());
            g.dcs_hook(params, intermediates, action);
            self.gfx = Some(g);
        } else if let Some(g) = self.gfx.as_mut() {
            g.dcs_hook(params, intermediates, action);
        }
    }

    pub(super) fn gfx_dcs_put(&mut self, byte: u8) {
        if let Some(g) = self.gfx.as_mut() {
            g.dcs_put(byte);
        }
    }

    pub(super) fn gfx_dcs_unhook(&mut self) {
        if self.gfx.is_some() {
            self.with_gfx(|g, s| g.dcs_unhook(s));
        }
    }

    pub(super) fn gfx_osc_1337(&mut self, data: &[u8]) {
        self.with_gfx(|g, s| g.osc_1337(data, s));
    }

    /// Full screen erase (ED 2): removes the visible placements. ED 3 removes those that
    /// left the screen with the erased history.
    pub(super) fn gfx_clear(&mut self, history_too: bool) {
        let geom = self.gfx_geometry(false);
        if let Some(g) = self.gfx.as_mut() {
            if history_too {
                g.drop_history_before(geom.top_row);
            } else {
                g.clear_screen(&geom);
            }
        }
    }

    /// Cell size in pixels, needed to convert between pixels and cells.
    pub fn set_cell_pixel_size(&mut self, width: u32, height: u32) {
        self.cell_px = (width.max(1), height.max(1));
    }

    /// Image resource limits (applied to new images).
    pub fn set_graphics_limits(&mut self, limits: Limits) {
        self.gfx_limits = limits.clone();
        if let Some(g) = self.gfx.as_mut() {
            g.core.store.limits = limits;
        }
    }

    /// Graphics state (images, placements) of the active screen, if there is one.
    pub fn graphics(&self) -> Option<&Graphics> {
        self.gfx.as_deref()
    }

    /// Placements visible in the current view (scrolling included), from the back toward the front.
    /// `RenderItem::row` is an absolute line; the view line is `row - view_top_row()`.
    pub fn graphics_items(&mut self) -> Vec<RenderItem> {
        let geom = self.gfx_geometry(true);
        let oldest = self.grid.scrolled_total as i64 - self.grid.history_size() as i64;
        let Some(mut g) = self.gfx.take() else { return Vec::new() };
        g.drop_history_before(oldest);
        let mut items = g.visible(&geom);
        if g.has_virtual() {
            let cells = self.placeholder_cells();
            let virt = g.placeholder_items(&cells, &geom);
            if !virt.is_empty() {
                items.extend(virt);
                items.sort_by_key(|i| i.z);
            }
        }
        self.gfx = Some(g);
        items
    }

    /// Unicode placeholders (U+10EEEE) of the view, decoded (see `termira_gfx::placeholder`).
    fn placeholder_cells(&self) -> Vec<PhCell> {
        use crate::term::cell::Cell;
        use crate::vte::ansi::Color;
        let code = |c: Color| match c {
            Color::Spec(rgb) => Some((rgb.r as u32) << 16 | (rgb.g as u32) << 8 | rgb.b as u32),
            Color::Indexed(n) => Some(n as u32),
            Color::Named(_) => None,
        };
        let total = self.grid.scrolled_total as i64;
        let mut out = Vec::new();
        let mut line: Vec<Option<Raw>> = Vec::new();
        let mut line_no = i32::MIN;
        let flush = |line: &mut Vec<Option<Raw>>, no: i32, out: &mut Vec<PhCell>| {
            if line.iter().any(Option::is_some) {
                out.extend(decode(total + no as i64, line));
            }
            line.clear();
        };
        for ix in self.grid.display_iter() {
            let cell: &Cell = ix.cell;
            let no = ix.point.line.0;
            if no != line_no {
                flush(&mut line, line_no, &mut out);
                line_no = no;
            }
            line.push((cell.c == PLACEHOLDER).then(|| {
                let mut marks = [None; 3];
                for (slot, m) in marks.iter_mut().zip(cell.zerowidth().into_iter().flatten()) {
                    *slot = diacritic_index(*m);
                }
                Raw { fg: code(cell.fg), underline: cell.underline_color().and_then(code), marks }
            }));
        }
        flush(&mut line, line_no, &mut out);
        out
    }

    /// Absolute line of the first line of the view.
    pub fn view_top_row(&self) -> i64 {
        self.gfx_geometry(true).top_row
    }

    /// Advances animations; `true` when a frame changed (redraw).
    pub fn graphics_tick(&mut self, now_ms: u64) -> bool {
        self.gfx.as_mut().is_some_and(|g| g.tick(now_ms))
    }

    /// Next animation deadline in milliseconds (the clock of `graphics_tick`).
    pub fn graphics_next_deadline(&self) -> Option<u64> {
        self.gfx.as_ref().and_then(|g| g.next_deadline())
    }
}

impl<T> Term<T> {
    /// Screen switch: images of the alternate screen are discarded on exit.
    pub(super) fn gfx_swap_screen(&mut self) {
        mem::swap(&mut self.gfx, &mut self.inactive_gfx);
        if !self.mode.contains(super::TermMode::ALT_SCREEN) {
            self.inactive_gfx = None;
        }
    }

    pub(super) fn gfx_reset(&mut self) {
        self.gfx = None;
        self.inactive_gfx = None;
    }
}
