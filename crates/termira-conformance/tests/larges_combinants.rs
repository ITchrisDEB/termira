//! Wide characters (CJK, emoji) and combining marks.
//! References: Unicode UAX #11 (East Asian Width), UAX #29/#44, xterm ctlseqs, xterm practice:
//! a wide character occupies two cells, combining marks attach to the previous cell.

//!
//! SOURCE STATUS: the expected values are written from my knowledge of ECMA-48, DEC STD 070, and xterm ctlseqs,
//! texts NOT reread during this session ("expected value not verified"). Only tests carrying the note
//! "[xterm 411 observed]" were checked against a real xterm 411 (CPR/DECRQM/DA reports; see docs/CONFORMANCE.md).

use termira_conformance::T;
use termira_term::term::cell::Flags;

#[test]
fn cjk_occupe_deux_cellules() {
    let mut t = T::new(10, 2);
    t.feed("漢a");
    assert!(t.cell(0, 0).flags.contains(Flags::WIDE_CHAR));
    assert!(t.cell(0, 1).flags.contains(Flags::WIDE_CHAR_SPACER));
    assert_eq!(t.cell(0, 2).c, 'a');
    assert_eq!(t.cursor(), (0, 3));
}

#[test]
fn emoji_est_large() {
    let mut t = T::new(10, 2);
    t.feed("😀a");
    assert!(t.cell(0, 0).flags.contains(Flags::WIDE_CHAR));
    assert_eq!(t.cell(0, 2).c, 'a');
}

#[test]
fn caractere_large_en_derniere_colonne_passe_a_la_ligne() {
    // Not enough room for two cells: a pending blank is left, and the glyph wraps.
    let mut t = T::new(5, 3);
    t.feed("abcd漢");
    assert_eq!(t.row(0), "abcd");
    assert!(t.cell(0, 4).flags.contains(Flags::LEADING_WIDE_CHAR_SPACER));
    assert_eq!(t.row(1), "漢");
    assert_eq!(t.cursor(), (1, 2));
}

#[test]
fn caractere_large_sans_retour_automatique_n_est_pas_ecrit_a_cheval() {
    let mut t = T::new(5, 3);
    t.feed("\x1b[?7labcd漢");
    assert_eq!(t.row(0), "abcd");
    assert_eq!(t.row(1), "");
}

#[test]
fn ecraser_la_moitie_droite_vide_la_gauche() {
    let mut t = T::new(10, 2);
    t.feed("漢\x1b[1;2Hx");
    assert_eq!(t.cell(0, 1).c, 'x');
    assert_eq!(t.cell(0, 0).c, ' ');
    assert!(!t.cell(0, 0).flags.contains(Flags::WIDE_CHAR));
}

#[test]
fn ecraser_la_moitie_gauche_vide_la_droite() {
    let mut t = T::new(10, 2);
    t.feed("漢\x1b[1;1Hx");
    assert_eq!(t.cell(0, 0).c, 'x');
    assert!(!t.cell(0, 1).flags.contains(Flags::WIDE_CHAR_SPACER));
    assert_eq!(t.cell(0, 1).c, ' ');
}

#[test]
fn effacement_de_ligne_supprime_les_deux_moities() {
    let mut t = T::new(10, 2);
    t.feed("a漢b\x1b[2K");
    assert_eq!(t.row(0), "");
}

#[test]
fn ech_sur_la_moitie_gauche_n_en_laisse_pas_d_orpheline() {
    let mut t = T::new(10, 2);
    t.feed("漢b\x1b[1;1H\x1b[X");
    // No cell may stay marked WIDE_CHAR / SPACER without its half.
    let g = t.cell(0, 0).flags.contains(Flags::WIDE_CHAR);
    let d = t.cell(0, 1).flags.contains(Flags::WIDE_CHAR_SPACER);
    assert_eq!(g, d, "orphan half: left={g} right={d}");
}

#[test]
fn combinant_s_attache_a_la_cellule_precedente() {
    let mut t = T::new(10, 2);
    t.feed("e\u{301}x");
    assert_eq!(t.cell(0, 0).c, 'e');
    assert_eq!(t.cell(0, 0).zerowidth(), Some(&['\u{301}'][..]));
    assert_eq!(t.cell(0, 1).c, 'x');
    assert_eq!(t.cursor(), (0, 2));
}

#[test]
fn plusieurs_combinants_sur_la_meme_base() {
    let mut t = T::new(10, 2);
    t.feed("a\u{300}\u{323}");
    assert_eq!(t.cell(0, 0).zerowidth(), Some(&['\u{300}', '\u{323}'][..]));
    assert_eq!(t.cursor(), (0, 1));
}

#[test]
fn combinant_apres_caractere_large_s_attache_a_la_base_pas_au_spacer() {
    let mut t = T::new(10, 2);
    t.feed("漢\u{301}");
    assert_eq!(t.cell(0, 0).zerowidth(), Some(&['\u{301}'][..]));
    assert_eq!(t.cell(0, 1).zerowidth(), None);
    assert_eq!(t.cursor(), (0, 2));
}

#[test]
fn combinant_en_attente_de_retour_s_attache_au_dernier_caractere() {
    // The cursor is "pending" after the last column: the combining mark attaches to the last cell.
    let mut t = T::new(3, 2);
    t.feed("abc\u{301}");
    assert_eq!(t.cell(0, 2).zerowidth(), Some(&['\u{301}'][..]));
    assert_eq!(t.row(1), "");
}

#[test]
fn zwj_et_zwnj_sont_de_largeur_nulle() {
    let mut t = T::new(10, 2);
    t.feed("a\u{200d}b");
    assert_eq!(t.cell(0, 1).c, 'b');
    assert_eq!(t.cursor(), (0, 2));
}

#[test]
fn rep_repete_un_caractere_large() {
    let mut t = T::new(10, 2);
    t.feed("漢\x1b[2b");
    assert_eq!(t.row(0), "漢漢漢");
}

#[test]
fn mode_insertion_decale_d_une_largeur_double() {
    let mut t = T::new(8, 2);
    t.feed("abcd\x1b[1;1H\x1b[4h漢");
    assert_eq!(t.row(0), "漢abcd");
}

#[test]
fn deplacement_curseur_a_travers_un_caractere_large() {
    let mut t = T::new(10, 2);
    t.feed("漢漢\x1b[2D");
    assert_eq!(t.cursor(), (0, 2));
}

#[test]
fn largeur_des_signes_ambigus_est_un_pour_les_latins() {
    let mut t = T::new(10, 2);
    t.feed("é±°");
    assert_eq!(t.cursor(), (0, 3));
}

#[test]
fn caractere_de_controle_c1_ne_s_affiche_pas() {
    let mut t = T::new(10, 2);
    t.feed("a\u{85}b");
    assert!(t.row(0).starts_with('a'));
}

#[test]
fn utf8_invalide_donne_u_fffd() {
    let mut t = T::new(10, 2);
    t.feed_bytes(b"a\xffb");
    assert_eq!(t.row(0), "a\u{fffd}b");
}

#[test]
fn utf8_coupe_entre_deux_blocs_est_recolle() {
    let mut t = T::new(10, 2);
    let b = "漢".as_bytes();
    t.feed_bytes(&b[..2]);
    t.feed_bytes(&b[2..]);
    assert_eq!(t.row(0), "漢");
}
