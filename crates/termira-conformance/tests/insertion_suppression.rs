//! Insertion and deletion: ICH, DCH, IL, DL.
//! References: ECMA-48 §8.3.64 (ICH), §8.3.26 (DCH), §8.3.67 (IL), §8.3.32 (DL); DEC STD 070.
//! Screen of 8 columns x 5 rows.

//!
//! SOURCE STATUS: the expected values are written from my knowledge of ECMA-48, DEC STD 070, and xterm ctlseqs,
//! texts NOT reread during this session ("expected value not verified"). Only tests carrying the note
//! "[xterm 411 observed]" were checked against a real xterm 411 (CPR/DECRQM/DA reports; see docs/CONFORMANCE.md).

use termira_conformance::T;
use termira_term::vte::ansi::{Color, NamedColor};

fn lignes() -> T {
    let mut t = T::new(8, 5);
    t.feed("11111111\r\n22222222\r\n33333333\r\n44444444\r\n55555555");
    t
}

fn alphabet() -> T {
    let mut t = T::new(8, 3);
    t.feed("ABCDEFGH\x1b[1;3H");
    t
}

#[test]
fn ich_decale_vers_la_droite() {
    let mut t = alphabet();
    t.feed("\x1b[2@");
    assert_eq!(t.row(0), "AB  CDEF");
    assert_eq!(t.cursor(), (0, 2));
}

#[test]
fn ich_defaut_un() {
    let mut t = alphabet();
    t.feed("\x1b[@");
    assert_eq!(t.row(0), "AB CDEFG");
}

#[test]
fn ich_compte_excessif_vide_le_reste_de_la_ligne() {
    let mut t = alphabet();
    t.feed("\x1b[99@");
    assert_eq!(t.row(0), "AB");
}

#[test]
fn ich_utilise_le_fond_courant() {
    let mut t = alphabet();
    t.feed("\x1b[42m\x1b[2@");
    assert_eq!(t.cell(0, 2).bg, Color::Named(NamedColor::Green));
    assert_eq!(t.cell(0, 4).bg, Color::Named(NamedColor::Background));
}

#[test]
fn dch_decale_vers_la_gauche_et_remplit_de_blancs() {
    let mut t = alphabet();
    t.feed("\x1b[2P");
    assert_eq!(t.row(0), "ABEFGH");
    assert_eq!(t.cursor(), (0, 2));
}

#[test]
fn dch_compte_excessif() {
    let mut t = alphabet();
    t.feed("\x1b[99P");
    assert_eq!(t.row(0), "AB");
}

#[test]
fn dch_defaut_un() {
    let mut t = alphabet();
    t.feed("\x1b[P");
    assert_eq!(t.row(0), "ABDEFGH");
}

#[test]
fn dch_utilise_le_fond_courant() {
    let mut t = alphabet();
    t.feed("\x1b[43m\x1b[2P");
    assert_eq!(t.cell(0, 7).bg, Color::Named(NamedColor::Yellow));
    assert_eq!(t.cell(0, 6).bg, Color::Named(NamedColor::Yellow));
    assert_eq!(t.cell(0, 5).bg, Color::Named(NamedColor::Background));
}

#[test]
fn il_insere_au_curseur_et_pousse_vers_le_bas() {
    let mut t = lignes();
    t.feed("\x1b[2;1H\x1b[2L");
    assert_eq!(t.rows(), ["11111111", "", "", "22222222", "33333333"]);
}

#[test]
fn il_defaut_un() {
    let mut t = lignes();
    t.feed("\x1b[3;1H\x1b[L");
    assert_eq!(t.rows(), ["11111111", "22222222", "", "33333333", "44444444"]);
}

#[test]
// [xterm 411 observed] CPR 2;1 observed
fn il_ramene_le_curseur_en_colonne_un() {
    // DEC STD 070 / xterm: IL and DL place the cursor on the left margin.
    let mut t = lignes();
    t.feed("\x1b[2;5H\x1b[L");
    assert_eq!(t.cursor(), (1, 0));
}

#[test]
fn dl_supprime_et_remonte() {
    let mut t = lignes();
    t.feed("\x1b[2;1H\x1b[2M");
    assert_eq!(t.rows(), ["11111111", "44444444", "55555555", "", ""]);
}

#[test]
// [xterm 411 observed] CPR 2;1 observed
fn dl_ramene_le_curseur_en_colonne_un() {
    let mut t = lignes();
    t.feed("\x1b[2;5H\x1b[M");
    assert_eq!(t.cursor(), (1, 0));
}

#[test]
fn dl_compte_excessif_borne_au_bas_de_region() {
    let mut t = lignes();
    t.feed("\x1b[3;1H\x1b[99M");
    assert_eq!(t.rows(), ["11111111", "22222222", "", "", ""]);
}

#[test]
fn il_dl_dans_une_region_ne_touchent_pas_l_exterieur() {
    let mut t = lignes();
    t.feed("\x1b[2;4r\x1b[2;1H\x1b[L");
    assert_eq!(t.rows(), ["11111111", "", "22222222", "33333333", "55555555"]);
    t.feed("\x1b[2;1H\x1b[M");
    assert_eq!(t.rows(), ["11111111", "22222222", "33333333", "", "55555555"]);
}

#[test]
fn il_dl_hors_region_sont_ignores() {
    let mut t = lignes();
    t.feed("\x1b[2;4r\x1b[?6l\x1b[5;1H\x1b[L");
    assert_eq!(t.rows(), ["11111111", "22222222", "33333333", "44444444", "55555555"]);
    t.feed("\x1b[M");
    assert_eq!(t.rows(), ["11111111", "22222222", "33333333", "44444444", "55555555"]);
}

#[test]
fn il_dl_avec_fond_courant() {
    let mut t = lignes();
    t.feed("\x1b[45m\x1b[2;1H\x1b[L");
    assert_eq!(t.cell(1, 3).bg, Color::Named(NamedColor::Magenta));
}

#[test]
fn ich_decale_un_caractere_large_sans_le_couper() {
    // A wide character pushed off the line must not leave an orphan half.
    let mut t = T::new(6, 2);
    t.feed("ab漢字\x1b[1;1H\x1b[@");
    // "a b 漢 字" = 6 columns; after ICH 1: "_ a b 漢" and the left half of 字 disappears.
    assert_eq!(t.row(0), " ab漢");
}
