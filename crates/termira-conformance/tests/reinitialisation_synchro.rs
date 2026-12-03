//! DECALN, RIS, DECSTR, and synchronized output (mode 2026).
//! References: DEC STD 070 (DECALN, DECSTR), xterm ctlseqs (RIS), the "Synchronized
//! Output" specification (private mode 2026) published by the Contour/terminal-wg project.

//!
//! SOURCE STATUS: the expected values are written from my knowledge of ECMA-48, DEC STD 070, and xterm ctlseqs,
//! texts NOT reread during this session ("expected value not verified"). Only tests carrying the note
//! "[xterm 411 observed]" were checked against a real xterm 411 (CPR/DECRQM/DA reports; see docs/CONFORMANCE.md).

use termira_conformance::T;
use termira_term::term::TermMode;
use termira_term::term::cell::Flags;

#[test]
fn decaln_remplit_l_ecran_de_e() {
    let mut t = T::new(5, 3);
    t.feed("abc\x1b#8");
    assert_eq!(t.rows(), ["EEEEE", "EEEEE", "EEEEE"]);
}

#[test]
// [xterm 411 observed] CPR 1;1 then 6;1 observed
fn decaln_replace_le_curseur_et_reinitialise_les_marges() {
    // DEC STD 070 / xterm (verified on xterm 411): cursor at (1,1) and full-page margins.
    let mut t = T::new(5, 4);
    t.feed("\x1b[2;3r\x1b[3;3H\x1b#8");
    assert_eq!(t.cursor(), (0, 0));
    t.feed("\x1b[4;1H\n");
    // Full-page margins: the LF at the bottom scrolls the whole screen (row 4 cleared, row 3 kept).
    assert_eq!(t.row(3), "");
    assert_eq!(t.row(2), "EEEEE");
}

#[test]
fn decaln_efface_les_attributs() {
    let mut t = T::new(5, 2);
    t.feed("\x1b[1;31mab\x1b#8");
    assert!(t.cell(0, 0).flags.is_empty());
}

#[test]
fn ris_efface_ecran_et_replace_le_curseur() {
    let mut t = T::new(6, 3);
    t.feed("abc\r\ndef\x1b[2;3H\x1bc");
    assert_eq!(t.rows(), ["", "", ""]);
    assert_eq!(t.cursor(), (0, 0));
}

#[test]
fn ris_reinitialise_les_modes() {
    let mut t = T::new(6, 3);
    t.feed("\x1b[4h\x1b[20h\x1b[?7l\x1b[?25l\x1b[?1h\x1b[?6h\x1b[?2004h\x1bc");
    let m = t.mode();
    assert!(m.contains(TermMode::LINE_WRAP));
    assert!(m.contains(TermMode::SHOW_CURSOR));
    assert!(!m.intersects(TermMode::INSERT | TermMode::LINE_FEED_NEW_LINE | TermMode::APP_CURSOR));
    assert!(!m.intersects(TermMode::ORIGIN | TermMode::BRACKETED_PASTE));
}

#[test]
fn ris_reinitialise_sgr_regions_tabulations_jeux() {
    let mut t = T::new(20, 4);
    t.feed("\x1b[1;31m\x1b[2;3r\x1b[3g\x1b(0\x1bcq\t");
    assert_eq!(t.row(0), "q");
    assert!(t.cell(0, 0).flags.is_empty());
    assert_eq!(t.cursor().1, 8); // default tab restored (stop at column 8, 0-based)
    t.feed("\x1b[4;1H\n");
    assert_eq!(t.row(0), ""); // margins cleared: the LF scrolls the whole screen
}

#[test]
fn ris_quitte_l_ecran_alternatif() {
    let mut t = T::new(6, 3);
    t.feed("abc\x1b[?1049hz\x1bc");
    assert!(!t.mode().contains(TermMode::ALT_SCREEN));
}

#[test]
fn ris_reinitialise_la_position_sauvegardee() {
    let mut t = T::new(6, 3);
    t.feed("\x1b[3;4H\x1b7\x1bc\x1b8");
    assert_eq!(t.cursor(), (0, 0));
}

