//! Modes: DECAWM, DECOM, IRM, LNM, DECCKM, DECTCEM, alternate screen (47, 1047, 1049).
//! References: ECMA-48 §7 (SM/RM), DEC STD 070, xterm ctlseqs ("DEC Private Mode Set").

//!
//! SOURCE STATUS: the expected values are written from my knowledge of ECMA-48, DEC STD 070, and xterm ctlseqs,
//! texts NOT reread during this session ("expected value not verified"). Only tests carrying the note
//! "[xterm 411 observed]" were checked against a real xterm 411 (CPR/DECRQM/DA reports; see docs/CONFORMANCE.md).

use termira_conformance::T;
use termira_term::grid::Dimensions;
use termira_term::term::TermMode;

#[test]
fn decawm_actif_retour_automatique_differe() {
    let mut t = T::new(5, 3);
    t.feed("abcde");
    assert_eq!(t.cursor(), (0, 4)); // pending wrap: the cursor stays on the last column
    t.feed("f");
    assert_eq!(t.rows(), ["abcde", "f", ""]);
    assert_eq!(t.cursor(), (1, 1));
}

#[test]
fn decawm_par_defaut_actif() {
    let t = T::new(5, 3);
    assert!(t.mode().contains(TermMode::LINE_WRAP));
}

#[test]
fn decawm_inactif_ecrase_la_derniere_colonne() {
    let mut t = T::new(5, 3);
    t.feed("\x1b[?7labcdefg");
    assert_eq!(t.rows(), ["abcdg", "", ""]);
    assert_eq!(t.cursor(), (0, 4));
}

#[test]
fn decawm_reactive_reprend_le_retour() {
    let mut t = T::new(5, 3);
    t.feed("\x1b[?7labcdefg\x1b[?7hXY");
    // xterm 411 (verified): pending wrap set while DECAWM is off survives when it is turned back on.
    assert_eq!(t.row(1).chars().next(), Some('X'));
}

#[test]
fn decom_positionnement_relatif_a_la_region() {
    let mut t = T::new(6, 6);
    t.feed("\x1b[3;5r\x1b[?6h\x1b[1;1H");
    assert_eq!(t.cursor(), (2, 0));
    t.feed("\x1b[99;99H");
    assert_eq!(t.cursor(), (4, 5)); // clamped to the bottom of the region
    t.feed("\x1b[?6l\x1b[1;1H");
    assert_eq!(t.cursor(), (0, 0));
}

#[test]
fn decom_active_ramene_le_curseur_au_coin_de_la_region() {
    let mut t = T::new(6, 6);
    t.feed("\x1b[3;5r\x1b[6;6H\x1b[?6h");
    assert_eq!(t.cursor(), (2, 0));
}

#[test]
fn decom_vpa_relatif() {
    let mut t = T::new(6, 6);
    t.feed("\x1b[3;5r\x1b[?6h\x1b[2d");
    assert_eq!(t.cursor().0, 3);
}

#[test]
// [xterm 411 observed] CPR 1;1 observed
fn decom_desactive_ramene_le_curseur_en_haut_a_gauche() {
    // DEC STD 070: any DECOM change (set or reset) puts the cursor back at (1,1).
    let mut t = T::new(6, 6);
    t.feed("\x1b[3;5r\x1b[?6h\x1b[3;3H\x1b[?6l");
    assert_eq!(t.cursor(), (0, 0));
}

#[test]
fn irm_insere_au_lieu_d_ecraser() {
    let mut t = T::new(8, 2);
    t.feed("abcdef\x1b[1;3H\x1b[4hXY");
    assert_eq!(t.row(0), "abXYcdef");
    t.feed("\x1b[4l\x1b[1;1HZ");
    assert_eq!(t.row(0), "ZbXYcdef");
}

#[test]
fn irm_pousse_hors_de_la_ligne() {
    let mut t = T::new(5, 2);
    t.feed("abcde\x1b[1;1H\x1b[4hXY");
    assert_eq!(t.row(0), "XYabc");
}

#[test]
fn lnm_inactif_lf_ne_ramene_pas_a_la_colonne_un() {
    let mut t = T::new(8, 3);
    t.feed("ab\n");
    assert_eq!(t.cursor(), (1, 2));
}

#[test]
// [xterm 411 observed] CPR 2;1 observed
fn lnm_actif_lf_equivaut_a_nel() {
    let mut t = T::new(8, 3);
    t.feed("\x1b[20hab\n");
    assert_eq!(t.cursor(), (1, 0));
    t.feed("\x0b"); // VT behaves like LF
    assert_eq!(t.cursor(), (2, 0));
    t.feed("\x1b[20lx\n");
    assert_eq!(t.cursor().1, 1);
}

#[test]
fn deckcm_bascule_le_mode_curseur_application() {
    let mut t = T::new(8, 3);
    assert!(!t.mode().contains(TermMode::APP_CURSOR));
    t.feed("\x1b[?1h");
    assert!(t.mode().contains(TermMode::APP_CURSOR));
    t.feed("\x1b[?1l");
    assert!(!t.mode().contains(TermMode::APP_CURSOR));
}

