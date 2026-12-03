//! macOS text through the system: CoreText resolves the fallback font of a missing character (`CTFontCreateForString`, Apple's
//! LastResort refused) and lays out multi-character emoji (flags, skin tones, ZWJ families: Apple's `morx` ligatures, through
//! `CTLine`); CoreGraphics rasterises every glyph, colour emoji included. Fonts are read by the system, page by page: a 55 MB CJK
//! font or the 190 MB emoji font is never copied to the heap.
//!
//! Adapted from the `darwin` backend of Alacritty's `crossfont` (Apache-2.0, see `VENDORED.md`): fonts created from the resolved
//! files, `CTFontGetBoundingRectsForGlyphs` for the bitmap box, `CTFontDrawGlyphs` into a CoreGraphics bitmap context, colour
//! fonts recognised by `kCTFontColorGlyphsTrait`. Refusing LastResort as a fallback is what kitty and Ghostty also do.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;

use objc2_core_foundation::{CFArray, CFAttributedString, CFDictionary, CFRange, CFRetained, CFString, CFType, CFURL, CGFloat, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGBitmapContextCreate, CGBitmapContextGetData, CGColorSpace, CGContext, CGImageAlphaInfo};
use objc2_core_text::{kCTFontAttributeName, CTFont, CTFontDescriptor, CTFontManagerCreateFontDescriptorsFromURL, CTFontOrientation, CTFontSymbolicTraits, CTLine, CTRun};

/// One rasterised glyph, in the conventions of `font::Glyph` (`bottom` = distance of the bitmap bottom above the baseline).
pub enum Raster {
    Mask { w: usize, h: usize, left: i32, bottom: i32, data: Vec<u8> },
    /// RGBA, alpha not premultiplied.
    Color { w: usize, h: usize, rgba: Vec<u8> },
}

/// The system emoji font (`sbix` bitmaps and `morx` ligatures).
const EMOJI_FONT: &str = "AppleColorEmoji";

pub struct CoreText {
    /// Regular, Bold, Italic, Bold Italic at size 1 (`None` = no such face: the regular one is used).
    faces: [Option<CFRetained<CTFont>>; 4],
    /// Fonts at a pixel size: (style or fallback slot, size bits).
    sized: HashMap<(usize, u32), CFRetained<CTFont>>,
    /// Fallback font found for a character (`None`: none has it).
    fallback: HashMap<char, Option<usize>>,
    /// Fallback fonts at size 1, by slot (slot = 4 + index).
    fallbacks: Vec<CFRetained<CTFont>>,
    emoji: Option<CFRetained<CTFont>>,
}

fn utf16(c: char) -> ([u16; 2], usize) {
    let mut b = [0u16; 2];
    let n = c.encode_utf16(&mut b).len();
    (b, n)
}

/// Glyph of `c` in `font`, 0 if the font lacks it.
fn glyph_of(font: &CTFont, c: char) -> u16 {
    let (mut chars, n) = utf16(c);
    let mut glyphs = [0u16; 2];
    // SAFETY: both buffers hold `n` (1 or 2) UTF-16 units / glyphs.
    let ok = unsafe { font.glyphs_for_characters(NonNull::new_unchecked(chars.as_mut_ptr()), NonNull::new_unchecked(glyphs.as_mut_ptr()), n as isize) };
    if ok { glyphs[0] } else { 0 }
}

/// First font described by a font file (`.ttc`: the face whose traits match `want`, else the first one).
fn font_from_file(path: &Path, want: CTFontSymbolicTraits) -> Option<CFRetained<CTFont>> {
    let url = CFURL::from_file_path(path)?;
    // SAFETY: plain CoreText calls on a file URL; the array holds CTFontDescriptor values.
    unsafe {
        let descs: CFRetained<CFArray> = CTFontManagerCreateFontDescriptorsFromURL(&url)?;
        let n = descs.count();
        let mut first = None;
        for i in 0..n {
            let d = descs.value_at_index(i) as *const CTFontDescriptor;
            let font = CTFont::with_font_descriptor(&*d, 1.0, std::ptr::null());
            let traits = font.symbolic_traits() & (CTFontSymbolicTraits::TraitBold | CTFontSymbolicTraits::TraitItalic);
            if traits == want {
                return Some(font);
            }
            first.get_or_insert(font);
        }
        first
    }
}

fn is_last_resort(font: &CTFont) -> bool {
    // SAFETY: plain getter.
    let name = unsafe { font.family_name() }.to_string();
    name.trim_start_matches('.').eq_ignore_ascii_case("LastResort")
}

fn is_color(font: &CTFont) -> bool {
    // SAFETY: plain getter.
    unsafe { font.symbolic_traits() }.contains(CTFontSymbolicTraits::TraitColorGlyphs)
}

