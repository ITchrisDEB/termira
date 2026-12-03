//! Facade of `termira-gfx`: the terminal sends it raw APC, DCS, and OSC 1337 sequences, and reads
//! the visible placements for rendering.

use std::sync::Arc;

use crate::image::Image;
use crate::kitty::{self, KittyState};
use crate::kitty_anim;
use crate::iterm;
use crate::placement::{grid_size, Placement, PlacementKey, PlacementTable};
use crate::sink::{Geometry, GraphicsSink};
use crate::sixel::SixelDecoder;
use crate::store::{ImageStore, Limits, StoredImage};

/// State shared by the protocols: images, placements, Kitty load in progress, clock.
#[derive(Debug)]
pub struct Core {
    pub store: ImageStore,
    pub table: PlacementTable,
    pub kitty: KittyState,
    /// Monotonic clock (ms) supplied by the terminal, used by animations.
    pub clock_ms: u64,
}

impl Core {
    /// Places an “inline” image (Sixel, iTerm2): it receives an internal id and a
    /// placement at the cursor position, then the cursor moves to the line after the image.
    /// `cells` forces a size in cells (0 = automatic). Returns `false` if the image is rejected.
    pub fn place_inline(&mut self, sink: &mut dyn GraphicsSink, img: Image, cells: (u32, u32)) -> bool {
        let id = self.store.alloc_id();
        let (w, h) = (img.width, img.height);
        let mut stored = StoredImage::new(id, 0, img);
        stored.implicit_id = true;
        let table = &self.table;
        match self.store.insert(stored, &|i| table.image_in_use(i)) {
            Ok(ev) => ev.iter().for_each(|&e| {
                self.table.remove_image(e);
            }),
            Err(_) => return false,
        }
        let g = sink.geometry();
        let key = self.table.alloc_auto(id);
        let mut p = Placement::new(key, g.cursor_row, g.cursor_col);
        (p.cols, p.rows) = grid_size(w, h, (0, 0, 0, 0), (0, 0), cells, &g);
        let (c, r) = (p.cols, p.rows);
        self.table.add(p);
        self.store.touch(id);
        sink.changed();
        sink.advance_cursor(c, r, true);
        true
    }
}

/// What the renderer must draw for a visible placement.
#[derive(Debug, Clone)]
pub struct RenderItem {
    pub key: PlacementKey,
    pub image_id: u32,
    /// Effective absolute row and column (relative placements are resolved).
    pub row: i64,
    pub col: i64,
    pub x_off: u32,
    pub y_off: u32,
    /// Source rectangle in pixels (already clamped to the image).
    pub src: (u32, u32, u32, u32),
    pub cols: u32,
    pub rows: u32,
    /// Destination size in pixels from the offset (0, 0 = to the edge of the cells), for letterboxed placeholders.
    pub dst: (u32, u32),
    pub z: i32,
    pub img_w: u32,
    pub img_h: u32,
    /// RGBA pixels of the current frame.
    pub rgba: Arc<Vec<u8>>,
}

enum Dcs {
    Sixel(Box<SixelDecoder>),
    Ignore,
}

/// Entry point for the terminal.
pub struct Graphics {
    pub core: Core,
    apc: Vec<u8>,
    apc_over: bool,
    apc_on: bool,
    dcs: Option<Dcs>,
}

impl Graphics {
    pub fn new(limits: Limits) -> Graphics {
        Graphics {
            core: Core { store: ImageStore::new(limits), table: PlacementTable::new(), kitty: KittyState::default(), clock_ms: 0 },
            apc: Vec::new(),
            apc_over: false,
            apc_on: false,
            dcs: None,
        }
    }

    fn max_payload(&self) -> usize {
        self.core.store.limits.max_payload_bytes
    }

    // --- APC (Kitty) -------------------------------------------------------------------------

    /// Start of an APC string.
    pub fn apc_start(&mut self) {
        self.apc.clear();
        self.apc_over = false;
        self.apc_on = true;
    }

    /// Bytes of the APC string (silently truncated past the limit).
    pub fn apc_put(&mut self, bytes: &[u8]) {
        if !self.apc_on {
            return;
        }
        let room = self.max_payload().saturating_sub(self.apc.len());
        if bytes.len() > room {
            self.apc_over = true;
        }
        self.apc.extend_from_slice(&bytes[..bytes.len().min(room)]);
    }

    /// Normal end (ST): runs the command if this is a Kitty sequence (`G`).
    pub fn apc_end(&mut self, sink: &mut dyn GraphicsSink) {
        if !std::mem::take(&mut self.apc_on) {
            return;
        }
        let data = std::mem::take(&mut self.apc);
        if let Some((b'G', rest)) = data.split_first() {
            kitty::execute(&mut self.core, sink, rest, std::mem::take(&mut self.apc_over));
        }
        self.apc = data;
        self.apc.clear();
    }

    /// Cancelled sequence (CAN/SUB): nothing is executed.
    pub fn apc_cancel(&mut self) {
        self.apc_on = false;
        self.apc.clear();
    }

