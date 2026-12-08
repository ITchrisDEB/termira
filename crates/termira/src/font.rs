//! Font discovery, rasterisation and glyph cache.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::builtin;
#[cfg(feature = "cosmic")]
use crate::font_cosmic::{Cosmic, Raster};
#[cfg(not(feature = "cosmic"))]
use nocosmic::{Cosmic, Raster};
#[cfg(target_os = "macos")]
use crate::font_coretext::{CoreText, Raster as CtRaster};
#[cfg(not(target_os = "macos"))]
use nocoretext::{CoreText, CtRaster};

/// Text engine: `fontdue` (default; rasterisation only, shaping and emoji by `termira-font`) or `cosmic` (`cosmic-text`: matching,
/// shaping and swash rasterisation, colour outlines included; needs the `cosmic` feature).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TextEngine {
    Fontdue,
    Cosmic,
}

static ENGINE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Engine chosen by `appearance.text_engine`. A build without the `cosmic` feature keeps `fontdue` (and says so).
pub fn set_text_engine(e: TextEngine) {
    if e == TextEngine::Cosmic && !cfg!(feature = "cosmic") {
        eprintln!("termira: this build has no cosmic text engine (rebuild with --features cosmic); using fontdue");
        return;
    }
    ENGINE.store(e as u8, std::sync::atomic::Ordering::Relaxed);
}

/// `TERMIRA_TEXT_ENGINE=fontdue|cosmic` takes precedence over the configuration (tests, benchmarks).
pub fn text_engine() -> TextEngine {
    match std::env::var("TERMIRA_TEXT_ENGINE").as_deref() {
        Ok("cosmic") if cfg!(feature = "cosmic") => TextEngine::Cosmic,
        Ok("fontdue") => TextEngine::Fontdue,
        _ if ENGINE.load(std::sync::atomic::Ordering::Relaxed) == TextEngine::Cosmic as u8 => TextEngine::Cosmic,
        _ => TextEngine::Fontdue,
    }
}

/// CoreText exists on macOS only: elsewhere this engine is never built.
#[cfg(not(target_os = "macos"))]
mod nocoretext {
    use std::path::PathBuf;

    #[allow(dead_code)] // matched by `font.rs`, never built off macOS
    pub enum CtRaster {
        Mask { w: usize, h: usize, left: i32, bottom: i32, data: Vec<u8> },
        Color { w: usize, h: usize, rgba: Vec<u8> },
    }
    pub struct CoreText;
    impl CoreText {
        pub fn new(_: &[Option<PathBuf>; 4]) -> Option<CoreText> {
            None
        }
        pub fn has_style(&self, _: usize) -> bool {
            false
        }
        pub fn metrics(&mut self, _: f32) -> (f32, f32, f32, f32) {
            (0.0, 0.0, 0.0, 0.0)
        }
        pub fn glyph(&mut self, _: char, _: usize, _: f32) -> Option<CtRaster> {
            None
        }
        pub fn glyph_by_id(&mut self, _: u16, _: f32) -> Option<CtRaster> {
            None
        }
        pub fn emoji(&mut self, _: &str, _: f32) -> Option<CtRaster> {
            None
        }
    }
}

