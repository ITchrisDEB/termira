//! Model tests: block construction, statuses, incomplete sequences.

use crate::testutil::*;
use crate::{BlockError, BlockStatus, CopyKind, Gutter, Integration};

#[test]
fn bloc_reussi_basique() {
    let mut s = Sim::std();
    s.run("ls -l", "a.txt\r\nb.txt", 0);
    let b = s.blocks();
    let bl = &b.all()[0];
    assert_eq!(bl.status, BlockStatus::Succeeded);
    assert_eq!(bl.status.gutter(), Gutter::Success);
    assert_eq!(b.command_text(bl.id).unwrap(), "ls -l");
    assert_eq!(b.output_text(bl.id).unwrap(), "a.txt\nb.txt");
    assert!(!bl.partial);
    assert_eq!(b.integration(), Integration::Full);
}

#[test]
fn bloc_en_echec() {
    let mut s = Sim::std();
    s.run("false", "", 1);
    let b = s.blocks();
    assert_eq!(b.all()[0].status, BlockStatus::Failed(1));
    assert_eq!(b.all()[0].status.gutter(), Gutter::Failure);
    assert_eq!(b.all()[0].exit, Some(1));
}

#[test]
fn fin_sans_code_de_sortie() {
    let mut s = Sim::std();
    s.start("echo x").feed("x\r\n\x1b]133;D\x07");
    let b = s.blocks();
    assert_eq!(b.all()[0].status, BlockStatus::Finished);
    assert_eq!(b.all()[0].status.gutter(), Gutter::Neutral);
}

#[test]
fn commande_en_cours_et_duree() {
    let mut s = Sim::std();
    s.start("sleep 9").feed("partial\r\n");
    s.set_times(1000, 500); // A=1000, B=1500, C=2000
    let b = s.blocks(); // now = 1_000_000
    let bl = &b.all()[0];
    assert_eq!(bl.status, BlockStatus::Running);
    assert_eq!(bl.status.gutter(), Gutter::Running);
    assert_eq!(bl.duration_ms(5000), Some(3000));
    assert_eq!(b.output_text(bl.id).unwrap(), "partial");
}

#[test]
fn duree_de_c_a_d() {
    let mut s = Sim::std();
    s.run("x", "y", 0);
    s.set_times(100, 250);
    let b = s.blocks();
    // marks: A=100, B=350, C=600, D=850
    assert_eq!(b.all()[0].duration_ms(0), Some(250));
}

#[test]
fn saisie_en_cours_est_editing() {
    let mut s = Sim::std();
    s.run("ls", "f", 0).feed(&format!("{A}$ {B}git sta"));
    let b = s.blocks();
    assert_eq!(b.all().len(), 2);
    assert_eq!(b.all()[1].status, BlockStatus::Editing);
    assert!(!b.all()[1].is_command());
    assert_eq!(b.commands().count(), 1);
    assert_eq!(b.command_text(b.all()[1].id).unwrap(), "git sta");
}

#[test]
fn prompt_abandonne() {
    let mut s = Sim::std();
    s.feed(&format!("{A}$ {B}rm -rf^C\r\n"));
    s.run("ls", "f", 0);
    let b = s.blocks();
    assert_eq!(b.all()[0].status, BlockStatus::Aborted);
    assert_eq!(b.all()[0].status.label(), "aborted");
    assert_eq!(b.commands().count(), 1);
    assert!(b.all()[0].duration_ms(0).is_none());
}

#[test]
fn entree_sur_ligne_vide() {
    let mut s = Sim::std();
    s.feed(&format!("{A}$ {B}\r\n{A}$ {B}"));
    let b = s.blocks();
    assert_eq!(b.all()[0].status, BlockStatus::Aborted);
    assert_eq!(b.command_text(b.all()[0].id).unwrap(), "");
}

#[test]
fn sortie_commencee_puis_nouveau_prompt_sans_d() {
    let mut s = Sim::std();
    s.start("tail -f x").feed("l1\r\n");
    s.feed(&format!("{A}$ {B}"));
    let b = s.blocks();
    assert_eq!(b.all()[0].status, BlockStatus::Interrupted);
    assert!(b.all()[0].was_interrupted());
    assert_eq!(b.output_text(b.all()[0].id).unwrap(), "l1");
    assert_eq!(b.all()[0].status.gutter(), Gutter::Failure);
}

#[test]
fn code_130_est_une_interruption() {
    let mut s = Sim::std();
    s.run("sleep 100", "^C", 130);
    let b = s.blocks();
    assert!(b.all()[0].was_interrupted());
    assert_eq!(b.all()[0].status, BlockStatus::Failed(130));
}

