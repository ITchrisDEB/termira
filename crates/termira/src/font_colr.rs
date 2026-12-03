//! COLRv1 colour glyphs (and COLRv0): the paint graph is walked by `skrifa` (MIT OR Apache-2.0, Google Fontations) and drawn with
//! `tiny-skia` (BSD-3-Clause, port of Skia's raster pipeline): clips and layers with the 28 compositing modes of the specification are
//! done by tiny-skia, gradients (linear, two-circle radial, sweep) are evaluated per pixel here because tiny-skia 0.11 has no sweep
//! gradient and only the focal case of the radial one. The `ColorPainter` implementation follows the one in the skrifa documentation
//! and the COLRv1 section of the OpenType specification; see `docs/VENDORED.md`.

use skrifa::color::{Brush, ColorPainter, ColorStop, CompositeMode, Extend, Transform};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use tiny_skia::{BlendMode, FillRule, Mask, PathBuilder, Pixmap, PixmapPaint, Rect};

/// A font that may carry colour glyphs in `COLR` (version 0 or 1); owns the font file.
pub struct ColrFont {
    data: Vec<u8>,
}

/// Rendering size of the colour glyph before the caller fits it to the cell.
const PPEM: f32 = 128.0;

impl ColrFont {
    /// `None` unless the file has a readable `COLR` table with a `CPAL` palette.
    pub fn new(data: Vec<u8>) -> Option<ColrFont> {
        let f = FontRef::new(&data).ok()?;
        f.colr().ok()?;
        f.cpal().ok()?;
        Some(ColrFont { data })
    }

    pub fn has_glyph(&self, gid: u16) -> bool {
        FontRef::new(&self.data).ok().is_some_and(|f| f.color_glyphs().get(GlyphId::new(gid as u32)).is_some())
    }

    pub fn glyph_index(&self, c: char) -> Option<u16> {
        let f = FontRef::new(&self.data).ok()?;
        f.charmap().map(c).and_then(|g| u16::try_from(g.to_u32()).ok())
    }

    /// Straight (not premultiplied) RGBA of glyph `gid` on its advance box, `(width, height, pixels)`. The text colour of the
    /// `0xFFFF` palette entry is white.
    pub fn render(&self, gid: u16) -> Option<(usize, usize, Vec<u8>)> {
        let font = FontRef::new(&self.data).ok()?;
        let glyph = font.color_glyphs().get(GlyphId::new(gid as u32))?;
        let metrics = font.metrics(Size::unscaled(), LocationRef::default());
        let upem = metrics.units_per_em as f32;
        let s = PPEM / upem;
        let advance = font.glyph_metrics(Size::unscaled(), LocationRef::default()).advance_width(GlyphId::new(gid as u32)).unwrap_or(upem);
        let (asc, desc) = (metrics.ascent, metrics.descent);
        let (w, h) = (((advance * s).ceil() as u32).clamp(1, 1024), (((asc - desc) * s).ceil() as u32).clamp(1, 1024));
        let cpal = font.cpal().ok()?;
        let records = cpal.color_records_array()?.ok()?;
        let first = cpal.color_record_indices().first().map_or(0, |i| i.get() as usize);
        let palette: Vec<[u8; 4]> = records.iter().skip(first).map(|c| [c.red, c.green, c.blue, c.alpha]).collect();
        let base = tiny_skia::Transform::from_row(s, 0.0, 0.0, -s, 0.0, asc * s);
        let mut p = Canvas::new(&font, w, h, base, palette)?;
        glyph.paint(LocationRef::default(), &mut p).ok()?;
        let pm = p.layers.pop()?;
        Some((w as usize, h as usize, unpremultiply(pm.data())))
    }

    /// COLRv1 specifically (used by tests to show that a glyph is not a v0 layer stack).
    #[cfg(test)]
    pub fn glyph_format_is_v1(&self, gid: u16) -> bool {
        use skrifa::color::ColorGlyphFormat;
        FontRef::new(&self.data).ok().and_then(|f| f.color_glyphs().get_with_format(GlyphId::new(gid as u32), ColorGlyphFormat::ColrV1)).is_some()
    }
}

fn unpremultiply(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for px in data.as_chunks::<4>().0 {
        let a = px[3] as u32;
        if a == 0 {
            out.extend_from_slice(&[0, 0, 0, 0]);
        } else {
            out.extend(px[..3].iter().map(|c| ((*c as u32 * 255 + a / 2) / a).min(255) as u8));
            out.push(a as u8);
        }
    }
    out
}