impl CoreText {
    /// `paths` are the Regular, Bold, Italic and Bold Italic files `font.rs` resolved (`None` = same as Regular). `None` if the
    /// regular one cannot be opened by CoreText.
    pub fn new(paths: &[Option<PathBuf>; 4]) -> Option<CoreText> {
        let want = [
            CTFontSymbolicTraits::empty(),
            CTFontSymbolicTraits::TraitBold,
            CTFontSymbolicTraits::TraitItalic,
            CTFontSymbolicTraits::TraitBold | CTFontSymbolicTraits::TraitItalic,
        ];
        let regular = font_from_file(paths[0].as_deref()?, want[0])?;
        let mut faces: [Option<CFRetained<CTFont>>; 4] = [Some(regular), None, None, None];
        for i in 1..4 {
            // A separate file (SF Mono-Bold.otf), or the matching face of the same collection (Menlo.ttc).
            let f = paths[i].as_deref().and_then(|p| font_from_file(p, want[i]));
            // SAFETY: plain getter.
            faces[i] = f.filter(|f| unsafe { f.symbolic_traits() }.contains(want[i]));
        }
        Some(CoreText { faces, sized: HashMap::new(), fallback: HashMap::new(), fallbacks: Vec::new(), emoji: None })
    }

    pub fn has_style(&self, i: usize) -> bool {
        self.faces[i].is_some()
    }

    fn base(&self, slot: usize) -> &CFRetained<CTFont> {
        if slot >= 4 {
            return &self.fallbacks[slot - 4];
        }
        self.faces[slot].as_ref().or(self.faces[0].as_ref()).expect("regular face")
    }

    /// Font of `slot` (style 0..4 or fallback 4..) at `px` pixels.
    fn at(&mut self, slot: usize, px: f32) -> CFRetained<CTFont> {
        let key = (slot, px.to_bits());
        if let Some(f) = self.sized.get(&key) {
            return f.clone();
        }
        // SAFETY: copy of a valid font at another size.
        let f = unsafe { self.base(slot).copy_with_attributes(px as CGFloat, std::ptr::null(), None) };
        if self.sized.len() > 256 {
            self.sized.clear();
        }
        self.sized.insert(key, f.clone());
        f
    }

    /// (advance of `M`, ascent, descent (negative), line gap) at `px`, from the regular font.
    pub fn metrics(&mut self, px: f32) -> (f32, f32, f32, f32) {
        let f = self.at(0, px);
        let mut g = glyph_of(&f, 'M');
        let mut adv = CGSize { width: 0.0, height: 0.0 };
        // SAFETY: one glyph, one advance.
        unsafe { f.advances_for_glyphs(CTFontOrientation::Horizontal, NonNull::new_unchecked(&mut g), &mut adv, 1) };
        // SAFETY: plain getters.
        let (a, d, l) = unsafe { (f.ascent(), f.descent(), f.leading()) };
        let adv = if adv.width > 0.0 { adv.width as f32 } else { px * 0.6 };
        (adv, a as f32, -(d as f32), l as f32)
    }

    /// Slot (style, or 4 + fallback) and glyph of `c`; the fallback is asked to CoreText once per character.
    fn find(&mut self, c: char, style: usize) -> Option<(usize, u16)> {
        let slot = if self.faces[style].is_some() { style } else { 0 };
        let g = glyph_of(self.base(slot), c);
        if g != 0 {
            return Some((slot, g));
        }
        if slot != 0 {
            let g = glyph_of(self.base(0), c);
            if g != 0 {
                return Some((0, g));
            }
        }
        let fb = match self.fallback.get(&c) {
            Some(fb) => *fb,
            None => {
                let (u, n) = utf16(c);
                let s = CFString::from_str(&String::from_utf16_lossy(&u[..n]));
                // SAFETY: the range covers the whole string.
                let f = unsafe { self.base(0).for_string(&s, CFRange { location: 0, length: n as isize }) };
                let fb = (!is_last_resort(&f) && glyph_of(&f, c) != 0).then(|| {
                    // The same font may serve many characters (Hiragino for every kanji): one slot per family.
                    // SAFETY: plain getter.
                    let fam = unsafe { f.family_name() }.to_string();
                    match self.fallbacks.iter().position(|o| unsafe { o.family_name() }.to_string() == fam) {
                        Some(i) => 4 + i,
                        None => {
                            self.fallbacks.push(f);
                            4 + self.fallbacks.len() - 1
                        }
                    }
                });
                self.fallback.insert(c, fb);
                fb
            }
        }?;
        let g = glyph_of(self.base(fb), c);
        (g != 0).then_some((fb, g))
    }

    /// Glyph of a character in a style, with the system fallback.
    pub fn glyph(&mut self, c: char, style: usize, px: f32) -> Option<Raster> {
        let (slot, g) = self.find(c, style)?;
        let font = self.at(slot, px);
        rasterize(&font, g)
    }

    /// Glyph of the regular font by identifier (ligatures found by `termira-font`).
    pub fn glyph_by_id(&mut self, gid: u16, px: f32) -> Option<Raster> {
        let font = self.at(0, px);
        rasterize(&font, gid)
    }

