//! Loaded font: entry point of the API (cmap, metrics, outlines, rasterization, shaping).

use std::ops::Range;
use std::path::Path;

use crate::cmap::{CmapIndex, VarGlyph};
use crate::error::{FontError, Result};
use crate::glyf::Glyf;
use crate::name::Names;
use crate::outline::Outline;
use crate::raster::{rasterize, Bitmap};
use crate::sfnt::Sfnt;
use crate::shape::{GlyphRun, Shaper};
use crate::tables::{advance, parse_maxp, Head, Hhea, Os2, Post};

/// Vertical metrics of a line of text, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineMetrics {
    pub ascent: f32,
    /// Negative value below the baseline.
    pub descent: f32,
    pub line_gap: f32,
}

impl LineMetrics {
    /// Line height: ascent - descent + line_gap.
    pub fn height(&self) -> f32 {
        self.ascent - self.descent + self.line_gap
    }
}

/// Terminal cell metrics, in integer pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellMetrics {
    pub width: u32,
    pub height: u32,
    /// Distance from the top of the cell to the baseline.
    pub baseline: u32,
    /// Distance from the top of the cell to the top of the underline.
    pub underline_top: u32,
    pub underline_thickness: u32,
}

/// Bytes of a font: a `Vec`, or any storage the caller keeps alive (a file mapped in memory, so that a 190 MB emoji font is not copied
/// to the heap).
pub type FontBytes = Box<dyn AsRef<[u8]> + Send + Sync>;

/// TrueType/OpenType font (`glyf` outlines) that owns its bytes.
pub struct Font {
    data: FontBytes,
    head: Head,
    hhea: Hhea,
    num_glyphs: u16,
    post: Post,
    os2: Option<Os2>,
    cmap: CmapIndex,
    cmap_r: Range<usize>,
    loca: Range<usize>,
    glyf: Range<usize>,
    hmtx: Range<usize>,
    gsub: Option<Range<usize>>,
    name: Option<Range<usize>>,
    /// Color bitmaps (`CBLC`, `CBDT`): Noto Color Emoji glyphs.
    color: Option<(Range<usize>, Range<usize>)>,
    /// Color bitmaps (`sbix`): Apple Color Emoji glyphs.
    sbix: Option<Range<usize>>,
}

impl Font {
    /// Loads font `index` (0 when not a collection) from bytes.
    pub fn from_bytes(data: Vec<u8>, index: u32) -> Result<Self> {
        Self::from_storage(Box::new(data), index)
    }