#[cfg(not(feature = "cosmic"))]
mod nocosmic {
    use std::path::PathBuf;
    /// Same shape as the real one; never built.
    #[allow(dead_code)] // matched by `font.rs`, never built without the `cosmic` feature
    pub enum Raster {
        Mask { w: usize, h: usize, left: i32, bottom: i32, data: Vec<u8> },
        Color { w: usize, h: usize, rgba: Vec<u8> },
    }
    /// Never built: `text_engine()` cannot return `Cosmic` without the feature.
    pub struct Cosmic;
    impl Cosmic {
        pub fn new(_: &[Option<PathBuf>; 4]) -> Option<Cosmic> {
            None
        }
        pub fn has_style(&self, _: usize) -> bool {
            false
        }
        pub fn metrics(&mut self, _: f32) -> (f32, f32, f32, f32) {
            (0.0, 0.0, 0.0, 0.0)
        }
        pub fn glyph(&mut self, _: char, _: usize, _: f32) -> Option<Raster> {
            None
        }
        pub fn glyph_by_id(&mut self, _: u16, _: f32) -> Option<Raster> {
            None
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Style {
    Regular,
    Bold,
    Italic,
    BoldItalic,
}

impl Style {
    pub fn new(bold: bool, italic: bool) -> Style {
        match (bold, italic) {
            (false, false) => Style::Regular,
            (true, false) => Style::Bold,
            (false, true) => Style::Italic,
            (true, true) => Style::BoldItalic,
        }
    }
    fn fc(self) -> &'static str {
        match self {
            Style::Regular => "style=Regular",
            Style::Bold => "style=Bold",
            Style::Italic => "style=Italic",
            Style::BoldItalic => "style=Bold Italic",
        }
    }
}

/// Fonts are looked up through `fc-match` (fontconfig) when installed, else by scanning the
/// standard font directories for well-known monospace families.
fn fc_match(pattern: &str) -> Option<PathBuf> {
    let out = Command::new("fc-match").args(["-f", "%{file}", pattern]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let p = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    p.is_file().then_some(p)
}

/// Candidate font files for emoji: the one fontconfig returns for "emoji", then every font that has U+1F600. Only fonts with
/// `CBDT` bitmaps are used (the COLRv1 builds of Noto Color Emoji, which some distributions install, have no image to read).
fn emoji_font_candidates() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    // macOS: the system emoji font (`sbix`), found without fontconfig, which a Mac does not have by default.
    #[cfg(target_os = "macos")]
    v.extend(Some(PathBuf::from("/System/Library/Fonts/Apple Color Emoji.ttc")).filter(|p| p.is_file()));
    v.extend(fc_match("emoji").filter(|p| !v.contains(p)));
    if let Ok(out) = Command::new("fc-list").args([":charset=1f600", "file"]).output() {
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let p = PathBuf::from(line.trim().trim_end_matches(':'));
            if p.is_file() && !v.contains(&p) {
                v.push(p);
            }
        }
    }
    v
}

fn scan_dirs() -> Vec<PathBuf> {
    let mut v = vec![PathBuf::from("/usr/share/fonts"), PathBuf::from("/usr/local/share/fonts")];
    if let Some(h) = std::env::var_os("HOME") {
        v.push(Path::new(&h).join(".local/share/fonts"));
        v.push(Path::new(&h).join(".fonts"));
        if cfg!(target_os = "macos") {
            v.push(Path::new(&h).join("Library/Fonts"));
        }
    }
    if cfg!(target_os = "macos") {
        // SF Mono (shipped inside Terminal.app, all styles), Menlo, Monaco, Courier...
        v.extend(
            ["/System/Applications/Utilities/Terminal.app/Contents/Resources/Fonts", "/System/Library/Fonts", "/System/Library/Fonts/Supplemental", "/Library/Fonts"]
                .map(PathBuf::from),
        );
    }
    v
}

fn walk(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() && depth < 6 {
            walk(&p, depth + 1, out);
        } else if matches!(p.extension().and_then(|x| x.to_str()), Some("ttf" | "otf" | "TTF" | "OTF")) || (cfg!(target_os = "macos") && p.extension().and_then(|x| x.to_str()) == Some("ttc")) {
            out.push(p);
        }
    }
}

fn fallback_file(family: &str, style: Style) -> Option<PathBuf> {
    let mut files = Vec::new();
    for d in scan_dirs() {
        walk(&d, 0, &mut files);
    }
    let fam = family.to_lowercase().replace(' ', "");
    let want_bold = matches!(style, Style::Bold | Style::BoldItalic);
    let want_italic = matches!(style, Style::Italic | Style::BoldItalic);
    let score = |p: &PathBuf| -> i32 {
        let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_lowercase();
        // macOS file names separate words with `-` (`SF-Mono-Bold.otf`): compare without them.
        #[cfg(target_os = "macos")]
        let n = n.replace(['-', '_'], "");
        let mut s = 0;
        if n.contains(&fam) {
            s += 20;
        }
        for known in ["dejavusansmono", "liberationmono", "notosansmono", "jetbrainsmono", "firacode", "hack", "ubuntumono", "cousine", "sfnsmono", "menlo", "monaco"] {
            if n.contains(known) {
                s += 5;
            }
        }
        if s == 0 {
            return -1;
        }
        if n.contains("bold") == want_bold {
            s += 3;
        }
        if (n.contains("italic") || n.contains("oblique")) == want_italic {
            s += 3;
        }
        if n.contains("nerd") || n.contains("propo") {
            s -= 2;
        }
        // A family shipped in several weights (SF Mono: Light, Medium, Heavy...): the regular and bold files win.
        #[cfg(target_os = "macos")]
        if ["light", "medium", "heavy", "semibold", "thin", "black"].iter().any(|w| n.contains(w)) {
            s -= 4;
        }
        s
    };
    files.into_iter().map(|p| (score(&p), p)).filter(|(s, _)| *s > 0).max_by_key(|(s, _)| *s).map(|(_, p)| p)
}

/// Fonts already loaded, by path: every window of the process shares the same copy (an extra window neither rereads nor duplicates the fonts).
type Shared<T> = std::sync::Arc<T>;
static FONT_CACHE: std::sync::Mutex<Vec<(PathBuf, Shared<fontdue::Font>)>> = std::sync::Mutex::new(Vec::new());
static SHAPE_CACHE: std::sync::Mutex<Vec<(PathBuf, Option<Shared<termira_font::Font>>)>> = std::sync::Mutex::new(Vec::new());

fn load(path: &Path) -> Option<Shared<fontdue::Font>> {
    // Apple's LastResort maps every code point to a placeholder box: taken as a fallback, it would answer for every later character.
    if path.file_stem().is_some_and(|n| n.eq_ignore_ascii_case("LastResort")) {
        return None;
    }
    let mut cache = FONT_CACHE.lock().ok()?;
    if let Some((_, f)) = cache.iter().find(|(p, _)| p == path) {
        return Some(f.clone());
    }
    let data = std::fs::read(path).ok()?;
    let f = Shared::new(fontdue::Font::from_bytes(data, fontdue::FontSettings::default()).ok()?);
    cache.push((path.to_path_buf(), f.clone()));
    Some(f)
}

