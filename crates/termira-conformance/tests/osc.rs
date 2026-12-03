//! OSC sequences: title (0/1/2), palette (4/104), hyperlink (8), clipboard (52),
//! dynamic colors (10/11/12, 110-112), shell integration (133), current directory (7).
//! References: xterm ctlseqs ("Operating System Commands"), Egmont Koblinger's OSC 8 specification,
//! the semantic-prompt specification (OSC 133) of FinalTerm/iTerm2, documented publicly.

//!
//! SOURCE STATUS: the expected values are written from my knowledge of ECMA-48, DEC STD 070, and xterm ctlseqs,
//! texts NOT reread during this session ("expected value not verified"). Only tests carrying the note
//! "[xterm 411 observed]" were checked against a real xterm 411 (CPR/DECRQM/DA reports; see docs/CONFORMANCE.md).

use termira_conformance::T;
use termira_term::event::Event;
use termira_term::term::{Config, Osc52};
use termira_term::vte::ansi::Rgb;

fn titres(t: &mut T) -> Vec<String> {
    t.take_events()
        .into_iter()
        .filter_map(|e| match e {
            Event::Title(s) => Some(s),
            _ => None,
        })
        .collect()
}

#[test]
fn osc0_et_osc2_fixent_le_titre() {
    let mut t = T::new(10, 2);
    t.feed("\x1b]0;alpha\x07\x1b]2;beta\x1b\\");
    assert_eq!(titres(&mut t), ["alpha", "beta"]);
}

#[test]
fn titre_avec_point_virgule_conserve_le_texte() {
    let mut t = T::new(10, 2);
    t.feed("\x1b]2;a;b;c\x07");
    assert_eq!(titres(&mut t), ["a;b;c"]);
}

#[test]
fn titre_utf8() {
    let mut t = T::new(10, 2);
    t.feed("\x1b]2;héllo 漢\x07");
    assert_eq!(titres(&mut t), ["héllo 漢"]);
}

#[test]
fn osc_annule_par_can_ne_change_pas_le_titre() {
    let mut t = T::new(10, 2);
    t.feed("\x1b]2;abc\x18ok");
    assert!(titres(&mut t).is_empty());
    assert_eq!(t.row(0), "ok");
}

#[test]
fn osc_coupe_en_morceaux() {
    let mut t = T::new(10, 2);
    t.feed("\x1b]2;ab").feed("cd\x1b").feed("\\");
    assert_eq!(titres(&mut t), ["abcd"]);
}

#[test]
fn pile_de_titres_csi_22_23_t() {
    let mut t = T::new(10, 2);
    t.feed("\x1b]2;un\x07\x1b[22t\x1b]2;deux\x07\x1b[23t");
    assert_eq!(titres(&mut t), ["un", "deux", "un"]);
}

#[test]
fn osc4_fixe_une_couleur_de_palette() {
    let mut t = T::new(10, 2);
    t.feed("\x1b]4;1;rgb:ff/00/80\x07");
    assert_eq!(t.term.colors()[1], Some(Rgb { r: 0xff, g: 0, b: 0x80 }));
}

#[test]
fn osc4_forme_hexadecimale_diese() {
    let mut t = T::new(10, 2);
    t.feed("\x1b]4;2;#10a0f0\x07");
    assert_eq!(t.term.colors()[2], Some(Rgb { r: 0x10, g: 0xa0, b: 0xf0 }));
}

#[test]
fn osc4_plusieurs_couples() {
    let mut t = T::new(10, 2);
    t.feed("\x1b]4;1;rgb:01/02/03;2;rgb:04/05/06\x07");
    assert_eq!(t.term.colors()[1], Some(Rgb { r: 1, g: 2, b: 3 }));
    assert_eq!(t.term.colors()[2], Some(Rgb { r: 4, g: 5, b: 6 }));
}

#[test]
fn osc104_reinitialise_un_index_ou_tous() {
    let mut t = T::new(10, 2);
    t.feed("\x1b]4;1;rgb:01/02/03;2;rgb:04/05/06;3;rgb:07/08/09\x07\x1b]104;1\x07");
    assert_eq!(t.term.colors()[1], None);
    assert!(t.term.colors()[2].is_some());
    t.feed("\x1b]104\x07");
    assert_eq!(t.term.colors()[2], None);
    assert_eq!(t.term.colors()[3], None);
}

