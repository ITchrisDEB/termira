//! Empty command text with a prompt that rewrites the input line (powerlevel10k, transient prompt).

use crate::testutil::*;
use crate::{BlockId, Blocks};
use std::collections::HashMap;

/// Sequence observed for real with zsh + powerlevel10k: `B` after the left part of the prompt, right prompt
/// drawn further along, input, then on Enter the line is cleared and replaced by a transient prompt.
fn p10k(s: &mut Sim, cmd: &str) {
    s.feed(&format!("{A}~/proj > {B}\x1b[K\x1b[30C[rprompt]\x1b[39D{cmd}"));
    s.feed(&format!("\r\x1b[J> {cmd}\r\n{C}"));
}

#[test]
fn zone_b_c_vide_donne_la_derniere_ligne_entre_a_et_c() {
    let mut s = Sim::std();
    p10k(&mut s, "echo hi");
    s.feed("hi\r\n").feed(&d(0));
    let b = s.blocks();
    let id = b.last_command().unwrap().id;
    // without the input fallback, the rewritten line is read: the transient prompt is included
    assert_eq!(b.command_text(id).unwrap(), "> echo hi");
    assert_eq!(b.output_text(id).unwrap(), "hi");
}

#[test]
fn le_titre_connu_remplace_la_zone_vide() {
    let mut s = Sim::std();
    p10k(&mut s, "echo hi");
    s.feed("hi\r\n").feed(&d(0));
    let mut h: HashMap<BlockId, String> = HashMap::new();
    let id = s.blocks().last_command().unwrap().id;
    h.insert(id, "echo hi".into());
    let b = Blocks::with_now(&s.term, 1).with_hints(&h);
    assert_eq!(b.command_text(id).unwrap(), "echo hi");
    let md = b.export_markdown(id, None, &Default::default()).unwrap();
    assert!(md.contains("```sh\necho hi\n```"), "{md}");
}

#[test]
fn le_repli_ne_masque_pas_une_saisie_normale() {
    let mut s = Sim::std();
    s.run("ls -l", "x", 0);
    let mut h: HashMap<BlockId, String> = HashMap::new();
    let id = s.blocks().last_command().unwrap().id;
    h.insert(id, "autre".into());
    let b = Blocks::with_now(&s.term, 1).with_hints(&h);
    assert_eq!(b.command_text(id).unwrap(), "ls -l");
}
