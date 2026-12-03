//! Chained shortcuts (`ctrl+a>c`, as in Ghostty): desugared into single-use implicit key tables.

use std::collections::BTreeMap;
use termira_config::keys::{split_chain, Action, Bound, Chord, KeyMap, CHAIN_PREFIX};

fn ch(s: &str) -> Chord {
    Chord::parse(s).unwrap()
}

fn build(entries: &[(&str, &[&str])]) -> Result<KeyMap, String> {
    let o: BTreeMap<String, Vec<String>> = entries.iter().map(|(a, c)| (a.to_string(), c.iter().map(|s| s.to_string()).collect())).collect();
    KeyMap::build(&o)
}

#[test]
fn decoupage_des_chaines() {
    assert_eq!(split_chain("ctrl+a>c"), Some(vec!["ctrl+a".into(), "c".into()]));
    assert_eq!(split_chain("ctrl+a > n > shift+x"), Some(vec!["ctrl+a".into(), "n".into(), "shift+x".into()]));
    // A `>` preceded by `+` is the key itself.
    assert_eq!(split_chain("ctrl+>"), None);
    assert_eq!(split_chain("ctrl+shift+>"), None);
    assert_eq!(split_chain("ctrl+b"), None);
    assert_eq!(split_chain(">"), None);
    assert_eq!(split_chain("a>"), None);
}

#[test]
fn une_chaine_cree_une_table_a_usage_unique() {
    let km = build(&[("new-tab", &["ctrl+a>c"])]).unwrap();
    let t = format!("{CHAIN_PREFIX}ctrl+a");
    assert_eq!(km.lookup_bound(None, &ch("ctrl+a")), Some(Bound::Table(t.clone())));
    assert_eq!(km.lookup_bound(Some(&t), &ch("c")), Some(Bound::Action(Action::NewTab)));
    assert_eq!(km.lookup_bound(Some(&t), &ch("x")), None);
}

#[test]
fn chaine_de_trois_touches_et_branches_communes() {
    let km = build(&[("new-tab", &["ctrl+a>w>n"]), ("close-tab", &["ctrl+a>w>x"]), ("next-tab", &["ctrl+a>n"])]).unwrap();
    let t1 = format!("{CHAIN_PREFIX}ctrl+a");
    let t2 = format!("{CHAIN_PREFIX}ctrl+a>w");
    assert_eq!(km.lookup_bound(Some(&t1), &ch("w")), Some(Bound::Table(t2.clone())));
    assert_eq!(km.lookup_bound(Some(&t2), &ch("n")), Some(Bound::Action(Action::NewTab)));
    assert_eq!(km.lookup_bound(Some(&t2), &ch("x")), Some(Bound::Action(Action::CloseTab)));
    assert_eq!(km.lookup_bound(Some(&t1), &ch("n")), Some(Bound::Action(Action::NextTab)));
}

#[test]
fn conflits_signales() {
    // The first key is already an ordinary shortcut.
    let e = build(&[("new-tab", &["ctrl+a"]), ("close-tab", &["ctrl+a>c"])]).unwrap_err();
    assert!(e.contains("start of the chained shortcut"), "{e}");
    // Two actions for the same chain.
    let e = build(&[("new-tab", &["ctrl+a>c"]), ("close-tab", &["ctrl+a>c"])]).unwrap_err();
    assert!(e.contains("conflicts"), "{e}");
    // An unknown key in the chain.
    assert!(build(&[("new-tab", &["ctrl+a>nonexistentkey"])]).is_err());
    // A chain that extends a shorter shortcut of the same table.
    let e = build(&[("new-tab", &["ctrl+a>c"]), ("close-tab", &["ctrl+a>c>d"])]).unwrap_err();
    assert!(e.contains("conflicts"), "{e}");
}

#[test]
fn les_raccourcis_ordinaires_et_la_touche_chevron_ne_changent_pas() {
    let km = build(&[("new-tab", &["ctrl+shift+t", "ctrl+>"])]).unwrap();
    assert_eq!(km.lookup(&ch("ctrl+shift+t")), Some(Action::NewTab));
    assert_eq!(km.lookup(&ch("ctrl+>")), Some(Action::NewTab));
    let defaults = KeyMap::defaults();
    assert!(defaults.lookup(&ch("ctrl+shift+t")).is_some());
}