#[test]
fn dectcem_bascule_la_visibilite_du_curseur() {
    let mut t = T::new(8, 3);
    assert!(t.mode().contains(TermMode::SHOW_CURSOR));
    t.feed("\x1b[?25l");
    assert!(!t.mode().contains(TermMode::SHOW_CURSOR));
    t.feed("\x1b[?25h");
    assert!(t.mode().contains(TermMode::SHOW_CURSOR));
}

#[test]
fn plusieurs_modes_dans_une_sequence() {
    let mut t = T::new(8, 3);
    t.feed("\x1b[?1;25;7l");
    assert!(!t.mode().contains(TermMode::LINE_WRAP));
    assert!(!t.mode().contains(TermMode::SHOW_CURSOR));
    t.feed("\x1b[?7;25h");
    assert!(t.mode().contains(TermMode::LINE_WRAP));
    assert!(t.mode().contains(TermMode::SHOW_CURSOR));
}

#[test]
fn ecran_alternatif_1049_sauve_le_curseur_et_efface() {
    let mut t = T::new(8, 3);
    t.feed("abc\x1b[2;4H\x1b[?1049h");
    assert!(t.mode().contains(TermMode::ALT_SCREEN));
    assert_eq!(t.row(0), ""); // the alternate screen is blank
    t.feed("\x1b[1;1Hzzz\x1b[?1049l");
    assert!(!t.mode().contains(TermMode::ALT_SCREEN));
    assert_eq!(t.row(0), "abc");
    assert_eq!(t.cursor(), (1, 3));
}

#[test]
fn ecran_alternatif_1049_est_efface_a_chaque_entree() {
    let mut t = T::new(8, 3);
    t.feed("\x1b[?1049hzzz\x1b[?1049l\x1b[?1049h");
    assert_eq!(t.row(0), "");
}

#[test]
fn ecran_alternatif_sans_historique() {
    let mut t = T::new(8, 3);
    t.feed("\x1b[?1049h1\r\n2\r\n3\r\n4\r\n5");
    assert_eq!(t.term.grid().total_lines(), 3);
}

#[test]
fn ecran_alternatif_1049_double_entree_est_idempotente() {
    let mut t = T::new(8, 3);
    t.feed("abc\x1b[?1049h\x1b[?1049hxyz\x1b[?1049l");
    assert_eq!(t.row(0), "abc");
}

#[test]
fn ecran_alternatif_47_bascule_sans_effacer_ni_sauver_le_curseur() {
    // xterm: 47 = "use alternate screen buffer" without saving the cursor or erasing.
    let mut t = T::new(8, 3);
    t.feed("abc\x1b[?47h");
    assert!(t.mode().contains(TermMode::ALT_SCREEN));
    t.feed("zz\x1b[?47l");
    assert!(!t.mode().contains(TermMode::ALT_SCREEN));
    assert_eq!(t.row(0), "abc");
}

#[test]
fn ecran_alternatif_47_conserve_le_contenu_entre_deux_passages() {
    let mut t = T::new(8, 3);
    t.feed("\x1b[?47hzz\x1b[?47l\x1b[?47h");
    assert_eq!(t.row(0), "zz");
}

#[test]
fn ecran_alternatif_1047_bascule() {
    // xterm: 1047 = alternate screen, erased on exit.
    let mut t = T::new(8, 3);
    t.feed("abc\x1b[?1047hzz\x1b[?1047l");
    assert!(!t.mode().contains(TermMode::ALT_SCREEN));
    assert_eq!(t.row(0), "abc");
    t.feed("\x1b[?1047h");
    assert_eq!(t.row(0), "");
}

#[test]
fn rm_sm_inconnus_sont_ignores() {
    let mut t = T::new(8, 3);
    t.feed("\x1b[99h\x1b[?9999hok");
    assert_eq!(t.row(0), "ok");
}

// Expectation not verified on xterm: CHA changes only the column, so never the row, even under DECOM.
#[test]
fn decom_cha_ne_change_pas_la_ligne() {
    let mut t = T::new(6, 6);
    t.feed("\x1b[3;5r\x1b[?6h\x1b[2;1H");
    let avant = t.cursor().0;
    t.feed("\x1b[4G");
    assert_eq!(t.cursor(), (avant, 3));
}

// Expectation not verified on xterm: CUU/CUD move by a number of rows, with no offset tied to DECOM.
#[test]
fn decom_cuu_cud_deplacement_relatif_pur() {
    let mut t = T::new(6, 6);
    t.feed("\x1b[2;5r\x1b[?6h\x1b[3;1H");
    assert_eq!(t.cursor().0, 3);
    t.feed("\x1b[B");
    assert_eq!(t.cursor().0, 4);
    t.feed("\x1b[2A");
    assert_eq!(t.cursor().0, 2);
}
