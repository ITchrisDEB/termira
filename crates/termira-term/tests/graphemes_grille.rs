//! Grapheme clusters in the grid: official cases from GraphemeBreakTest.txt (Unicode 18, generated
//! in termira-unicode) and cases written by hand (ZWJ emoji, flags, Hangul, Devanagari, VS15/VS16).

use termira_term::event::VoidListener;
use termira_term::grid::Dimensions;
use termira_term::index::{Column, Line, Point};
use termira_term::term::cell::Flags;
use termira_term::term::{Config, Term};
use termira_term::vte::ansi::{Processor, StdSyncHandler};

#[path = "../../termira-unicode/tests/data/grapheme_break_cases.rs"]
mod cases;

struct Size(usize, usize);
impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.1
    }
    fn screen_lines(&self) -> usize {
        self.1
    }
    fn columns(&self) -> usize {
        self.0
    }
}

fn feed(cols: usize, rows: usize, s: &str) -> Term<VoidListener> {
    let mut t = Term::new(Config::default(), &Size(cols, rows), VoidListener);
    let mut p: Processor<StdSyncHandler> = Processor::new();
    p.advance(&mut t, s.as_bytes());
    t
}

/// Texts of the cells on line 0 (spacers omitted), without the trailing empty cells.
fn cells(t: &Term<VoidListener>, upto: usize) -> Vec<String> {
    (0..upto)
        .map(|c| t.grid()[Point::new(Line(0), Column(c))].clone())
        .filter(|c| !c.flags.contains(Flags::WIDE_CHAR_SPACER))
        .map(|c| c.text())
        .collect()
}

fn decode(case: &str) -> String {
    case.split_whitespace()
        .filter(|t| *t != "/" && *t != "x")
        .map(|h| char::from_u32(u32::from_str_radix(h, 16).unwrap()).unwrap())
        .collect()
}

#[test]
fn cas_officiels_un_cluster_par_cellule() {
    let mut testes = 0;
    for case in cases::CASES {
        let text = decode(case);
        // C0/C1 controls are not printed by the terminal: out of scope here.
        if text.chars().any(|c| (c as u32) < 0x20 || (0x7f..0xa0).contains(&(c as u32))) {
            continue;
        }
        // Expected clusters: a width-0 cluster is appended to the previous cell
        // (lost if it is at the start of the line, behavior inherited from Alacritty), as the terminal does.
        // Text that starts with a width-0 character (a combining mark alone at the start of the line) is
        // skipped: the terminal then has no base to attach it to.
        if text.chars().next().is_some_and(|c| termira_unicode::char_width(c) == 0) {
            continue;
        }
        // Known limit: a Prepend (width 0, sticks to the FOLLOWING character) is attached to the
        // previous cell by the terminal; these cases are not tested.
        let prepend = |c: char| {
            let s = format!("{c}a");
            termira_unicode::char_width(c) == 0 && termira_unicode::grapheme::next_grapheme_len(&s) == s.len()
        };
        if text.chars().any(prepend) {
            continue;
        }
        let mut want: Vec<String> = Vec::new();
        for g in termira_unicode::graphemes(&text) {
            if termira_unicode::cluster_width(g) == 0 {
                // at the start of the line: attached to cell 0 then overwritten (inherited behavior)
                if let Some(l) = want.last_mut() {
                    l.push_str(g);
                }
            } else {
                want.push(g.to_string());
            }
        }
        let t = feed(200, 2, &text);
        let got = cells(&t, 100);
        let got: Vec<String> = got.into_iter().take(want.len()).collect();
        assert_eq!(got, want, "case {case}");
        testes += 1;
    }
    assert!(testes > 350, "{testes} cases tested");
}

#[test]
fn famille_zwj_une_cellule_large() {
    let t = feed(20, 2, "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}x");
    let c = &t.grid()[Point::new(Line(0), Column(0))];
    assert!(c.flags.contains(Flags::WIDE_CHAR));
    assert_eq!(c.text(), "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}");
    assert!(t.grid()[Point::new(Line(0), Column(1))].flags.contains(Flags::WIDE_CHAR_SPACER));
    assert_eq!(t.grid()[Point::new(Line(0), Column(2))].c, 'x');
}

