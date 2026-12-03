//! kitty extensions: "unscrolling" (`CSI n + T`) and multiple cursors (`CSI > … SP q`).
//! Expectations written from kitty's `unscroll` and `multiple-cursors-protocol` documents (read online during this session);
//! not checked against a real kitty. No kitty code is copied.

use termira_conformance::T;
use termira_term::grid::Dimensions;
use termira_term::index::{Column, Point};
use termira_term::term::multicursor::ExtraColor;

fn numbered(rows: usize, total: usize) -> T {
    let mut t = T::new(6, rows);
    for i in 0..total {
        t.feed(&format!("L{i:02}"));
        if i + 1 < total {
            t.feed("\r\n");
        }
    }
    t
}

// ---------- unscrolling ----------

#[test]
fn unscroll_ramene_les_lignes_de_l_historique_en_haut() {
    // 5 screen rows, 30 rows written: the screen shows L25..L29, the history L00..L24.
    let mut t = numbered(5, 30);
    assert_eq!(t.rows(), ["L25", "L26", "L27", "L28", "L29"]);
    t.feed("\x1b[3+T");
    assert_eq!(t.rows(), ["L22", "L23", "L24", "L25", "L26"], "the last 3 history rows come back, the bottom leaves");
    // A second time: keep moving up through the history.
    t.feed("\x1b[2+T");
    assert_eq!(t.rows(), ["L20", "L21", "L22", "L23", "L24"]);
}

#[test]
fn unscroll_retire_les_lignes_de_l_historique() {
    let mut t = numbered(5, 30);
    let before = t.term.history_size();
    t.feed("\x1b[3+T");
    assert_eq!(t.term.history_size(), before - 3);
    // Scrolling one row puts L25 back into the history: nothing is duplicated.
    t.feed("\x1b[5;1H\r\n");
    let all = t.term.bounds_to_string(Point::new(t.term.topmost_line(), Column(0)), Point::new(t.term.bottommost_line(), t.term.last_column()));
    let lines: Vec<&str> = all.lines().filter(|l| !l.trim().is_empty()).collect();
    let mut uniq = lines.clone();
    uniq.sort();
    uniq.dedup();
    assert_eq!(uniq.len(), lines.len(), "no duplicated row: {all}");
}

#[test]
fn unscroll_sans_historique_est_un_sd() {
    let mut t = T::new(6, 4);
    t.feed("a\r\nb\r\nc\r\nd\x1b[2+T");
    assert_eq!(t.rows(), ["", "", "a", "b"], "empty rows at the top, like SD");
}

#[test]
fn unscroll_plus_que_l_historique_complete_par_des_lignes_vides() {
    // 4 screen rows, 6 written: history L00..L01, screen L02..L05.
    let mut t = numbered(4, 6);
    t.feed("\x1b[3+T");
    // 2 history rows come back, stuck to the content; the third row is empty, above.
    assert_eq!(t.rows(), ["", "L00", "L01", "L02"]);
}

#[test]
fn unscroll_sur_l_ecran_alterne_est_un_sd() {
    let mut t = numbered(4, 12);
    t.feed("\x1b[?1049h\x1b[H");
    t.feed("x\r\ny\x1b[1+T");
    assert_eq!(t.rows(), ["", "x", "y", ""], "no history on the alternate screen: empty row");
}

#[test]
fn unscroll_hors_region_complete_est_un_sd() {
    let mut t = numbered(5, 30);
    t.feed("\x1b[2;4r\x1b[1+T");
    // Partial scrolling region: no history, the inserted row is empty.
    assert_eq!(t.row(1), "");
}

#[test]
fn unscroll_et_sd_simple_restent_distincts() {
    let mut a = numbered(5, 30);
    a.feed("\x1b[2T");
    assert_eq!(a.rows(), ["", "", "L25", "L26", "L27"], "SD without \"+\" does not touch the history");
}

// ---------- multiple cursors ----------

#[test]
fn curseurs_multiples_requete_de_prise_en_charge() {
    let mut t = T::new(10, 5);
    t.feed("\x1b[> q");
    assert_eq!(t.reply(), "\x1b[>1;2;3;29;30;40;100;101 q");
}

#[test]
fn curseurs_multiples_exemples_de_la_documentation() {
    let mut t = T::new(10, 8);
    // "y=4, x=5" with the primary cursor's shape.
    t.feed("\x1b[>29;2:4:5 q");
    assert_eq!(t.term.extra_cursor(3, 4), Some(29));
    // Several shapes on row 7; the underline twice.
    t.feed("\x1b[>1;2:7:1 q\x1b[>2;2:7:3 q\x1b[>3;2:7:5;2:7:7 q");
    assert_eq!(t.term.extra_cursor(6, 0), Some(1));
    assert_eq!(t.term.extra_cursor(6, 2), Some(2));
    assert_eq!(t.term.extra_cursor(6, 4), Some(3));
    assert_eq!(t.term.extra_cursor(6, 6), Some(3));
    assert_eq!(t.term.extra_cursor_count(), 5);
}

#[test]
fn curseurs_multiples_rectangle_et_exemple_du_texte() {
    // "1;2:3:4;4:5:6:7:8": a block at (x=4,y=3) and inside the rectangle (6,5)-(8,7), bounds included.
    let mut t = T::new(12, 10);
    t.feed("\x1b[>1;2:3:4;4:5:6:7:8 q");
    assert_eq!(t.term.extra_cursor(2, 3), Some(1));
    assert_eq!(t.term.extra_cursor_count(), 1 + 3 * 3);
    for r in 4..=6 {
        for c in 5..=7 {
            assert_eq!(t.term.extra_cursor(r, c), Some(1), "({r},{c})");
        }
    }
    assert_eq!(t.term.extra_cursor(3, 5), None);
    assert_eq!(t.term.extra_cursor(7, 5), None);
}

