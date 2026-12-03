//! Rectangular area operations: DECERA, DECSERA, DECFRA, DECCRA, DECCARA, DECRARA, DECSACE.
//! Written from the xterm ctlseqs description; expected values not checked against a real xterm.

use termira_conformance::T;
use termira_term::term::cell::Flags;

fn filled() -> T {
    let mut t = T::new(10, 5);
    for r in 0..5 {
        t.feed(&format!("\x1b[{};1H0123456789", r + 1));
    }
    t
}

#[test]
fn decera_efface_le_rectangle() {
    let mut t = filled();
    t.feed("\x1b[2;3;3;5$z");
    assert_eq!(t.row(0), "0123456789");
    assert_eq!(t.row(1), "01   56789");
    assert_eq!(t.row(2), "01   56789");
    assert_eq!(t.row(3), "0123456789");
}

#[test]
fn decera_sans_parametre_efface_tout_l_ecran() {
    let mut t = filled();
    t.feed("\x1b[$z");
    assert!(t.rows().iter().all(|r| r.is_empty()));
}

#[test]
fn decera_rectangle_vide_ou_inverse_est_ignore() {
    let mut t = filled();
    t.feed("\x1b[4;1;2;10$z");
    assert_eq!(t.row(1), "0123456789");
}

#[test]
fn decera_ne_deplace_pas_le_curseur() {
    let mut t = filled();
    t.feed("\x1b[3;4H\x1b[1;1;2;2$z");
    assert_eq!(t.cursor(), (2, 3));
}

#[test]
fn decera_efface_aussi_les_cellules_protegees_mais_pas_decsera() {
    let mut t = T::new(10, 2);
    t.feed("\x1b[1\"qAB\x1b[0\"qCD");
    t.feed("\x1b[1;1;1;4${");
    assert_eq!(t.row(0), "AB");
    t.feed("\x1b[1;1;1;4$z");
    assert_eq!(t.row(0), "");
}

#[test]
fn decfra_remplit_avec_le_caractere() {
    let mut t = T::new(10, 4);
    t.feed("\x1b[42;2;2;3;4$x");
    assert_eq!(t.row(0), "");
    assert_eq!(t.row(1), " ***");
    assert_eq!(t.row(2), " ***");
    assert_eq!(t.row(3), "");
}

#[test]
fn decfra_refuse_un_caractere_de_controle() {
    let mut t = T::new(10, 2);
    t.feed("\x1b[10;1;1;2;2$x");
    assert_eq!(t.rows(), vec!["", ""]);
}

#[test]
fn decfra_utilise_les_attributs_courants() {
    let mut t = T::new(10, 2);
    t.feed("\x1b[1m\x1b[88;1;1;1;2$x");
    assert!(t.cell(0, 0).flags.contains(Flags::BOLD) && t.cell(0, 1).flags.contains(Flags::BOLD));
}

#[test]
fn deccra_copie_un_rectangle() {
    let mut t = filled();
    t.feed("\x1b[1;1;2;3;1;4;6;1$v");
    assert_eq!(t.row(3), "0123401289");
    assert_eq!(t.row(4), "0123401289");
    assert_eq!(t.row(0), "0123456789");
}

#[test]
fn deccra_gere_le_recouvrement() {
    let mut t = T::new(10, 1);
    t.feed("abcdef\x1b[1;1;1;4;1;1;3;1$v");
    assert_eq!(t.row(0), "ababcd");
}

#[test]
fn deccra_coupe_au_bord_de_l_ecran() {
    let mut t = T::new(6, 2);
    t.feed("abcdef\x1b[1;1;1;4;1;1;5;1$v");
    assert_eq!(t.row(0), "abcdab");
}

#[test]
fn deccara_met_et_retire_les_attributs() {
    let mut t = filled();
    t.feed("\x1b[2*x\x1b[2;2;3;4;1;4$r");
    for (r, c) in [(1, 1), (2, 3)] {
        assert!(t.cell(r, c).flags.contains(Flags::BOLD | Flags::UNDERLINE), "{r},{c}");
    }
    assert!(!t.cell(1, 4).flags.contains(Flags::BOLD));
    assert!(!t.cell(0, 1).flags.contains(Flags::BOLD));
    t.feed("\x1b[2;2;3;4;22$r");
    assert!(!t.cell(1, 1).flags.contains(Flags::BOLD));
    assert!(t.cell(1, 1).flags.contains(Flags::UNDERLINE));
    t.feed("\x1b[2;2;3;4;0$r");
    assert!(!t.cell(1, 1).flags.intersects(Flags::UNDERLINE));
}