/// Font file mapped read-only in memory: its pages stay in the system file cache instead of being copied to the heap (Apple Color
/// Emoji is 190 MB, of which a terminal reads a few images).
#[cfg(unix)]
struct MappedFile {
    ptr: *mut libc::c_void,
    len: usize,
}

// SAFETY: a read-only private mapping, never written, unmapped once on drop.
#[cfg(unix)]
unsafe impl Send for MappedFile {}
#[cfg(unix)]
unsafe impl Sync for MappedFile {}

#[cfg(unix)]
impl AsRef<[u8]> for MappedFile {
    fn as_ref(&self) -> &[u8] {
        // SAFETY: `ptr` maps `len` readable bytes for the lifetime of `self`.
        unsafe { std::slice::from_raw_parts(self.ptr.cast::<u8>(), self.len) }
    }
}

#[cfg(unix)]
impl Drop for MappedFile {
    fn drop(&mut self) {
        // SAFETY: the mapping made in `map_file`, unmapped once.
        unsafe { libc::munmap(self.ptr, self.len) };
    }
}

#[cfg(unix)]
fn map_file(path: &Path) -> Option<termira_font::FontBytes> {
    use std::os::fd::AsRawFd;
    let file = std::fs::File::open(path).ok()?;
    let len = usize::try_from(file.metadata().ok()?.len()).ok().filter(|l| *l > 0)?;
    // SAFETY: read-only private mapping of a whole regular file; the descriptor may be closed afterwards.
    let ptr = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_PRIVATE, file.as_raw_fd(), 0) };
    (ptr != libc::MAP_FAILED).then(|| Box::new(MappedFile { ptr, len }) as termira_font::FontBytes)
}

#[cfg(not(unix))]
fn map_file(_: &Path) -> Option<termira_font::FontBytes> {
    None
}

/// Font reread by `termira-font` (ligatures, emoji), shared like [`load`]; `None` if it cannot be read.
fn load_shape(path: &Path) -> Option<Shared<termira_font::Font>> {
    let mut cache = SHAPE_CACHE.lock().ok()?;
    if let Some((_, f)) = cache.iter().find(|(p, _)| p == path) {
        return f.clone();
    }
    let f = match map_file(path) {
        Some(bytes) => termira_font::Font::from_storage(bytes, 0),
        None => termira_font::Font::from_file(path, 0),
    }
    .ok()
    .map(Shared::new);
    cache.push((path.to_path_buf(), f.clone()));
    f
}

/// Ligature or contextual form found by shaping a line: a glyph of the font
/// (identifier `gid`) that covers `cells` cells starting at column `col`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lig {
    pub col: usize,
    pub cells: usize,
    pub gid: u16,
}

/// Ligatures can be turned off with `TERMIRA_LIGATURES=0`.
fn ligatures_enabled() -> bool {
    std::env::var("TERMIRA_LIGATURES").map_or(true, |v| v != "0")
}

pub struct FontSet {
    pub family: String,
    /// Regular font reread by termira-font (TrueType only) for ligature shaping.
    shape: Option<Shared<termira_font::Font>>,
    lig_cache: HashMap<String, Vec<Lig>>,
    faces: [Option<Shared<fontdue::Font>>; 4],
    fallbacks: Vec<Shared<fontdue::Font>>,
    /// Characters for which no font has been found.
    missing: std::collections::HashSet<char>,
    char_font: HashMap<char, usize>,
    /// Colour-bitmap emoji font (Noto Color Emoji), loaded on demand; `Some(None)` = not found.
    emoji: Option<Option<Shared<termira_font::Font>>>,
    /// COLR emoji font (no bitmaps) with the file read by `font_colr`; same convention.
    emoji_colr: Option<Option<(Shared<termira_font::Font>, std::rc::Rc<crate::font_colr::ColrFont>)>>,
    /// `cosmic` engine: replaces `faces` and `fallbacks`.
    cosmic: Option<Cosmic>,
    /// macOS (default engine): CoreText finds fallbacks and CoreGraphics draws every glyph, colour emoji included; replaces
    /// `faces`, `fallbacks` and the emoji fonts for drawing (`faces` still loaded as a safety net).
    ct: Option<CoreText>,
}

fn idx(s: Style) -> usize {
    s as usize
}

impl FontSet {
    pub fn load(family: &str) -> Result<FontSet, String> {
        Self::load_with(family, text_engine())
    }