#[test]
fn curseurs_multiples_ignorent_ce_qui_depasse_et_les_coordonnees_en_trop() {
    let mut t = T::new(5, 3);
    t.feed("\x1b[>1;2:99:1;2:1:99;2:2:2:3 q");
    assert_eq!(t.term.extra_cursor_count(), 1, "off screen ignored, and the lone \"3\" (odd coordinate) too");
    assert_eq!(t.term.extra_cursor(1, 1), Some(1));
    // Rectangle of which only the intersection with the screen counts; a coordinate count not a multiple of four: the tail is ignored.
    let mut t = T::new(5, 3);
    t.feed("\x1b[>2;4:2:4:50:50:7 q");
    assert_eq!(t.term.extra_cursor_count(), 2 * 2, "rows 2-3, columns 4-5");
    // Coordinate 0: not a cell.
    let mut t = T::new(5, 3);
    t.feed("\x1b[>1;2:0:1 q");
    assert_eq!(t.term.extra_cursor_count(), 0);
}

#[test]
fn curseurs_multiples_type_zero_est_le_curseur_principal_et_rectangle_vide_tout_l_ecran() {
    let mut t = T::new(4, 3);
    t.feed("\x1b[2;3H\x1b[>1;0 q");
    assert_eq!(t.term.extra_cursor(1, 2), Some(1));
    t.feed("\x1b[>2;4 q");
    assert_eq!(t.term.extra_cursor_count(), 12, "rectangle with no count = the whole screen");
    t.feed("\x1b[>0;4 q");
    assert_eq!(t.term.extra_cursor_count(), 0, "shape 0 over the whole screen: no cursor left");
}

#[test]
fn curseurs_multiples_requete_des_curseurs_poses() {
    let mut t = T::new(10, 8);
    t.feed("\x1b[>100 q");
    assert_eq!(t.reply(), "\x1b[>100 q", "no cursor: empty reply");
    t.feed("\x1b[>1;2:4:5:4:6 q\x1b[>3;2:7:1 q\x1b[>100 q");
    assert_eq!(t.reply(), "\x1b[>100;1:2:4:5:4:6;3:2:7:1 q");
}

#[test]
fn curseurs_multiples_couleurs() {
    let mut t = T::new(10, 4);
    t.feed("\x1b[>101 q");
    assert_eq!(t.reply(), "\x1b[>101;30:0;40:0 q");
    t.feed("\x1b[>40;2:255:128:0 q\x1b[>30;5:7 q");
    assert_eq!(t.term.extra_cursor_colors(), (ExtraColor::Indexed(7), ExtraColor::Rgb(255, 128, 0)));
    t.feed("\x1b[>101 q");
    assert_eq!(t.reply(), "\x1b[>101;30:5:7;40:2:255:128:0 q");
    t.feed("\x1b[>40;1 q");
    assert_eq!(t.term.extra_cursor_colors().1, ExtraColor::Special);
    t.feed("\x1b[>40;0 q\x1b[>30;0 q");
    assert_eq!(t.term.extra_cursor_colors(), (ExtraColor::Unset, ExtraColor::Unset));
}

#[test]
fn curseurs_multiples_disparaissent_a_l_effacement_au_reset_et_au_changement_d_ecran() {
    for clear in ["\x1b[2J", "\x1b[3J", "\x1bc", "\x1b[?1049h", "\x1b[?1049h\x1b[?1049l"] {
        let mut t = T::new(10, 4);
        t.feed("\x1b[>1;2:1:1 q");
        assert_eq!(t.term.extra_cursor_count(), 1);
        t.feed(clear);
        assert_eq!(t.term.extra_cursor_count(), 0, "{clear:?}");
    }
}

#[test]
fn curseurs_multiples_ne_suivent_pas_le_defilement() {
    let mut t = T::new(6, 3);
    t.feed("\x1b[>1;2:2:2 q");
    t.feed("a\r\nb\r\nc\r\nd\r\ne\r\n");
    assert_eq!(t.term.extra_cursor(1, 1), Some(1), "scrolling does not move them");
}

#[test]
fn curseurs_multiples_un_redimensionnement_retire_ceux_qui_sortent() {
    let mut t = T::new(10, 6);
    t.feed("\x1b[>1;2:6:10;2:1:1 q");
    t.term.resize(termira_conformance::Size(5, 3));
    assert_eq!(t.term.extra_cursor_count(), 1);
    assert_eq!(t.term.extra_cursor(0, 0), Some(1));
}

#[test]
fn xtversion_reste_distinct_des_curseurs_multiples() {
    let mut t = T::new(10, 3);
    t.feed("\x1b[>0q");
    assert!(t.reply().starts_with("\x1bP>|termira("));
    assert_eq!(t.term.extra_cursor_count(), 0);
}

#[test]
fn osc_5113_transfert_de_fichiers_devient_un_evenement() {
    use termira_term::event::Event;
    let mut t = T::new(20, 4);
    t.feed("\x1b]5113;ac=send;id=x;n=Zm9v\x1b\\");
    t.feed("\x1b]5113;ac=file;id=x;fid=f1;d=AQID\x07");
    let bodies: Vec<String> = t.take_events().into_iter().filter_map(|e| if let Event::FileTransfer(b) = e { Some(b) } else { None }).collect();
    assert_eq!(bodies, ["ac=send;id=x;n=Zm9v", "ac=file;id=x;fid=f1;d=AQID"]);
    // Nothing is displayed on the screen.
    assert_eq!(t.row(0), "");
}