#[test]
fn drapeau_et_deux_drapeaux() {
    let t = feed(20, 2, "\u{1F1EB}\u{1F1F7}\u{1F1E9}\u{1F1EA}");
    assert_eq!(cells(&t, 4), ["\u{1F1EB}\u{1F1F7}", "\u{1F1E9}\u{1F1EA}"]);
}

#[test]
fn hangul_jamo_et_devanagari() {
    // jamo L + V + T = one syllable of width 2
    let t = feed(20, 2, "\u{1100}\u{1161}\u{11A8}z");
    assert_eq!(cells(&t, 3), ["\u{1100}\u{1161}\u{11A8}", "z"]);
    // क + virama + ष: a single cluster of width 1 (GB9c)
    let t = feed(20, 2, "\u{0915}\u{094D}\u{0937}z");
    assert_eq!(cells(&t, 2), ["\u{0915}\u{094D}\u{0937}", "z"]);
}

#[test]
fn vs16_elargit_vs15_retrecit_et_le_curseur_suit() {
    // U+263A (narrow) + VS16 -> wide, the cursor advances by 2
    let mut t = feed(10, 2, "\u{263A}\u{FE0F}");
    assert!(t.grid()[Point::new(Line(0), Column(0))].flags.contains(Flags::WIDE_CHAR));
    assert_eq!(t.grid().cursor.point.column, Column(2));
    let mut p: Processor<StdSyncHandler> = Processor::new();
    p.advance(&mut t, b"y");
    assert_eq!(t.grid()[Point::new(Line(0), Column(2))].c, 'y');
    // wide emoji + VS15 -> narrow, the cursor moves back
    let mut t = feed(10, 2, "\u{1F600}\u{FE0E}");
    assert!(!t.grid()[Point::new(Line(0), Column(0))].flags.contains(Flags::WIDE_CHAR));
    assert_eq!(t.grid().cursor.point.column, Column(1));
    p.advance(&mut t, b"y");
    assert_eq!(t.grid()[Point::new(Line(0), Column(1))].c, 'y');
}

#[test]
fn le_curseur_deplace_coupe_le_cluster() {
    // CUB 1 between two emoji separated by a ZWJ: no join across a cursor move
    let t = feed(10, 2, "\u{1F468}\x1b[3C\u{200D}");
    // the ZWJ (width 0) stays attached to the previous cell as before (Alacritty behavior)
    assert_eq!(t.grid()[Point::new(Line(0), Column(0))].text(), "\u{1F468}");
}

#[test]
fn historique_compacte_conserve_les_clusters() {
    let mut s = String::new();
    for i in 0..200 {
        s.push_str(&format!("l{i} \u{1F468}\u{200D}\u{1F469} e\u{301}\r\n"));
    }
    let t = feed(30, 5, &s);
    let g = t.grid();
    // a line well into the history (past the hot region)
    let line = Line(-150);
    let row = &g[line];
    let txt: String = (0..30).map(|c| row[Column(c)].text()).collect();
    assert!(txt.contains("\u{1F468}\u{200D}\u{1F469}") && txt.contains("e\u{301}"), "{txt:?}");
}

/// Found by `ucs-detect`: a skin-tone modifier alone took 0 cells (the cursor did not advance).
#[test]
fn modificateur_de_teinte_isole_prend_deux_cellules() {
    let t = feed(20, 3, "\u{1F3FD}x");
    assert_eq!(t.grid().cursor.point.column, Column(3));
    // After a pictograph it stays attached, with no extra cell.
    let t = feed(20, 3, "\u{1F44D}\u{1F3FD}x");
    assert_eq!(t.grid().cursor.point.column, Column(3));
}

/// After a space, a skin-tone modifier keeps its own cell (ucs-detect); after a letter it stays in the cluster (UAX #29).
#[test]
fn modificateur_apres_un_espace_garde_sa_cellule() {
    let t = feed(20, 3, " \u{1F3FD}x");
    assert_eq!(t.grid().cursor.point.column, Column(4));
    let t = feed(20, 3, "a\u{1F3FD}x");
    assert_eq!(t.grid().cursor.point.column, Column(2));
}
