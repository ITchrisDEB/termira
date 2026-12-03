//! Robustness: truncated or corrupt fonts -> never a panic, typed errors.

use std::path::Path;
use termira_font::{Font, FontError};

/// Exercises everything the public API can do on a loaded font.
fn exercise(font: &Font) {
    let _ = font.names();
    let _ = font.cell_metrics(14.0);
    let _ = font.line_metrics(14.0);
    for c in ['a', 'é', '漢', '\u{1F600}', '\u{FE0F}'] {
        let _ = font.glyph_index(c);
        let _ = font.glyph_index_variation(c, '\u{FE0F}');
    }
    let n = font.num_glyphs().min(400);
    for g in 0..n {
        let _ = font.advance_units(g);
        let _ = font.rasterize(g, 13.0);
    }
    let _ = font.rasterize(u16::MAX, 13.0);
    let _ = font.shape_line("-> => != == <= >= :: && ||  a\u{301}漢 ///");
}

/// Deterministic pseudo-random generator (xorshift).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn fonts() -> Vec<Vec<u8>> {
    ["/usr/share/fonts/TTF/JetBrainsMono-Regular.ttf", "/usr/share/fonts/TTF/DejaVuSansMono.ttf"]
        .iter()
        .filter_map(|p| std::fs::read(Path::new(p)).ok())
        .collect()
}

#[test]
fn donnees_absurdes() {
    for data in [vec![], vec![0], b"OTTO".to_vec(), vec![0; 4096], vec![0xFF; 4096], b"ttcf\0\x01\0\0\xFF\xFF\xFF\xFF".to_vec()] {
        assert!(Font::from_bytes(data, 0).is_err());
    }
    assert!(matches!(Font::from_bytes(b"hello world, not a font".to_vec(), 0), Err(FontError::BadMagic(_))));
    assert!(Font::from_file(Path::new("/nonexistent.ttf"), 0).is_err());
}

#[test]
fn polices_tronquees() {
    for data in fonts() {
        let step = (data.len() / 150).max(1);
        let mut ok = 0;
        for n in (0..data.len()).step_by(step).chain([data.len() - 1]) {
            if let Ok(f) = Font::from_bytes(data[..n].to_vec(), 0) {
                exercise(&f);
                ok += 1;
            }
        }
        // Tables are at the end of the file: a late truncation may still load.
        eprintln!("{ok} truncations loaded without error");
        // Index outside the collection: typed error.
        assert!(matches!(Font::from_bytes(data, 7), Err(FontError::IndexOutOfRange { .. })));
    }
}

#[test]
fn polices_corrompues() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for data in fonts() {
        for round in 0..60 {
            let mut d = data.clone();
            // Corruption aimed at the header/directory every other time, otherwise anywhere.
            let zone = if round % 2 == 0 { 400.min(d.len()) } else { d.len() };
            for _ in 0..1 + round % 12 {
                let i = (rng.next() as usize) % zone;
                d[i] = rng.next() as u8;
            }
            if let Ok(f) = Font::from_bytes(d, 0) {
                exercise(&f);
            }
        }
    }
}

#[test]
fn tables_corrompues_en_profondeur() {
    // Corrupts bytes in the tables (cmap, glyf, GSUB...): targets outlandish offsets.
    let mut rng = Rng(0xDEAD_BEEF_CAFE_F00D);
    for data in fonts() {
        for _ in 0..80 {
            let mut d = data.clone();
            for _ in 0..40 {
                let i = (rng.next() as usize) % d.len();
                d[i] = 0xFF;
            }
            if let Ok(f) = Font::from_bytes(d, 0) {
                exercise(&f);
            }
        }
    }
}
