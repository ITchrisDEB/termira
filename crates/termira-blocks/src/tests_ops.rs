//! Operation tests: point -> block, copy, navigation, search, folding, user state, export.

use crate::testutil::*;
use crate::{BlockBook, CopyKind, Dir, ExportOptions, Field, FoldMap, Query, Scope, StatusFilter};
use termira_term::index::Line;

fn three() -> Sim {
    let mut s = Sim::std();
    s.run("ls", "a.txt\r\nb.txt", 0);
    s.run("make", "error: boom\r\nwarning: x\r\nerror: again", 2);
    s.run("echo hi", "hi", 0);
    s
}

#[test]
fn bloc_sous_un_point() {
    let s = three();
    let b = s.blocks();
    // ls: rows 0..=2 ; make: 3..=6 ; echo: 7..=8
    assert_eq!(b.at_line(Line(0)).unwrap().index, 0);
    assert_eq!(b.at_line(Line(2)).unwrap().index, 0);
    assert_eq!(b.at_line(Line(3)).unwrap().index, 1);
    assert_eq!(b.at_line(Line(6)).unwrap().index, 1);
    assert_eq!(b.at_line(Line(7)).unwrap().index, 2);
    assert!(b.at_line(Line(20)).is_none() || b.at_line(Line(20)).unwrap().index == 3);
    assert!(b.at_row(-5).is_none());
}

#[test]
fn copie_commande_sortie_les_deux() {
    let s = three();
    let b = s.blocks();
    let id = b.all()[0].id;
    assert_eq!(b.copy(id, CopyKind::Command).unwrap(), "ls");
    assert_eq!(b.copy(id, CopyKind::Output).unwrap(), "a.txt\nb.txt");
    assert_eq!(b.copy(id, CopyKind::Both).unwrap(), "ls\na.txt\nb.txt");
}

#[test]
fn copie_both_sans_sortie_donne_la_commande() {
    let mut s = Sim::std();
    s.run("true", "", 0);
    let b = s.blocks();
    assert_eq!(b.copy(b.all()[0].id, CopyKind::Both).unwrap(), "true");
}

#[test]
fn navigation_precedent_suivant() {
    let s = three();
    let b = s.blocks();
    let ids = s.ids();
    assert_eq!(b.next(ids[0]).unwrap().id, ids[1]);
    assert_eq!(b.prev(ids[2]).unwrap().id, ids[1]);
    assert!(b.prev(ids[0]).is_none());
    assert!(b.next(ids[2]).is_none() || !b.next(ids[2]).unwrap().is_command());
}

#[test]
fn navigation_vers_les_echecs() {
    let s = three();
    let b = s.blocks();
    let ids = s.ids();
    assert_eq!(b.step_failed(ids[2], Dir::Prev).unwrap().id, ids[1]);
    assert!(b.step_failed(ids[1], Dir::Next).is_none());
    assert!(b.step_failed(ids[0], Dir::Prev).is_none());
}

#[test]
fn navigation_depuis_une_ligne() {
    let s = three();
    let b = s.blocks();
    let ids = s.ids();
    assert_eq!(b.step_from_row(4, Dir::Prev, |_| true).unwrap().id, ids[0]);
    assert_eq!(b.step_from_row(4, Dir::Next, |_| true).unwrap().id, ids[2]);
    assert!(b.step_from_row(0, Dir::Prev, |_| true).is_none());
}

#[test]
fn recherche_texte_et_positions() {
    let s = three();
    let b = s.blocks();
    let hits = b.search(&Query::text("error"), None).unwrap();
    assert_eq!(hits.len(), 2);
    assert!(hits.iter().all(|h| h.field == Field::Output));
    assert_eq!(hits[0].start, 0);
    assert_eq!(hits[0].end, 5);
    assert_eq!(hits[0].line, "error: boom");
    assert!(hits[1].row > hits[0].row);
}

