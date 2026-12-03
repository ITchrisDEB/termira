//! Resize with a shell prompt on screen (reported bug: copies of the prompt remain after a mouse resize).
//! Like kitty and Ghostty, a prompt being edited (OSC 133 `A`/`B` marks) is erased before reflow; the shell redraws it.

use termira_conformance::{Size, T};

#[test]
fn l_invite_en_cours_est_effacee_au_changement_de_largeur() {
    let mut t = T::new(40, 6);
    t.feed("previous output\r\n\x1b]133;A\x07~/project main  !6 ?2   system 08:30\r\n\x1b]133;B\x07> ");
    assert_eq!(t.row(0), "previous output");
    t.term.resize(Size(20, 6));
    // The previous output remains; the prompt (two lines) is gone. The cursor stays on the prompt's last line: the shell goes back
    // to the prompt start by moving up as many lines as it had printed.
    assert_eq!(t.row(0), "previous output");
    assert_eq!(t.row(1), "");
    assert_eq!(t.row(2), "");
    assert_eq!(t.cursor(), (2, 0));
}

/// What zsh does on SIGWINCH with a two-line prompt: carriage return, one line up (it had printed two lines), clear below, redraw.
/// The redraw must land where the prompt was, never over the previous command's output, however many resizes follow.
#[test]
fn le_redessin_du_shell_n_ecrase_pas_la_sortie_precedente() {
    let mut t = T::new(40, 8);
    t.feed("\x1b]133;A\x07$ echo one\r\n\x1b]133;C\x07one\r\ntwo\r\n\x1b]133;D;0\x07");
    t.feed("\x1b]133;A\x07~/project main  !6 ?2   system 08:30\r\n\x1b]133;B\x07> ");
    for (w, _) in [(30u16, 0), (40, 0), (25, 0), (40, 0), (30, 0), (40, 0)] {
        t.term.resize(Size(w as usize, 8));
        // zsh: back to the prompt start (it printed two lines), clear below, redraw the prompt.
        t.feed("\r\x1b[1A\x1b[J\x1b]133;A\x07~/project main\r\n\x1b]133;B\x07> ");
        let all = t.rows().join("\n");
        assert!(all.contains("echo one") && all.contains("one") && all.contains("two"), "output overwritten after resizing to {w}:\n{all}");
        assert_eq!(t.rows().iter().filter(|r| r.contains("~/project")).count(), 1, "prompt copies after resizing to {w}:\n{all}");
    }
}

#[test]
fn une_commande_en_cours_n_est_pas_touchee() {
    let mut t = T::new(40, 6);
    t.feed("\x1b]133;A\x07$ ls\r\n\x1b]133;B\x07\x1b]133;C\x07file\r\n");
    t.term.resize(Size(20, 6));
    assert!(t.row(0).contains("ls"));
    assert!(t.rows().iter().any(|r| r.contains("file")));
}

#[test]
fn sans_changement_de_largeur_rien_n_est_efface() {
    let mut t = T::new(40, 6);
    t.feed("\x1b]133;A\x07$ \x1b]133;B\x07");
    t.term.resize(Size(40, 4));
    assert!(t.row(0).starts_with("$"));
}

#[test]
fn sans_marques_le_comportement_est_inchange() {
    let mut t = T::new(40, 6);
    t.feed("text without shell integration");
    t.term.resize(Size(20, 6));
    // Classic reflow applies (the text is split into two lines, the first goes into the history).
    assert!(t.rows().concat().contains("ntegration"));
}

#[test]
fn un_nouveau_a_remplace_l_invite_non_terminee() {
    let mut t = T::new(40, 6);
    t.feed("\x1b]133;A\x07line1\r\n\x1b]133;B\x07> ");
    // zsh redraws on SIGWINCH: back to the first line of the prompt, then a new A and B.
    t.feed("\r\x1b[1A\x1b[J\x1b]133;A\x07line1\r\n\x1b]133;B\x07> ");
    let kinds: Vec<u8> = t.term.marks.iter().map(|m| m.kind).collect();
    assert_eq!(kinds, vec![b'A', b'B']);
}

