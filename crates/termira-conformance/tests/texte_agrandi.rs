//! Text size (OSC 66, kitty). Expectations written from kitty's document "The text sizing protocol" (read online during
//! this session); not checked against a real kitty. No kitty code is copied.

use termira_conformance::T;

fn osc(meta: &str, text: &str) -> String {
    format!("\x1b]66;{meta};{text}\x07")
}

#[test]
fn echelle_double_cree_des_blocs_de_deux_sur_deux() {
    let mut t = T::new(10, 6);
    t.feed(&osc("s=2", "ab"));
    let b = t.term.sized_blocks();
    assert_eq!(b.len(), 2);
    assert_eq!((b[0].col, b[0].cols, b[0].rows, b[0].text.as_str()), (0, 2, 2, "a"));
    assert_eq!((b[1].col, b[1].cols, b[1].rows, b[1].text.as_str()), (2, 2, 2, "b"));
    assert_eq!(t.cursor(), (0, 4), "the cursor advances by s·w cells on its row");
    assert_eq!(t.row(0), "a b", "the text stays copyable from the top-left cell");
    assert_eq!(t.row(1), "");
}

#[test]
fn largeur_imposee_met_tout_le_texte_dans_un_seul_bloc() {
    let mut t = T::new(10, 4);
    t.feed(&osc("w=2", "ab"));
    let b = t.term.sized_blocks();
    assert_eq!(b.len(), 1);
    assert_eq!((b[0].cols, b[0].rows, b[0].text.as_str()), (2, 1, "ab"));
    assert_eq!(t.cursor(), (0, 2));
    // With the scale: s·w by s.
    let mut t = T::new(10, 6);
    t.feed(&osc("s=3:w=2", "x"));
    let b = t.term.sized_blocks();
    assert_eq!((b[0].cols, b[0].rows), (6, 3));
    assert_eq!(t.cursor(), (0, 6));
}

#[test]
fn le_texte_sans_echelle_ni_largeur_reste_du_texte_ordinaire() {
    let mut t = T::new(10, 3);
    t.feed(&osc("", "abc"));
    assert!(t.term.sized_blocks().is_empty());
    assert_eq!(t.row(0), "abc");
    t.feed(&osc("s=1", "def"));
    assert_eq!(t.row(0), "abcdef");
}

#[test]
fn mise_a_l_echelle_fractionnaire_garde_la_taille_en_cellules() {
    // Half size: the row keeps its cells (n/d does not change the number of cells).
    let mut t = T::new(10, 3);
    t.feed(&osc("n=1:d=2:w=1", "ab"));
    let b = &t.term.sized_blocks()[0];
    assert_eq!((b.cols, b.rows, b.n, b.d), (1, 1, 1, 2));
    assert_eq!(t.cursor(), (0, 1));
    // d must be > n: otherwise the sequence is ignored.
    let mut t = T::new(10, 3);
    t.feed(&osc("n=2:d=2:w=1", "ab"));
    t.feed(&osc("n=3:d=2:w=1", "ab"));
    assert!(t.term.sized_blocks().is_empty());
    assert_eq!(t.cursor(), (0, 0));
}

#[test]
fn sequences_invalides_ou_non_prises_en_charge_sont_ignorees() {
    let mut t = T::new(10, 4);
    for meta in ["s=0", "s=8", "w=9", "v=3", "h=3", "n=16", "s=abc", "x=1:w=2", "y=1:s=2:w=1", "c=1:w=2", "r=1:s=2:w=1"] {
        t.feed(&osc(meta, "a"));
        assert!(t.term.sized_blocks().is_empty(), "{meta}");
        assert_eq!(t.cursor(), (0, 0), "{meta}");
    }
    // More than 4096 bytes: ignored.
    t.feed(&osc("s=2", &"a".repeat(4097)));
    assert!(t.term.sized_blocks().is_empty());
    // Unknown keys are ignored.
    t.feed(&osc("zz=1:s=2:w=1", "a"));
    assert_eq!(t.term.sized_blocks().len(), 1);
}

#[test]
fn bloc_trop_grand_pour_l_ecran_est_ignore() {
    let mut t = T::new(5, 5);
    t.feed(&osc("s=6", "a"));
    assert!(t.term.sized_blocks().is_empty());
    assert_eq!(t.cursor(), (0, 0));
    t.feed(&osc("s=3:w=2", "a")); // 6 columns on 5
    assert!(t.term.sized_blocks().is_empty());
}

#[test]
fn retour_a_la_ligne_et_saut_des_rangees_du_dessous() {
    // Screen of 6 columns: three 2×2 blocks fill rows 0 and 1; the fourth wraps, and because row 1 is
    // full of bottom halves, the cursor jumps to row 2.
    let mut t = T::new(6, 8);
    for _ in 0..4 {
        t.feed(&osc("s=2:w=1", "x"));
    }
    let b = t.term.sized_blocks();
    assert_eq!(b.len(), 4);
    let base = t.term.grid().scrolled_total as i64;
    assert_eq!((b[3].row - base, b[3].col), (2, 0));
}

