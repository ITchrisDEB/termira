//! Compares our bitmaps to fontdue's (dev-dependency): bounded mean coverage difference.

use std::path::Path;
use termira_font::Font;

/// Mean absolute difference (0..255) between two bitmaps placed on a common canvas.
fn diff(ours: &termira_font::Bitmap, fm: &fontdue::Metrics, theirs: &[u8]) -> f32 {
    let (tl, tt) = (fm.xmin, fm.ymin + fm.height as i32);
    let l = ours.left.min(tl);
    let t = ours.top.max(tt);
    let r = (ours.left + ours.width as i32).max(tl + fm.width as i32);
    let b = (ours.top - ours.height as i32).min(tt - fm.height as i32);
    let (w, h) = ((r - l) as usize, (t - b) as usize);
    let mut a = vec![0f32; w * h];
    let mut c = vec![0f32; w * h];
    for y in 0..ours.height {
        for x in 0..ours.width {
            let (px, py) = ((ours.left - l) as usize + x, (t - ours.top) as usize + y);
            a[py * w + px] = ours.data[y * ours.width + x] as f32;
        }
    }
    for y in 0..fm.height {
        for x in 0..fm.width {
            let (px, py) = ((tl - l) as usize + x, (t - tt) as usize + y);
            c[py * w + px] = theirs[y * fm.width + x] as f32;
        }
    }
    let total: f32 = a.iter().zip(&c).map(|(p, q)| (p - q).abs()).sum();
    total / (w * h).max(1) as f32
}

fn compare(path: &str, px: f32, mean_limit: f32, worst_limit: f32) {
    if !Path::new(path).exists() {
        eprintln!("font missing, test skipped: {path}");
        return;
    }
    let data = std::fs::read(path).unwrap();
    let ours = Font::from_bytes(data.clone(), 0).unwrap();
    let theirs = fontdue::Font::from_bytes(data.as_slice(), fontdue::FontSettings::default()).unwrap();
    let (mut sum, mut worst, mut n) = (0f32, 0f32, 0);
    for c in '!'..='~' {
        let gid = ours.glyph_index(c).unwrap();
        let bm = ours.rasterize(gid, px).unwrap();
        let (fm, fb) = theirs.rasterize_indexed(gid, px);
        // Dimensions must agree within one pixel (box rounding).
        assert!(
            (bm.width as i32 - fm.width as i32).abs() <= 1 && (bm.height as i32 - fm.height as i32).abs() <= 1,
            "{path} {c:?}: {}x{} vs {}x{}",
            bm.width, bm.height, fm.width, fm.height
        );
        let d = diff(&bm, &fm, &fb);
        sum += d;
        worst = worst.max(d);
        n += 1;
    }
    let mean = sum / n as f32;
    eprintln!("{path} @{px}px: mean difference {mean:.3}, worst {worst:.3}");
    assert!(mean < mean_limit, "mean difference {mean} >= {mean_limit}");
    assert!(worst < worst_limit, "worst difference {worst} >= {worst_limit}");
}

#[test]
fn dejavu_sans_mono_contre_fontdue() {
    for px in [12.0, 16.0, 24.0] {
        compare("/usr/share/fonts/TTF/DejaVuSansMono.ttf", px, 1.0, 4.0);
    }
}

#[test]
fn jetbrains_mono_contre_fontdue() {
    for px in [12.0, 16.0, 24.0] {
        compare("/usr/share/fonts/TTF/JetBrainsMono-Regular.ttf", px, 1.0, 4.0);
    }
}
