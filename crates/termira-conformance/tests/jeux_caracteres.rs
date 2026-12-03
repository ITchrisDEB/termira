//! Character sets: DEC Special Graphics (ESC ( 0), SO/SI, G0..G3, ISO 2022.
//! References: DEC STD 070, ECMA-35, xterm ctlseqs ("Controls beginning with ESC"),
//! VT100 table "Special Characters and Line Drawing".

//!
//! SOURCE STATUS: the expected values are written from my knowledge of ECMA-48, DEC STD 070, and xterm ctlseqs,
//! texts NOT reread during this session ("expected value not verified"). Only tests carrying the note
//! "[xterm 411 observed]" were checked against a real xterm 411 (CPR/DECRQM/DA reports; see docs/CONFORMANCE.md).

use termira_conformance::T;

/// DEC Special Graphics table for 0x60..=0x7e.
const GRAPHIQUES: &str = "◆▒␉␌␍␊°±␤␋┘┐┌└┼⎺⎻─⎼⎽├┤┴┬│≤≥π≠£·";

fn ecrit(prefix: &str, s: &str) -> String {
    let mut t = T::new(40, 2);
    t.feed(prefix).feed(s);
    t.row(0)
}

#[test]
fn table_complete_special_graphics_g0() {
    let entree: String = (0x60u8..=0x7e).map(|b| b as char).collect();
    assert_eq!(ecrit("\x1b(0", &entree), GRAPHIQUES);
}

#[test]
fn special_graphics_n_affecte_pas_les_autres_caracteres() {
    assert_eq!(ecrit("\x1b(0", "ABC 123 ["), "ABC 123 [");
}

#[test]
fn retour_a_ascii_par_esc_paren_b() {
    assert_eq!(ecrit("\x1b(0q\x1b(B", "q"), "─q");
}

#[test]
fn so_si_invoquent_g1_et_g0() {
    // G1 designated as graphics, SO (0x0E) invokes it, SI (0x0F) returns to G0.
    assert_eq!(ecrit("\x1b)0", "a\x0eq\x0fq"), "a─q");
}

#[test]
fn g1_n_est_pas_actif_avant_so() {
    assert_eq!(ecrit("\x1b)0", "qq"), "qq");
}

#[test]
fn so_sans_designation_reste_ascii() {
    assert_eq!(ecrit("", "\x0eq\x0f"), "q");
}

#[test]
fn designation_de_g0_pendant_que_g1_est_invoque() {
    // G1 active (SO): designating G0 has no visible effect until SI has been received.
    assert_eq!(ecrit("\x1b)0\x0e", "q\x1b(0q\x0fq"), "───");
}

#[test]
fn ris_reinitialise_les_jeux_de_caracteres() {
    assert_eq!(ecrit("\x1b(0\x1bc", "q"), "q");
}

#[test]
fn g2_g3_et_decalages_verrouilles_ls2_ls3() {
    // ESC * 0 designates G2; ESC n (LS2) invokes it; ESC o (LS3) invokes G3; ESC ~ (LS1R) and the rest omitted.
    assert_eq!(ecrit("\x1b*0\x1bn", "q"), "─");
    assert_eq!(ecrit("\x1b+0\x1bo", "q"), "─");
}

#[test]
fn jeu_national_britannique_remplace_le_diese() {
    // ESC ( A: UK set, 0x23 becomes £.
    assert_eq!(ecrit("\x1b(A", "#"), "£");
}

#[test]
fn utf8_et_special_graphics_se_combinent() {
    // Non-ASCII characters are not translated by the table.
    assert_eq!(ecrit("\x1b(0", "é"), "é");
}

#[test]
fn csi_b_rep_repete_le_caractere_traduit() {
    // REP repeats the last graphic character; with graphic G0, the cell contains the glyph.
    assert_eq!(ecrit("\x1b(0", "q\x1b[2b"), "───");
}

#[test]
fn decalage_simple_ss2_ne_vaut_que_pour_un_caractere() {
    // ESC * 0 designates G2; ESC N (SS2): only the next character is translated.
    assert_eq!(ecrit("\x1b*0\x1bNqq", ""), "─q");
}

#[test]
fn le_decalage_simple_est_oublie_par_ris() {
    assert_eq!(ecrit("\x1b*0\x1bN\x1bcq", ""), "q");
}