#[test]
fn osc10_11_12_fixent_les_couleurs_dynamiques_et_110_112_les_reinitialisent() {
    use termira_term::vte::ansi::NamedColor;
    let mut t = T::new(10, 2);
    t.feed("\x1b]10;rgb:11/22/33\x07\x1b]11;rgb:44/55/66\x07\x1b]12;rgb:77/88/99\x07");
    assert_eq!(t.term.colors()[NamedColor::Foreground], Some(Rgb { r: 0x11, g: 0x22, b: 0x33 }));
    assert_eq!(t.term.colors()[NamedColor::Background], Some(Rgb { r: 0x44, g: 0x55, b: 0x66 }));
    assert_eq!(t.term.colors()[NamedColor::Cursor], Some(Rgb { r: 0x77, g: 0x88, b: 0x99 }));
    t.feed("\x1b]110\x07\x1b]111\x07\x1b]112\x07");
    assert_eq!(t.term.colors()[NamedColor::Foreground], None);
    assert_eq!(t.term.colors()[NamedColor::Background], None);
    assert_eq!(t.term.colors()[NamedColor::Cursor], None);
}

#[test]
fn osc4_couleur_invalide_est_ignoree() {
    let mut t = T::new(10, 2);
    t.feed("\x1b]4;1;not-a-color\x07ok");
    assert_eq!(t.term.colors()[1], None);
    assert_eq!(t.row(0), "ok");
}

#[test]
fn osc8_marque_les_cellules_du_lien() {
    let mut t = T::new(10, 2);
    t.feed("a\x1b]8;;http://example.org/\x07bc\x1b]8;;\x07d");
    assert!(t.cell(0, 0).hyperlink().is_none());
    assert_eq!(t.cell(0, 1).hyperlink().unwrap().uri(), "http://example.org/");
    assert_eq!(t.cell(0, 2).hyperlink().unwrap().uri(), "http://example.org/");
    assert!(t.cell(0, 3).hyperlink().is_none());
}

#[test]
fn osc8_conserve_l_identifiant() {
    let mut t = T::new(10, 2);
    t.feed("\x1b]8;id=zz;http://a/\x1b\\x\x1b]8;;\x1b\\");
    let h = t.cell(0, 0).hyperlink().unwrap();
    assert_eq!(h.id(), "zz");
    assert_eq!(h.uri(), "http://a/");
}

#[test]
fn osc8_uri_contenant_des_points_virgules() {
    let mut t = T::new(10, 2);
    t.feed("\x1b]8;;http://a/?x=1;y=2\x07z\x1b]8;;\x07");
    assert_eq!(t.cell(0, 0).hyperlink().unwrap().uri(), "http://a/?x=1;y=2");
}

#[test]
fn osc8_deux_liens_successifs() {
    let mut t = T::new(10, 2);
    t.feed("\x1b]8;;http://a/\x07x\x1b]8;;http://b/\x07y\x1b]8;;\x07");
    assert_eq!(t.cell(0, 0).hyperlink().unwrap().uri(), "http://a/");
    assert_eq!(t.cell(0, 1).hyperlink().unwrap().uri(), "http://b/");
}

#[test]
fn osc8_survit_au_retour_a_la_ligne() {
    let mut t = T::new(3, 3);
    t.feed("\x1b]8;;http://a/\x07abcde");
    assert!(t.cell(1, 1).hyperlink().is_some());
}

fn avec_osc52(m: Osc52) -> T {
    T::with_config(10, 2, Config { osc52: m, ..Config::default() })
}

fn magasin(t: &mut T) -> Vec<String> {
    t.take_events()
        .into_iter()
        .filter_map(|e| match e {
            Event::ClipboardStore(_, s) => Some(s),
            _ => None,
        })
        .collect()
}

#[test]
fn osc52_ecriture_decode_la_base64() {
    let mut t = avec_osc52(Osc52::CopyPaste);
    t.feed("\x1b]52;c;aGVsbG8=\x07");
    assert_eq!(magasin(&mut t), ["hello"]);
}

#[test]
fn osc52_base64_invalide_est_ignore() {
    let mut t = avec_osc52(Osc52::CopyPaste);
    t.feed("\x1b]52;c;@@@@\x07");
    assert!(magasin(&mut t).is_empty());
}

#[test]
fn osc52_desactive_ne_fait_rien() {
    let mut t = avec_osc52(Osc52::Disabled);
    t.feed("\x1b]52;c;aGVsbG8=\x07\x1b]52;c;?\x07");
    assert!(t.take_events().iter().all(|e| !matches!(e, Event::ClipboardStore(..) | Event::ClipboardLoad(..))));
}

#[test]
fn osc52_lecture_refusee_par_defaut() {
    // Security: reading the clipboard from a remote application is disabled by default.
    let mut t = T::new(10, 2);
    t.feed("\x1b]52;c;?\x07");
    assert_eq!(t.reply(), "");
}

