//! VT52 mode (DECANM: `CSI ? 2 l` enters it, `ESC <` leaves it). Found while running `vttest` (menu 7): the mode did not exist, and VT52
//! sequences were displayed as text. References: VT100 manual (VT52 appendix), xterm ctlseqs.

use termira_conformance::T;

fn vt52() -> T {
    let mut t = T::new(20, 6);
    t.feed("\x1b[?2l");
    t
}

#[test]
fn deplacements_du_curseur() {
    let mut t = vt52();
    // Coordinates are encoded as 31 + n, with n starting at 1: "#" (35) = row 4, "\'" (39) = column 8.
    t.feed("\x1bY#'");
    assert_eq!(t.cursor(), (3, 7));
    t.feed("\x1bA\x1bD\x1bD");
    assert_eq!(t.cursor(), (2, 5));
    t.feed("\x1bB\x1bC");
    assert_eq!(t.cursor(), (3, 6));
    t.feed("\x1bH");
    assert_eq!(t.cursor(), (0, 0));
}

#[test]
fn effacements_et_graphiques() {
    let mut t = vt52();
    t.feed("abcdef\x1bY \"\x1bK"); // row 0, column 2, then erase to the end of the line
    assert_eq!(t.row(0), "ab");
    t.feed("\x1bF").feed("\x1bY!!q");
    assert_eq!(t.row(1), " ─");
    t.feed("\x1bGq");
    assert_eq!(t.row(1), " ─q");
}

#[test]
fn identification_et_retour_au_mode_ansi() {
    let mut t = vt52();
    t.feed("\x1bZ");
    assert_eq!(t.reply(), "\x1b/Z");
    t.feed("\x1b<").feed("\x1b[2;3H");
    assert_eq!(t.cursor(), (1, 2));
}

#[test]
fn les_sequences_csi_ne_comptent_plus_en_vt52_mais_le_texte_reste_affiche() {
    let mut t = vt52();
    t.feed("hello");
    assert_eq!(t.row(0), "hello");
}

#[test]
fn pas_de_retour_automatique_a_la_ligne() {
    let mut t = vt52();
    t.feed("12345678901234567890XYZ");
    assert_eq!(t.row(0), "1234567890123456789Z");
    assert_eq!(t.row(1), "");
}

#[test]
fn coordonnee_hors_ecran_ignoree_axe_par_axe() {
    // Source: VT52 specification (as reported by the Microsoft Terminal note "VT52 escape sequences"): a coordinate off the screen does not move the cursor on that axis.
    let mut t = vt52();
    t.feed("\x1bY#'"); // row 3, column 7
    t.feed("\x1bY#\x7e"); // column off screen: only the row is taken into account
    assert_eq!(t.cursor(), (3, 7));
    t.feed("\x1bY\x7e&"); // row off screen: only the column is taken into account
    assert_eq!(t.cursor(), (3, 6));
}

#[test]
fn le_reset_complet_quitte_le_mode_vt52() {
    let mut t = vt52();
    t.feed("\x1bc").feed("\x1b[2;3H");
    assert_eq!(t.cursor(), (1, 2));
}