#[test]
fn recherche_regex_et_casse() {
    let s = three();
    let b = s.blocks();
    assert_eq!(b.search(&Query::regex("err[a-z]+:"), None).unwrap().len(), 2);
    assert!(b.search(&Query::text("ERROR"), None).unwrap().is_empty());
    assert_eq!(b.search(&Query::text("ERROR").ignore_case(true), None).unwrap().len(), 2);
}

#[test]
fn recherche_portee_commande() {
    let s = three();
    let b = s.blocks();
    let q = Query::text("echo").scope(Scope::COMMAND);
    let hits = b.search(&q, None).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].field, Field::Command);
    assert!(b.search(&Query::text("a.txt").scope(Scope::COMMAND), None).unwrap().is_empty());
}

#[test]
fn recherche_texte_litteral_echappe_les_metacaracteres() {
    let mut s = Sim::std();
    s.run("echo", "a+b (x) [y]", 0);
    let b = s.blocks();
    assert_eq!(b.search(&Query::text("a+b"), None).unwrap().len(), 1);
    assert_eq!(b.search(&Query::text("(x) [y]"), None).unwrap().len(), 1);
}

#[test]
fn filtre_de_blocs() {
    let s = three();
    let b = s.blocks();
    let ids = s.ids();
    assert_eq!(b.filter(&Query::text("error"), None).unwrap(), vec![ids[1]]);
    assert_eq!(b.filter(&Query::text("x").scope(Scope::BOTH), None).unwrap(), vec![ids[0], ids[1]]);
}

#[test]
fn filtre_par_statut_et_motif_vide() {
    let s = three();
    let b = s.blocks();
    let ids = s.ids();
    let f = Query::text("").status(StatusFilter::Failure);
    assert_eq!(b.filter(&f, None).unwrap(), vec![ids[1]]);
    let ok = Query::text("").status(StatusFilter::Success);
    assert_eq!(b.filter(&ok, None).unwrap(), vec![ids[0], ids[2]]);
    assert!(b.search(&Query::text(""), None).unwrap().is_empty());
    let both = Query::text("error").status(StatusFilter::Success);
    assert!(b.filter(&both, None).unwrap().is_empty());
}

#[test]
fn regex_invalide_signale_une_erreur() {
    let s = three();
    assert!(s.blocks().search(&Query::regex("(abc"), None).is_err());
    assert!(s.blocks().filter(&Query::regex("[a-"), None).is_err());
}

#[test]
fn recherche_dans_etiquettes_et_annotations() {
    let s = three();
    let b = s.blocks();
    let ids = s.ids();
    let mut bk = BlockBook::new();
    bk.set_label(ids[0], "inventaire");
    bk.add_note(ids[2], "à revoir demain");
    let q = Query::text("inventaire").scope(Scope::ALL);
    assert_eq!(b.filter(&q, Some(&bk)).unwrap(), vec![ids[0]]);
    let hits = b.search(&Query::text("demain").scope(Scope::ALL), Some(&bk)).unwrap();
    assert_eq!(hits[0].field, Field::Note);
    assert!(b.filter(&Query::text("inventaire"), Some(&bk)).unwrap().is_empty()); // scope without meta
}

#[test]
fn repli_calcule_les_lignes_masquees() {
    let s = three();
    let b = s.blocks();
    let ids = s.ids();
    let mut bk = BlockBook::new();
    assert!(bk.toggle_fold(ids[1]));
    let f = FoldMap::compute(&b, &bk);
    assert_eq!(f.ranges.len(), 1);
    assert_eq!((f.ranges[0].first_row, f.ranges[0].last_row), (4, 6));
    assert_eq!(f.total_hidden(), 3);
    assert!(f.is_hidden(5));
    assert!(!f.is_hidden(3)); // the command row stays visible
    assert!(!f.is_hidden(7));
    assert_eq!(f.ranges[0].placeholder(), "▸ 3 lines hidden");
    assert_eq!(f.hidden_at(4).unwrap().id, ids[1]);
    assert_eq!(f.hidden_before(7), 3);
    assert_eq!(f.visible_index(7, 0), Some(4));
    assert_eq!(f.visible_index(5, 0), None);
    assert_eq!(f.visible_rows(2, 8), vec![2, 3, 7, 8]);
}

