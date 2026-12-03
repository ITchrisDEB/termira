//! Scrolling regions (DECSTBM, DECSLRM), IND/NEL/RI, SU/SD.
//! References: DEC STD 070 (DECSTBM), xterm ctlseqs (DECSLRM, SU, SD), ECMA-48 §8.3.147/§8.3.113.
//! Screen of 6 columns x 6 rows.

//!
//! SOURCE STATUS: the expected values are written from my knowledge of ECMA-48, DEC STD 070, and xterm ctlseqs,
//! texts NOT reread during this session ("expected value not verified"). Only tests carrying the note
//! "[xterm 411 observed]" were checked against a real xterm 411 (CPR/DECRQM/DA reports; see docs/CONFORMANCE.md).

use termira_conformance::T;
use termira_term::grid::Dimensions;

fn num() -> T {
    let mut t = T::new(6, 6);
    t.feed("1\r\n2\r\n3\r\n4\r\n5\r\n6");
    t
}

#[test]
fn decstbm_limite_le_defilement_du_lf() {
    let mut t = num();
    t.feed("\x1b[2;4r\x1b[4;1H\n");
    assert_eq!(t.rows(), ["1", "3", "4", "", "5", "6"]);
}

#[test]
fn decstbm_ramene_le_curseur_en_haut_a_gauche() {
    let mut t = num();
    t.feed("\x1b[4;4H\x1b[2;5r");
    assert_eq!(t.cursor(), (0, 0));
}

#[test]
fn decstbm_avec_decom_ramene_au_haut_de_la_region() {
    let mut t = num();
    t.feed("\x1b[?6h\x1b[2;5r");
    assert_eq!(t.cursor(), (1, 0));
}

#[test]
fn decstbm_sans_parametre_reinitialise_la_region() {
    let mut t = num();
    t.feed("\x1b[2;4r\x1b[r\x1b[6;1H\n");
    assert_eq!(t.rows(), ["2", "3", "4", "5", "6", ""]);
}

#[test]
fn decstbm_bas_omis_prend_la_derniere_ligne() {
    let mut t = num();
    t.feed("\x1b[3r\x1b[6;1H\n");
    assert_eq!(t.rows(), ["1", "2", "4", "5", "6", ""]);
}

#[test]
fn decstbm_invalide_est_ignore() {
    // Top >= bottom: the previous region is kept (DEC STD 070: minimum two rows).
    let mut t = num();
    t.feed("\x1b[2;4r\x1b[4;4r\x1b[4;1H\n");
    assert_eq!(t.rows(), ["1", "3", "4", "", "5", "6"]);
}

#[test]
fn decstbm_borne_par_la_hauteur_d_ecran() {
    let mut t = num();
    t.feed("\x1b[2;99r\x1b[6;1H\n");
    assert_eq!(t.rows(), ["1", "3", "4", "5", "6", ""]);
}

#[test]
fn lf_hors_region_ne_fait_pas_defiler() {
    let mut t = num();
    t.feed("\x1b[2;4r\x1b[6;1H\n");
    assert_eq!(t.rows(), ["1", "2", "3", "4", "5", "6"]);
    assert_eq!(t.cursor().0, 5);
}

#[test]
fn ind_et_nel_au_bas_de_region() {
    let mut t = num();
    t.feed("\x1b[2;4r\x1b[4;3H\x1bD");
    assert_eq!(t.rows(), ["1", "3", "4", "", "5", "6"]);
    assert_eq!(t.cursor(), (3, 2)); // IND does not change the column
    t.feed("\x1bE");
    assert_eq!(t.cursor(), (3, 0)); // NEL = IND + CR
}

#[test]
fn ri_au_haut_de_region_fait_defiler_vers_le_bas() {
    let mut t = num();
    t.feed("\x1b[2;4r\x1b[2;1H\x1bM");
    assert_eq!(t.rows(), ["1", "", "2", "3", "5", "6"]);
}

#[test]
fn ri_hors_haut_de_region_remonte_le_curseur() {
    let mut t = num();
    t.feed("\x1b[3;3H\x1bM");
    assert_eq!(t.cursor(), (1, 2));
}

#[test]
fn ri_en_haut_d_ecran_sans_region_fait_defiler() {
    let mut t = num();
    t.feed("\x1b[1;1H\x1bM");
    assert_eq!(t.rows(), ["", "1", "2", "3", "4", "5"]);
}

#[test]
fn su_fait_defiler_la_region_vers_le_haut() {
    let mut t = num();
    t.feed("\x1b[2;5r\x1b[2S");
    assert_eq!(t.rows(), ["1", "4", "5", "", "", "6"]);
}

#[test]
fn sd_fait_defiler_la_region_vers_le_bas() {
    let mut t = num();
    t.feed("\x1b[2;5r\x1b[2T");
    assert_eq!(t.rows(), ["1", "", "", "2", "3", "6"]);
}

#[test]
fn su_sd_defaut_un_et_curseur_inchange() {
    let mut t = num();
    t.feed("\x1b[3;4H\x1b[S");
    assert_eq!(t.cursor(), (2, 3));
    assert_eq!(t.rows(), ["2", "3", "4", "5", "6", ""]);
    t.feed("\x1b[T");
    assert_eq!(t.rows(), ["", "2", "3", "4", "5", "6"]);
    assert_eq!(t.cursor(), (2, 3));
}

#[test]
fn su_compte_excessif_vide_la_region() {
    let mut t = num();
    t.feed("\x1b[2;4r\x1b[99S");
    assert_eq!(t.rows(), ["1", "", "", "", "5", "6"]);
}

