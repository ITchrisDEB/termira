//! Cursor movement: CUP, CUU, CUD, CUF, CUB, CNL, CPL, CHA, VPA, HVP, DECSC/DECRC.
//! References: ECMA-48 §8.3, DEC STD 070, xterm ctlseqs ("CSI Ps A" and so on).
//! Original tests, screen of 10 columns x 5 rows unless stated otherwise.

//!
//! SOURCE STATUS: the expected values are written from my knowledge of ECMA-48, DEC STD 070, and xterm ctlseqs,
//! texts NOT reread during this session ("expected value not verified"). Only tests carrying the note
//! "[xterm 411 observed]" were checked against a real xterm 411 (CPR/DECRQM/DA reports; see docs/CONFORMANCE.md).

use termira_conformance::T;
use termira_term::term::TermMode;
use termira_term::term::cell::Flags;
use termira_term::vte::ansi::{Color, NamedColor};

fn t() -> T {
    T::new(10, 5)
}

#[test]
fn cup_absolu_et_defauts() {
    let mut t = t();
    t.feed("\x1b[3;4H");
    assert_eq!(t.cursor(), (2, 3));
    t.feed("\x1b[H");
    assert_eq!(t.cursor(), (0, 0));
    t.feed("\x1b[2H"); // omitted column = 1
    assert_eq!(t.cursor(), (1, 0));
    t.feed("\x1b[;5H"); // omitted row = 1
    assert_eq!(t.cursor(), (0, 4));
}

#[test]
fn cup_param_zero_vaut_un() {
    let mut t = t();
    t.feed("\x1b[0;0H");
    assert_eq!(t.cursor(), (0, 0));
    t.feed("\x1b[3;3H\x1b[0;0H");
    assert_eq!(t.cursor(), (0, 0));
}

#[test]
fn cup_borne_aux_dimensions() {
    let mut t = t();
    t.feed("\x1b[99;99H");
    assert_eq!(t.cursor(), (4, 9));
}

#[test]
fn hvp_equivaut_a_cup() {
    let mut t = t();
    t.feed("\x1b[2;3f");
    assert_eq!(t.cursor(), (1, 2));
    t.feed("\x1b[f");
    assert_eq!(t.cursor(), (0, 0));
}

#[test]
fn cuu_cud_cuf_cub_defaut_et_compte() {
    let mut t = t();
    t.feed("\x1b[3;5H");
    t.feed("\x1b[A");
    assert_eq!(t.cursor(), (1, 4));
    t.feed("\x1b[B");
    assert_eq!(t.cursor(), (2, 4));
    t.feed("\x1b[2C");
    assert_eq!(t.cursor(), (2, 6));
    t.feed("\x1b[3D");
    assert_eq!(t.cursor(), (2, 3));
    t.feed("\x1b[0A"); // 0 = 1
    assert_eq!(t.cursor(), (1, 3));
}

#[test]
fn deplacements_bornes_aux_bords() {
    let mut t = t();
    t.feed("\x1b[3;5H\x1b[99A");
    assert_eq!(t.cursor(), (0, 4));
    t.feed("\x1b[99B");
    assert_eq!(t.cursor(), (4, 4));
    t.feed("\x1b[99C");
    assert_eq!(t.cursor(), (4, 9));
    t.feed("\x1b[99D");
    assert_eq!(t.cursor(), (4, 0));
}

#[test]
fn cnl_descend_et_va_colonne_un() {
    let mut t = t();
    t.feed("\x1b[2;6H\x1b[2E");
    assert_eq!(t.cursor(), (3, 0));
    t.feed("\x1b[E");
    assert_eq!(t.cursor(), (4, 0));
}

#[test]
fn cpl_monte_et_va_colonne_un() {
    let mut t = t();
    t.feed("\x1b[4;6H\x1b[2F");
    assert_eq!(t.cursor(), (1, 0));
    t.feed("\x1b[99F");
    assert_eq!(t.cursor(), (0, 0));
}

#[test]
fn cha_et_vpa_absolus() {
    let mut t = t();
    t.feed("\x1b[3;3H\x1b[7G");
    assert_eq!(t.cursor(), (2, 6));
    t.feed("\x1b[4d");
    assert_eq!(t.cursor(), (3, 6));
    t.feed("\x1b[G\x1b[d");
    assert_eq!(t.cursor(), (0, 0));
    t.feed("\x1b[99G\x1b[99d");
    assert_eq!(t.cursor(), (4, 9));
}