    /// Loads font `index` from bytes kept in any storage (see [`FontBytes`]).
    pub fn from_storage(data: FontBytes, index: u32) -> Result<Self> {
        let sfnt = Sfnt::parse((*data).as_ref(), index)?;
        let head = Head::parse(sfnt.require(b"head", "head")?)?;
        let num_glyphs = parse_maxp(sfnt.require(b"maxp", "maxp")?)?;
        let hhea = Hhea::parse(sfnt.require(b"hhea", "hhea")?)?;
        let post = sfnt.table(b"post").and_then(|t| Post::parse(t).ok()).unwrap_or_default();
        let os2 = sfnt.table(b"OS/2").and_then(|t| Os2::parse(t).ok());
        let cmap_t = sfnt.require(b"cmap", "cmap")?;
        let cmap = CmapIndex::parse(cmap_t)?;
        let range = |tag: &[u8; 4], n: &'static str| {
            sfnt.require(tag, n)?;
            sfnt.range(tag).ok_or(FontError::Truncated(n))
        };
        let cmap_r = range(b"cmap", "cmap")?;
        let hmtx = range(b"hmtx", "hmtx")?;
        if sfnt.table(b"glyf").is_none() && sfnt.is_cff {
            return Err(FontError::Unsupported("outlines CFF/CFF2"));
        }
        // A color-bitmap-only font (Noto Color Emoji) has neither `loca` nor `glyf`: outlines are then empty.
        let has_color = (sfnt.range(b"CBLC").is_some() && sfnt.range(b"CBDT").is_some()) || sfnt.range(b"sbix").is_some();
        let (loca, glyf) = if has_color && sfnt.range(b"glyf").is_none() { (0..0, 0..0) } else { (range(b"loca", "loca")?, range(b"glyf", "glyf")?) };
        let gsub = sfnt.range(b"GSUB");
        let name = sfnt.range(b"name");
        let color = sfnt.range(b"CBLC").zip(sfnt.range(b"CBDT"));
        let sbix = sfnt.range(b"sbix");
        drop(sfnt);
        Ok(Self { data, head, hhea, num_glyphs, post, os2, cmap, cmap_r, loca, glyf, hmtx, gsub, name, color, sbix })
    }

    /// Loads a font from a file.
    pub fn from_file(path: &Path, index: u32) -> Result<Self> {
        Self::from_bytes(std::fs::read(path)?, index)
    }

    /// Does the font carry color bitmaps (`CBDT` or `sbix`)?
    pub fn has_color_bitmaps(&self) -> bool {
        self.color.is_some() || self.sbix.is_some()
    }

    /// Color bitmap (PNG) of glyph `gid`, if it exists.
    pub fn color_glyph(&self, gid: u16) -> Option<crate::color::ColorGlyph<'_>> {
        if let Some((cblc, cbdt)) = self.color.as_ref() {
            return crate::color::find(self.bytes().get(cblc.clone())?, self.bytes().get(cbdt.clone())?, gid).ok().flatten();
        }
        crate::color::find_sbix(self.bytes().get(self.sbix.clone()?)?, self.num_glyphs, gid).ok().flatten()
    }

    fn bytes(&self) -> &[u8] {
        (*self.data).as_ref()
    }

    /// Number of glyphs.
    pub fn num_glyphs(&self) -> u16 {
        self.num_glyphs
    }

    /// Font units per em.
    pub fn units_per_em(&self) -> u16 {
        self.head.units_per_em
    }

    pub(crate) fn gsub_table(&self) -> Option<&[u8]> {
        self.bytes().get(self.gsub.clone()?)
    }

    /// Font names (family, subfamily, ...).
    pub fn names(&self) -> Names {
        self.name
            .clone()
            .and_then(|r| self.bytes().get(r))
            .and_then(|t| Names::parse(t).ok())
            .unwrap_or_default()
    }

    /// Weight (OS/2 usWeightClass, 400 by default).
    pub fn weight(&self) -> u16 {
        self.os2.map_or(400, |o| o.weight)
    }

    /// True for an italic/oblique font.
    pub fn is_italic(&self) -> bool {
        self.head.mac_style & 2 != 0 || self.os2.is_some_and(|o| o.italic)
    }

    /// True if the font is fixed-pitch (table `post`).
    pub fn is_monospaced(&self) -> bool {
        self.post.is_fixed_pitch
    }

    /// Glyph of a character (`None` if the font does not contain it).
    pub fn glyph_index(&self, c: char) -> Option<u16> {
        let t = self.bytes().get(self.cmap_r.clone())?;
        self.cmap.lookup(t, c).filter(|&g| g < self.num_glyphs)
    }

    /// Glyph of a character + variation selector sequence (cmap format 14).
    pub fn glyph_index_variation(&self, c: char, selector: char) -> Option<VarGlyph> {
        let t = self.bytes().get(self.cmap_r.clone())?;
        match self.cmap.lookup_variation(t, c, selector)? {
            VarGlyph::Glyph(g) if g >= self.num_glyphs => None,
            v => Some(v),
        }
    }

    /// Glyph advance in font units.
    pub fn advance_units(&self, gid: u16) -> Result<u16> {
        let t = self.bytes().get(self.hmtx.clone()).ok_or(FontError::Truncated("hmtx"))?;
        advance(t, self.hhea.num_h_metrics, gid)
    }

    /// Glyph outline in font units.
    pub fn outline(&self, gid: u16) -> Result<Outline> {
        let get = |r: &Range<usize>, n| self.bytes().get(r.clone()).ok_or(FontError::Truncated(n));
        Glyf {
            loca: get(&self.loca, "loca")?,
            glyf: get(&self.glyf, "glyf")?,
            long_loca: self.head.index_to_loc_format == 1,
            num_glyphs: self.num_glyphs,
        }
        .outline(gid)
    }

    /// Coverage bitmap of the glyph at `px` pixels per em.
    pub fn rasterize(&self, gid: u16, px: f32) -> Result<Bitmap> {
        self.rasterize_at(gid, px, 0.0, 0.0)
    }

    /// Like [`Font::rasterize`] with a subpixel offset (`oy` upward).
    pub fn rasterize_at(&self, gid: u16, px: f32, ox: f32, oy: f32) -> Result<Bitmap> {
        rasterize(&self.outline(gid)?, px / self.head.units_per_em as f32, ox, oy)
    }

    /// Line metrics at `px` pixels per em.
    pub fn line_metrics(&self, px: f32) -> LineMetrics {
        let s = px / self.head.units_per_em as f32;
        let (mut a, mut d) = (self.hhea.ascent as f32, self.hhea.descent as f32);
        if a == 0.0 && d == 0.0 {
            if let Some((ta, td)) = self.os2.and_then(|o| Some((o.typo_ascender?, o.typo_descender?))) {
                (a, d) = (ta as f32, td as f32);
            }
        }
        LineMetrics { ascent: a * s, descent: d * s, line_gap: self.hhea.line_gap as f32 * s }
    }

    /// Terminal cell metrics: width of “M” (or of glyph 0), rounded line height.
    pub fn cell_metrics(&self, px: f32) -> CellMetrics {
        let s = px / self.head.units_per_em as f32;
        let adv = self
            .glyph_index('M')
            .or_else(|| self.glyph_index('0'))
            .and_then(|g| self.advance_units(g).ok())
            .unwrap_or(self.head.units_per_em / 2);
        let lm = self.line_metrics(px);
        let ascent = lm.ascent.round().max(0.0);
        let descent = (-lm.descent).round().max(0.0);
        let gap = lm.line_gap.round().max(0.0);
        let height = (ascent + descent + gap).max(1.0);
        let baseline = (ascent + (gap / 2.0).floor()).min(height);
        let thick = (self.post.underline_thickness as f32 * s).round().max(1.0);
        let pos = self.post.underline_position as f32 * s; // negative below the baseline
        let top = (baseline - pos.round()).clamp(0.0, height - 1.0);
        CellMetrics {
            width: (adv as f32 * s).round().max(1.0) as u32,
            height: height as u32,
            baseline: baseline as u32,
            underline_top: top as u32,
            underline_thickness: thick as u32,
        }
    }

    /// Shapes a line with the default features (`calt`, `liga`, `clig`).
    pub fn shape_line(&self, text: &str) -> Vec<GlyphRun> {
        Shaper::new(self).shape_line(text)
    }

    /// Like [`Font::shape_line`] with an explicit feature list (Noto emoji go through `ccmp`, `rlig`, and `liga`).
    pub fn shape_line_with(&self, text: &str, features: &[[u8; 4]]) -> Vec<GlyphRun> {
        Shaper::with_features(self, features).shape_line(text)
    }
}