#[test]
fn defilement_en_region_haute_non_nulle_n_alimente_pas_l_historique() {
    let mut t = T::new(6, 4);
    t.feed("a\r\nb\r\nc\r\nd\x1b[2;4r\x1b[4;1H\n\n\n");
    assert_eq!(t.term.grid().total_lines(), t.term.grid().screen_lines());
}

#[test]
fn defilement_plein_ecran_alimente_l_historique() {
    let mut t = T::new(6, 3);
    t.feed("a\r\nb\r\nc\r\nd\r\ne");
    assert_eq!(t.term.grid().total_lines(), 3 + 2);
}

#[test]
fn defilement_sur_ecran_alternatif_n_alimente_pas_l_historique() {
    let mut t = T::new(6, 3);
    t.feed("\x1b[?1049ha\r\nb\r\nc\r\nd\r\ne");
    assert_eq!(t.term.grid().total_lines(), 3);
}

#[test]
fn decslrm_est_reconnu_par_decrqm() {
    // xterm: mode 69 (DECLRMM) is known: reply 1 or 2, never 0.
    let mut t = num();
    t.feed("\x1b[?69$p");
    let r = t.reply();
    assert!(r == "\x1b[?69;1$y" || r == "\x1b[?69;2$y", "received {r:?}");
}

#[test]
fn decslrm_confine_l_ecriture_et_le_retour_a_la_ligne() {
    // Margins 2..4: a long text returns to the left margin (column 2).
    let mut t = T::new(8, 3);
    t.feed("\x1b[?69h\x1b[2;4s\x1b[1;2HABCDE");
    assert_eq!(t.row(0), " ABC");
    assert_eq!(t.row(1), " DE");
}

#[test]
fn decslrm_confine_ich_dch() {
    let mut t = T::new(8, 2);
    // margins 3..6: ICH shifts "3456" to "␠345" (the 6 leaves through the right margin), columns 7 and 8 do not move
    t.feed("12345678\x1b[?69h\x1b[3;6s\x1b[1;3H\x1b[@");
    assert_eq!(t.row(0), "12 34578");
    // DCH brings "␠345" back to "345␠" inside the margins
    t.feed("\x1b[P");
    assert_eq!(t.row(0), "12345 78");
    // outside the margins, ICH and DCH have no effect
    t.feed("\x1b[1;1H\x1b[@\x1b[P");
    assert_eq!(t.row(0), "12345 78");
}

#[test]
fn decslrm_confine_su() {
    let mut t = T::new(6, 3);
    t.feed("abcdef\r\nghijkl\r\nmnopqr\x1b[?69h\x1b[2;4s\x1b[S");
    assert_eq!(t.rows(), ["ahijef", "gnopkl", "m   qr"]);
}

#[test]
fn decslrm_sans_mode_69_est_scosc() {
    // Outside DECLRMM, "CSI s" with no parameter saves the cursor; with parameters it is ignored.
    let mut t = T::new(8, 2);
    t.feed("\x1b[1;3H\x1b[s\x1b[2;1H\x1b[u");
    assert_eq!(t.cursor(), (0, 2));
}

// --- DECSLRM: extra cases (written for termira, expectations from xterm ctlseqs; not checked against xterm) ---

#[test]
fn decslrm_sd_et_il_dl_restent_dans_les_colonnes() {
    let mut t = T::new(6, 3);
    t.feed("abcdef\r\nghijkl\r\nmnopqr\x1b[?69h\x1b[2;4s\x1b[T");
    assert_eq!(t.rows(), ["a   ef", "gbcdkl", "mhijqr"], "SD: rows move down between the margins only");
    // IL at row 2: inserts a blank line in columns 2..4 and returns the cursor to the left margin
    let mut t = T::new(6, 3);
    t.feed("abcdef\r\nghijkl\r\nmnopqr\x1b[?69h\x1b[2;4s\x1b[2;3H\x1b[L");
    // margin row 2 ("hij") moves down one row, "nop" leaves through the bottom
    assert_eq!(t.rows(), ["abcdef", "g   kl", "mhijqr"]);
    assert_eq!(t.cursor().1, 1, "IL returns the cursor to the left margin");
}

#[test]
fn decslrm_retour_chariot_va_a_la_marge_gauche_et_pas_a_gauche_de_celle_ci() {
    let mut t = T::new(8, 2);
    t.feed("\x1b[?69h\x1b[3;6s\x1b[1;5Hx\r");
    assert_eq!(t.cursor(), (0, 2), "from inside: left margin");
    t.feed("\x1b[1;1H\r");
    assert_eq!(t.cursor(), (0, 0), "from the left of the margins: column 1");
}

#[test]
fn decslrm_se_desactive_et_se_remet_a_zero() {
    let mut t = T::new(8, 2);
    t.feed("\x1b[?69h\x1b[3;6s\x1b[?69l");
    t.feed("\x1b[1;1HABCDEFGHIJ");
    assert_eq!(t.row(0), "ABCDEFGH", "mode 69 removed: full width");
    let mut t = T::new(8, 2);
    t.feed("\x1b[?69h\x1b[3;6s\x1b[s\x1b[1;1H1234567890");
    assert_eq!(t.row(0), "12345678", "CSI s with no parameter restores full width under mode 69");
    let mut t = T::new(8, 2);
    t.feed("\x1b[?69h\x1b[3;6s\x1b[!p\x1b[1;1H1234567890");
    assert_eq!(t.row(0), "12345678", "DECSTR restores the margins");
}

#[test]
fn decslrm_marges_invalides_sont_ignorees() {
    let mut t = T::new(8, 2);
    t.feed("\x1b[?69h\x1b[5;3s\x1b[1;1H1234567890");
    assert_eq!(t.row(0), "12345678");
    t.feed("\x1b[?69h\x1b[9;99s\x1b[2;1HABCDEFGH");
    assert_eq!(t.row(1), "ABCDEFGH");
}