    fn load_with(family: &str, engine: TextEngine) -> Result<FontSet, String> {
        let fam = if family.is_empty() { "monospace" } else { family };
        // macOS: the generic family is SF Mono, as in Terminal.app (Menlo when it is missing, through the scan's known names).
        #[cfg(target_os = "macos")]
        let fam = if fam == "monospace" { "SF Mono" } else { fam };
        let mut faces: [Option<Shared<fontdue::Font>>; 4] = [None, None, None, None];
        let mut regular_path = None;
        let cosmic_wanted = engine == TextEngine::Cosmic;
        let mut paths: [Option<PathBuf>; 4] = [None, None, None, None];
        for s in [Style::Regular, Style::Bold, Style::Italic, Style::BoldItalic] {
            // macOS: the scan of the system font folders first; a fontconfig installed by conda or Homebrew answers with any font
            // (`fc-match` never fails) and does not know the fonts inside Terminal.app.
            #[cfg(target_os = "macos")]
            let path = fallback_file(fam, s).or_else(|| fc_match(&format!("{fam}:{}", s.fc())));
            #[cfg(not(target_os = "macos"))]
            let path = fc_match(&format!("{fam}:{}", s.fc())).or_else(|| fallback_file(fam, s));
            if s == Style::Regular {
                regular_path = path.clone();
            }
            if !cosmic_wanted {
                faces[idx(s)] = path.as_ref().and_then(|p| load(p));
            }
            paths[idx(s)] = path;
        }
        if cosmic_wanted {
            if paths[0].is_none() {
                paths[0] = fc_match("monospace").or_else(|| fallback_file("dejavusansmono", Style::Regular));
                regular_path = paths[0].clone();
            }
            if let Some(c) = Cosmic::new(&paths) {
                let shape = regular_path.and_then(|p| load_shape(&p));
                return Ok(FontSet { family: fam.to_string(), shape, lig_cache: HashMap::new(), faces, fallbacks: vec![], missing: Default::default(), char_font: HashMap::new(), emoji: None, emoji_colr: None, cosmic: Some(c), ct: None });
            }
            // The font could not be read by cosmic-text: fontdue takes over.
            for s in [Style::Regular, Style::Bold, Style::Italic, Style::BoldItalic] {
                faces[idx(s)] = paths[idx(s)].as_ref().and_then(|p| load(p));
            }
        }
        if faces[0].is_none() {
            // Last resort: whatever monospace fontconfig/scan gives.
            faces[0] = fc_match("monospace").and_then(|p| load(&p)).or_else(|| fallback_file("dejavusansmono", Style::Regular).and_then(|p| load(&p)));
        }
        if faces[0].is_none() {
            return Err(format!("no usable font found for `{fam}` (install a monospace font, e.g. DejaVu Sans Mono)"));
        }
        let shape = regular_path.and_then(|p| load_shape(&p));
        let ct = CoreText::new(&paths);
        Ok(FontSet { family: fam.to_string(), shape, lig_cache: HashMap::new(), faces, fallbacks: vec![], missing: Default::default(), char_font: HashMap::new(), emoji: None, emoji_colr: None, cosmic: None, ct })
    }

    fn face(&self, s: Style) -> &fontdue::Font {
        self.faces[idx(s)].as_ref().or(self.faces[0].as_ref()).expect("regular face")
    }

    pub fn has_style(&self, s: Style) -> bool {
        if let Some(c) = &self.ct {
            return c.has_style(idx(s));
        }
        if let Some(c) = &self.cosmic {
            return c.has_style(idx(s));
        }
        self.faces[idx(s)].is_some()
    }

    /// Cell metrics for a pixel size: (width, height, ascent).
    pub fn cell_metrics(&mut self, px: f32, line_height: f32) -> (u32, u32, i32) {
        let (adv, asc, desc, gap) = if let Some(c) = &mut self.ct {
            c.metrics(px)
        } else if let Some(c) = &mut self.cosmic {
            c.metrics(px)
        } else {
            let f = self.face(Style::Regular);
            let lm = f.horizontal_line_metrics(px);
            let (asc, desc, gap) = lm.map_or((px * 0.8, -px * 0.2, 0.0), |m| (m.ascent, m.descent, m.line_gap));
            (f.metrics('M', px).advance_width, asc, desc, gap)
        };
        let h = ((asc - desc + gap) * line_height).ceil().max(1.0);
        let extra = (h - (asc - desc)) / 2.0;
        (adv.round().max(1.0) as u32, h as u32, (asc + extra).round() as i32)
    }

    /// Pick the font index for `c`: Some(face index 0..4) or Some(4 + fallback) .
    fn font_for(&mut self, c: char, style: Style) -> Option<usize> {
        if self.face(style).lookup_glyph_index(c) != 0 {
            return Some(if self.faces[idx(style)].is_some() { idx(style) } else { 0 });
        }
        if self.faces[0].as_ref().is_some_and(|f| f.lookup_glyph_index(c) != 0) {
            return Some(0);
        }
        if let Some(i) = self.char_font.get(&c) {
            return Some(*i);
        }
        if self.missing.contains(&c) {
            return None;
        }
        for (i, f) in self.fallbacks.iter().enumerate() {
            if f.lookup_glyph_index(c) != 0 {
                self.char_font.insert(c, 4 + i);
                return Some(4 + i);
            }
        }
        // Ask fontconfig for a font that has the character.
        if let Some(p) = fc_match(&format!("monospace:charset={:x}", c as u32))
            && let Some(f) = load(&p)
                && f.lookup_glyph_index(c) != 0 {
                    self.fallbacks.push(f);
                    let i = 4 + self.fallbacks.len() - 1;
                    self.char_font.insert(c, i);
                    return Some(i);
                }
        self.missing.insert(c);
        None
    }