#[test]
fn deccara_ne_change_pas_le_texte() {
    let mut t = filled();
    t.feed("\x1b[1;1;5;10;7$r");
    assert_eq!(t.row(2), "0123456789");
    assert!(t.cell(2, 5).flags.contains(Flags::INVERSE));
}

#[test]
fn decrara_inverse_les_attributs() {
    let mut t = filled();
    t.feed("\x1b[1;1;1;3;7$r\x1b[1;2;1;5;7$t");
    assert!(t.cell(0, 0).flags.contains(Flags::INVERSE));
    assert!(!t.cell(0, 1).flags.contains(Flags::INVERSE));
    assert!(!t.cell(0, 2).flags.contains(Flags::INVERSE));
    assert!(t.cell(0, 3).flags.contains(Flags::INVERSE));
    assert!(t.cell(0, 4).flags.contains(Flags::INVERSE));
}

#[test]
fn decsace_flux_par_defaut_et_rectangle_apres_2() {
    // Stream: the first line from the left column, the last up to the right column, the middle ones whole.
    let mut t = filled();
    t.feed("\x1b[1;3;3;5;7$r");
    assert!(!t.cell(0, 1).flags.contains(Flags::INVERSE));
    assert!(t.cell(0, 9).flags.contains(Flags::INVERSE));
    assert!(t.cell(1, 0).flags.contains(Flags::INVERSE));
    assert!(!t.cell(2, 5).flags.contains(Flags::INVERSE));
    assert!(t.cell(2, 4).flags.contains(Flags::INVERSE));
    // Rectangle.
    let mut t = filled();
    t.feed("\x1b[2*x\x1b[1;3;3;5;7$r");
    assert!(!t.cell(0, 9).flags.contains(Flags::INVERSE));
    assert!(!t.cell(1, 0).flags.contains(Flags::INVERSE));
    assert!(t.cell(1, 3).flags.contains(Flags::INVERSE));
    t.feed("\x1b[0*x\x1b[1;1;2;2;1$r");
    assert!(t.cell(0, 9).flags.contains(Flags::BOLD) && t.cell(1, 1).flags.contains(Flags::BOLD));
    assert!(!t.cell(1, 2).flags.contains(Flags::BOLD));
}

#[test]
fn origine_relative_aux_marges() {
    let mut t = filled();
    // Region lines 2..4 and origin mode: the area 1;1;1;2 is the second screen line.
    t.feed("\x1b[2;4r\x1b[?6h\x1b[1;1;1;2$z");
    assert_eq!(t.row(0), "0123456789");
    assert_eq!(t.row(1), "  23456789");
    // Without parameters, only the region is erased.
    t.feed("\x1b[$z");
    assert_eq!(t.row(0), "0123456789");
    assert_eq!(t.row(1), "");
    assert_eq!(t.row(3), "");
    assert_eq!(t.row(4), "0123456789");
}

#[test]
fn decrqcra_reports_the_negated_sum_of_the_character_codes() {
    let mut t = T::new(10, 5);
    t.feed("\x1b[1;1Habc");
    t.feed("\x1b[7;1;1;1;1;3*y");
    // 0x61 + 0x62 + 0x63 = 0x126; negated on 16 bits: 0x10000 - 0x126 = 0xFEDA
    assert_eq!(t.reply(), "\x1bP7!~FEDA\x1b\\");
}

#[test]
fn decrqcra_counts_empty_cells_as_spaces_and_defaults_to_the_whole_screen() {
    let mut t = T::new(4, 2);
    t.feed("\x1b[9;1*y");
    // 8 cells of 0x20 = 0x100, negated = 0xFF00
    assert_eq!(t.reply(), "\x1bP9!~FF00\x1b\\");
}
