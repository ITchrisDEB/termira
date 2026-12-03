//! Ligature and grid-alignment tests with JetBrains Mono.

use std::path::Path;
use termira_font::{Font, Shaper};

const JB: &str = "/usr/share/fonts/TTF/JetBrainsMono-Regular.ttf";

fn load() -> Option<Font> {
    if !Path::new(JB).exists() {
        eprintln!("JetBrains Mono missing, test skipped");
        return None;
    }
    Some(Font::from_file(Path::new(JB), 0).unwrap())
}

fn unshaped(font: &Font, s: &str) -> Vec<u16> {
    s.chars().map(|c| font.glyph_index(c).unwrap()).collect()
}

#[test]
fn ligatures_de_programmation() {
    let Some(font) = load() else { return };
    for s in ["->", "=>", "!=", "==", ">=", "<=", "::", "&&"] {
        let runs = font.shape_line(s);
        let ids: Vec<u16> = runs.iter().map(|r| r.glyph).collect();
        assert_ne!(ids, unshaped(&font, s), "{s} was not substituted");
        assert!(runs.iter().any(|r| r.substituted), "{s}");
        // Alignment: the cells cover columns 0..N exactly, with no gap.
        assert_eq!(runs.iter().map(|r| r.cells).sum::<usize>(), s.chars().count(), "{s}");
        let mut col = 0;
        for r in &runs {
            assert_eq!(r.col, col, "{s}");
            col += r.cells;
        }
    }
}

#[test]
fn sans_ligature_quand_desactivee() {
    let Some(font) = load() else { return };
    let none = Shaper::with_features(&font, &[]);
    let runs = none.shape_line("->");
    let ids: Vec<u16> = runs.iter().map(|r| r.glyph).collect();
    assert_eq!(ids, unshaped(&font, "->"));
    assert!(runs.iter().all(|r| !r.substituted));
}

#[test]
fn texte_ordinaire_inchange() {
    let Some(font) = load() else { return };
    let s = "let x = foo(a, b);";
    let runs = font.shape_line(s);
    assert_eq!(runs.len(), s.chars().count());
    assert!(runs.iter().all(|r| r.cells == 1));
    // Each glyph keeps its source text.
    for r in &runs {
        assert_eq!(r.text.len(), 1);
    }
}

#[test]
fn texte_large_et_combinant() {
    let Some(font) = load() else { return };
    let runs = font.shape_line("a\u{301}漢b");
    // a (1), mark (0, same column), 漢 (2), then b: column 3.
    assert_eq!(runs[0].col, 0);
    assert_eq!(runs[1].cells, 0);
    assert_eq!(runs[1].col, 0);
    assert_eq!(runs[2].cells, 2);
    assert_eq!(runs[3].col, 3);
}

#[test]
fn metriques_de_cellule() {
    let Some(font) = load() else { return };
    let cm = font.cell_metrics(16.0);
    assert!(cm.width >= 8 && cm.width <= 11, "{cm:?}");
    assert!(cm.height > cm.width && cm.baseline < cm.height, "{cm:?}");
    // Every glyph on the line has a one-cell advance (fixed pitch).
    let a = font.advance_units(font.glyph_index('i').unwrap()).unwrap();
    let b = font.advance_units(font.glyph_index('W').unwrap()).unwrap();
    assert_eq!(a, b);
    assert!(font.is_monospaced());
    assert_eq!(font.names().family, "JetBrains Mono");
}