/// Gradient parameter `t` of a font-space point (`None` = not painted).
type Param = Box<dyn Fn(f32, f32) -> Option<f32>>;

struct Pen(PathBuilder);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.0.quad_to(cx0, cy0, x, y);
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.cubic_to(cx0, cy0, cx1, cy1, x, y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

struct Canvas<'a> {
    font: &'a FontRef<'a>,
    w: u32,
    h: u32,
    palette: Vec<[u8; 4]>,
    layers: Vec<Pixmap>,
    ctm: Vec<tiny_skia::Transform>,
    /// One entry per `push_clip_*`; each is the intersection of everything pushed so far (`None` = unclipped).
    clips: Vec<Option<Mask>>,
}

impl<'a> Canvas<'a> {
    fn new(font: &'a FontRef<'a>, w: u32, h: u32, base: tiny_skia::Transform, palette: Vec<[u8; 4]>) -> Option<Canvas<'a>> {
        Some(Canvas { font, w, h, palette, layers: vec![Pixmap::new(w, h)?], ctm: vec![base], clips: vec![None] })
    }

    fn color(&self, index: u16, alpha: f32) -> [f32; 4] {
        let [r, g, b, a] = if index == 0xFFFF { [255, 255, 255, 255] } else { self.palette.get(index as usize).copied().unwrap_or([0, 0, 0, 255]) };
        [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a as f32 / 255.0 * alpha.clamp(0.0, 1.0)]
    }

    fn clip_with(&mut self, path: &tiny_skia::Path) {
        let ctm = *self.ctm.last().unwrap();
        let mask = match self.clips.last().unwrap() {
            Some(m) => {
                let mut m = m.clone();
                m.intersect_path(path, FillRule::Winding, true, ctm);
                Some(m)
            }
            None => Mask::new(self.w, self.h).map(|mut m| {
                m.fill_path(path, FillRule::Winding, true, ctm);
                m
            }),
        };
        self.clips.push(mask);
    }

    /// Paints `src` (premultiplied RGBA of the canvas size) through the clip.
    fn composite(&mut self, src: &Pixmap, mode: BlendMode) {
        let paint = PixmapPaint { blend_mode: mode, ..PixmapPaint::default() };
        let mask = self.clips.last().unwrap().clone();
        let layer = self.layers.last_mut().unwrap();
        layer.draw_pixmap(0, 0, src.as_ref(), &paint, tiny_skia::Transform::identity(), mask.as_ref());
    }
}

fn blend(m: CompositeMode) -> BlendMode {
    match m {
        CompositeMode::Clear => BlendMode::Clear,
        CompositeMode::Src => BlendMode::Source,
        CompositeMode::Dest => BlendMode::Destination,
        CompositeMode::SrcOver => BlendMode::SourceOver,
        CompositeMode::DestOver => BlendMode::DestinationOver,
        CompositeMode::SrcIn => BlendMode::SourceIn,
        CompositeMode::DestIn => BlendMode::DestinationIn,
        CompositeMode::SrcOut => BlendMode::SourceOut,
        CompositeMode::DestOut => BlendMode::DestinationOut,
        CompositeMode::SrcAtop => BlendMode::SourceAtop,
        CompositeMode::DestAtop => BlendMode::DestinationAtop,
        CompositeMode::Xor => BlendMode::Xor,
        CompositeMode::Plus => BlendMode::Plus,
        CompositeMode::Screen => BlendMode::Screen,
        CompositeMode::Overlay => BlendMode::Overlay,
        CompositeMode::Darken => BlendMode::Darken,
        CompositeMode::Lighten => BlendMode::Lighten,
        CompositeMode::ColorDodge => BlendMode::ColorDodge,
        CompositeMode::ColorBurn => BlendMode::ColorBurn,
        CompositeMode::HardLight => BlendMode::HardLight,
        CompositeMode::SoftLight => BlendMode::SoftLight,
        CompositeMode::Difference => BlendMode::Difference,
        CompositeMode::Exclusion => BlendMode::Exclusion,
        CompositeMode::Multiply => BlendMode::Multiply,
        CompositeMode::HslHue => BlendMode::Hue,
        CompositeMode::HslSaturation => BlendMode::Saturation,
        CompositeMode::HslColor => BlendMode::Color,
        CompositeMode::HslLuminosity => BlendMode::Luminosity,
        _ => BlendMode::SourceOver,
    }
}