#[test]
fn un_a_sur_une_ligne_plus_basse_est_un_nouveau_prompt_et_garde_l_ancien() {
    // Ctrl-C or an empty Enter: no C/D in between, the old prompt stays (aborted block), the new one comes below.
    let mut t = T::new(40, 6);
    t.feed("\x1b]133;A\x07$ \x1b]133;B\x07\r\n\x1b]133;A\x07$ \x1b]133;B\x07");
    let kinds: Vec<u8> = t.term.marks.iter().map(|m| m.kind).collect();
    assert_eq!(kinds, vec![b'A', b'B', b'A', b'B']);
}

#[test]
fn plusieurs_redimensionnements_puis_redessin_ne_laissent_qu_une_invite() {
    let mut t = T::new(40, 8);
    t.feed("out\r\n\x1b]133;A\x07~/project main  !6 ?2   system 08:30\r\n\x1b]133;B\x07> ");
    for w in [30, 22, 36, 18, 40] {
        t.term.resize(Size(w, 8));
        // zsh on SIGWINCH: back to the prompt start, clear to end of screen, redraw.
        t.feed("\r\x1b[1A\x1b[J\x1b]133;A\x07~/project main  !6 ?2   system 08:30\r\n\x1b]133;B\x07> ");
    }
    let rows: Vec<String> = t.rows();
    assert_eq!(rows.iter().filter(|r| r.contains("~/project")).count(), 1, "{rows:?}");
    let kinds: Vec<u8> = t.term.marks.iter().map(|m| m.kind).collect();
    assert_eq!(kinds, vec![b'A', b'B']);
}

#[test]
fn le_texte_sous_le_curseur_est_efface_aussi() {
    let mut t = T::new(40, 6);
    t.feed("\x1b]133;A\x07prompt\r\n\x1b]133;B\x07> stale\x1b[2B\x1b[1Gbelow");
    t.term.resize(Size(20, 6));
    assert!(!t.rows().iter().any(|r| r.contains("below") || r.contains("prompt")));
}

/// What p10k sends to redraw a one-line prompt after SIGWINCH (captured from a real zsh): no cursor up, only `\r` and `ED 0`;
/// the right prompt is placed with a relative move and the cursor comes back with CUB.
fn p10k_redessin(left: &str, right: &str) -> String {
    format!("\r\r\x1b[J\x1b]133;A\x07{left}\x1b]133;B\x07\x1b[K\x1b[12C{right}\x1b[{}D", right.chars().count())
}

const GAUCHE: &str = "~/D/p/my-project-01  main !13";
const DROITE: &str = "ok system 19:33:24";

#[test]
fn un_redessin_calcule_pour_une_autre_largeur_ne_laisse_pas_de_copie() {
    // The redraw is laid out for 70 columns but lands on a 45-column grid: the right prompt wraps, the cursor ends one row too low.
    let mut t = T::new(70, 8);
    t.feed("previous output\r\n");
    t.feed(&p10k_redessin(GAUCHE, DROITE));
    t.term.resize(Size(45, 8));
    t.feed(&p10k_redessin(GAUCHE, DROITE));
    t.term.resize(Size(70, 8));
    t.feed(&p10k_redessin(GAUCHE, DROITE));
    let rows = t.rows();
    assert_eq!(rows[0], "previous output");
    assert_eq!(rows.iter().filter(|r| r.contains("~/D/p")).count(), 1, "{rows:?}");
    assert_eq!(rows.iter().filter(|r| r.contains("system")).count(), 1, "{rows:?}");
}

#[test]
fn redessin_decale_par_une_course_de_redimensionnements() {
    // Every position where a resize can cut the redraw, with the shell then redrawing at the final width.
    let full = p10k_redessin(GAUCHE, DROITE);
    for cut in 0..=full.len() {
        if !full.is_char_boundary(cut) {
            continue;
        }
        for (w1, w2) in [(45usize, 70usize), (70, 45), (60, 38), (38, 90)] {
            let mut t = T::new(w1, 8);
            t.feed("previous output\r\n");
            t.feed(&p10k_redessin(GAUCHE, DROITE));
            t.term.resize(Size(w2, 8));
            t.feed(&full[..cut]);
            t.term.resize(Size(w1, 8));
            t.feed(&full[cut..]);
            t.feed(&p10k_redessin(GAUCHE, DROITE));
            let rows = t.rows();
            assert_eq!(rows[0], "previous output", "cut={cut} {w1}->{w2}: {rows:?}");
            assert_eq!(rows.iter().filter(|r| r.contains("~/D/p")).count(), 1, "cut={cut} {w1}->{w2}: {rows:?}");
        }
    }
}
