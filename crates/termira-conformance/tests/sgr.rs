//! SGR (Select Graphic Rendition): attributes, 16/256/true colors, colon
//! forms (ITU T.416 / xterm), styled underlines, and underline color.
//! References: ECMA-48 §8.3.117, xterm ctlseqs ("CSI Pm m"), Kitty/VTE convention for `4:n`.

//!
//! SOURCE STATUS: the expected values are written from my knowledge of ECMA-48, DEC STD 070, and xterm ctlseqs,
//! texts NOT reread during this session ("expected value not verified"). Only tests carrying the note
//! "[xterm 411 observed]" were checked against a real xterm 411 (CPR/DECRQM/DA reports; see docs/CONFORMANCE.md).

use termira_conformance::T;
use termira_term::term::cell::Flags;
use termira_term::vte::ansi::{Color, NamedColor, Rgb};

/// Writes "X" after the SGR sequence and returns cell (0,0).
fn x(sgr: &str) -> T {
    let mut t = T::new(10, 2);
    t.feed(sgr).feed("X");
    t
}

fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Spec(Rgb { r, g, b })
}

#[test]
fn attributs_simples() {
    assert!(x("\x1b[1m").cell(0, 0).flags.contains(Flags::BOLD));
    assert!(x("\x1b[2m").cell(0, 0).flags.contains(Flags::DIM));
    assert!(x("\x1b[3m").cell(0, 0).flags.contains(Flags::ITALIC));
    assert!(x("\x1b[4m").cell(0, 0).flags.contains(Flags::UNDERLINE));
    assert!(x("\x1b[7m").cell(0, 0).flags.contains(Flags::INVERSE));
    assert!(x("\x1b[8m").cell(0, 0).flags.contains(Flags::HIDDEN));
    assert!(x("\x1b[9m").cell(0, 0).flags.contains(Flags::STRIKEOUT));
}

#[test]
fn attributs_cumules_et_retires_un_par_un() {
    let mut t = T::new(10, 2);
    t.feed("\x1b[1;3;4;7;9m\x1b[22mA\x1b[23mB\x1b[24mC\x1b[27mD\x1b[29mE");
    assert_eq!(t.cell(0, 0).flags, Flags::ITALIC | Flags::UNDERLINE | Flags::INVERSE | Flags::STRIKEOUT);
    assert_eq!(t.cell(0, 1).flags, Flags::UNDERLINE | Flags::INVERSE | Flags::STRIKEOUT);
    assert_eq!(t.cell(0, 2).flags, Flags::INVERSE | Flags::STRIKEOUT);
    assert_eq!(t.cell(0, 3).flags, Flags::STRIKEOUT);
    assert_eq!(t.cell(0, 4).flags, Flags::empty());
}

#[test]
fn sgr_8_28_masque_et_demasque() {
    let mut t = T::new(10, 2);
    t.feed("\x1b[8mA\x1b[28mB");
    assert!(t.cell(0, 0).flags.contains(Flags::HIDDEN));
    assert!(!t.cell(0, 1).flags.contains(Flags::HIDDEN));
}

#[test]
fn sgr_22_annule_gras_et_demi_intensite() {
    let mut t = T::new(10, 2);
    t.feed("\x1b[1;2mA\x1b[22mB");
    assert!(t.cell(0, 0).flags.contains(Flags::BOLD | Flags::DIM));
    assert!(!t.cell(0, 1).flags.intersects(Flags::BOLD | Flags::DIM));
}

#[test]
fn sgr_0_et_sgr_vide_reinitialisent() {
    let mut t = T::new(10, 2);
    t.feed("\x1b[1;31;44mA\x1b[0mB\x1b[1;32m\x1b[mC");
    for col in [1, 2] {
        let c = t.cell(0, col);
        assert!(c.flags.is_empty());
        assert_eq!(c.fg, Color::Named(NamedColor::Foreground));
        assert_eq!(c.bg, Color::Named(NamedColor::Background));
    }
}

#[test]
fn parametre_vide_vaut_zero() {
    // "CSI ; 1 m" = SGR 0 then SGR 1.
    let mut t = T::new(10, 2);
    t.feed("\x1b[4m\x1b[;1mX");
    let f = t.cell(0, 0).flags;
    assert!(f.contains(Flags::BOLD));
    assert!(!f.contains(Flags::UNDERLINE));
}

#[test]
fn couleurs_16_standard_et_vives() {
    assert_eq!(x("\x1b[31m").cell(0, 0).fg, Color::Named(NamedColor::Red));
    assert_eq!(x("\x1b[37m").cell(0, 0).fg, Color::Named(NamedColor::White));
    assert_eq!(x("\x1b[91m").cell(0, 0).fg, Color::Named(NamedColor::BrightRed));
    assert_eq!(x("\x1b[42m").cell(0, 0).bg, Color::Named(NamedColor::Green));
    assert_eq!(x("\x1b[107m").cell(0, 0).bg, Color::Named(NamedColor::BrightWhite));
}

#[test]
fn couleurs_par_defaut_39_49() {
    let t = x("\x1b[31;42m\x1b[39;49m");
    assert_eq!(t.cell(0, 0).fg, Color::Named(NamedColor::Foreground));
    assert_eq!(t.cell(0, 0).bg, Color::Named(NamedColor::Background));
}

#[test]
fn couleurs_256_avec_points_virgules() {
    assert_eq!(x("\x1b[38;5;196m").cell(0, 0).fg, Color::Indexed(196));
    assert_eq!(x("\x1b[48;5;21m").cell(0, 0).bg, Color::Indexed(21));
    assert_eq!(x("\x1b[38;5;0m").cell(0, 0).fg, Color::Indexed(0));
}