impl ColorPainter for Canvas<'_> {
    fn push_transform(&mut self, t: Transform) {
        let m = tiny_skia::Transform::from_row(t.xx, t.yx, t.xy, t.yy, t.dx, t.dy);
        let top = *self.ctm.last().unwrap();
        self.ctm.push(top.pre_concat(m));
    }

    fn pop_transform(&mut self) {
        if self.ctm.len() > 1 {
            self.ctm.pop();
        }
    }

    fn push_clip_glyph(&mut self, glyph_id: GlyphId) {
        let mut pen = Pen(PathBuilder::new());
        if let Some(g) = self.font.outline_glyphs().get(glyph_id) {
            let _ = g.draw(DrawSettings::unhinted(Size::unscaled(), LocationRef::default()), &mut pen);
        }
        match pen.0.finish() {
            Some(path) => self.clip_with(&path),
            // An empty outline clips everything.
            None => {
                let m = Mask::new(self.w, self.h);
                self.clips.push(m);
            }
        }
    }

    fn push_clip_box(&mut self, b: skrifa::raw::types::BoundingBox<f32>) {
        match Rect::from_ltrb(b.x_min, b.y_min, b.x_max, b.y_max).map(PathBuilder::from_rect) {
            Some(path) => self.clip_with(&path),
            None => self.clips.push(Mask::new(self.w, self.h)),
        }
    }

    fn pop_clip(&mut self) {
        if self.clips.len() > 1 {
            self.clips.pop();
        }
    }

    fn fill(&mut self, brush: Brush<'_>) {
        let Some(mut src) = Pixmap::new(self.w, self.h) else { return };
        let inv = self.ctm.last().unwrap().invert();
        match &brush {
            Brush::Solid { palette_index, alpha } => {
                let [r, g, b, a] = self.color(*palette_index, *alpha);
                src.fill(tiny_skia::Color::from_rgba(r, g, b, a).unwrap_or(tiny_skia::Color::TRANSPARENT));
            }
            _ => {
                let Some(inv) = inv else { return };
                let stops_of = |stops: &[ColorStop]| -> Vec<(f32, [f32; 4])> {
                    let mut v: Vec<(f32, [f32; 4])> = stops.iter().map(|s| (s.offset, self.color(s.palette_index, s.alpha))).collect();
                    v.sort_by(|a, b| a.0.total_cmp(&b.0));
                    v
                };
                let (stops, extend, param): (Vec<(f32, [f32; 4])>, Extend, Param) = match &brush {
                    Brush::LinearGradient { p0, p1, color_stops, extend } => {
                        let (dx, dy) = (p1.x - p0.x, p1.y - p0.y);
                        let (p0x, p0y) = (p0.x, p0.y);
                        let len2 = dx * dx + dy * dy;
                        (stops_of(color_stops), *extend, Box::new(move |x, y| (len2 > 0.0).then(|| ((x - p0x) * dx + (y - p0y) * dy) / len2)))
                    }
                    Brush::RadialGradient { c0, r0, c1, r1, color_stops, extend } => {
                        let (c0, r0, c1, r1) = (*c0, *r0, *c1, *r1);
                        (stops_of(color_stops), *extend, Box::new(move |x, y| two_circle(c0.x, c0.y, r0, c1.x, c1.y, r1, x, y)))
                    }
                    Brush::SweepGradient { c0, start_angle, end_angle, color_stops, extend } => {
                        let (c0, a0, a1) = (*c0, *start_angle, *end_angle);
                        (
                            stops_of(color_stops),
                            *extend,
                            Box::new(move |x, y| {
                                // skrifa hands over Skia's convention: angles in degrees, clockwise from +x (it has already turned the
                                // specification's counter-clockwise angles into `360 - angle`), so the y axis of font space is flipped here.
                                let mut a = (c0.y - y).atan2(x - c0.x).to_degrees();
                                if a < 0.0 {
                                    a += 360.0;
                                }
                                (a1 != a0).then(|| (a - a0) / (a1 - a0))
                            }),
                        )
                    }
                    Brush::Solid { .. } => return,
                };
                if stops.is_empty() {
                    return;
                }
                let w = self.w as usize;
                for (i, px) in src.data_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let mut pt = tiny_skia::Point::from_xy((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
                    inv.map_point(&mut pt);
                    let Some(t) = param(pt.x, pt.y) else { continue };
                    let Some(c) = sample(&stops, extend, t) else { continue };
                    // Interpolated in premultiplied space (OpenType: "premultiplied RGBA").
                    let a = c[3];
                    px.copy_from_slice(&[(c[0] * 255.0 + 0.5) as u8, (c[1] * 255.0 + 0.5) as u8, (c[2] * 255.0 + 0.5) as u8, (a * 255.0 + 0.5) as u8]);
                }
            }
        }
        self.composite(&src, BlendMode::SourceOver);
    }

    fn push_layer(&mut self, _mode: CompositeMode) {
        if let Some(p) = Pixmap::new(self.w, self.h) {
            self.layers.push(p);
        }
    }

    fn pop_layer_with_mode(&mut self, mode: CompositeMode) {
        if self.layers.len() > 1
            && let Some(top) = self.layers.pop()
        {
            self.composite(&top, blend(mode));
        }
    }
}

