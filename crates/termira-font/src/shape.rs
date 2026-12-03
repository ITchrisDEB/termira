//! Shaping of a terminal line: characters -> glyphs -> GSUB substitutions, keeping
//! alignment on the cell grid (a ligature of N characters occupies N cells).

use std::ops::Range;

use crate::cellwidth::char_cells;
use crate::cmap::VarGlyph;
use crate::font::Font;
use crate::gsub::Gsub;
use crate::gsub_apply::{apply_lookup, GlyphInfo};

/// Features applied by default: programming and contextual ligatures.
pub const DEFAULT_FEATURES: [[u8; 4]; 3] = [*b"calt", *b"liga", *b"clig"];

/// Glyph positioned on the grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlyphRun {
    pub glyph: u16,
    /// Column of the first occupied cell.
    pub col: usize,
    /// Number of cells occupied (0 for a combining mark, N for a ligature of N cells).
    pub cells: usize,
    /// Corresponding bytes of the source text.
    pub text: Range<usize>,
    /// True if the glyph comes from a GSUB substitution (ligature or contextual form).
    pub substituted: bool,
}

/// Shaper bound to a font, with the lookups of the chosen features already resolved.
pub struct Shaper<'f> {
    font: &'f Font,
    lookups: Vec<u16>,
}

impl<'f> Shaper<'f> {
    /// Shaper with `calt`, `liga`, and `clig`.
    pub fn new(font: &'f Font) -> Self {
        Self::with_features(font, &DEFAULT_FEATURES)
    }

    /// Shaper with an explicit feature list (empty list = no ligatures).
    pub fn with_features(font: &'f Font, features: &[[u8; 4]]) -> Self {
        let lookups = font
            .gsub_table()
            .and_then(|t| Gsub::parse(t).ok())
            .map(|g| g.lookups_for(features))
            .unwrap_or_default();
        Self { font, lookups }
    }

    /// Turns a line of text into glyphs aligned on the grid.
    pub fn shape_line(&self, text: &str) -> Vec<GlyphRun> {
        let mut buf: Vec<GlyphInfo> = Vec::with_capacity(text.len());
        let mut col = 0usize;
        let mut prev: Option<(char, usize)> = None; // last base character and its index
        for (start, c) in text.char_indices() {
            let end = start + c.len_utf8();
            let cells = if c.is_control() { 1 } else { char_cells(c) };
            let is_vs = ('\u{FE00}'..='\u{FE0F}').contains(&c) || ('\u{E0100}'..='\u{E01EF}').contains(&c);
            if is_vs {
                if let Some((base, i)) = prev {
                    buf[i].end = end;
                    if let Some(VarGlyph::Glyph(g)) = self.font.glyph_index_variation(base, c) {
                        buf[i].glyph = g;
                    }
                    continue;
                }
            }
            let glyph = self.font.glyph_index(c).unwrap_or(0);
            let gcol = match prev {
                Some((_, i)) if cells == 0 => buf[i].col,
                _ => col,
            };
            buf.push(GlyphInfo { glyph, start, end, col: gcol, cells, substituted: false });
            if cells > 0 {
                prev = Some((c, buf.len() - 1));
            }
            col += cells;
        }
        if let Some(g) = self.font.gsub_table().and_then(|t| Gsub::parse(t).ok()) {
            for &l in &self.lookups {
                apply_lookup(&g, l, &mut buf);
            }
        }
        buf.into_iter()
            .map(|b| GlyphRun {
                glyph: b.glyph,
                col: b.col,
                cells: b.cells,
                text: b.start..b.end,
                substituted: b.substituted,
            })
            .collect()
    }
}
