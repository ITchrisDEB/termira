//! `cosmic` text engine (`appearance.text_engine = "cosmic"`, needs the `cosmic` feature): font matching, shaping (harfrust)
//! and rasterisation (swash, including colour outlines and colour bitmaps) done by `cosmic-text`.
//!
//! The files are the ones `font.rs` already resolved (fontconfig or directory scan), so both engines draw the same fonts; the
//! rest of the system fonts are only loaded the first time a character is missing from them (fallback).

use std::path::PathBuf;

use cosmic_text::fontdb::{self, Database};
use cosmic_text::{Attrs, Buffer, CacheKey, CacheKeyFlags, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent};

/// One rasterised glyph, in the conventions of `font::Glyph` (`bottom` = distance of the bitmap bottom above the baseline).
pub enum Raster {
    Mask { w: usize, h: usize, left: i32, bottom: i32, data: Vec<u8> },
    /// RGBA, alpha not premultiplied.
    Color { w: usize, h: usize, rgba: Vec<u8> },
}

#[derive(Clone)]
struct Face {
    family: String,
    weight: fontdb::Weight,
    style: fontdb::Style,
    id: fontdb::ID,
}

pub struct Cosmic {
    fs: FontSystem,
    sc: SwashCache,
    buf: Buffer,
    faces: [Option<Face>; 4],
    system_loaded: bool,
}

impl Cosmic {
    /// `paths` are the Regular, Bold, Italic and Bold Italic files (`None` = same as Regular). `None` if the regular one cannot be read.
    pub fn new(paths: &[Option<PathBuf>; 4]) -> Option<Cosmic> {
        let mut db = Database::new();
        for p in paths.iter().flatten() {
            let _ = db.load_font_file(p);
        }
        let find = |p: &PathBuf| -> Option<Face> {
            db.faces()
                .find(|f| matches!(&f.source, fontdb::Source::File(q) if q == p))
                .map(|f| Face { family: f.families.first().map(|x| x.0.clone()).unwrap_or_default(), weight: f.weight, style: f.style, id: f.id })
        };
        let faces: [Option<Face>; 4] = std::array::from_fn(|i| paths[i].as_ref().and_then(find));
        faces[0].as_ref()?;
        let mut fs = FontSystem::new_with_locale_and_db("en-US".into(), db);
        let buf = Buffer::new(&mut fs, Metrics::new(16.0, 16.0));
        Some(Cosmic { fs, sc: SwashCache::new(), buf, faces, system_loaded: false })
    }

    pub fn has_style(&self, i: usize) -> bool {
        self.faces[i].is_some()
    }

    fn face(&self, i: usize) -> &Face {
        self.faces[i].as_ref().or(self.faces[0].as_ref()).expect("regular face")
    }

    /// Shapes `c` alone; returns (font id, weight, glyph id, advance) of the first glyph. Loads the system fonts once if the
    /// configured ones lack the character.
    fn shape_char(&mut self, c: char, style: usize, px: f32) -> Option<(fontdb::ID, fontdb::Weight, u16, f32)> {
        for attempt in 0..2 {
            let f = self.face(style).clone();
            let attrs = Attrs::new().family(Family::Name(&f.family)).weight(f.weight).style(f.style);
            self.buf.set_metrics(Metrics::new(px, px));
            self.buf.set_text(c.encode_utf8(&mut [0; 4]), &attrs, Shaping::Advanced, None);
            self.buf.shape_until_scroll(&mut self.fs, false);
            let g = self.buf.layout_runs().next().and_then(|r| r.glyphs.first().map(|g| (g.font_id, g.font_weight, g.glyph_id, g.w)));
            match g {
                Some((_, _, 0, _)) | None if attempt == 0 && !self.system_loaded => {
                    self.system_loaded = true;
                    self.fs.db_mut().load_system_fonts();
                }
                Some((_, _, 0, _)) | None => return None,
                Some(g) => return Some(g),
            }
        }
        None
    }

    /// (advance of `M`, ascent, descent (negative), line gap) at `px`, from the regular font.
    pub fn metrics(&mut self, px: f32) -> (f32, f32, f32, f32) {
        let adv = self.shape_char('M', 0, px).map_or(px * 0.6, |g| g.3);
        let (id, w) = (self.face(0).id, self.face(0).weight);
        let m = self.fs.get_font(id, w).map(|f| {
            let m = f.metrics();
            let s = px / m.units_per_em.max(1) as f32;
            (m.ascent * s, m.descent * s, m.leading * s)
        });
        let (a, d, g) = m.unwrap_or((px * 0.8, -px * 0.2, 0.0));
        (adv, a, if d > 0.0 { -d } else { d }, g)
    }

    fn render(&mut self, key: CacheKey) -> Option<Raster> {
        let img = self.sc.get_image(&mut self.fs, key).as_ref()?;
        let (w, h) = (img.placement.width as usize, img.placement.height as usize);
        if w == 0 || h == 0 {
            return None;
        }
        match img.content {
            SwashContent::Mask => Some(Raster::Mask { w, h, left: img.placement.left, bottom: img.placement.top - h as i32, data: img.data.clone() }),
            SwashContent::Color => Some(Raster::Color { w, h, rgba: img.data.clone() }),
            SwashContent::SubpixelMask => None,
        }
    }

    /// Glyph of a character in a style, with fallback to the other system fonts.
    pub fn glyph(&mut self, c: char, style: usize, px: f32) -> Option<Raster> {
        let (id, weight, gid, _) = self.shape_char(c, style, px)?;
        let (key, _, _) = CacheKey::new(id, gid, px, (0.0, 0.0), weight, CacheKeyFlags::DISABLE_HINTING);
        self.render(key)
    }

    /// Glyph of the regular font by identifier (ligatures found by `termira-font`).
    pub fn glyph_by_id(&mut self, gid: u16, px: f32) -> Option<Raster> {
        let f = self.face(0).clone();
        let (key, _, _) = CacheKey::new(f.id, gid, px, (0.0, 0.0), f.weight, CacheKeyFlags::DISABLE_HINTING);
        self.render(key)
    }
}