/// Colour at `t` along the stops: premultiplied, linearly interpolated, extended by `extend`.
fn sample(stops: &[(f32, [f32; 4])], extend: Extend, t: f32) -> Option<[f32; 4]> {
    let (first, last) = (stops[0].0, stops[stops.len() - 1].0);
    let t = match extend {
        Extend::Pad => t,
        Extend::Repeat => {
            let span = (last - first).max(f32::EPSILON);
            first + (t - first).rem_euclid(span)
        }
        Extend::Reflect => {
            let span = (last - first).max(f32::EPSILON);
            let m = (t - first).rem_euclid(2.0 * span);
            first + if m > span { 2.0 * span - m } else { m }
        }
        _ => t,
    };
    let pm = |c: [f32; 4]| [c[0] * c[3], c[1] * c[3], c[2] * c[3], c[3]];
    if t <= first {
        return Some(pm(stops[0].1));
    }
    if t >= last {
        return Some(pm(stops[stops.len() - 1].1));
    }
    for w in stops.windows(2) {
        let ((o0, c0), (o1, c1)) = (w[0], w[1]);
        if t >= o0 && t <= o1 {
            let k = if o1 > o0 { (t - o0) / (o1 - o0) } else { 1.0 };
            let (a, b) = (pm(c0), pm(c1));
            return Some([0, 1, 2, 3].map(|i| a[i] + (b[i] - a[i]) * k));
        }
    }
    None
}