#[test]
fn repli_ignore_commande_en_cours_et_sortie_vide() {
    let mut s = Sim::std();
    s.run("true", "", 0);
    s.start("sleep 5").feed("x\r\n");
    let b = s.blocks();
    let mut bk = BlockBook::new();
    bk.fold_all(&b, true);
    let ids = s.ids();
    bk.set_folded(ids[1], true);
    let f = FoldMap::compute(&b, &bk);
    assert!(f.ranges.is_empty());
    assert_eq!(FoldMap::default().total_hidden(), 0);
}

#[test]
fn repli_de_toutes_les_commandes_terminees() {
    let s = three();
    let b = s.blocks();
    let mut bk = BlockBook::new();
    bk.fold_all(&b, true);
    assert_eq!(FoldMap::compute(&b, &bk).ranges.len(), 3);
    bk.fold_all(&b, false);
    assert!(FoldMap::compute(&b, &bk).ranges.is_empty());
    assert!(bk.is_empty());
}

#[test]
fn etiquettes_marqueurs_annotations() {
    let s = three();
    let b = s.blocks();
    let ids = s.ids();
    let mut bk = BlockBook::new();
    bk.set_label(ids[0], "  first  ");
    assert_eq!(bk.label(ids[0]), Some("first"));
    bk.set_label(ids[0], "   ");
    assert_eq!(bk.label(ids[0]), None);
    assert!(bk.toggle_marker(ids[1]));
    assert!(bk.toggle_marker(ids[2]));
    assert_eq!(bk.markers(&b).len(), 2);
    assert_eq!(bk.step_marker(&b, 0, Dir::Next).unwrap().id, ids[1]);
    assert_eq!(bk.step_marker(&b, 4, Dir::Next).unwrap().id, ids[2]);
    assert!(bk.step_marker(&b, 4, Dir::Prev).is_none());
    bk.add_note(ids[0], "one");
    bk.add_note(ids[0], "  ");
    bk.add_note(ids[0], "two");
    assert_eq!(bk.notes(ids[0]), ["one", "two"]);
    assert!(bk.remove_note(ids[0], 0));
    assert!(!bk.remove_note(ids[0], 5));
    assert_eq!(bk.notes(ids[0]), ["two"]);
}

#[test]
fn prune_oublie_les_blocs_disparus() {
    let s = three();
    let b = s.blocks();
    let mut bk = BlockBook::new();
    bk.set_label(crate::BlockId { time_ms: 1, n: 0 }, "fantôme");
    bk.set_label(s.ids()[0], "vrai");
    assert_eq!(bk.prune(&b), 1);
    assert_eq!(bk.len(), 1);
}

#[test]
fn export_texte_avec_statut_et_notes() {
    let mut s = three();
    s.set_times(0, 600);
    let b = s.blocks();
    let ids = s.ids();
    let mut bk = BlockBook::new();
    bk.set_label(ids[1], "build");
    bk.add_note(ids[1], "échoue en CI");
    let t = b.export_text(ids[1], Some(&bk), &ExportOptions::default()).unwrap();
    assert!(t.starts_with("# build\n$ make\nerror: boom\n"), "{t}");
    assert!(t.contains("[failed (code 2), duration 600 ms]"), "{t}");
    assert!(t.contains("# note: échoue en CI"), "{t}");
}