#[test]
fn osc52_lecture_repond_en_base64_avec_meme_terminateur() {
    let mut t = avec_osc52(Osc52::CopyPaste);
    t.feed("\x1b]52;c;?\x07");
    assert_eq!(t.reply(), "\x1b]52;c;Y29udGVudHM=\x07");
    t.feed("\x1b]52;p;?\x1b\\");
    assert_eq!(t.reply(), "\x1b]52;p;Y29udGVudHM=\x1b\\");
}

#[test]
fn osc52_selection_primaire() {
    let mut t = avec_osc52(Osc52::CopyPaste);
    t.feed("\x1b]52;p;eA==\x07");
    let ev = t.take_events();
    assert!(ev.iter().any(|e| matches!(e, Event::ClipboardStore(termira_term::term::ClipboardType::Selection, s) if s == "x")));
}

#[test]
fn osc133_marques_de_commande() {
    let mut t = T::new(10, 4);
    t.feed("\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07out\r\n\x1b]133;D;3\x07");
    let k: Vec<u8> = t.term.marks.iter().map(|m| m.kind).collect();
    assert_eq!(k, b"ABCD");
    assert_eq!(t.term.marks[3].exit, Some(3));
    assert_eq!(t.term.marks[0].row, 0);
    assert_eq!(t.term.marks[2].row, 1);
    assert_eq!(t.term.marks[3].row, 2);
}

#[test]
fn osc133_avec_options_apres_la_lettre() {
    // The specification allows options after the letter: "A;aid=1;cl=m".
    let mut t = T::new(10, 2);
    t.feed("\x1b]133;A;aid=1\x07");
    assert_eq!(t.term.marks.len(), 1);
    assert_eq!(t.term.marks[0].kind, b'A');
}

#[test]
fn osc133_inconnu_est_ignore() {
    let mut t = T::new(10, 2);
    t.feed("\x1b]133;Z\x07\x1b]133\x07");
    assert!(t.term.marks.is_empty());
}

#[test]
fn osc133_ignore_sur_ecran_alternatif() {
    let mut t = T::new(10, 2);
    t.feed("\x1b[?1049h\x1b]133;A\x07");
    assert!(t.term.marks.is_empty());
}

#[test]
fn osc7_dossier_courant_decode_les_pourcentages() {
    let mut t = T::new(10, 2);
    t.feed("\x1b]7;file://hote/tmp/a%20b/%C3%A9\x07");
    assert_eq!(t.term.cwd.as_deref(), Some("/tmp/a b/é"));
}

#[test]
fn osc7_sans_hote() {
    let mut t = T::new(10, 2);
    t.feed("\x1b]7;file:///home/x\x07");
    assert_eq!(t.term.cwd.as_deref(), Some("/home/x"));
}

#[test]
fn osc7_schema_non_file_est_ignore() {
    let mut t = T::new(10, 2);
    t.feed("\x1b]7;http://x/y\x07");
    assert_eq!(t.term.cwd, None);
}

#[test]
fn osc_inconnu_est_avale_sans_afficher() {
    let mut t = T::new(10, 2);
    t.feed("a\x1b]99999;truc\x07b");
    assert_eq!(t.row(0), "ab");
}

#[test]
fn osc_tres_long_ne_deborde_pas() {
    let mut t = T::new(10, 2);
    let long = "x".repeat(200_000);
    t.feed("\x1b]2;").feed(&long).feed("\x07ok");
    assert!(t.row(0).ends_with("ok") || t.row(0).is_empty());
}

#[test]
fn le_titre_est_assaini_et_borne() {
    use termira_term::event::Event;
    let mut t = T::new(20, 3);
    // Carriage return, line feed, tab, DEL, and C1 controls: removed; the text remains.
    t.feed("\x1b]0;mon\r\ntitre\t\x7f\u{9b}!\x07");
    let titles = |t: &mut T| -> Vec<String> { t.take_events().into_iter().filter_map(|e| if let Event::Title(s) = e { Some(s) } else { None }).collect() };
    assert_eq!(titles(&mut t), ["montitre!"]);
    // Length capped at 1024 characters.
    t.feed(&format!("\x1b]2;{}\x07", "x".repeat(5000)));
    let long = titles(&mut t);
    assert_eq!(long.len(), 1);
    assert_eq!(long[0].chars().count(), 1024);
    // The title report (CSI 21 t) is not supported: no title echo back to the program is possible.
    t.feed("\x1b]0;rm -rf x\x07\x1b[21t");
    assert_eq!(t.reply(), "", "no reply to CSI 21 t");
}