/// Parameter `t` of the gradient between two circles (the largest `t` whose circle has a non-negative radius and contains the point),
/// as in the canvas / COLRv1 definition; `None` outside the cone.
#[allow(clippy::too_many_arguments)]
fn two_circle(x0: f32, y0: f32, r0: f32, x1: f32, y1: f32, r1: f32, px: f32, py: f32) -> Option<f32> {
    let (cdx, cdy, dr) = (x1 - x0, y1 - y0, r1 - r0);
    let (pdx, pdy) = (px - x0, py - y0);
    let a = cdx * cdx + cdy * cdy - dr * dr;
    let b = pdx * cdx + pdy * cdy + r0 * dr;
    let c = pdx * pdx + pdy * pdy - r0 * r0;
    let ok = |t: f32| r0 + t * dr >= 0.0;
    if a.abs() < 1e-6 {
        if b.abs() < 1e-9 {
            return None;
        }
        let t = c / (2.0 * b);
        return ok(t).then_some(t);
    }
    let disc = b * b - a * c;
    if disc < 0.0 {
        return None;
    }
    let sq = disc.sqrt();
    let (t1, t2) = ((b + sq) / a, (b - sq) / a);
    let (hi, lo) = if t1 > t2 { (t1, t2) } else { (t2, t1) };
    if ok(hi) {
        Some(hi)
    } else if ok(lo) {
        Some(lo)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FONT: &[u8] = include_bytes!("../testdata/colrv1-test.ttf");

    fn render(c: char) -> (usize, Vec<u8>) {
        let f = ColrFont::new(FONT.to_vec()).expect("COLR font");
        let gid = f.glyph_index(c).expect("glyph");
        assert!(f.glyph_format_is_v1(gid), "U+{:X} must be a COLRv1 glyph", c as u32);
        let (w, h, px) = f.render(gid).expect("rendered");
        assert_eq!((w, h), (128, 128), "advance box 1000 x (900+100) units at 128 ppem");
        (w, px)
    }

    /// Straight RGBA at the font-space point `(x, y)` (1000 units per em, baseline at 900 units from the top).
    fn at(w: usize, px: &[u8], x: f32, y: f32) -> [u8; 4] {
        let (cx, cy) = ((x * 0.128) as usize, ((900.0 - y) * 0.128) as usize);
        px[(cy * w + cx) * 4..][..4].try_into().unwrap()
    }

    fn near(a: [u8; 4], b: [u8; 4], tol: i32) -> bool {
        a.iter().zip(b).all(|(x, y)| (*x as i32 - y as i32).abs() <= tol)
    }

    #[test]
    fn solid_fill_clipped_by_the_glyph() {
        let (w, px) = render('\u{E000}');
        assert_eq!(at(w, &px, 500.0, 500.0), [255, 0, 0, 255]);
        assert_eq!(at(w, &px, 50.0, 500.0)[3], 0, "outside the glyph outline");
    }

    #[test]
    fn linear_gradient_goes_from_red_to_blue() {
        let (w, px) = render('\u{E001}');
        let (l, m, r) = (at(w, &px, 130.0, 500.0), at(w, &px, 500.0, 500.0), at(w, &px, 870.0, 500.0));
        assert!(l[0] > 220 && l[2] < 40, "left is red: {l:?}");
        assert!(r[2] > 220 && r[0] < 40, "right is blue: {r:?}");
        assert!(m[0] > 100 && m[0] < 160 && m[2] > 100 && m[2] < 160, "middle is a mix: {m:?}");
    }

    #[test]
    fn radial_gradient_with_a_single_centre() {
        let (w, px) = render('\u{E002}');
        assert!(near(at(w, &px, 500.0, 500.0), [255, 255, 0, 255], 12), "centre yellow");
        let edge = at(w, &px, 500.0, 860.0);
        assert!(edge[1] > 200 && edge[0] < 60 && edge[3] == 255, "edge green: {edge:?}");
        assert_eq!(at(w, &px, 130.0, 130.0)[3], 0, "the corner is outside the circle outline");
    }

    #[test]
    fn two_circle_radial_gradient_is_not_symmetric() {
        let (w, px) = render('\u{E003}');
        // Start circle (350, 500) r 100 is red; the far side of the end circle (500, 500) r 400 is blue.
        assert!(near(at(w, &px, 350.0, 500.0), [255, 0, 0, 255], 25), "inside the start circle: red {:?}", at(w, &px, 350.0, 500.0));
        let far = at(w, &px, 890.0, 500.0);
        assert!(far[2] > 200 && far[0] < 60, "far right blue: {far:?}");
        // Along the axis the circles move right while growing: a point at x = 600 is reached at t = 1/3 (rightmost point 450 + 450 t).
        let mid = at(w, &px, 600.0, 500.0);
        assert!(near(mid, [170, 0, 85, 255], 30), "one third of the way: {mid:?}");
    }

    #[test]
    fn sweep_gradient_turns_around_the_centre() {
        let (w, px) = render('\u{E004}');
        // 0 .. 180 degrees counter-clockwise from +x: right of the centre red, above it half way, left of it blue.
        let right = at(w, &px, 880.0, 540.0);
        let up = at(w, &px, 500.0, 880.0);
        let left = at(w, &px, 120.0, 520.0);
        assert!(right[0] > 230 && right[2] < 30, "start of the sweep is red: {right:?}");
        assert!(up[0] > 90 && up[0] < 170 && up[2] > 90 && up[2] < 170, "a quarter turn is half way: {up:?}");
        assert!(left[2] > 230 && left[0] < 30, "end of the sweep is blue: {left:?}");
    }

    #[test]
    fn transform_scales_the_layer() {
        let (w, px) = render('\u{E005}');
        assert_eq!(at(w, &px, 200.0, 200.0), [0, 0, 255, 255], "inside the half-size square (50..450)");
        assert_eq!(at(w, &px, 700.0, 700.0)[3], 0, "outside it");
    }

    #[test]
    fn composite_mode_src_in_keeps_the_source_where_the_backdrop_is() {
        let (w, px) = render('\u{E006}');
        assert_eq!(at(w, &px, 500.0, 500.0), [0, 0, 255, 255], "circle in blue");
        assert_eq!(at(w, &px, 130.0, 130.0)[3], 0, "the red backdrop itself is gone");
    }

    #[test]
    fn layers_are_stacked_in_order() {
        let (w, px) = render('\u{E007}');
        assert_eq!(at(w, &px, 500.0, 500.0), [255, 0, 0, 255], "red circle on top");
        assert_eq!(at(w, &px, 130.0, 130.0), [0, 255, 0, 255], "green square below");
    }

    #[test]
    fn a_font_without_colr_is_refused() {
        assert!(ColrFont::new(vec![0, 1, 2, 3]).is_none());
    }
}
