//! Sharing tests: real daemon, real `/bin/sh` shells, unix socket, owner and guests on separate connections.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use termira_mux::proto::Msg;
use termira_mux::share::ShareConfig;
use termira_mux::snapshot::{feed, new_term, plain_text};
use termira_mux::{Client, Daemon, DaemonConfig, Domain, Paths, SpawnSpec};
use termira_term::event::VoidListener;

static N: AtomicU32 = AtomicU32::new(0);

fn tmp() -> PathBuf {
    let d = std::env::temp_dir().join(format!("trshare-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn start_with(base: &Path, share: ShareConfig) -> Daemon {
    let mut cfg = DaemonConfig::new(Paths::in_dir(base));
    cfg.snapshot_interval = Duration::ZERO;
    cfg.share = share;
    Daemon::start(cfg).unwrap()
}

fn on() -> ShareConfig {
    ShareConfig { enabled: true, consent_timeout: 5, ..ShareConfig::default() }
}


/// Test shell: `/bin/sh`, except where it is busybox `ash` (Alpine) and bash is installed. `ash` asks the
/// terminal for the cursor position (`ESC[6n`) at every prompt and the daemon answers at once; a test that
/// types the next command in the same instant races with that answer and loses the start of its line
/// (a person never types that fast). The tests are about the daemon, not about `ash`.
fn test_shell() -> String {
    let busybox = std::fs::canonicalize("/bin/sh").is_ok_and(|p| p.ends_with("busybox"));
    if busybox && std::path::Path::new("/bin/bash").exists() { "/bin/bash".into() } else { "/bin/sh".into() }
}

fn sh() -> SpawnSpec {
    SpawnSpec { argv: vec![test_shell()], cwd: Some("/".into()), env: vec![("PS1".into(), "$ ".into())], cols: 80, rows: 24 }
}

fn domain(base: &Path) -> Domain {
    Domain::Unix(Paths::in_dir(base))
}

fn owner(base: &Path) -> Client {
    Client::connect(&domain(base)).unwrap()
}

fn guest(base: &Path, token: &str) -> std::io::Result<Client> {
    Client::over(domain(base).connect_as_guest(token)?)
}

/// Waits for an event that `f` accepts.
fn wait_for<T>(c: &Client, mut f: impl FnMut(Msg) -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end {
        if let Ok(m) = c.next_event(Duration::from_millis(100)) {
            if let Some(v) = f(m) {
                return v;
            }
        }
    }
    panic!("expected event never received");
}

fn wait_output(c: &Client, pane: u64, needle: &str) {
    let mut acc = String::new();
    wait_for(c, |m| match m {
        Msg::Output { pane: p, data } if p == pane => {
            acc.push_str(&String::from_utf8_lossy(&data));
            acc.contains(needle).then_some(())
        }
        _ => None,
    });
}

/// Host side: answers the next consent prompt and returns its content.
fn answer_next(host: &Client, allow: bool) -> (String, String, bool) {
    let (req, who, session, writable) = wait_for(host, |m| match m {
        Msg::ShareRequest { request, who, session, writable, .. } => Some((request, who, session, writable)),
        _ => None,
    });
    host.share_answer(req, allow).unwrap();
    (who, session, writable)
}

fn join(base: &Path, host: &Client, token: &str, allow: bool) -> (std::io::Result<Client>, (String, String, bool)) {
    let b = base.to_path_buf();
    let t = token.to_string();
    let h = thread::spawn(move || guest(&b, &t));
    let info = answer_next(host, allow);
    (h.join().unwrap(), info)
}

fn snapshot_text(data: &[u8], cols: u16, rows: u16) -> String {
    let mut t = new_term(cols, rows, 10_000, VoidListener);
    feed(&mut t, data);
    plain_text(&t)
}

#[test]
fn partage_desactive_par_defaut() {
    let base = tmp();
    let _d = start_with(&base, ShareConfig::default());
    let c = owner(&base);
    c.create_session("dev", sh()).unwrap();
    let e = c.share_create("dev", false, 60, "").unwrap_err().to_string();
    assert!(e.contains("Forbidden") && e.contains("disabled"), "{e}");
}

#[test]
fn invite_sans_hote_refusee() {
    let base = tmp();
    let _d = start_with(&base, on());
    let host = owner(&base);
    host.create_session("dev", sh()).unwrap();
    let inv = host.share_create("dev", false, 60, "").unwrap();
    // No watcher: nobody can approve, so nobody gets in.
    let e = guest(&base, &inv.token).err().unwrap().to_string();
    assert!(e.contains("Forbidden"), "{e}");
    // The invite is burned.
    let e = guest(&base, &inv.token).err().unwrap().to_string();
    assert!(e.contains("Auth"), "{e}");
}

#[test]
fn invite_inconnue_ou_jeton_proprietaire_inutile() {
    let base = tmp();
    let _d = start_with(&base, on());
    let host = owner(&base);
    host.create_session("dev", sh()).unwrap();
    assert!(guest(&base, "0123").err().unwrap().to_string().contains("Auth"));
    assert!(guest(&base, "resume:abcd").err().unwrap().to_string().contains("Auth"));
}

#[test]
fn lecture_ecriture_avec_consentement_et_indicateur() {
    let base = tmp();
    let _d = start_with(&base, on());
    let host = owner(&base);
    host.share_watch().unwrap();
    let pane = host.create_session("dev", sh()).unwrap();
    host.attach(pane, 80, 24, 100).unwrap();
    let inv = host.share_create("dev", true, 60, "pair\x1b[2Jing").unwrap();
    let (g, (who, session, writable)) = join(&base, &host, &inv.token, true);
    let g = g.unwrap();
    assert_eq!((session.as_str(), writable), ("dev", true));
    assert!(!who.contains('\x1b'));
    // Indicator: the host is told who is attached.
    let peers = wait_for(&host, |m| match m {
        Msg::Shares { peers, .. } if peers.iter().any(|p| p.connected) => Some(peers),
        _ => None,
    });
    assert_eq!(peers.len(), 1);
    assert!(peers[0].writable && peers[0].session == "dev");
    let granted = wait_for(&g, |m| matches!(m, Msg::Granted { .. }).then_some(m));
    assert!(matches!(granted, Msg::Granted { writable: true, .. }));
    // The guest sees and types in the shared shell.
    g.attach(pane, 120, 50, 10_000).unwrap();
    g.input(pane, b"echo hote-$((6*7))\n").unwrap();
    wait_output(&g, pane, "hote-42");
    wait_output(&host, pane, "hote-42");
    // The guest did not resize the pane (cols/rows ignored).
    assert_eq!(host.tree("dev").unwrap().panes[0].cols, 80);
}

#[test]
fn spectateur_lecture_seule() {
    let base = tmp();
    let _d = start_with(&base, on());
    let host = owner(&base);
    host.share_watch().unwrap();
    let pane = host.create_session("dev", sh()).unwrap();
    host.create_session("autre", sh()).unwrap();
    let other = host.tree("autre").unwrap().panes[0].id;
    let inv = host.share_create("dev", false, 60, "").unwrap();
    let (g, _) = join(&base, &host, &inv.token, true);
    let g = g.unwrap();
    g.attach(pane, 0, 0, 0).unwrap();
    // Input is refused (no reply for req 0, so check by effect) ...
    g.input(pane, b"echo intrus-$((1+1))\n").unwrap();
    host.attach(pane, 80, 24, 0).unwrap();
    host.input(pane, b"echo hote-$((2+2))\n").unwrap();
    wait_output(&host, pane, "hote-4");
    let snap = host.attach(pane, 80, 24, 1000).unwrap();
    assert!(!snapshot_text(&snap.data, snap.cols, snap.rows).contains("intrus-2"));
    // ... and everything beyond watching is refused.
    let denied = |r: std::io::Result<()>| assert!(r.unwrap_err().to_string().contains("Forbidden"));
    denied(g.kill_pane(pane));
    denied(g.share_create("dev", true, 60, "").map(|_| ()));
    denied(g.share_revoke(1));
    denied(g.share_watch());
    denied(g.resize(pane, 10, 10, 8, 16));
    denied(g.new_window("dev", sh()).map(|_| ()));
    denied(g.kill_session("dev"));
    denied(g.layout("dev", 0, termira_mux::LayoutOp::MovePane { pane, tab: termira_mux::NEW_TAB, vertical: true }));
    denied(g.layout("nouveau", 0, termira_mux::LayoutOp::MovePane { pane, tab: termira_mux::NEW_TAB, vertical: true }));
    denied(g.layout("dev", 0, termira_mux::LayoutOp::SetTree { tab: 0, items: vec![termira_mux::TreeItem::Pane(pane)] }));
    // Other sessions are invisible and out of reach.
    denied(g.attach(other, 0, 0, 0).map(|_| ()));
    assert!(g.tree("autre").is_err());
    let l = g.list_sessions().unwrap();
    assert_eq!(l.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["dev"]);
}

#[test]
fn historique_limite_pour_un_invite() {
    let base = tmp();
    let _d = start_with(&base, on());
    let host = owner(&base);
    host.share_watch().unwrap();
    let pane = host.create_session("dev", SpawnSpec { rows: 5, ..sh() }).unwrap();
    host.attach(pane, 80, 5, 0).unwrap();
    host.input(pane, b"echo secret-$((1+1)); for i in 1 2 3 4 5 6 7 8 9 10; do echo l$i; done\n").unwrap();
    wait_output(&host, pane, "l10");
    let inv = host.share_create("dev", false, 60, "").unwrap();
    let (g, _) = join(&base, &host, &inv.token, true);
    let g = g.unwrap();
    let s = g.attach(pane, 80, 5, 10_000).unwrap();
    assert!(!snapshot_text(&s.data, 80, 5).contains("secret-2"));
    assert!(host.attach(pane, 80, 5, 10_000).map(|s| snapshot_text(&s.data, 80, 5)).unwrap().contains("secret-2"));
}

#[test]
fn refus_de_l_hote() {
    let base = tmp();
    let _d = start_with(&base, on());
    let host = owner(&base);
    host.share_watch().unwrap();
    host.create_session("dev", sh()).unwrap();
    let inv = host.share_create("dev", false, 60, "").unwrap();
    let (g, _) = join(&base, &host, &inv.token, false);
    assert!(g.err().unwrap().to_string().contains("declined"));
    assert!(host.share_list().unwrap().1.is_empty());
}

#[test]
fn delai_de_reponse_depasse() {
    let base = tmp();
    let _d = start_with(&base, ShareConfig { consent_timeout: 1, ..on() });
    let host = owner(&base);
    host.share_watch().unwrap();
    host.create_session("dev", sh()).unwrap();
    let inv = host.share_create("dev", false, 60, "").unwrap();
    let t = Instant::now();
    let e = guest(&base, &inv.token).err().unwrap().to_string();
    assert!(e.contains("did not answer") && t.elapsed() < Duration::from_secs(4), "{e}");
}

#[test]
fn expiration_coupe_l_invite_connecte() {
    let base = tmp();
    let _d = start_with(&base, on());
    let host = owner(&base);
    host.share_watch().unwrap();
    let pane = host.create_session("dev", sh()).unwrap();
    let inv = host.share_create("dev", false, 2, "").unwrap();
    let (g, _) = join(&base, &host, &inv.token, true);
    let g = g.unwrap();
    g.attach(pane, 0, 0, 0).unwrap();
    thread::sleep(Duration::from_millis(2600));
    assert!(g.ping().is_err(), "the guest session must end with the invite");
    assert!(host.share_list().unwrap().1.is_empty());
    // An expired invite cannot be redeemed either.
    let inv = host.share_create("dev", false, 1, "").unwrap();
    thread::sleep(Duration::from_millis(1300));
    assert!(guest(&base, &inv.token).err().unwrap().to_string().contains("Auth"));
}

#[test]
fn revocation_deconnecte_et_bloque_la_reprise() {
    let base = tmp();
    let _d = start_with(&base, on());
    let host = owner(&base);
    host.share_watch().unwrap();
    host.create_session("dev", sh()).unwrap();
    let inv = host.share_create("dev", true, 60, "").unwrap();
    let (g, _) = join(&base, &host, &inv.token, true);
    let g = g.unwrap();
    let resume = wait_for(&g, |m| match m {
        Msg::Granted { resume, .. } => Some(resume),
        _ => None,
    });
    let peer = host.share_list().unwrap().1[0].id;
    host.share_revoke(peer).unwrap();
    thread::sleep(Duration::from_millis(200));
    assert!(g.ping().is_err());
    assert!(guest(&base, &format!("resume:{resume}")).err().unwrap().to_string().contains("Auth"));
}

#[test]
fn reprise_sans_nouvelle_demande() {
    let base = tmp();
    let _d = start_with(&base, on());
    let host = owner(&base);
    host.share_watch().unwrap();
    let pane = host.create_session("dev", sh()).unwrap();
    let inv = host.share_create("dev", true, 60, "").unwrap();
    let (g, _) = join(&base, &host, &inv.token, true);
    let g = g.unwrap();
    let resume = wait_for(&g, |m| match m {
        Msg::Granted { resume, .. } => Some(resume),
        _ => None,
    });
    drop(g);
    let peers = wait_for(&host, |m| match m {
        Msg::Shares { peers, .. } if peers.len() == 1 && !peers[0].connected => Some(peers),
        _ => None,
    });
    assert!(!peers[0].connected);
    let g2 = guest(&base, &format!("resume:{resume}")).unwrap();
    g2.attach(pane, 0, 0, 0).unwrap();
    g2.input(pane, b"echo repris-$((5+5))\n").unwrap();
    wait_output(&g2, pane, "repris-10");
    // The original invite stays single-use.
    assert!(guest(&base, &inv.token).err().unwrap().to_string().contains("Auth"));
}

#[test]
fn fin_de_session_retire_les_invites() {
    let base = tmp();
    let _d = start_with(&base, on());
    let host = owner(&base);
    host.share_watch().unwrap();
    host.create_session("dev", sh()).unwrap();
    let inv = host.share_create("dev", false, 60, "").unwrap();
    let (g, _) = join(&base, &host, &inv.token, true);
    let g = g.unwrap();
    host.kill_session("dev").unwrap();
    // The daemon drops the guest asynchronously: wait for it (a fixed 200 ms was too short on a loaded CI node).
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while g.ping().is_ok() && std::time::Instant::now() < deadline {
        thread::sleep(Duration::from_millis(50));
    }
    assert!(g.ping().is_err(), "the guest is still connected 5 s after the session ended");
    // A session recreated under the same name does not inherit the access.
    host.create_session("dev", sh()).unwrap();
    assert!(host.share_list().unwrap().1.is_empty());
}

#[test]
fn nombre_de_invites_limite() {
    let base = tmp();
    let _d = start_with(&base, ShareConfig { max_guests: 1, ..on() });
    let host = owner(&base);
    host.share_watch().unwrap();
    host.create_session("dev", sh()).unwrap();
    let i1 = host.share_create("dev", false, 60, "").unwrap();
    let i2 = host.share_create("dev", false, 60, "").unwrap();
    let (g1, _) = join(&base, &host, &i1.token, true);
    let _g1 = g1.unwrap();
    let e = guest(&base, &i2.token).err().unwrap().to_string();
    assert!(e.contains("too many"), "{e}");
}

#[test]
fn proxy_invite_ne_donne_jamais_le_jeton_proprietaire() {
    use std::os::unix::net::UnixStream;
    use termira_mux::domain::Connection;
    let base = tmp();
    let _d = start_with(&base, on());
    let paths = Paths::in_dir(&base);
    // `termira mux proxy --guest` with an empty token: refused, the owner's token is not supplied.
    let (cin, pin) = UnixStream::pair().unwrap();
    let (pout, cout) = UnixStream::pair().unwrap();
    let p = paths.clone();
    thread::spawn(move || {
        let _ = termira_mux::run_proxy_as(&p, pin, pout, true);
    });
    let conn = Connection { reader: Box::new(cout), writer: Box::new(cin), child: None, token: String::new(), closer: None };
    let e = Client::over(conn).err().unwrap().to_string();
    assert!(e.contains("Auth"), "{e}");
}

#[test]
fn demandes_en_attente_comptent_dans_le_maximum() {
    let base = tmp();
    let _d = start_with(&base, ShareConfig { max_guests: 1, ..on() });
    let host = owner(&base);
    host.share_watch().unwrap();
    host.create_session("dev", sh()).unwrap();
    let i1 = host.share_create("dev", false, 60, "").unwrap();
    let i2 = host.share_create("dev", false, 60, "").unwrap();
    let (b1, t1) = (base.clone(), i1.token.clone());
    let first = thread::spawn(move || guest(&b1, &t1));
    // The first request is pending (the host has not answered): the second must already be refused.
    let (req, ..) = wait_for(&host, |m| match m {
        Msg::ShareRequest { request, who, session, writable, .. } => Some((request, who, session, writable)),
        _ => None,
    });
    let e = guest(&base, &i2.token).err().unwrap().to_string();
    assert!(e.contains("too many"), "{e}");
    host.share_answer(req, true).unwrap();
    assert!(first.join().unwrap().is_ok());
}
