//! Edge cases: truncated scrollback, alternate screen, reflow, scrolling, stable identifiers.

use crate::testutil::*;
use crate::{BlockBook, BlockError, BlockStatus, CopyKind, ExportOptions, FoldMap, Integration, Query};
use termira_term::grid::Scroll;
use termira_term::index::Line;

const LONG: &str = "0123456789012345678901234567890123456789";

/// Text (command, output) of each launched command.
fn texts(s: &Sim) -> Vec<(String, String)> {
    let b = s.blocks();
    b.commands()
        .map(|bl| (b.command_text(bl.id).unwrap_or_default(), b.output_text(bl.id).unwrap_or_default()))
        .collect()
}

#[test]
fn scrollback_tronque_supprime_les_vieilles_marques() {
    let mut s = Sim::new(40, 5, 3);
    for i in 0..8 {
        s.run(&format!("cmd{i}"), &format!("out{i}"), 0);
    }
    let b = s.blocks();
    assert!(b.commands().count() < 8);
    let last = b.last_command().unwrap();
    assert_eq!(b.command_text(last.id).unwrap(), "cmd7");
    assert_eq!(b.output_text(last.id).unwrap(), "out7");
    // everything that remains is consistent
    for bl in b.commands() {
        if let (Ok(c), Ok(o)) = (b.command_text(bl.id), b.output_text(bl.id)) {
            assert_eq!(c.replace("cmd", "out"), o);
        }
    }
}

#[test]
fn texte_sorti_du_scrollback_est_signale() {
    let mut s = Sim::new(40, 5, 3);
    s.run("old", "o", 0);
    s.feed("\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n");
    let b = s.blocks();
    let id = b.all()[0].id;
    assert_eq!(b.output_text(id), Err(BlockError::Scrolled));
    assert_eq!(b.command_text(id), Err(BlockError::Scrolled));
    assert!(b.line_of(b.all()[0].first.row).is_none());
}

#[test]
fn debut_de_bloc_perdu_est_partiel_et_tronque() {
    let mut s = Sim::new(40, 4, 2);
    s.start("long").feed("1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\n");
    s.feed(&d(0));
    // a new mark forces pruning of marks that have left the buffer
    s.feed(&format!("{A}$ {B}"));
    let b = s.blocks();
    assert!(b.all().iter().all(|bl| bl.index < 2));
    assert_eq!(b.all().len(), 1);
    assert_eq!(b.all()[0].status, BlockStatus::Editing);
}

#[test]
fn identifiants_stables_au_defilement() {
    let mut s = Sim::new(40, 6, 1000);
    s.run("a", "1", 0).run("b", "2", 1);
    let before = s.ids();
    let t0 = texts(&s);
    for i in 0..30 {
        s.run(&format!("n{i}"), "x", 0);
    }
    let after = s.ids();
    assert_eq!(&after[..2], &before[..]);
    assert_eq!(&texts(&s)[..2], &t0[..]);
    assert_eq!(s.blocks().get(before[1]).unwrap().status, BlockStatus::Failed(1));
}

#[test]
fn ecran_alterne_ne_pollue_pas_les_blocs() {
    let mut s = Sim::std();
    s.run("a", "1", 0);
    s.start("vim");
    let n = s.term.marks.len();
    s.feed("\x1b[?1049h\x1b[2J");
    s.feed("\x1b]133;A\x07ALT TEXT\x1b]133;D;9\x07");
    {
        let b = s.blocks();
        assert!(b.in_alt_screen());
        assert!(b.at_line(Line(0)).is_none());
        assert_eq!(b.all()[1].status, BlockStatus::Running);
        assert_eq!(b.command_text(b.all()[1].id).unwrap(), "vim");
        assert_eq!(b.output_text(b.all()[0].id).unwrap(), "1");
    }
    assert_eq!(s.term.marks.len(), n, "marks ignored on the alternate screen");
    s.feed("\x1b[?1049l");
    s.feed(&d(0));
    let b = s.blocks();
    assert!(!b.in_alt_screen());
    assert_eq!(b.all()[1].status, BlockStatus::Succeeded);
    assert_eq!(b.output_text(b.all()[1].id).unwrap(), "");
}

#[test]
fn reflow_resserrement_conserve_les_textes() {
    let mut s = Sim::new(20, 10, 200);
    s.run("echo long", LONG, 0).run("pwd", "/tmp", 0);
    let ref_t = texts(&s);
    assert_eq!(ref_t[0], ("echo long".to_string(), LONG.to_string()));
    for w in [10, 8, 5, 20, 33, 80, 20] {
        s.resize(w, 10);
        assert_eq!(texts(&s), ref_t, "width {w}");
        assert_eq!(s.blocks().commands().count(), 2);
    }
}

#[test]
fn reflow_changement_de_hauteur() {
    let mut s = Sim::new(30, 10, 200);
    for i in 0..8 {
        s.run(&format!("c{i}"), &format!("o{i}\r\nz{i}"), 0);
    }
    let ref_t = texts(&s);
    for h in [4, 3, 12, 6, 10] {
        s.resize(30, h);
        assert_eq!(texts(&s), ref_t, "hauteur {h}");
    }
    s.resize(15, 5);
    assert_eq!(texts(&s), ref_t);
}

