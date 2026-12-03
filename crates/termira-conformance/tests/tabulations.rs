//! Tabs: HT, HTS, TBC, CHT, CBT, DECST8C.
//! References: ECMA-48 §8.3.62 (HTS), §8.3.154 (TBC), §8.3.10 (CHT), §8.3.7 (CBT); xterm ctlseqs.
//! Screen of 40 columns: default stops every 8 columns (0-based columns 8, 16, 24, 32).

//!
//! SOURCE STATUS: the expected values are written from my knowledge of ECMA-48, DEC STD 070, and xterm ctlseqs,
//! texts NOT reread during this session ("expected value not verified"). Only tests carrying the note
//! "[xterm 411 observed]" were checked against a real xterm 411 (CPR/DECRQM/DA reports; see docs/CONFORMANCE.md).

use termira_conformance::T;

fn t() -> T {
    T::new(40, 3)
}

#[test]
fn taquets_par_defaut_tous_les_huit() {
    let mut t = t();
    t.feed("\t");
    assert_eq!(t.cursor().1, 8);
    t.feed("\t");
    assert_eq!(t.cursor().1, 16);
    t.feed("abc\t");
    assert_eq!(t.cursor().1, 24);
}

#[test]
fn ht_depuis_milieu_de_colonne() {
    let mut t = t();
    t.feed("\x1b[1;10H\t");
    assert_eq!(t.cursor().1, 16);
}

#[test]
fn ht_s_arrete_a_la_derniere_colonne() {
    let mut t = t();
    t.feed("\x1b[1;38H\t");
    assert_eq!(t.cursor().1, 39);
    t.feed("\t");
    assert_eq!(t.cursor(), (0, 39));
}

#[test]
fn ht_ne_passe_pas_a_la_ligne() {
    let mut t = t();
    t.feed("\x1b[1;40H\t");
    assert_eq!(t.cursor(), (0, 39));
}

#[test]
#[ignore = "known divergence: D08 HT writes a TAB character into the cell (see docs/CONFORMANCE.md)"]
fn ht_n_ecrit_rien_dans_les_cellules() {
    let mut t = t();
    t.feed("a\tb");
    assert_eq!(t.row(0), "a       b");
}

#[test]
fn hts_pose_un_taquet() {
    let mut t = t();
    t.feed("\x1b[1;4H\x1bH\x1b[1;1H\t");
    assert_eq!(t.cursor().1, 3);
    t.feed("\t");
    assert_eq!(t.cursor().1, 8);
}

#[test]
fn tbc0_supprime_le_taquet_courant() {
    let mut t = t();
    t.feed("\x1b[1;9H\x1b[g\x1b[1;1H\t");
    assert_eq!(t.cursor().1, 16);
}

#[test]
fn tbc0_sur_colonne_sans_taquet_ne_fait_rien() {
    let mut t = t();
    t.feed("\x1b[1;5H\x1b[0g\x1b[1;1H\t");
    assert_eq!(t.cursor().1, 8);
}

#[test]
fn tbc3_supprime_tous_les_taquets() {
    let mut t = t();
    t.feed("\x1b[3g\t");
    assert_eq!(t.cursor().1, 39);
}

#[test]
fn tbc3_puis_hts_pose_un_seul_taquet() {
    let mut t = t();
    t.feed("\x1b[3g\x1b[1;11H\x1bH\x1b[1;1H\t");
    assert_eq!(t.cursor().1, 10);
    t.feed("\t");
    assert_eq!(t.cursor().1, 39);
}

#[test]
fn cht_avance_de_n_taquets() {
    let mut t = t();
    t.feed("\x1b[2I");
    assert_eq!(t.cursor().1, 16);
    t.feed("\x1b[I");
    assert_eq!(t.cursor().1, 24);
    t.feed("\x1b[0I"); // 0 = 1
    assert_eq!(t.cursor().1, 32);
}

#[test]
fn cht_borne_a_la_derniere_colonne() {
    let mut t = t();
    t.feed("\x1b[99I");
    assert_eq!(t.cursor().1, 39);
}

#[test]
fn cbt_recule_de_n_taquets() {
    let mut t = t();
    t.feed("\x1b[1;30H\x1b[Z");
    assert_eq!(t.cursor().1, 24);
    t.feed("\x1b[2Z");
    assert_eq!(t.cursor().1, 8);
}

#[test]
fn cbt_borne_a_la_colonne_un() {
    let mut t = t();
    t.feed("\x1b[1;20H\x1b[99Z");
    assert_eq!(t.cursor().1, 0);
}

#[test]
fn cbt_depuis_un_taquet_va_au_precedent() {
    let mut t = t();
    t.feed("\x1b[1;17H\x1b[Z"); // 0-based column 16 = a tab stop
    assert_eq!(t.cursor().1, 8);
}

#[test]
fn decst8c_retablit_les_taquets_par_defaut() {
    let mut t = t();
    t.feed("\x1b[3g\x1b[?5W\t");
    assert_eq!(t.cursor().1, 8);
}

#[test]
fn taquets_suivent_le_redimensionnement() {
    use termira_conformance::Size;
    let mut t = T::new(20, 2);
    t.term.resize(Size(40, 2));
    t.feed("\x1b[1;30H\t");
    assert_eq!(t.cursor().1, 32);
}

/// DECRQPSR 2 (DECTABSR, vttest 11.2.5.3): tab stops reported as 1-based columns. Expected value written from the DEC
/// description, not checked against a real terminal.
#[test]
fn dectabsr_reports_the_tab_stops() {
    let mut t = T::new(20, 3);
    t.feed("\x1b[2$w");
    assert_eq!(t.reply(), "\x1bP2$u1/9/17\x1b\\");
    t.feed("\x1b[3g\x1b[1;5H\x1bH\x1b[1;12H\x1bH\x1b[2$w");
    assert_eq!(t.reply(), "\x1bP2$u5/12\x1b\\");
}