#[test]
fn couleurs_256_avec_deux_points() {
    assert_eq!(x("\x1b[38:5:99m").cell(0, 0).fg, Color::Indexed(99));
    assert_eq!(x("\x1b[48:5:7m").cell(0, 0).bg, Color::Indexed(7));
}

#[test]
fn vraies_couleurs_points_virgules() {
    assert_eq!(x("\x1b[38;2;10;20;30m").cell(0, 0).fg, rgb(10, 20, 30));
    assert_eq!(x("\x1b[48;2;255;0;128m").cell(0, 0).bg, rgb(255, 0, 128));
}

#[test]
fn vraies_couleurs_deux_points_avec_espace_colorimetrique_vide() {
    // ITU T.416: 38:2:<colorimetry id>:r:g:b; the identifier is often left empty.
    assert_eq!(x("\x1b[38:2::10:20:30m").cell(0, 0).fg, rgb(10, 20, 30));
    assert_eq!(x("\x1b[48:2::1:2:3m").cell(0, 0).bg, rgb(1, 2, 3));
}

#[test]
fn vraies_couleurs_deux_points_sans_identifiant() {
    // Form tolerated by xterm: 38:2:r:g:b.
    assert_eq!(x("\x1b[38:2:10:20:30m").cell(0, 0).fg, rgb(10, 20, 30));
}

#[test]
fn couleur_suivie_d_un_autre_attribut() {
    let t = x("\x1b[38;2;1;2;3;1m");
    assert_eq!(t.cell(0, 0).fg, rgb(1, 2, 3));
    assert!(t.cell(0, 0).flags.contains(Flags::BOLD));
    let t = x("\x1b[38:2::1:2:3;1m");
    assert_eq!(t.cell(0, 0).fg, rgb(1, 2, 3));
    assert!(t.cell(0, 0).flags.contains(Flags::BOLD));
}

#[test]
fn couleur_incomplete_ne_fait_pas_de_degats() {
    // Missing parameters: ignored, the rest stays readable and the text is written.
    let t = x("\x1b[38;2;1;2m");
    assert_eq!(t.row(0), "X");
}

#[test]
fn soulignements_styles_deux_points() {
    let f = |s: &str| x(s).cell(0, 0).flags;
    assert!(f("\x1b[4:1m").contains(Flags::UNDERLINE));
    assert!(f("\x1b[4:2m").contains(Flags::DOUBLE_UNDERLINE));
    assert!(f("\x1b[4:3m").contains(Flags::UNDERCURL));
    assert!(f("\x1b[4:4m").contains(Flags::DOTTED_UNDERLINE));
    assert!(f("\x1b[4:5m").contains(Flags::DASHED_UNDERLINE));
}

#[test]
fn soulignement_4_0_supprime_le_soulignement() {
    let t = x("\x1b[4m\x1b[4:0m");
    assert!(!t.cell(0, 0).flags.intersects(Flags::ALL_UNDERLINES));
}

#[test]
fn soulignement_un_seul_style_a_la_fois() {
    let t = x("\x1b[4m\x1b[4:3m");
    let f = t.cell(0, 0).flags;
    assert!(f.contains(Flags::UNDERCURL));
    assert!(!f.contains(Flags::UNDERLINE));
}

#[test]
fn sgr_24_annule_tous_les_styles_de_soulignement() {
    let t = x("\x1b[4:3m\x1b[24m");
    assert!(!t.cell(0, 0).flags.intersects(Flags::ALL_UNDERLINES));
}

#[test]
fn sgr_21_double_soulignement() {
    // ECMA-48 §8.3.117: 21 = doubly underlined (xterm and VTE follow).
    assert!(x("\x1b[21m").cell(0, 0).flags.contains(Flags::DOUBLE_UNDERLINE));
}

#[test]
fn couleur_de_soulignement_58_59() {
    let t = x("\x1b[4;58;2;9;8;7m");
    assert_eq!(t.cell(0, 0).underline_color(), Some(rgb(9, 8, 7)));
    let t = x("\x1b[4;58:2::9:8:7m");
    assert_eq!(t.cell(0, 0).underline_color(), Some(rgb(9, 8, 7)));
    let t = x("\x1b[58;5;12m");
    assert_eq!(t.cell(0, 0).underline_color(), Some(Color::Indexed(12)));
    let t = x("\x1b[58;5;12m\x1b[59m");
    assert_eq!(t.cell(0, 0).underline_color(), None);
}

#[test]
fn sgr_0_reinitialise_la_couleur_de_soulignement() {
    let t = x("\x1b[58;5;12m\x1b[0m");
    assert_eq!(t.cell(0, 0).underline_color(), None);
}

#[test]
fn sgr_inconnu_est_ignore_sans_perturber_la_suite() {
    let t = x("\x1b[1;999;3m");
    assert!(t.cell(0, 0).flags.contains(Flags::BOLD | Flags::ITALIC));
}

#[test]
fn sgr_avec_intermediaire_n_est_pas_un_sgr() {
    // "CSI ? 1 m" and "CSI > 1 m" are not SGR and must not set bold.
    let t = x("\x1b[?1m");
    assert!(!t.cell(0, 0).flags.contains(Flags::BOLD));
}

#[test]
fn attributs_persistent_a_travers_les_lignes_et_le_defilement() {
    let mut t = T::new(4, 2);
    t.feed("\x1b[1;31mab\r\n\r\ncd");
    assert!(t.cell(1, 0).flags.contains(Flags::BOLD));
    assert_eq!(t.cell(1, 0).fg, Color::Named(NamedColor::Red));
}

#[test]
fn clignotement_5_et_6_n_ecrasent_pas_les_autres_attributs() {
    let t = x("\x1b[1;5;6m");
    assert!(t.cell(0, 0).flags.contains(Flags::BOLD));
}
