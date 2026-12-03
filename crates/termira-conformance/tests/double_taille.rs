//! Double-width lines (DECDWL, `ESC # 6`) and double-height lines (DECDHL, `ESC # 3` top, `ESC # 4` bottom), `ESC # 5` to return to normal size.
//! Found by `vttest` (menu 4): these sequences were ignored.

use termira_conformance::T;

fn taille(t: &T, row: usize) -> u8 {
    use termira_term::index::{Line, Point};
    let _ = Point::new(Line(0), termira_term::index::Column(0));
    t.term.grid()[Line(row as i32)].line_size
}

#[test]
fn les_quatre_tailles_se_posent_sur_la_ligne_du_curseur() {
    let mut t = T::new(20, 6);
    t.feed("\x1b#6a\r\n\x1b#3b\r\n\x1b#4b\r\n\x1b#5c");
    assert_eq!([taille(&t, 0), taille(&t, 1), taille(&t, 2), taille(&t, 3)], [1, 2, 3, 0]);
}

#[test]
fn une_ligne_double_n_a_que_la_moitie_des_colonnes() {
    let mut t = T::new(20, 6);
    // 10 usable columns: the text wraps to the next line after 10 characters.
    t.feed("\x1b#6abcdefghijklm");
    assert_eq!(t.row(0), "abcdefghij");
    assert_eq!(t.row(1), "klm");
}

#[test]
fn effacer_la_ligne_la_remet_a_la_taille_normale() {
    let mut t = T::new(20, 6);
    t.feed("\x1b#6abc\x1b[2K");
    t.feed("\x1b[2J");
    assert_eq!(taille(&t, 0), 0);
}

#[test]
fn le_curseur_ne_reste_pas_dans_la_moitie_cachee() {
    let mut t = T::new(20, 6);
    t.feed("\x1b[1;15H\x1b#6");
    assert_eq!(t.cursor(), (0, 9));
}

#[test]
fn le_defilement_emporte_l_attribut_avec_la_ligne() {
    let mut t = T::new(10, 3);
    t.feed("\x1b#6x\r\ny\r\nz\r\nw");
    // The first line has left the screen; "y", "z", and "w" are normal.
    assert!((0..3).all(|r| taille(&t, r) == 0));
}
