//! Background image (`background_image` of the profile): decoded once, composed once per window
//! size and theme, then copied under the cells of the software renderer.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::SystemTime;

use termira_config::theme::Rgb;
use termira_config::{Background, BackgroundLayout};
use termira_gfx::background::{self, Layout};
use termira_gfx::Image;

/// Opaque RGB pixels the size of the window, already blended with the theme background.
pub struct BgLayer {
    /// Unique per composed layer (the GPU keys its texture on it).
    pub id: u64,
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
}

impl BgLayer {
    pub fn new(w: usize, h: usize, rgb: Vec<u8>) -> BgLayer {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        BgLayer { id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed), w, h, rgb }
    }
}

#[derive(PartialEq, Eq, Hash, Clone)]
struct LayerKey {
    path: String,
    layout: u8,
    opacity: u32,
    tint: u32,
    bg: [u8; 3],
    w: usize,
    h: usize,
}

const MAX_FILE: u64 = 64 * 1024 * 1024;

type Stamp = (String, Option<SystemTime>);

#[derive(Default)]
pub struct BgCache {
    decoded: HashMap<Stamp, Option<Rc<Image>>>,
    layers: HashMap<LayerKey, Rc<BgLayer>>,
}

/// Expands a leading `~/`.
pub fn expand_home(p: &str) -> PathBuf {
    match (p.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(h)) => PathBuf::from(h).join(rest),
        _ => PathBuf::from(p),
    }
}

fn layout(l: BackgroundLayout) -> Layout {
    match l {
        BackgroundLayout::Center => Layout::Center,
        BackgroundLayout::Fit => Layout::Fit,
        BackgroundLayout::Fill => Layout::Fill,
        BackgroundLayout::Tile => Layout::Tile,
    }
}

impl BgCache {
    fn image(&mut self, path: &str) -> Option<Rc<Image>> {
        let file = expand_home(path);
        let stamp = (path.to_string(), std::fs::metadata(&file).and_then(|m| m.modified()).ok());
        if let Some(v) = self.decoded.get(&stamp) {
            return v.clone();
        }
        // A changed file replaces the previous decode and its composed layers.
        self.decoded.retain(|(p, _), _| p != path);
        self.layers.retain(|k, _| k.path != path);
        let read = || -> Result<Vec<u8>, String> {
            let m = std::fs::metadata(&file).map_err(|e| e.to_string())?;
            if !m.is_file() || m.len() > MAX_FILE {
                return Err("not a regular file or larger than 64 MB".into());
            }
            std::fs::read(&file).map_err(|e| e.to_string())
        };
        let img = match read().and_then(|d| background::decode(&d).map_err(|e| e.to_string())) {
            Ok(i) => Some(Rc::new(i)),
            Err(e) => {
                eprintln!("termira: background image {}: {e}", file.display());
                None
            }
        };
        self.decoded.insert(stamp, img.clone());
        img
    }

    /// The layer for a window of `w` x `h` pixels, or `None` when the image cannot be used.
    pub fn layer(&mut self, bg: &Background, theme_bg: Rgb, w: usize, h: usize) -> Option<Rc<BgLayer>> {
        let key = LayerKey {
            path: bg.path.clone(),
            layout: bg.layout as u8,
            opacity: bg.opacity.to_bits(),
            tint: bg.tint.to_bits(),
            bg: [theme_bg.0, theme_bg.1, theme_bg.2],
            w,
            h,
        };
        let img = self.image(&bg.path)?;
        if let Some(l) = self.layers.get(&key) {
            return Some(l.clone());
        }
        if self.layers.len() >= 6 {
            self.layers.clear();
        }
        let rgb = background::compose(&img, layout(bg.layout), w, h, key.bg, bg.opacity, bg.tint);
        let l = Rc::new(BgLayer::new(w, h, rgb));
        self.layers.insert(key, l.clone());
        Some(l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_png(path: &std::path::Path) {
        std::fs::write(path, termira_gfx::encode::encode_rgba(2, 2, &[255, 0, 0, 255].repeat(4))).unwrap();
    }

    #[test]
    fn decode_une_fois_et_compose_une_fois_par_taille() {
        let dir = std::env::temp_dir().join(format!("termira-bg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("a.png");
        write_png(&f);
        let bg = Background { path: f.to_string_lossy().into_owned(), layout: BackgroundLayout::Fill, opacity: 1.0, tint: 0.0 };
        let mut c = BgCache::default();
        let a = c.layer(&bg, Rgb(0, 0, 0), 8, 6).unwrap();
        assert_eq!(&a.rgb[..3], &[255, 0, 0]);
        let b = c.layer(&bg, Rgb(0, 0, 0), 8, 6).unwrap();
        assert!(Rc::ptr_eq(&a, &b));
        let d = c.layer(&bg, Rgb(0, 0, 0), 10, 6).unwrap();
        assert_eq!(d.w, 10);
        let missing = Background { path: "/nonexistent/x.png".into(), ..bg };
        assert!(c.layer(&missing, Rgb(0, 0, 0), 8, 6).is_none());
        let dirbg = Background { path: dir.to_string_lossy().into_owned(), ..missing };
        assert!(c.layer(&dirbg, Rgb(0, 0, 0), 8, 6).is_none());
    }

    #[test]
    fn blit_layer_recouvre_la_zone_et_respecte_l_opacite() {
        use crate::render::{Frame, Px};
        let l = BgLayer::new(4, 4, [10u8, 200, 30].repeat(16));
        let mut f = Frame::new(4, 4);
        f.blit_layer(Px::new(1, 1, 2, 2), &l, 255);
        assert_eq!(f.pix[0], 0);
        assert_eq!(f.pix[5], 0xff_0a_c8_1e);
        assert_eq!(f.pix[10], 0xff_0a_c8_1e);
        assert_eq!(f.pix[15], 0);
        let mut g = Frame::new(2, 2);
        g.blit_layer(Px::new(0, 0, 2, 2), &l, 128);
        assert_eq!(g.pix[0] >> 24, 128);
        let mut r = Frame::new(2, 2);
        r.recording = true;
        r.blit_layer(Px::new(0, 0, 2, 2), &l, 255);
        assert_eq!(r.pix[0], 0);
        assert_eq!(r.cmds.len(), 1);
        assert!(r.layer_data(l.id).is_some());
    }
}
