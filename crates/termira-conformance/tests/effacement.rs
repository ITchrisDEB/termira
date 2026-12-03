//! Erasures: ED, EL, ECH, DECSED, DECSEL (and DECSCA for protection).
//! References: ECMA-48 §8.3.39 (ED), §8.3.41 (EL), §8.3.38 (ECH); DEC STD 070; xterm ctlseqs.
//! Screen of 6 columns x 3 rows.

//!
//! SOURCE STATUS: the expected values are written from my knowledge of ECMA-48, DEC STD 070, and xterm ctlseqs,
//! texts NOT reread during this session ("expected value not verified"). Only tests carrying the note
//! "[xterm 411 observed]" were checked against a real xterm 411 (CPR/DECRQM/DA reports; see docs/CONFORMANCE.md).

use termira_conformance::T;
use termira_term::grid::Dimensions;
use termira_term::vte::ansi::{Color, NamedColor};

/// Screen filled with `a`..`f` on each row, cursor at (1,2).
fn plein() -> T {
    let mut t = T::new(6, 3);
    t.feed("AAAAAA\r\nBBBBBB\r\nCCCCCC\x1b[2;3H");
    t
}

#[test]
fn ed0_efface_du_curseur_a_la_fin() {
    let mut t = plein();
    t.feed("\x1b[J");
    assert_eq!(t.rows(), ["AAAAAA", "BB", ""]);
}

#[test]
fn ed1_efface_du_debut_au_curseur_inclus() {
    let mut t = plein();
    t.feed("\x1b[1J");
    assert_eq!(t.rows(), ["", "   BBB", "CCCCCC"]);
}

#[test]
fn ed2_efface_tout_sans_bouger_le_curseur() {
    let mut t = plein();
    t.feed("\x1b[2J");
    assert_eq!(t.rows(), ["", "", ""]);
    assert_eq!(t.cursor(), (1, 2));
}

#[test]
fn ed3_efface_le_defilement_seulement() {
    let mut t = T::new(6, 2);
    t.feed("1\r\n2\r\n3\r\n4");
    assert!(t.term.grid().total_lines() > 2);
    t.feed("\x1b[3J");
    assert_eq!(t.term.grid().total_lines(), 2);
    assert_eq!(t.rows(), ["3", "4"]);
}

#[test]
fn ed_param_zero_equivaut_au_defaut() {
    let mut a = plein();
    let mut b = plein();
    a.feed("\x1b[J");
    b.feed("\x1b[0J");
    assert_eq!(a.rows(), b.rows());
}

#[test]
fn el0_efface_du_curseur_a_la_fin_de_ligne() {
    let mut t = plein();
    t.feed("\x1b[K");
    assert_eq!(t.rows(), ["AAAAAA", "BB", "CCCCCC"]);
}

#[test]
fn el1_efface_du_debut_au_curseur_inclus() {
    let mut t = plein();
    t.feed("\x1b[1K");
    assert_eq!(t.rows(), ["AAAAAA", "   BBB", "CCCCCC"]);
}

#[test]
fn el2_efface_toute_la_ligne() {
    let mut t = plein();
    t.feed("\x1b[2K");
    assert_eq!(t.rows(), ["AAAAAA", "", "CCCCCC"]);
    assert_eq!(t.cursor(), (1, 2));
}

#[test]
fn ech_efface_sans_deplacer_ni_decaler() {
    let mut t = plein();
    t.feed("\x1b[2X");
    assert_eq!(t.rows(), ["AAAAAA", "BB  BB", "CCCCCC"]);
    assert_eq!(t.cursor(), (1, 2));
}

#[test]
fn ech_defaut_un_et_borne_a_la_ligne() {
    let mut t = plein();
    t.feed("\x1b[X");
    assert_eq!(t.row(1), "BB BBB");
    t.feed("\x1b[99X");
    assert_eq!(t.row(1), "BB");
    assert_eq!(t.row(2), "CCCCCC");
}

#[test]
fn effacement_utilise_le_fond_courant_bce() {
    // xterm (BCE): erased cells take the current background color.
    let mut t = plein();
    t.feed("\x1b[44m\x1b[K");
    assert_eq!(t.cell(1, 4).bg, Color::Named(NamedColor::Blue));
    assert_eq!(t.cell(1, 1).bg, Color::Named(NamedColor::Background));
    t.feed("\x1b[0m\x1b[41m\x1b[2J");
    assert_eq!(t.cell(2, 5).bg, Color::Named(NamedColor::Red));
}

#[test]
fn ed_n_efface_pas_les_attributs_de_texte_du_curseur() {
    // Erasure leaves neither bold nor a character: only the background is kept.
    let mut t = plein();
    t.feed("\x1b[1m\x1b[2K");
    assert_eq!(t.cell(1, 0).c, ' ');
    assert!(t.cell(1, 0).flags.is_empty());
}

#[test]
fn decsed_respecte_les_cellules_protegees() {
    // DECSCA 1: protects characters written afterwards; DECSED spares them.
    let mut t = T::new(6, 2);
    t.feed("ab\x1b[1\"qPP\x1b[0\"qcd\x1b[?2J");
    assert_eq!(t.row(0), "  PP");
}

#[test]
fn decsel_respecte_les_cellules_protegees() {
    let mut t = T::new(6, 2);
    t.feed("ab\x1b[1\"qPP\x1b[0\"qcd\x1b[?2K");
    assert_eq!(t.row(0), "  PP");
}

#[test]
fn decsed_sans_protection_equivaut_a_ed() {
    let mut t = plein();
    t.feed("\x1b[?J");
    assert_eq!(t.rows(), ["AAAAAA", "BB", ""]);
}

#[test]
fn decsel_sans_protection_equivaut_a_el() {
    let mut t = plein();
    t.feed("\x1b[?1K");
    assert_eq!(t.rows(), ["AAAAAA", "   BBB", "CCCCCC"]);
}

#[test]
fn ed_apres_attente_de_retour_efface_la_derniere_cellule() {
    // After writing in the last column, the cursor is logically on the last cell.
    let mut t = T::new(4, 2);
    t.feed("abcd\x1b[K");
    assert_eq!(t.row(0), "abc");
}