    /// Colour emoji of a cluster (one or several characters), laid out by CoreText with the system emoji font; `None` unless the
    /// cluster becomes a single colour glyph.
    pub fn emoji(&mut self, text: &str, px: f32) -> Option<Raster> {
        if self.emoji.is_none() {
            // SAFETY: font by PostScript name.
            let f = unsafe { CTFont::with_name(&CFString::from_str(EMOJI_FONT), 1.0, std::ptr::null()) };
            self.emoji = Some(f);
        }
        // SAFETY: copy at another size.
        let font = unsafe { self.emoji.as_ref()?.copy_with_attributes(px as CGFloat, std::ptr::null(), None) };
        if !is_color(&font) {
            return None;
        }
        let s = CFString::from_str(text);
        let key: &CFString = unsafe { kCTFontAttributeName };
        let attrs = CFDictionary::<CFString, CFType>::from_slices(&[key], &[font.as_ref()]);
        // SAFETY: attributed string over a valid string and dictionary; the line and its runs live in this scope.
        unsafe {
            let astr = CFAttributedString::new(None, Some(&s), Some(attrs.as_opaque()))?;
            let line = CTLine::with_attributed_string(&astr);
            if line.glyph_count() != 1 {
                return None;
            }
            let runs = line.glyph_runs();
            let run = runs.value_at_index(0) as *const CTRun;
            let mut g = 0u16;
            (*run).glyphs(CFRange { location: 0, length: 1 }, NonNull::new_unchecked(&mut g));
            if g == 0 {
                return None;
            }
            match rasterize(&font, g)? {
                r @ Raster::Color { .. } => Some(r),
                Raster::Mask { .. } => None,
            }
        }
    }
}

/// Draws glyph `g` of `font` (already at its pixel size) into a CoreGraphics bitmap: alpha mask, or RGBA for a colour font.
fn rasterize(font: &CTFont, mut g: u16) -> Option<Raster> {
    let mut rect = CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: 0.0, height: 0.0 } };
    // SAFETY: one glyph, one rectangle.
    unsafe { font.bounding_rects_for_glyphs(CTFontOrientation::Horizontal, NonNull::new_unchecked(&mut g), &mut rect, 1) };
    if rect.size.width <= 0.0 || rect.size.height <= 0.0 {
        return None;
    }
    // Box in whole pixels around the ink, one pixel of margin for antialiasing.
    let left = rect.origin.x.floor() as i32 - 1;
    let bottom = rect.origin.y.floor() as i32 - 1;
    let w = ((rect.origin.x + rect.size.width).ceil() as i32 + 1 - left).max(1) as usize;
    let h = ((rect.origin.y + rect.size.height).ceil() as i32 + 1 - bottom).max(1) as usize;
    if w > 4096 || h > 4096 {
        return None;
    }
    let color = is_color(font);
    let (bpp, space, info) = if color {
        (4, CGColorSpace::new_device_rgb()?, CGImageAlphaInfo::PremultipliedLast.0)
    } else {
        (1, CGColorSpace::new_device_gray()?, CGImageAlphaInfo::None.0)
    };
    let mut buf = vec![0u8; w * h * bpp];
    // SAFETY: `buf` holds `w * h * bpp` bytes, rows of `w * bpp` bytes, and outlives the context.
    let ctx: CFRetained<CGContext> = unsafe { CGBitmapContextCreate(buf.as_mut_ptr().cast(), w, h, 8, w * bpp, Some(&space), info)? };
    CGContext::set_allows_antialiasing(Some(&ctx), true);
    CGContext::set_should_antialias(Some(&ctx), true);
    CGContext::set_allows_font_smoothing(Some(&ctx), false);
    CGContext::set_should_smooth_fonts(Some(&ctx), false);
    if !color {
        // White ink on black: the gray value is the coverage.
        CGContext::set_gray_fill_color(Some(&ctx), 1.0, 1.0);
    }
    let mut pos = CGPoint { x: -left as CGFloat, y: -bottom as CGFloat };
    // SAFETY: one glyph at one position, drawn into the live context.
    unsafe { font.draw_glyphs(NonNull::new_unchecked(&mut g), NonNull::new_unchecked(&mut pos), 1, &ctx) };
    debug_assert_eq!(CGBitmapContextGetData(Some(&ctx)).cast::<u8>(), buf.as_mut_ptr());
    drop(ctx);
    if color {
        // Premultiplied RGBA to straight alpha (the renderers blend straight RGBA).
        for p in buf.as_chunks_mut::<4>().0 {
            let a = p[3] as u32;
            if a != 0 && a != 255 {
                for c in &mut p[..3] {
                    *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        return Some(Raster::Color { w, h, rgba: buf });
    }
    // Bitmap rows run from the top; `bottom` is the distance of the bitmap bottom above the baseline.
    Some(Raster::Mask { w, h, left, bottom, data: buf })
}