    /// Substituted glyphs (ligatures, contextual forms) of a line of text; empty if the font
    /// has none or if ligatures are turned off.
    pub fn ligatures(&mut self, text: &str) -> &[Lig] {
        const EMPTY: &[Lig] = &[];
        if self.shape.is_none() || !ligatures_enabled() {
            return EMPTY;
        }
        // Only punctuation marks form programming ligatures.
        if !text.chars().any(|c| "-=<>!|&*/:+.#~_^%$?\\{}[]()@".contains(c)) {
            return EMPTY;
        }
        if self.lig_cache.len() > 4096 {
            self.lig_cache.clear();
        }
        if !self.lig_cache.contains_key(text) {
            let runs = self.shape.as_ref().map(|f| f.shape_line(text)).unwrap_or_default();
            let ligs: Vec<Lig> = runs.iter().filter(|r| r.substituted && r.cells > 0).map(|r| Lig { col: r.col, cells: r.cells, gid: r.glyph }).collect();
            self.lig_cache.insert(text.to_string(), ligs);
        }
        &self.lig_cache[text]
    }

    /// Colour emoji: the PNG from the colour-bitmap font, scaled down to fit in `w` x `h` pixels (centred, aspect ratio kept).
    /// `text` is a cluster: a sequence (flag, ZWJ family, skin tone) goes through the font's GSUB and yields a single glyph;
    /// otherwise the first character is drawn.
    fn emoji_glyph(&mut self, text: &str, w: usize, h: usize) -> Option<Glyph> {
        if let Some(ct) = &mut self.ct {
            // CoreText lays the cluster out (flags, skin tones, ZWJ sequences) with the system emoji font.
            let CtRaster::Color { w: sw, h: sh, rgba } = ct.emoji(text, h as f32)? else { return None };
            let rgba = fit_rgba(&rgba, sw, sh, w, h);
            let mask: Vec<u8> = rgba.as_chunks::<4>().0.iter().map(|p| p[3]).collect();
            return Some(Glyph { w, h, left: 0, bottom: 0, data: mask, cell_aligned: true, rgba: Some(rgba) });
        }
        if self.emoji.is_none() {
            let font = emoji_font_candidates().into_iter().find_map(|p| load_shape(&p).filter(|f| f.has_color_bitmaps()));
            self.emoji = Some(font);
        }
        let Some(Some(font)) = self.emoji.as_ref() else { return self.emoji_glyph_colr(text, w, h) };
        let mut gid = None;
        if text.chars().nth(1).is_some() {
            let runs = font.shape_line_with(text, &[*b"ccmp", *b"rlig", *b"liga", *b"calt", *b"clig"]);
            if let [r] = runs.as_slice() && r.glyph != 0 && font.color_glyph(r.glyph).is_some() {
                gid = Some(r.glyph);
            }
        }
        let gid = gid.or_else(|| font.glyph_index(text.chars().next()?))?;
        let cg = font.color_glyph(gid)?;
        let img = termira_gfx::png::decode(cg.png, &termira_gfx::png::PngLimits::default()).ok()?;
        let rgba = fit_rgba(&img.rgba, img.width as usize, img.height as usize, w, h);
        let mask: Vec<u8> = rgba.as_chunks::<4>().0.iter().map(|p| p[3]).collect();
        Some(Glyph { w, h, left: 0, bottom: 0, data: mask, cell_aligned: true, rgba: Some(rgba) })
    }

    /// Colour emoji from a COLR font (v1 paint graph or v0 layers) when no bitmap font is installed: the same cluster lookup through the
    /// font's GSUB, the glyph painted by `font_colr` and fitted to the cell like the bitmap.
    fn emoji_glyph_colr(&mut self, text: &str, w: usize, h: usize) -> Option<Glyph> {
        if self.emoji_colr.is_none() {
            let found = emoji_font_candidates().into_iter().find_map(|p| {
                let colr = crate::font_colr::ColrFont::new(std::fs::read(&p).ok()?)?;
                Some((load_shape(&p)?, colr))
            });
            self.emoji_colr = Some(found.map(|(s, c)| (s, std::rc::Rc::new(c))));
        }
        let (shape, colr) = self.emoji_colr.as_ref()?.as_ref()?;
        let mut gid = None;
        if text.chars().nth(1).is_some() {
            let runs = shape.shape_line_with(text, &[*b"ccmp", *b"rlig", *b"liga", *b"calt", *b"clig"]);
            if let [r] = runs.as_slice() && r.glyph != 0 && colr.has_glyph(r.glyph) {
                gid = Some(r.glyph);
            }
        }
        let gid = gid.or_else(|| colr.glyph_index(text.chars().next()?))?;
        let (sw, sh, rgba) = colr.render(gid)?;
        let rgba = fit_rgba(&rgba, sw, sh, w, h);
        let mask: Vec<u8> = rgba.as_chunks::<4>().0.iter().map(|p| p[3]).collect();
        Some(Glyph { w, h, left: 0, bottom: 0, data: mask, cell_aligned: true, rgba: Some(rgba) })
    }

    fn font_at(&self, i: usize) -> &fontdue::Font {
        if i < 4 { self.faces[i].as_ref().unwrap() } else { &self.fallbacks[i - 4] }
    }
}