#[test]
fn marque_a_manquante_donne_un_bloc_partiel() {
    let mut s = Sim::std();
    s.feed(&format!("$ {B}ls\r\n{C}out\r\n{}", d(0)));
    let b = s.blocks();
    assert!(b.all()[0].partial);
    assert_eq!(b.command_text(b.all()[0].id).unwrap(), "ls");
    assert_eq!(b.integration(), Integration::Partial);
}

#[test]
fn marque_b_manquante_repli_sur_le_prompt() {
    let mut s = Sim::std();
    s.feed(&format!("{A}$ ls\r\n{C}out\r\n{}", d(0)));
    let b = s.blocks();
    let id = b.all()[0].id;
    // without B, the text contains the prompt
    assert_eq!(b.command_text(id).unwrap(), "$ ls");
    assert_eq!(b.output_text(id).unwrap(), "out");
    assert_eq!(b.integration(), Integration::Partial);
}

#[test]
fn seules_c_et_d_commande_inconnue() {
    let mut s = Sim::std();
    s.feed(&format!("{C}out\r\n{}", d(3)));
    let b = s.blocks();
    let id = b.all()[0].id;
    assert_eq!(b.command_text(id), Err(BlockError::NoCommand));
    assert_eq!(b.output_text(id).unwrap(), "out");
    assert_eq!(b.all()[0].status, BlockStatus::Failed(3));
}

#[test]
fn shell_sans_integration() {
    let mut s = Sim::std();
    s.feed("$ ls\r\nfile\r\n$ ");
    let b = s.blocks();
    assert!(b.all().is_empty());
    assert_eq!(b.integration(), Integration::None);
    assert!(b.last_command().is_none());
    assert_eq!(b.get(crate::BlockId { time_ms: 0, n: 0 }).map(|_| ()), None);
    assert_eq!(b.copy(crate::BlockId { time_ms: 0, n: 0 }, CopyKind::Output), Err(BlockError::NoIntegration));
}

#[test]
fn d_orphelin_ignore_style_fish() {
    // fish/kitty emit D;code before the first A: with no open block it is ignored.
    let mut s = Sim::std();
    s.feed(&d(0)).feed(&format!("{A}$ {B}"));
    let b = s.blocks();
    assert_eq!(b.all().len(), 1);
    assert_eq!(b.all()[0].status, BlockStatus::Editing);
}

#[test]
fn marques_inconnues_ignorees() {
    let mut s = Sim::std();
    s.feed("\x1b]133;E;ls\x07\x1b]133;Z\x07");
    s.run("ls", "x", 0);
    assert_eq!(s.blocks().all().len(), 1);
}

#[test]
fn ids_uniques_et_ordonnes_meme_milliseconde() {
    let mut s = Sim::std();
    for i in 0..5 {
        s.run(&format!("cmd{i}"), "o", 0);
    }
    for m in s.term.marks.iter_mut() {
        m.time_ms = 42;
    }
    let ids = s.ids();
    assert_eq!(ids.len(), 5);
    let mut sorted = ids.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted, ids);
}

#[test]
fn commande_sur_plusieurs_lignes() {
    let mut s = Sim::std();
    s.feed(&format!("{A}$ {B}echo a \\\r\n> b\r\n{C}a b\r\n{}", d(0)));
    let b = s.blocks();
    assert_eq!(b.command_text(b.all()[0].id).unwrap(), "echo a \\\n> b");
}

#[test]
fn sortie_sans_saut_de_ligne_final() {
    let mut s = Sim::std();
    s.start("printf abc").feed(&format!("abc{}", d(0)));
    let b = s.blocks();
    assert_eq!(b.output_text(b.all()[0].id).unwrap(), "abc");
}

#[test]
fn sortie_vide() {
    let mut s = Sim::std();
    s.run("true", "", 0);
    let b = s.blocks();
    assert_eq!(b.output_text(b.all()[0].id), Ok(String::new()));
    assert!(b.all()[0].output_rows().is_none());
}

#[test]
fn espaces_de_fin_retires_et_unicode_conserve() {
    let mut s = Sim::std();
    s.run("echo  é日本", "é日本   \r\nfin", 0);
    let b = s.blocks();
    assert_eq!(b.command_text(b.all()[0].id).unwrap(), "echo  é日本");
    assert_eq!(b.output_text(b.all()[0].id).unwrap(), "é日本\nfin");
}

#[test]
fn bloc_sans_rien_en_cours_noutput() {
    let mut s = Sim::std();
    s.feed(&format!("{A}$ {B}ls"));
    let b = s.blocks();
    assert_eq!(b.output_text(b.all()[0].id), Err(BlockError::NoOutput));
    assert_eq!(b.copy(b.all()[0].id, CopyKind::Both).unwrap(), "ls");
}