#[test]
fn export_markdown_structure() {
    let s = three();
    let b = s.blocks();
    let o = ExportOptions { include_meta: false, ..Default::default() };
    let md = b.export_markdown(s.ids()[0], None, &o).unwrap();
    assert_eq!(md, "### ls\n\n```sh\nls\n```\n\n```text\na.txt\nb.txt\n```\n");
}

#[test]
fn export_markdown_cloture_adaptee_aux_backticks() {
    let mut s = Sim::std();
    s.run("cat x.md", "```rust\nfn main(){}\n```", 0);
    let b = s.blocks();
    let o = ExportOptions { include_meta: false, ..Default::default() };
    let md = b.export_markdown(s.ids()[0], None, &o).unwrap();
    assert!(md.contains("````text\n```rust"), "{md}");
    assert!(md.trim_end().ends_with("````"), "{md}");
}

#[test]
fn export_sans_sortie_et_limite_de_lignes() {
    let mut s = Sim::std();
    let out: Vec<String> = (1..=10).map(|i| format!("l{i}")).collect();
    s.run("seq", &out.join("\r\n"), 0);
    let b = s.blocks();
    let id = s.ids()[0];
    let none = ExportOptions { include_output: false, include_meta: false, ..Default::default() };
    assert_eq!(b.export_text(id, None, &none).unwrap(), "$ seq\n");
    let clipped = ExportOptions { max_output_lines: Some(4), include_meta: false, ..Default::default() };
    assert_eq!(b.export_text(id, None, &clipped).unwrap(), "$ seq\nl1\nl2\n… 6 lines omitted\nl9\nl10\n");
}

#[test]
fn export_de_plusieurs_blocs_et_duree_formatee() {
    let s = three();
    let b = s.blocks();
    let md = b.export_markdown_many(&s.ids(), None, &ExportOptions::default());
    assert_eq!(md.matches("---").count(), 2);
    assert!(md.contains("### make"));
    assert_eq!(crate::format_duration(250), "250 ms");
    assert_eq!(crate::format_duration(1250), "1.2 s");
    assert_eq!(crate::format_duration(123_000), "2 min 03 s");
}

#[test]
fn export_bloc_introuvable() {
    let s = three();
    let r = s.blocks().export_text(crate::BlockId { time_ms: 9, n: 9 }, None, &ExportOptions::default());
    assert_eq!(r, Err(crate::BlockError::NotFound));
}

/// The command line attached to mark C (`133;C;cmdline_url=…`) is the source of the text: it stays correct when the theme
/// redraws the prompt after the command (powerlevel10k “transient prompt”), where B and C no longer point at the input.
#[test]
fn command_text_comes_from_the_shell_when_the_prompt_is_redrawn() {
    use crate::testutil::*;
    let mut t = Sim::new(40, 6, 100);
    // prompt at the bottom, input, then C with the command line; then the screen is cleared and a short prompt is redrawn
    t.feed("\x1b]133;A\x07bar-de-statut\r\n\x1b]133;B\x07");
    t.feed("\x1b]133;C;cmdline_url=echo%20bonjour%20%C3%A9t%C3%A9\x07\x1b[2J\x1b[H\u{276f} echo bonjour\r\nbonjour\r\n\x1b]133;D;0\x07");
    let b = t.blocks();
    let id = b.last_command().expect("a command").id;
    assert_eq!(b.command_text(id).unwrap(), "echo bonjour été");
}

#[test]
fn control_characters_in_a_command_line_are_neutralised() {
    use crate::testutil::*;
    let mut t = Sim::new(40, 4, 100);
    t.feed("\x1b]133;A\x07$ \x1b]133;B\x07\x1b]133;C;cmdline_url=ls%0A%1B%5B31mrm%07\x07\r\n\x1b]133;D;0\x07");
    let b = t.blocks();
    let id = b.last_command().unwrap().id;
    let text = b.command_text(id).unwrap();
    assert!(!text.chars().any(|c| c.is_control()), "{text:?}");
    assert!(text.starts_with("ls"));
}