    // --- DCS (Sixel) -------------------------------------------------------------------------

    /// Start of a DCS string; only `q` (Sixel) with no intermediate is supported.
    pub fn dcs_hook(&mut self, params: &[u16], intermediates: &[u8], action: char) {
        self.dcs = Some(if action == 'q' && intermediates.is_empty() {
            let lim = &self.core.store.limits;
            Dcs::Sixel(Box::new(SixelDecoder::new(params.get(1).copied().unwrap_or(0), lim.max_side, lim.max_image_bytes / 4)))
        } else {
            Dcs::Ignore
        });
    }

    pub fn dcs_put(&mut self, byte: u8) {
        if let Some(Dcs::Sixel(d)) = self.dcs.as_mut() {
            d.put(byte);
        }
    }

    /// End of the DCS string: places the decoded Sixel image.
    pub fn dcs_unhook(&mut self, sink: &mut dyn GraphicsSink) {
        if let Some(Dcs::Sixel(d)) = self.dcs.take() {
            if let Some(img) = d.finish() {
                self.core.place_inline(sink, img, (0, 0));
            }
        }
    }

    // --- OSC 1337 ----------------------------------------------------------------------------

    /// `OSC 1337 ; <data>`: `data` is everything after `1337;` (semicolons included).
    pub fn osc_1337(&mut self, data: &[u8], sink: &mut dyn GraphicsSink) {
        if data.len() > self.max_payload() {
            return;
        }
        if let Some(rest) = data.strip_prefix(b"File=") {
            iterm::file(&mut self.core, sink, rest);
        }
    }

    // --- Rendering and lifecycle -------------------------------------------------------------

    /// Advances animations up to `now_ms`. Returns `true` if a displayed frame changed.
    pub fn tick(&mut self, now_ms: u64) -> bool {
        self.core.clock_ms = now_ms;
        let mut changed = false;
        for id in self.core.store.ids() {
            if let Some(img) = self.core.store.get_mut(id) {
                changed |= kitty_anim::tick(img, now_ms);
            }
        }
        changed
    }

    /// Next animation deadline (ms), to schedule a wake-up.
    pub fn next_deadline(&self) -> Option<u64> {
        self.core.store.iter().filter_map(kitty_anim::next_deadline).min()
    }

    /// Placements visible in `geom`, sorted from back to front (z then creation order).
    pub fn visible(&self, geom: &Geometry) -> Vec<RenderItem> {
        let last = geom.top_row + geom.rows as i64 - 1;
        let mut out = Vec::new();
        for p in self.core.table.in_rows(geom.top_row, last) {
            let (Some(img), Some((row, col))) = (self.core.store.get(p.key.image), self.core.table.position(&p.key)) else { continue };
            let sx = p.src_x.min(img.width.saturating_sub(1));
            let sy = p.src_y.min(img.height.saturating_sub(1));
            let sw = if p.src_w == 0 { img.width - sx } else { p.src_w.min(img.width - sx) };
            let sh = if p.src_h == 0 { img.height - sy } else { p.src_h.min(img.height - sy) };
            out.push(RenderItem {
                key: p.key,
                image_id: img.id,
                row,
                col,
                x_off: p.x_off,
                y_off: p.y_off,
                src: (sx, sy, sw, sh),
                cols: p.cols,
                rows: p.rows,
                dst: (0, 0),
                z: p.z,
                img_w: img.width,
                img_h: img.height,
                rgba: img.current_rgba().clone(),
            });
        }
        out
    }

    /// Absolute rows before `row` have left the history: removes their placements,
    /// then images that became orphaned and have no explicit id.
    pub fn drop_history_before(&mut self, row: i64) {
        self.core.table.drop_before(row);
        self.collect_orphans();
    }

    /// Screen erase (ED 2/3): removes visible placements, like Kitty.
    pub fn clear_screen(&mut self, geom: &Geometry) {
        let last = geom.top_row + geom.rows as i64 - 1;
        let keys: Vec<PlacementKey> = self.core.table.in_rows(geom.top_row, last).iter().map(|p| p.key).collect();
        keys.iter().for_each(|k| {
            self.core.table.remove(k);
        });
        self.collect_orphans();
    }

    /// Full reset (RIS).
    pub fn reset(&mut self) {
        self.core.table.clear();
        self.core.store.clear();
        self.core.kitty = KittyState::default();
        self.apc_cancel();
        self.dcs = None;
    }

    /// Removes internal images (Sixel, iTerm2, anonymous transmissions) that have no placement.
    fn collect_orphans(&mut self) {
        let dead: Vec<u32> = self.core.store.iter().filter(|i| i.implicit_id && !self.core.table.image_in_use(i.id)).map(|i| i.id).collect();
        dead.iter().for_each(|&i| {
            self.core.store.remove(i);
        });
    }
}

impl Default for Graphics {
    fn default() -> Self {
        Graphics::new(Limits::default())
    }
}