#[derive(Clone)]
pub struct Glyph {
    pub w: usize,
    pub h: usize,
    pub left: i32,
    /// Distance of the bitmap bottom above the baseline.
    pub bottom: i32,
    pub data: Vec<u8>,
    /// True when the bitmap fills exactly one (or two) cells and must be placed at the cell origin.
    pub cell_aligned: bool,
    /// Colour bitmap (RGBA, `w * h * 4`, alpha not premultiplied) of emoji; `data` then carries the silhouette (alpha) for renderers without colour.
    pub rgba: Option<Vec<u8>>,
}

#[derive(Hash, PartialEq, Eq)]
struct Key {
    /// Glyph identifier (ligature); `u32::MAX` for an ordinary character.
    gid: u32,
    c: char,
    style: Style,
    px: u32,
    cells: u8,
}

pub struct GlyphCache {
    map: HashMap<Key, Option<Glyph>>,
    /// Colour emoji of multi-character clusters (flags, families, skin tones), by text and box size.
    clusters: HashMap<(String, usize, usize), Option<Glyph>>,
    /// Bumped whenever cached bitmaps are dropped (lets the GPU atlas notice).
    pub generation: u64,
}

impl GlyphCache {
    pub fn new() -> Self {
        GlyphCache { map: HashMap::new(), clusters: HashMap::new(), generation: 0 }
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.clusters.clear();
        self.generation += 1;
    }

    pub fn get(&mut self, fonts: &mut FontSet, c: char, style: Style, px: f32, cell_w: u32, cell_h: u32, cells: u8) -> Option<&Glyph> {
        let key = Key { gid: u32::MAX, c, style, px: px.to_bits(), cells };
        if let std::collections::hash_map::Entry::Vacant(e) = self.map.entry(key) {
            let g = Self::build(fonts, c, style, px, cell_w, cell_h, cells);
            e.insert(g);
        } else if self.map.len() > 20_000 {
            self.map.clear();
            self.generation += 1;
        }
        let key = Key { gid: u32::MAX, c, style, px: px.to_bits(), cells };
        self.map.get(&key).and_then(|g| g.as_ref())
    }

    /// Colour emoji of a multi-character cluster; `None` if the emoji font has none (the base character is drawn instead).
    pub fn get_emoji_cluster(&mut self, fonts: &mut FontSet, text: &str, w: usize, h: usize) -> Option<&Glyph> {
        if self.clusters.len() > 2_000 {
            self.clusters.clear();
        }
        let key = (text.to_string(), w, h);
        if !self.clusters.contains_key(&key) {
            let g = fonts.emoji_glyph(text, w, h);
            self.clusters.insert(key.clone(), g);
        }
        self.clusters.get(&key).and_then(|g| g.as_ref())
    }

    /// Bitmap of a glyph identified by its id (ligatures), drawn with the regular font.
    pub fn get_gid(&mut self, fonts: &mut FontSet, gid: u16, px: f32, cells: u8) -> Option<&Glyph> {
        let key = Key { gid: gid as u32, c: ' ', style: Style::Regular, px: px.to_bits(), cells };
        if !self.map.contains_key(&key) {
            let g = if let Some(c) = &mut fonts.ct {
                c.glyph_by_id(gid, px).and_then(ct_glyph_mask)
            } else if let Some(c) = &mut fonts.cosmic {
                c.glyph_by_id(gid, px).and_then(mask_glyph)
            } else {
                let f = fonts.face(Style::Regular);
                let (m, bitmap) = f.rasterize_indexed(gid, px);
                (m.width > 0 && m.height > 0).then_some(Glyph { w: m.width, h: m.height, left: m.xmin, bottom: m.ymin, data: bitmap, cell_aligned: false, rgba: None })
            };
            self.map.insert(Key { gid: gid as u32, c: ' ', style: Style::Regular, px: px.to_bits(), cells }, g);
        }
        self.map.get(&key).and_then(|g| g.as_ref())
    }

    fn build(fonts: &mut FontSet, c: char, style: Style, px: f32, cw: u32, ch: u32, cells: u8) -> Option<Glyph> {
        let w = cw as usize * cells.max(1) as usize;
        if let Some(data) = builtin::render(c, w, ch as usize) {
            return Some(Glyph { w, h: ch as usize, left: 0, bottom: 0, data, cell_aligned: true, rgba: None });
        }
        if c == ' ' || c == '\0' {
            return None;
        }
        if cells >= 2
            && termira_unicode::grapheme::props(c).ext_pict
            && let Some(g) = fonts.emoji_glyph(&c.to_string(), w, ch as usize)
        {
            return Some(g);
        }
        if let Some(ct) = &mut fonts.ct {
            return match ct.glyph(c, idx(style), px)? {
                CtRaster::Color { w: sw, h: sh, rgba } => {
                    // Colour glyph (emoji drawn by CoreGraphics): fitted to the cell box like the other engines.
                    let rgba = fit_rgba(&rgba, sw, sh, w, ch as usize);
                    let mask = rgba.as_chunks::<4>().0.iter().map(|p| p[3]).collect();
                    Some(Glyph { w, h: ch as usize, left: 0, bottom: 0, data: mask, cell_aligned: true, rgba: Some(rgba) })
                }
                r => ct_glyph_mask(r),
            };
        }
        if let Some(co) = &mut fonts.cosmic {
            return match co.glyph(c, idx(style), px)? {
                Raster::Color { w: sw, h: sh, rgba } => {
                    // Colour glyph (emoji, COLR outline or CBDT bitmap): fitted to the cell box like the `termira-font` path.
                    let rgba = fit_rgba(&rgba, sw, sh, w, ch as usize);
                    let mask = rgba.as_chunks::<4>().0.iter().map(|p| p[3]).collect();
                    Some(Glyph { w, h: ch as usize, left: 0, bottom: 0, data: mask, cell_aligned: true, rgba: Some(rgba) })
                }
                r => mask_glyph(r),
            };
        }
        let i = fonts.font_for(c, style)?;
        let f = fonts.font_at(i);
        let (m, bitmap) = f.rasterize(c, px);
        if m.width == 0 || m.height == 0 {
            return None;
        }
        Some(Glyph { w: m.width, h: m.height, left: m.xmin, bottom: m.ymin, data: bitmap, cell_aligned: false, rgba: None })
    }
}

