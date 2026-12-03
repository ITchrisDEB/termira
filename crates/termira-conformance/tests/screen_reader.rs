//! Screen-reader control sequence (Microsoft Terminal spec #13666): OSC 200 / 201 / 202.
use termira_conformance::T;
use termira_term::event::Event;

fn announced(t: &mut T) -> Vec<String> {
    t.take_events().into_iter().filter_map(|e| if let Event::Announce(s) = e { Some(s) } else { None }).collect()
}

#[test]
fn osc_200_pause_et_annonce_optionnelle() {
    let mut t = T::new(20, 4);
    t.feed("\x1b]200\x1b\\");
    assert!(t.term.sr_paused);
    assert!(announced(&mut t).is_empty());
    t.feed("\x1b]200;Loading\x07");
    assert!(t.term.sr_paused);
    assert_eq!(announced(&mut t), ["Loading"]);
}

#[test]
fn osc_201_reprend() {
    let mut t = T::new(20, 4);
    t.feed("\x1b]200\x07");
    t.feed("\x1b]201;Done\x1b\\");
    assert!(!t.term.sr_paused);
    assert_eq!(announced(&mut t), ["Done"]);
}

#[test]
fn osc_202_annonce_sans_changer_l_etat_et_sans_afficher() {
    let mut t = T::new(20, 4);
    t.feed("\x1b]202;a;b\x07");
    assert!(!t.term.sr_paused);
    assert_eq!(announced(&mut t), ["a;b"]);
    t.feed("\x1b]200\x07\x1b]202;x\x07");
    assert!(t.term.sr_paused);
    assert_eq!(t.row(0), "");
}

#[test]
fn reinitialisation_complete_reprend() {
    let mut t = T::new(20, 4);
    t.feed("\x1b]200\x07\x1bc");
    assert!(!t.term.sr_paused);
}
