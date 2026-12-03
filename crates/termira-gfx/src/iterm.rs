//! OSC 1337 `File=` (iTerm2 inline images): arguments `key=value;…`, then `:` and the
//! base64 data. Only PNG images with `inline=1` are displayed.
//!
//! Written from the “Inline Images Protocol” page of the iTerm2 documentation (keys `name`,
//! `size`, `width`, `height`, `preserveAspectRatio`, `inline`; units `N`, `Npx`, `N%`, `auto`).
//! `MultipartFile`/`FilePart`/`FileEnd` are not supported. No iTerm2 code was consulted.

use crate::base64;
use crate::graphics::Core;
use crate::png::{self, PngLimits};
use crate::sink::{Geometry, GraphicsSink};

/// Requested dimension: automatic, cells, pixels, or a percentage of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dim {
    Auto,
    Cells(u32),
    Pixels(u32),
    Percent(u32),
}

/// Parses `auto`, `N`, `Npx`, `N%`.
pub fn parse_dim(s: &str) -> Dim {
    let s = s.trim();
    let num = |t: &str| t.parse::<u32>().ok();
    if let Some(n) = s.strip_suffix("px").and_then(num) {
        Dim::Pixels(n)
    } else if let Some(n) = s.strip_suffix('%').and_then(num) {
        Dim::Percent(n)
    } else {
        num(s).map_or(Dim::Auto, Dim::Cells)
    }
}

fn to_cells(d: Dim, cell_px: u32, screen_cells: u32) -> u32 {
    match d {
        Dim::Auto => 0,
        Dim::Cells(n) => n,
        Dim::Pixels(p) => p.div_ceil(cell_px.max(1)),
        Dim::Percent(p) => (screen_cells as u64 * p as u64 / 100) as u32,
    }
    .min(1 << 16)
}

/// Final size in cells (0 = automatic), taking `preserveAspectRatio` into account.
pub fn target_cells(w: Dim, h: Dim, preserve: bool, img: (u32, u32), g: &Geometry) -> (u32, u32) {
    let (cw, ch) = g.cell();
    let (c, r) = (to_cells(w, cw, g.cols), to_cells(h, ch, g.rows));
    if c > 0 && r > 0 && preserve {
        let (bw, bh) = (c as f64 * cw as f64, r as f64 * ch as f64);
        let scale = (bw / img.0.max(1) as f64).min(bh / img.1.max(1) as f64);
        let cols = ((img.0 as f64 * scale) / cw as f64).ceil().max(1.0) as u32;
        let rows = ((img.1 as f64 * scale) / ch as f64).ceil().max(1.0) as u32;
        return (cols.min(c), rows.min(r));
    }
    (c, r)
}

/// Handles `File=`: `rest` is what follows `File=`.
pub fn file(core: &mut Core, sink: &mut dyn GraphicsSink, rest: &[u8]) {
    let Some(colon) = rest.iter().position(|&b| b == b':') else { return };
    let args = String::from_utf8_lossy(&rest[..colon]);
    let (mut inline, mut preserve) = (false, true);
    let (mut w, mut h) = (Dim::Auto, Dim::Auto);
    for kv in args.split(';') {
        let Some((k, v)) = kv.split_once('=') else { continue };
        match k {
            "inline" => inline = v == "1",
            "preserveAspectRatio" => preserve = v != "0",
            "width" => w = parse_dim(v),
            "height" => h = parse_dim(v),
            _ => {}
        }
    }
    if !inline {
        return;
    }
    let Some(data) = base64::decode(&rest[colon + 1..]) else { return };
    let lim = &core.store.limits;
    let pl = PngLimits { max_pixels: (lim.max_image_bytes / 4) as u64, max_side: lim.max_side };
    let Ok(img) = png::decode(&data, &pl) else { return };
    let cells = target_cells(w, h, preserve, (img.width, img.height), &sink.geometry());
    core.place_inline(sink, img, cells);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimensions() {
        assert_eq!(parse_dim("10"), Dim::Cells(10));
        assert_eq!(parse_dim("40px"), Dim::Pixels(40));
        assert_eq!(parse_dim("50%"), Dim::Percent(50));
        assert_eq!(parse_dim("auto"), Dim::Auto);
        assert_eq!(parse_dim("-3"), Dim::Auto);
    }

    #[test]
    fn taille_cible() {
        let g = Geometry { cols: 80, rows: 24, cell_w: 10, cell_h: 20, ..Geometry::default() };
        assert_eq!(target_cells(Dim::Auto, Dim::Auto, true, (100, 100), &g), (0, 0));
        assert_eq!(target_cells(Dim::Pixels(25), Dim::Auto, true, (100, 100), &g), (3, 0));
        assert_eq!(target_cells(Dim::Percent(50), Dim::Auto, true, (100, 100), &g), (40, 0));
        // 10x10 cell box (100x200 px) for a square image: limited by the width
        assert_eq!(target_cells(Dim::Cells(10), Dim::Cells(10), true, (100, 100), &g), (10, 5));
        assert_eq!(target_cells(Dim::Cells(10), Dim::Cells(10), false, (100, 100), &g), (10, 10));
    }
}