#[test]
fn sans_retour_automatique_le_curseur_recule_pour_tenir() {
    let mut t = T::new(6, 4);
    t.feed("\x1b[?7l\x1b[1;6H");
    t.feed(&osc("s=2:w=1", "x"));
    let b = &t.term.sized_blocks()[0];
    assert_eq!(b.col, 4, "backed up by 1 so that s·w = 2 cells fit");
}

#[test]
fn le_bloc_qui_depasse_le_bas_fait_defiler_l_ecran() {
    let mut t = T::new(10, 3);
    t.feed("a\r\nb\r\nc\x1b[3;1H");
    t.feed(&osc("s=2:w=1", "X"));
    let b = &t.term.sized_blocks()[0];
    let base = t.term.grid().scrolled_total as i64;
    assert_eq!(b.row - base, 1, "the block occupies the last two rows");
    assert_eq!(t.row(0), "b", "the screen scrolled by one row");
    assert_eq!(t.row(1), "X");
}

#[test]
fn ecraser_la_cellule_du_haut_a_gauche_efface_le_bloc() {
    let mut t = T::new(8, 4);
    t.feed(&osc("s=2:w=1", "A"));
    t.feed("\x1b[1;1Hx");
    assert!(t.term.sized_blocks().is_empty());
    assert_eq!(t.row(0), "x");
}

#[test]
fn ecraser_une_autre_cellule_de_la_rangee_du_haut_remplace_le_bloc_par_des_espaces() {
    let mut t = T::new(8, 4);
    t.feed(&osc("s=2:w=1", "A"));
    t.feed("\x1b[1;2Hx");
    assert!(t.term.sized_blocks().is_empty());
    assert_eq!(t.row(0), " x", "the block's letter is gone, only the written text remains");
}

#[test]
fn ecrire_sur_une_rangee_suivante_saute_le_bloc() {
    let mut t = T::new(8, 4);
    t.feed(&osc("s=2:w=1", "A"));
    t.feed("\x1b[2;1Hxy");
    assert_eq!(t.term.sized_blocks().len(), 1, "the block survives");
    assert_eq!(t.row(1), "  xy", "the cursor skipped the block's two cells on this row");
}

#[test]
fn les_effacements_retirent_les_blocs_touches() {
    // ECH on the row below.
    let mut t = T::new(8, 4);
    t.feed(&osc("s=2:w=1", "A"));
    t.feed("\x1b[2;2H\x1b[X");
    assert!(t.term.sized_blocks().is_empty(), "ECH");
    assert_eq!(t.row(0), "", "the block's text is erased too");
    // EL 2.
    let mut t = T::new(8, 4);
    t.feed(&osc("s=2:w=1", "A"));
    t.feed("\x1b[2;5H\x1b[2K");
    assert!(t.term.sized_blocks().is_empty(), "EL");
    // Outside the touched cells: the block remains.
    let mut t = T::new(8, 4);
    t.feed(&osc("s=2:w=1", "A"));
    t.feed("\x1b[1;5H\x1b[K");
    assert_eq!(t.term.sized_blocks().len(), 1, "EL to the right of the block");
    // ICH and DCH: everything from the column onward is shifted, so a cut or shifted block is erased.
    let mut t = T::new(8, 4);
    t.feed(&osc("s=2:w=1", "A"));
    t.feed("\x1b[1;1H\x1b[@");
    assert!(t.term.sized_blocks().is_empty(), "ICH");
    let mut t = T::new(8, 4);
    t.feed(&osc("s=2:w=1", "A"));
    t.feed("\x1b[2;1H\x1b[P");
    assert!(t.term.sized_blocks().is_empty(), "DCH");
    // ED 0 from row 2.
    let mut t = T::new(8, 4);
    t.feed(&osc("s=2:w=1", "A"));
    t.feed("\x1b[2;1H\x1b[J");
    assert!(t.term.sized_blocks().is_empty(), "ED 0");
}

#[test]
fn le_defilement_normal_garde_les_blocs_et_les_ancre_sur_leur_contenu() {
    let mut t = T::new(8, 4);
    t.feed(&osc("s=2:w=1", "A"));
    assert_eq!(t.term.sized_visible()[0].line, 0);
    t.feed("\x1b[4;1H\n");
    let after = t.term.sized_visible();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].line, -1, "scrolled by one row: only the bottom half stays visible");
    // One more row: fully out of view, but kept with the history.
    t.feed("\n");
    assert!(t.term.sized_visible().is_empty());
    assert_eq!(t.term.sized_blocks().len(), 1);
}