#[test]
// [xterm 411 observed] cursor unchanged, observed; content not verified
fn decstr_conserve_ecran_et_curseur() {
    // DECSTR (CSI ! p): soft reset, content and position are kept.
    let mut t = T::new(8, 3);
    t.feed("abc\x1b[2;4H\x1b[!p");
    assert_eq!(t.row(0), "abc");
    assert_eq!(t.cursor(), (1, 3));
}

#[test]
fn decstr_reinitialise_les_modes() {
    let mut t = T::new(8, 3);
    t.feed("\x1b[4h\x1b[?6h\x1b[?7l\x1b[?25l\x1b[?1h\x1b[!p");
    let m = t.mode();
    assert!(!m.intersects(TermMode::INSERT | TermMode::ORIGIN | TermMode::APP_CURSOR));
    assert!(m.contains(TermMode::LINE_WRAP | TermMode::SHOW_CURSOR));
}

#[test]
fn decstr_reinitialise_sgr_et_region() {
    let mut t = T::new(8, 4);
    t.feed("\x1b[1m\x1b[2;3r\x1b[!p\x1b[4;1HX\n");
    assert!(!t.cell(3, 0).flags.contains(Flags::BOLD));
    // Full-page region: the LF at the bottom scrolls the whole screen.
    assert_eq!(t.row(2), "X");
}

#[test]
fn synchro_2026_retient_l_affichage_jusqu_a_la_fin() {
    let mut t = T::new(10, 2);
    t.feed("A\x1b[?2026hB\x1b[?2026l");
    assert_eq!(t.row(0), "AB");
}

#[test]
fn synchro_2026_rien_n_est_applique_avant_esu() {
    let mut t = T::new(10, 2);
    t.feed("A\x1b[?2026hBCD");
    assert_eq!(t.row(0), "A"); // BSU received, ESU not yet: the content is held back
    t.feed("\x1b[?2026l");
    assert_eq!(t.row(0), "ABCD");
}

#[test]
fn synchro_2026_coupee_en_morceaux() {
    let mut t = T::new(10, 2);
    t.feed("A\x1b[?20").feed("26hB").feed("\x1b[?202").feed("6lC");
    assert_eq!(t.row(0), "ABC");
}

#[test]
fn synchro_2026_flush_force_par_timeout() {
    // The front end calls stop_sync when the timeout expires: the held content is applied.
    let mut t = T::new(10, 2);
    t.feed("\x1b[?2026hXYZ");
    assert_eq!(t.row(0), "");
    t.proc.stop_sync(&mut t.term);
    assert_eq!(t.row(0), "XYZ");
}

#[test]
fn synchro_2026_expose_un_delai_d_expiration() {
    let mut t = T::new(10, 2);
    assert!(t.proc.sync_timeout().sync_timeout().is_none());
    t.feed("\x1b[?2026h");
    assert!(t.proc.sync_timeout().sync_timeout().is_some());
    t.feed("\x1b[?2026l");
    assert!(t.proc.sync_timeout().sync_timeout().is_none());
}

#[test]
fn synchro_2026_esu_sans_bsu_est_inoffensif() {
    let mut t = T::new(10, 2);
    t.feed("a\x1b[?2026lb");
    assert_eq!(t.row(0), "ab");
}

#[test]
fn synchro_2026_double_bsu_ne_perd_rien() {
    let mut t = T::new(10, 2);
    t.feed("\x1b[?2026hA\x1b[?2026hB\x1b[?2026l");
    assert_eq!(t.row(0), "AB");
}

#[test]
fn synchro_2026_les_requetes_retenues_recoivent_une_reponse_apres_esu() {
    let mut t = T::new(10, 2);
    t.feed("\x1b[?2026h\x1b[5n");
    assert_eq!(t.reply(), "");
    t.feed("\x1b[?2026l");
    assert_eq!(t.reply(), "\x1b[0n");
}