fn ct_glyph_mask(r: CtRaster) -> Option<Glyph> {
    match r {
        CtRaster::Mask { w, h, left, bottom, data } => Some(Glyph { w, h, left, bottom, data, cell_aligned: false, rgba: None }),
        CtRaster::Color { .. } => None,
    }
}

fn mask_glyph(r: Raster) -> Option<Glyph> {
    match r {
        Raster::Mask { w, h, left, bottom, data } => Some(Glyph { w, h, left, bottom, data, cell_aligned: false, rgba: None }),
        Raster::Color { .. } => None,
    }
}

/// Shrinks (or enlarges) an RGBA image so it fits in `bw` x `bh`, centred, averaging by region in premultiplied space.
fn fit_rgba(src: &[u8], sw: usize, sh: usize, bw: usize, bh: usize) -> Vec<u8> {
    let mut out = vec![0u8; bw * bh * 4];
    if sw == 0 || sh == 0 || bw == 0 || bh == 0 {
        return out;
    }
    let scale = (bw as f32 / sw as f32).min(bh as f32 / sh as f32);
    let (dw, dh) = (((sw as f32 * scale).round() as usize).clamp(1, bw), ((sh as f32 * scale).round() as usize).clamp(1, bh));
    let (ox, oy) = ((bw - dw) / 2, (bh - dh) / 2);
    for y in 0..dh {
        let (y0, y1) = (y * sh / dh, ((y + 1) * sh).div_ceil(dh).min(sh));
        for x in 0..dw {
            let (x0, x1) = (x * sw / dw, ((x + 1) * sw).div_ceil(dw).min(sw));
            let (mut r, mut g, mut b, mut a, mut n) = (0u32, 0u32, 0u32, 0u32, 0u32);
            for sy in y0..y1.max(y0 + 1) {
                for sx in x0..x1.max(x0 + 1) {
                    let p = &src[(sy.min(sh - 1) * sw + sx.min(sw - 1)) * 4..][..4];
                    let al = p[3] as u32;
                    r += p[0] as u32 * al;
                    g += p[1] as u32 * al;
                    b += p[2] as u32 * al;
                    a += al;
                    n += 1;
                }
            }
            let o = ((oy + y) * bw + ox + x) * 4;
            if let (Some(rr), Some(gg), Some(bb)) = (r.checked_div(a), g.checked_div(a), b.checked_div(a)) {
                out[o] = rr as u8;
                out[o + 1] = gg as u8;
                out[o + 2] = bb as u8;
            }
            out[o + 3] = (a / n.max(1)) as u8;
        }
    }
    out
}

#[cfg(test)]
mod emoji_tests {
    use super::fit_rgba;

    #[test]
    fn reduit_et_centre_en_gardant_les_proportions() {
        // Opaque red 4x2 image in a 4x4 box: scaled to 4x2, centred vertically.
        let src: Vec<u8> = std::iter::repeat_n([255u8, 0, 0, 255], 8).flatten().collect();
        let out = fit_rgba(&src, 4, 2, 4, 4);
        let a = |x: usize, y: usize| out[(y * 4 + x) * 4 + 3];
        assert_eq!((a(0, 0), a(0, 1), a(3, 2), a(0, 3)), (0, 255, 255, 0));
        assert_eq!(&out[16..19], &[255, 0, 0]);
    }

    #[test]
    fn image_vide_ne_plante_pas() {
        assert_eq!(fit_rgba(&[], 0, 0, 4, 4).len(), 64);
    }
}

/// Both engines on the same font: same cell grid, similar glyph coverage, colour emoji, fallback.
#[cfg(all(test, feature = "cosmic"))]
mod cosmic_tests {
    use super::*;

    fn pair() -> Option<(FontSet, FontSet)> {
        let a = FontSet::load_with("DejaVu Sans Mono", TextEngine::Fontdue).ok()?;
        let b = FontSet::load_with("DejaVu Sans Mono", TextEngine::Cosmic).ok()?;
        b.cosmic.as_ref()?;
        Some((a, b))
    }