#[test]
fn insertion_de_lignes_efface_les_blocs_coupes_et_decale_les_autres() {
    // IL on row 1 (middle of the block): the cut block is erased.
    let mut t = T::new(8, 6);
    t.feed(&osc("s=2:w=1", "A"));
    t.feed("\x1b[2;1H\x1b[L");
    assert!(t.term.sized_blocks().is_empty(), "block cut by IL");
    // IL before the block: it moves down.
    let mut t = T::new(8, 6);
    t.feed("\x1b[3;1H");
    t.feed(&osc("s=2:w=1", "A"));
    t.feed("\x1b[2;1H\x1b[L");
    let base = t.term.grid().scrolled_total as i64;
    assert_eq!(t.term.sized_blocks()[0].row - base, 3);
    // DL before the block: it moves up.
    t.feed("\x1b[2;1H\x1b[M");
    assert_eq!(t.term.sized_blocks()[0].row - base, 2);
    // DL that touches the block: erased.
    t.feed("\x1b[3;1H\x1b[M");
    assert!(t.term.sized_blocks().is_empty(), "block touched by DL");
}

#[test]
fn ecran_alterne_a_ses_propres_blocs() {
    let mut t = T::new(8, 4);
    t.feed(&osc("s=2:w=1", "A"));
    t.feed("\x1b[?1049h");
    assert!(t.term.sized_blocks().is_empty());
    t.feed(&osc("s=3:w=1", "B"));
    assert_eq!(t.term.sized_blocks().len(), 1);
    t.feed("\x1b[?1049l");
    assert_eq!(t.term.sized_blocks().len(), 1);
    assert_eq!(t.term.sized_blocks()[0].text, "A", "the primary screen's block is back");
}

#[test]
fn reinitialisation_et_effacement_de_l_ecran_alterne() {
    let mut t = T::new(8, 4);
    t.feed(&osc("s=2:w=1", "A"));
    t.feed("\x1bc");
    assert!(t.term.sized_blocks().is_empty());
    let mut t = T::new(8, 4);
    t.feed("\x1b[?1049h");
    t.feed(&osc("s=2:w=1", "A"));
    t.feed("\x1b[2J");
    assert!(t.term.sized_blocks().is_empty());
}

#[test]
fn redimensionnement_retire_les_blocs_qui_ne_tiennent_plus() {
    let mut t = T::new(10, 6);
    t.feed(&osc("s=3:w=1", "A"));
    t.feed("\x1b[1;8H");
    t.feed(&osc("s=1:w=2", "ab"));
    assert_eq!(t.term.sized_blocks().len(), 2);
    t.term.resize(termira_conformance::Size(8, 2));
    assert!(t.term.sized_blocks().is_empty(), "not tall enough for the first, too far right for the second");
}

#[test]
fn caracteres_larges_et_largeur_zero() {
    let mut t = T::new(10, 6);
    t.feed(&osc("s=2", "猫e\u{0301}"));
    let b = t.term.sized_blocks();
    assert_eq!(b.len(), 2);
    assert_eq!((b[0].cols, b[0].text.as_str()), (4, "猫"), "a wide character occupies 2·s cells");
    assert_eq!((b[1].col, b[1].text.as_str()), (4, "e\u{0301}"), "the combining mark joins the previous character");
}

#[test]
fn le_texte_peut_contenir_des_points_virgules_et_pas_de_controles() {
    let mut t = T::new(20, 4);
    t.feed(&osc("w=5", "a;b;c"));
    assert_eq!(t.term.sized_blocks()[0].text, "a;b;c");
    let mut t = T::new(20, 4);
    t.feed("\x1b]66;w=3;a\x01b\x1bc\x07");
    // Control characters are removed from the text (the specification: "safe UTF-8" text).
    assert!(t.term.sized_blocks().iter().all(|b| !b.text.chars().any(|c| c.is_control())));
}

#[test]
fn flux_de_l_application_sur_un_ecran_de_taille_realiste() {
    let mut t = T::new(100, 11);
    t.feed("\x1b[H\x1b[2J$ ");
    t.feed(&osc("s=3", "Big"));
    t.feed("\r\n\r\n\r\n");
    t.feed(&osc("s=2", "Twice "));
    t.feed(" ");
    t.feed(&osc("n=1:d=2:w=1", "ab"));
    t.feed(" ");
    t.feed(&osc("s=2:n=1:d=2:v=1:w=3", "low"));
    t.feed("\r\n\r\nnormal text\r\n$ ");
    assert!(!t.term.sized_blocks().is_empty());
}

#[test]
fn regression_fuzzing_bloc_qui_deborde_apres_des_sauts_repetes() {
    // Found by fuzzing: without automatic wrap, successive blocks that skip over each other must never leave the grid.
    let mut t = T::new(20, 6);
    t.feed("\x1b[?7l");
    for i in 0..40 {
        t.feed(&format!("\x1b[{};{}H", 1 + i % 6, 1 + (i * 7) % 20));
        t.feed(&osc("s=3:w=2", "ab"));
        t.feed(&osc("s=2:w=7", "cd"));
        t.feed(&osc("s=7:w=2", "e"));
    }
    t.feed("\x1b[?7h");
    for _ in 0..40 {
        t.feed(&osc("s=2:w=3", "xyz"));
    }
    assert!(t.term.sized_blocks().iter().all(|b| b.col + b.cols <= 20 && b.rows <= 6));
}
