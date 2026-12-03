//! Applies GSUB lookups to a glyph buffer: types 1 (single), 4 (ligature),
//! 7 (extension); contextual types 5 and 6 are in `gsub_ctx`.
//!
//! Assumed simplification: lookup flags (ignore marks, filtering sets)
//! are not interpreted; the targeted terminal font does not use them for its ligatures.

use crate::gsub::{coverage_index, Gsub};
use crate::gsub_ctx::apply_context;
use crate::reader::{u16_at, u32_at};

/// Maximum depth of nested lookups (contextual lookups calling lookups).
pub const MAX_NESTING: u32 = 4;

/// Glyph being shaped, with its origin in the text and its place on the grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlyphInfo {
    pub glyph: u16,
    /// Bytes of the original text covered by this glyph.
    pub start: usize,
    pub end: usize,
    /// Column of the first cell and number of cells occupied.
    pub col: usize,
    pub cells: usize,
    /// True if a GSUB lookup modified this glyph.
    pub substituted: bool,
}

/// Applies lookup `idx` over the whole buffer.
pub fn apply_lookup(g: &Gsub, idx: u16, buf: &mut Vec<GlyphInfo>) {
    let mut i = 0;
    while i < buf.len() {
        match apply_at(g, idx, buf, i, 0) {
            Some(n) => i += n.max(1),
            None => i += 1,
        }
    }
}

/// Tries lookup `idx` at position `pos`; returns the number of glyphs (after
/// substitution) to skip if a subtable applies.
pub fn apply_at(
    g: &Gsub,
    idx: u16,
    buf: &mut Vec<GlyphInfo>,
    pos: usize,
    depth: u32,
) -> Option<usize> {
    if depth > MAX_NESTING || pos >= buf.len() {
        return None;
    }
    let lo = g.lookup_offset(idx)?;
    let t = g.t;
    let kind = u16_at(t, lo).ok()?;
    let n = u16_at(t, lo + 4).ok()? as usize;
    for i in 0..n {
        let mut st = lo + u16_at(t, lo + 6 + 2 * i).ok()? as usize;
        let mut k = kind;
        if k == 7 {
            // Extension subtable: format, real type, 32-bit offset.
            k = u16_at(t, st + 2).ok()?;
            st += u32_at(t, st + 4).ok()? as usize;
        }
        let r = match k {
            1 => single(t, st, buf, pos),
            4 => ligature(t, st, buf, pos),
            5 | 6 => apply_context(g, k, st, buf, pos, depth),
            _ => None,
        };
        if r.is_some() {
            return r;
        }
    }
    None
}

fn single(t: &[u8], st: usize, buf: &mut [GlyphInfo], pos: usize) -> Option<usize> {
    let format = u16_at(t, st).ok()?;
    let cov = u16_at(t, st + 2).ok()? as usize;
    let gid = buf[pos].glyph;
    let ci = coverage_index(t, st + cov, gid)?;
    let new = match format {
        1 => gid.wrapping_add(u16_at(t, st + 4).ok()?),
        2 => {
            let count = u16_at(t, st + 4).ok()?;
            if ci >= count {
                return None;
            }
            u16_at(t, st + 6 + 2 * ci as usize).ok()?
        }
        _ => return None,
    };
    buf[pos].glyph = new;
    buf[pos].substituted = true;
    Some(1)
}

fn ligature(t: &[u8], st: usize, buf: &mut Vec<GlyphInfo>, pos: usize) -> Option<usize> {
    if u16_at(t, st).ok()? != 1 {
        return None;
    }
    let cov = u16_at(t, st + 2).ok()? as usize;
    let ci = coverage_index(t, st + cov, buf[pos].glyph)? as usize;
    let set_count = u16_at(t, st + 4).ok()? as usize;
    if ci >= set_count {
        return None;
    }
    let set = st + u16_at(t, st + 6 + 2 * ci).ok()? as usize;
    let n = u16_at(t, set).ok()? as usize;
    for i in 0..n {
        let lig = set + u16_at(t, set + 2 + 2 * i).ok()? as usize;
        let glyph = u16_at(t, lig).ok()?;
        let comps = u16_at(t, lig + 2).ok()? as usize;
        if comps == 0 || pos + comps > buf.len() {
            continue;
        }
        let ok = (1..comps).all(|k| {
            u16_at(t, lig + 4 + 2 * (k - 1)).is_ok_and(|c| c == buf[pos + k].glyph)
        });
        if !ok {
            continue;
        }
        let last = pos + comps - 1;
        let cells: usize = buf[pos..=last].iter().map(|b| b.cells).sum();
        let merged = GlyphInfo {
            glyph,
            start: buf[pos].start,
            end: buf[last].end,
            col: buf[pos].col,
            cells,
            substituted: true,
        };
        buf.splice(pos..=last, [merged]);
        return Some(1);
    }
    None
}