#[test]
fn reflow_garde_les_identifiants_et_l_etat_utilisateur() {
    let mut s = Sim::new(20, 10, 200);
    s.run("echo long", LONG, 0).run("pwd", "/tmp", 2);
    let ids = s.ids();
    let mut bk = BlockBook::new();
    bk.set_label(ids[0], "long");
    bk.toggle_fold(ids[0]);
    bk.toggle_marker(ids[1]);
    s.resize(7, 10);
    assert_eq!(s.ids(), ids);
    let b = s.blocks();
    assert_eq!(bk.label(ids[0]), Some("long"));
    assert_eq!(bk.prune(&b), 0);
    let f = FoldMap::compute(&b, &bk);
    // 40 characters on 7 columns: the output now occupies 6 physical rows
    assert_eq!(f.total_hidden(), 6);
    assert_eq!(b.all()[1].status, BlockStatus::Failed(2));
    assert_eq!(bk.markers(&b)[0].id, ids[1]);
}

#[test]
fn reflow_ligne_longue_recherchee_comme_une_seule_ligne() {
    let mut s = Sim::new(20, 10, 200);
    s.run("echo", LONG, 0);
    s.resize(9, 10);
    let hits = s.blocks().search(&Query::text("4567"), None).unwrap();
    assert_eq!(hits.len(), 4, "{hits:?}");
    assert!(hits[0].line.len() == 40);
}

#[test]
fn reflow_commande_en_cours_et_saisie_courante() {
    // A prompt being typed is cleared on a width change (the shell redraws it: see `clear_prompt_before_reflow`);
    // the block stays in the editing state and, once the shell redraws the prompt (emitting mark B again), the command is read back.
    let mut s = Sim::new(20, 8, 100);
    s.run("a", "x", 0).feed(&format!("{A}$ {B}git commit -m 'message long'"));
    s.resize(9, 8);
    assert_eq!(s.blocks().all()[1].status, BlockStatus::Editing);
    s.feed(&format!("$ {B}git commit -m 'message long'"));
    let b = s.blocks();
    assert_eq!(b.command_text(b.all()[1].id).unwrap(), "git commit -m 'message long'");
}

#[test]
fn sortie_plus_haute_que_l_ecran() {
    let mut s = Sim::new(30, 5, 1000);
    let lines: Vec<String> = (0..60).map(|i| format!("ligne {i}")).collect();
    s.run("seq", &lines.join("\r\n"), 0);
    let b = s.blocks();
    let out = b.output_text(b.all()[0].id).unwrap();
    assert_eq!(out.lines().count(), 60);
    assert!(out.ends_with("ligne 59"));
    assert_eq!(b.all()[0].output_rows().map(|(a, z)| z - a + 1), Some(60));
}

#[test]
fn defilement_de_la_vue_sans_effet_sur_les_blocs() {
    let mut s = Sim::new(30, 5, 1000);
    for i in 0..10 {
        s.run(&format!("c{i}"), "o", 0);
    }
    let ref_t = texts(&s);
    s.term.scroll_display(Scroll::Delta(7));
    assert_eq!(texts(&s), ref_t);
    s.term.scroll_display(Scroll::Bottom);
    assert_eq!(texts(&s), ref_t);
}

#[test]
fn ligne_visible_des_blocs_conversion_stable() {
    let mut s = Sim::new(30, 5, 1000);
    for i in 0..10 {
        s.run(&format!("c{i}"), "o", 0);
    }
    let b = s.blocks();
    let first = &b.all()[0];
    let line = b.line_of(first.first.row).unwrap();
    assert_eq!(b.row_of(line), first.first.row);
    assert_eq!(b.at_line(line).unwrap().id, first.id);
}

#[test]
fn integration_partielle_quand_un_bloc_manque_son_d() {
    let mut s = Sim::std();
    s.start("x").feed("o\r\n");
    s.feed(&format!("{A}$ {B}"));
    assert_eq!(s.blocks().integration(), Integration::Partial);
}

#[test]
fn export_d_un_bloc_partiel_sans_commande() {
    let mut s = Sim::std();
    s.feed(&format!("{C}out\r\n{}", d(0)));
    let b = s.blocks();
    assert_eq!(b.export_text(b.all()[0].id, None, &ExportOptions::default()), Err(BlockError::NoCommand));
    assert_eq!(b.copy(b.all()[0].id, CopyKind::Output).unwrap(), "out");
}

#[test]
fn marques_avec_colonne_et_horodatage_cote_tr_term() {
    let mut s = Sim::std();
    s.run("ls", "a", 0);
    let m = &s.term.marks;
    assert_eq!(m.len(), 4);
    assert_eq!(m[1].kind, b'B');
    assert_eq!(m[1].col, 2);
    assert!(m.iter().all(|m| m.time_ms > 1_600_000_000_000));
    assert!(m.windows(2).all(|w| w[0].time_ms <= w[1].time_ms));
}