#[test]
fn hpa_hpr_vpr_alias_courants() {
    // HPA = CSI `, HPR = CSI a, VPR = CSI e (ECMA-48 §8.3.57, 8.3.59, 8.3.160)
    let mut t = t();
    t.feed("\x1b[1;1H\x1b[5`");
    assert_eq!(t.cursor(), (0, 4));
    t.feed("\x1b[2a");
    assert_eq!(t.cursor(), (0, 6));
    t.feed("\x1b[2e");
    assert_eq!(t.cursor(), (2, 6));
}

#[test]
fn ecriture_deplace_le_curseur_cr_lf_bs() {
    let mut t = t();
    t.feed("abc");
    assert_eq!(t.cursor(), (0, 3));
    t.feed("\r");
    assert_eq!(t.cursor(), (0, 0));
    t.feed("\n");
    assert_eq!(t.cursor(), (1, 0));
    t.feed("\x08"); // BS in column 0: stays
    assert_eq!(t.cursor(), (1, 0));
}

#[test]
fn cub_apres_ecriture_en_derniere_colonne() {
    // Last column reached: deferred wrap; CUB starts from the last column.
    let mut t = t();
    t.feed("0123456789\x1b[D");
    assert_eq!(t.cursor(), (0, 8));
    t.feed("X");
    assert_eq!(t.row(0), "01234567X9");
}

#[test]
// [xterm 411 observed] CUU limited by the margin: CPR 2;1 observed (fixed in termira-term)
fn cuu_s_arrete_a_la_marge_haute() {
    // DEC STD 070 / xterm: CUU does not cross the top margin when the cursor is inside the region.
    let mut t = t();
    t.feed("\x1b[2;4r\x1b[3;1H\x1b[99A");
    assert_eq!(t.cursor().0, 1);
}

#[test]
// [xterm 411 observed] CUD limited by the margin: CPR 4;1 observed (fixed in termira-term)
fn cud_s_arrete_a_la_marge_basse() {
    let mut t = t();
    t.feed("\x1b[2;4r\x1b[3;1H\x1b[99B");
    assert_eq!(t.cursor().0, 3);
}

#[test]
fn cuu_hors_region_peut_atteindre_le_haut_de_l_ecran() {
    // Cursor above the top margin: CUU is not held by the margin.
    let mut t = t();
    t.feed("\x1b[3;5r\x1b[2;1H\x1b[99A");
    assert_eq!(t.cursor().0, 0);
}

#[test]
fn decsc_decrc_position() {
    let mut t = t();
    t.feed("\x1b[3;4H\x1b7\x1b[1;1H");
    assert_eq!(t.cursor(), (0, 0));
    t.feed("\x1b8");
    assert_eq!(t.cursor(), (2, 3));
}

#[test]
fn csi_s_csi_u_sauvegarde_position() {
    let mut t = t();
    t.feed("\x1b[2;5H\x1b[s\x1b[5;1H\x1b[u");
    assert_eq!(t.cursor(), (1, 4));
}

#[test]
fn decsc_sauve_les_attributs_sgr() {
    let mut t = t();
    t.feed("\x1b[1;31m\x1b7\x1b[0m\x1b8X");
    let c = t.cell(0, 0);
    assert!(c.flags.contains(Flags::BOLD));
    assert_ne!(c.fg, Color::Named(NamedColor::Foreground));
}

#[test]
fn decsc_sauve_le_jeu_de_caracteres() {
    let mut t = t();
    t.feed("\x1b(0\x1b7\x1b(B\x1b8q");
    assert_eq!(t.row(0), "─");
}

#[test]
fn decrc_sans_sauvegarde_revient_au_coin() {
    // DEC STD 070: without a prior DECSC, DECRC places the cursor at (1,1) with default attributes.
    let mut t = t();
    t.feed("\x1b[3;3H\x1b[1m\x1b8X");
    assert_eq!(t.row(0), "X");
    assert!(!t.cell(0, 0).flags.contains(Flags::BOLD));
}

#[test]
// [xterm 411 observed] CPR 2;2 observed (flag restored)
fn decsc_sauve_l_etat_d_attente_de_retour() {
    // xterm saves the "wrap pending" flag with the cursor.
    let mut t = t();
    t.feed("0123456789\x1b7\x1b[1;1H\x1b8Z");
    assert_eq!(t.row(0), "0123456789");
    assert_eq!(t.row(1), "Z");
}

#[test]
#[ignore = "known divergence: D02 DECSC does not save DECOM (see docs/CONFORMANCE.md)"]
// [xterm 411 observed] xterm 411 does NOT restore DECOM (CPR 1;1 observed); the expectation below is DEC STD 070's, not verified
fn decsc_sauve_le_mode_origine() {
    // xterm: DECSC saves DECOM; DECRC restores it.
    let mut t = t();
    t.feed("\x1b[2;4r\x1b[?6h\x1b7\x1b[?6l\x1b8");
    assert!(t.mode().contains(TermMode::ORIGIN));
}