    #[test]
    fn same_cell_grid_as_fontdue() {
        let Some((mut a, mut b)) = pair() else { return };
        for px in [12.0, 16.0, 21.0, 32.0] {
            let (ma, mb) = (a.cell_metrics(px, 1.0), b.cell_metrics(px, 1.0));
            assert!((ma.0 as i32 - mb.0 as i32).abs() <= 1, "width at {px}: {ma:?} vs {mb:?}");
            assert!((ma.1 as i32 - mb.1 as i32).abs() <= 1, "height at {px}: {ma:?} vs {mb:?}");
            assert!((ma.2 - mb.2).abs() <= 1, "ascent at {px}: {ma:?} vs {mb:?}");
        }
    }

    /// Mean coverage gap on a glyph set, painted on the same baseline.
    #[test]
    fn glyph_coverage_is_close_to_fontdue() {
        let Some((mut a, mut b)) = pair() else { return };
        let px = 16.0;
        let (cw, ch, _) = a.cell_metrics(px, 1.0);
        let (mut ca, mut cb) = (GlyphCache::new(), GlyphCache::new());
        let (mut sum, mut n) = (0.0f64, 0usize);
        for c in "AaBgjQ@%&{}0123456789xyzéÀ".chars() {
            let (Some(ga), Some(gb)) = (ca.get(&mut a, c, Style::Regular, px, cw, ch, 1).cloned(), cb.get(&mut b, c, Style::Regular, px, cw, ch, 1).cloned()) else { panic!("glyph {c:?} missing") };
            let paint = |g: &Glyph| {
                let mut cell = vec![0i32; (cw as usize + 8) * (ch as usize + 8)];
                for y in 0..g.h {
                    for x in 0..g.w {
                        let (px_x, px_y) = (x as i32 + g.left + 2, (ch as i32 + 4) - (g.bottom + g.h as i32 - y as i32));
                        if px_x >= 0 && px_y >= 0 && (px_x as usize) < cw as usize + 8 && (px_y as usize) < ch as usize + 8 {
                            cell[px_y as usize * (cw as usize + 8) + px_x as usize] = g.data[y * g.w + x] as i32;
                        }
                    }
                }
                cell
            };
            let (pa, pb) = (paint(&ga), paint(&gb));
            sum += pa.iter().zip(&pb).map(|(x, y)| (x - y).abs() as f64).sum::<f64>() / pa.len() as f64;
            n += 1;
        }
        let mean = sum / n as f64;
        eprintln!("mean coverage gap cosmic/fontdue: {mean:.2} / 255 per pixel");
        assert!(mean < 8.0, "mean gap {mean}");
    }

    #[test]
    fn box_drawing_and_powerline_are_the_builtin_ones() {
        let Some((_, mut b)) = pair() else { return };
        let (cw, ch, _) = b.cell_metrics(16.0, 1.0);
        let mut c = GlyphCache::new();
        for ch_ in ['─', '│', '┌', '█', '\u{e0b0}'] {
            let g = c.get(&mut b, ch_, Style::Regular, 16.0, cw, ch, 1).cloned();
            assert!(g.is_some_and(|g| g.cell_aligned && g.w == cw as usize), "{ch_:?}");
        }
    }

    #[test]
    fn fallback_font_and_missing_character() {
        let Some((_, mut b)) = pair() else { return };
        let (cw, ch, _) = b.cell_metrics(16.0, 1.0);
        let mut c = GlyphCache::new();
        // Not in DejaVu Sans Mono on most systems: found in the system fonts, or absent without a crash.
        let _ = c.get(&mut b, '漢', Style::Regular, 16.0, cw, ch, 2);
        assert!(c.get(&mut b, '\u{10ffff}', Style::Regular, 16.0, cw, ch, 1).is_none());
    }

    #[test]
    fn colour_emoji_when_a_font_has_it() {
        let Some((_, mut b)) = pair() else { return };
        let (cw, ch, _) = b.cell_metrics(16.0, 1.0);
        let mut c = GlyphCache::new();
        if let Some(g) = c.get(&mut b, '\u{1F600}', Style::Regular, 16.0, cw, ch, 2) {
            eprintln!("emoji: rgba={} {}x{}", g.rgba.is_some(), g.w, g.h);
        }
    }

    #[test]
    fn ligature_glyph_by_id() {
        let Some((_, mut b)) = pair() else { return };
        let mut c = GlyphCache::new();
        assert!(c.get_gid(&mut b, 36, 16.0, 1).is_some());
    }

    /// Measurement (`cargo test --release -p termira -F cosmic cold_cost -- --nocapture`): font loading and first rasterisation.
    #[test]
    fn cold_cost_of_each_engine() {
        for e in [TextEngine::Fontdue, TextEngine::Cosmic] {
            let t = std::time::Instant::now();
            let Ok(mut f) = FontSet::load_with("DejaVu Sans Mono", e) else { return };
            let (cw, ch, _) = f.cell_metrics(16.0, 1.0);
            let load = t.elapsed();
            let mut c = GlyphCache::new();
            let t = std::time::Instant::now();
            let mut n = 0;
            for cp in 0x21u32..0x6ff {
                if let Some(ch_) = char::from_u32(cp)
                    && c.get(&mut f, ch_, Style::Regular, 16.0, cw, ch, 1).is_some()
                {
                    n += 1;
                }
            }
            eprintln!("{e:?}: load {load:?}, {n} glyphs rasterised in {:?}", t.elapsed());
        }
    }
}
