//! Integration tests: a real daemon in a thread, sockets in a temporary directory,
//! real `/bin/sh` shells.

use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use termira_mux::codec::{encode_frame, read_frame, MAX_FRAME};
use termira_mux::domain::{Connection, Domain};
use termira_mux::proto::{ErrCode, Msg, Request, VERSION_MAX};
use termira_mux::snapshot::{feed, new_term, plain_text};
use termira_mux::{Client, Daemon, DaemonConfig, Paths, SpawnSpec};
use termira_term::event::VoidListener;

static N: AtomicU32 = AtomicU32::new(0);

fn tmp() -> PathBuf {
    let d = std::env::temp_dir().join(format!("trmux-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn start(base: &Path) -> Daemon {
    let mut cfg = DaemonConfig::new(Paths::in_dir(base));
    cfg.snapshot_interval = Duration::ZERO;
    Daemon::start(cfg).unwrap()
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

fn client(base: &Path) -> Client {
    Client::connect(&Domain::Unix(Paths::in_dir(base))).unwrap()
}

/// Reads `Output` events of `pane` until `needle` appears.
fn wait_output(c: &Client, pane: u64, needle: &str) -> String {
    let mut acc = String::new();
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end {
        if let Ok(Msg::Output { pane: p, data }) = c.next_event(Duration::from_millis(200)) {
            if p == pane {
                acc.push_str(&String::from_utf8_lossy(&data));
                if acc.contains(needle) {
                    return acc;
                }
            }
        }
    }
    panic!("`{needle}` never received; output: {acc:?}");
}

fn snapshot_text(data: &[u8], cols: u16, rows: u16) -> String {
    let mut t = new_term(cols, rows, 10_000, VoidListener);
    feed(&mut t, data);
    plain_text(&t)
}

fn alive(pid: u32) -> bool {
    // SAFETY: signal 0: a simple existence check.
    unsafe { libc::kill(pid as i32, 0) == 0 }
}

#[test]
fn creation_attache_et_saisie() {
    let base = tmp();
    let d = start(&base);
    let c = client(&base);
    assert_eq!(c.version, VERSION_MAX);
    let pane = c.create_session("dev", sh()).unwrap();
    let snap = c.attach(pane, 80, 24, 1000).unwrap();
    assert!(!snap.readonly);
    c.input(pane, b"echo salut-$((40+2))\n").unwrap();
    wait_output(&c, pane, "salut-42");
    let l = c.list_sessions().unwrap();
    assert_eq!((l[0].name.as_str(), l[0].panes, l[0].attached), ("dev", 1, 1));
    assert!(c.create_session("dev", sh()).is_err());
    assert!(c.create_session("../x", sh()).is_err());
    d.shutdown();
}

#[test]
fn permissions_des_fichiers() {
    let base = tmp();
    let d = start(&base);
    let p = Paths::in_dir(&base);
    let mode = |f: &Path| std::fs::metadata(f).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&p.socket()), 0o600);
    assert_eq!(mode(&p.token_file()), 0o600);
    assert_eq!(mode(&p.runtime), 0o700);
    d.shutdown();
}

#[test]
fn plusieurs_clients_simultanes() {
    let base = tmp();
    let d = start(&base);
    let a = client(&base);
    let pane = a.create_session("s", sh()).unwrap();
    let others: Vec<Client> = (0..3).map(|_| client(&base)).collect();
    a.attach(pane, 80, 24, 100).unwrap();
    for o in &others {
        o.attach(pane, 80, 24, 100).unwrap();
    }
    others[1].input(pane, b"echo multi-client\n").unwrap();
    wait_output(&a, pane, "multi-client");
    for o in &others {
        wait_output(o, pane, "multi-client");
    }
    assert_eq!(a.list_sessions().unwrap()[0].attached, 4);
    d.shutdown();
}

#[test]
fn detache_reattache_restaure_le_scrollback() {
    let base = tmp();
    let d = start(&base);
    let a = client(&base);
    let pane = a.create_session("s", sh()).unwrap();
    a.attach(pane, 80, 24, 100).unwrap();
    a.input(pane, b"seq 1 300; echo FINI-$((1+1))\n").unwrap();
    wait_output(&a, pane, "FINI-2");
    a.detach(pane).unwrap();
    // Output produced while nobody is attached.
    a.input(pane, b"echo PENDANT-ABSENCE\n").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let b = client(&base);
    let snap = b.attach(pane, 80, 24, 10_000).unwrap();
    let txt = snapshot_text(&snap.data, snap.cols, snap.rows);
    // The shell's first prompt can arrive after the echo of the typed command (the input is
    // sent before the shell is ready), so it may share the line of `1`: ignore a `$ ` prefix.
    let is = |n: &str| txt.lines().any(|l| l.trim().trim_start_matches("$ ") == n);
    assert!(is("1"), "start of seq lost: {:?}", &txt[..txt.len().min(600)]);
    assert!(is("300"));
    assert!(txt.contains("PENDANT-ABSENCE"));
    // The incremental stream resumes after the snapshot.
    b.input(pane, b"echo SUITE\n").unwrap();
    wait_output(&b, pane, "SUITE");
    d.shutdown();
}

#[test]
fn client_tue_sans_effet_sur_le_shell() {
    let base = tmp();
    let d = start(&base);
    let a = client(&base);
    let pane = a.create_session("s", sh()).unwrap();
    a.attach(pane, 80, 24, 100).unwrap();
    let pid = a.tree("s").unwrap().panes[0].pid;
    assert!(alive(pid));
    drop(a); // UI "crash"
    std::thread::sleep(Duration::from_millis(200));
    assert!(alive(pid));
    let b = client(&base);
    assert_eq!(b.list_sessions().unwrap()[0].attached, 0);
    b.attach(pane, 80, 24, 100).unwrap();
    b.input(pane, b"echo toujours-la\n").unwrap();
    wait_output(&b, pane, "toujours-la");
    d.shutdown();
}

#[test]
fn arbre_fenetres_onglets_panneaux() {
    let base = tmp();
    let d = start(&base);
    let c = client(&base);
    let p1 = c.create_session("s", sh()).unwrap();
    let p2 = c.split(p1, true, sh()).unwrap();
    let p3 = c.new_tab("s", 0, sh()).unwrap();
    let p4 = c.new_window("s", sh()).unwrap();
    let t = c.tree("s").unwrap();
    assert_eq!(t.windows.len(), 2);
    assert_eq!(t.windows[0].tabs.len(), 2);
    assert_eq!(t.panes.len(), 4);
    c.focus_pane(p1).unwrap();
    c.select_tab("s", 0, 0).unwrap();
    assert!(c.select_tab("s", 9, 0).is_err());
    c.kill_pane(p2).unwrap();
    c.kill_pane(p3).unwrap();
    assert_eq!(c.tree("s").unwrap().panes.len(), 2);
    // A shell that exits disappears from the tree; the last exit closes the session.
    c.attach(p4, 80, 24, 10).unwrap();
    c.input(p4, b"exit\n").unwrap();
    c.input(p1, b"exit\n").unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    while !c.list_sessions().unwrap().is_empty() {
        assert!(Instant::now() < end, "session never closed");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(c.tree("s").is_err());
    d.shutdown();
}

#[test]
fn survie_au_redemarrage_du_demon() {
    let base = tmp();
    let d = start(&base);
    let c = client(&base);
    let pane = c.create_session("hist", sh()).unwrap();
    let p2 = c.split(pane, false, sh()).unwrap();
    c.attach(pane, 80, 24, 100).unwrap();
    c.input(pane, b"seq 1 100; echo MARQUE-AVANT-$((2+2))\n").unwrap();
    wait_output(&c, pane, "MARQUE-AVANT-4");
    c.save_now().unwrap();
    drop(c);
    d.shutdown(); // save, then stop the shells
    drop(d);

    let d2 = start(&base);
    let c = client(&base);
    let l = c.list_sessions().unwrap();
    assert_eq!((l[0].name.as_str(), l[0].panes), ("hist", 2));
    let t = c.tree("hist").unwrap();
    assert!(t.panes.iter().all(|p| p.dead));
    let snap = c.attach(pane, 80, 24, 10_000).unwrap();
    assert!(snap.readonly);
    let txt = snapshot_text(&snap.data, snap.cols, snap.rows);
    assert!(txt.contains("MARQUE-AVANT") && txt.lines().any(|l| l.trim() == "1"), "{txt:?}");
    assert!(c.attach(p2, 80, 24, 10).unwrap().readonly);
    assert!(c.input(pane, b"x").is_ok(), "input with no acknowledgement reports nothing");
    // Shell restart: the history is kept and the pane becomes live again.
    c.respawn(pane, sh()).unwrap();
    let snap = c.attach(pane, 80, 24, 10_000).unwrap();
    assert!(!snap.readonly);
    assert!(snapshot_text(&snap.data, snap.cols, snap.rows).contains("MARQUE-AVANT"));
    c.input(pane, b"echo APRES-RELANCE\n").unwrap();
    wait_output(&c, pane, "APRES-RELANCE");
    d2.shutdown();
}

#[test]
fn sauvegarde_periodique() {
    let base = tmp();
    let mut cfg = DaemonConfig::new(Paths::in_dir(&base));
    cfg.snapshot_interval = Duration::from_millis(100);
    let d = Daemon::start(cfg).unwrap();
    let c = client(&base);
    c.create_session("p", sh()).unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    while !Paths::in_dir(&base).layout_file().exists() {
        assert!(Instant::now() < end, "no periodic save");
        std::thread::sleep(Duration::from_millis(50));
    }
    d.shutdown();
}

fn raw_connect(base: &Path) -> UnixStream {
    let s = UnixStream::connect(Paths::in_dir(base).socket()).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s
}

fn hello(token: &str, min: u16, max: u16) -> Vec<u8> {
    let (ty, body) = Request::Hello { min, max, token: token.into(), client: "t".into() }.encode();
    encode_frame(ty, 1, &body)
}

fn expect_err(s: &mut UnixStream, code: ErrCode) {
    let f = read_frame(s, MAX_FRAME).unwrap();
    match Msg::decode(&f).unwrap() {
        Msg::Err { code: c, .. } => assert_eq!(c, code),
        m => panic!("expected an error, got {m:?}"),
    }
}

#[test]
fn authentification_et_versions() {
    let base = tmp();
    let d = start(&base);
    let mut s = raw_connect(&base);
    s.write_all(&hello("mauvais", 1, 1)).unwrap();
    expect_err(&mut s, ErrCode::Auth);
    let mut s = raw_connect(&base);
    s.write_all(&hello(d.token(), 2, 7)).unwrap();
    expect_err(&mut s, ErrCode::Version);
    let mut s = raw_connect(&base);
    s.write_all(&hello(d.token(), 0, 9)).unwrap();
    let f = read_frame(&mut s, MAX_FRAME).unwrap();
    assert!(matches!(Msg::decode(&f).unwrap(), Msg::HelloOk { version: 1, .. }));
    // Without Hello first: rejected.
    let mut s = raw_connect(&base);
    let (ty, body) = Request::Ping.encode();
    s.write_all(&encode_frame(ty, 1, &body)).unwrap();
    expect_err(&mut s, ErrCode::Auth);
    d.shutdown();
}

#[test]
fn protocole_mal_forme_rejete_sans_panique() {
    let base = tmp();
    let d = start(&base);
    let token = d.token().to_string();
    let attaques: Vec<Vec<u8>> = vec![
        vec![],
        vec![0xff; 3],
        vec![1, 0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0],             // huge length before auth
        vec![1, 2, 0, 0, 0, 0, 0],                                // length < 4
        encode_frame(1, 1, b"XXXX\x01\x00\x01\x00"),               // bad magic
        encode_frame(250, 1, b"\0\0"),                             // unknown type
        encode_frame(1, 1, &[b'T', b'R', b'M', b'X', 1]),         // truncated Hello
        (0..300u32).map(|i| (i * 7 % 256) as u8).collect(),        // noise
    ];
    for a in attaques {
        let mut s = raw_connect(&base);
        let _ = s.write_all(&a);
        let mut sink = Vec::new();
        let _ = s.read_to_end(&mut sink); // the daemon closes or replies with an error
    }
    // After authentication: truncated bodies, unknown types, huge counters.
    let post: Vec<Vec<u8>> = vec![
        encode_frame(4, 5, b"\x05"),
        encode_frame(250, 5, b""),
        encode_frame(12, 5, b"\x01\x02"),
        encode_frame(4, 5, &[0xff; 40]),
        encode_frame(14, 5, b"\x01\0\0\0\0\0\0\0\xff\xff\xff\xff"),
        {
            // announced length > MAX_FRAME
            let mut v = vec![14u8];
            v.extend_from_slice(&(u32::MAX).to_le_bytes());
            v
        },
    ];
    for a in post {
        let mut s = raw_connect(&base);
        s.write_all(&hello(&token, 1, 1)).unwrap();
        let f = read_frame(&mut s, MAX_FRAME).unwrap();
        assert!(matches!(Msg::decode(&f).unwrap(), Msg::HelloOk { .. }));
        let _ = s.write_all(&a);
        let mut sink = Vec::new();
        let _ = s.read_to_end(&mut sink);
    }
    // The daemon still works.
    let c = client(&base);
    c.ping().unwrap();
    d.shutdown();
}

#[test]
fn proxy_stdio_injecte_le_jeton() {
    let base = tmp();
    let d = start(&base);
    let paths = Paths::in_dir(&base);
    // The proxy's "stdin/stdout" = two pairs of local sockets; on the client side, an empty token.
    let (cin, pin) = UnixStream::pair().unwrap();
    let (pout, cout) = UnixStream::pair().unwrap();
    let p = paths.clone();
    std::thread::spawn(move || {
        let _ = termira_mux::run_proxy(&p, pin, pout);
    });
    let conn = Connection { reader: Box::new(cout), writer: Box::new(cin), child: None, token: String::new(), closer: None };
    let c = Client::over(conn).unwrap();
    let pane = c.create_session("via-proxy", sh()).unwrap();
    c.attach(pane, 80, 24, 10).unwrap();
    c.input(pane, b"echo par-ssh\n").unwrap();
    wait_output(&c, pane, "par-ssh");
    d.shutdown();
}

#[test]
fn jeton_incorrect_refuse_par_le_client() {
    let base = tmp();
    let d = start(&base);
    let s = UnixStream::connect(Paths::in_dir(&base).socket()).unwrap();
    let conn = Connection { reader: Box::new(s.try_clone().unwrap()), writer: Box::new(s), child: None, token: "faux".into(), closer: None };
    assert!(Client::over(conn).is_err());
    d.shutdown();
}

#[test]
fn deuxieme_demon_refuse() {
    let base = tmp();
    let d = start(&base);
    let mut cfg = DaemonConfig::new(Paths::in_dir(&base));
    cfg.snapshot_interval = Duration::ZERO;
    assert_eq!(Daemon::start(cfg).err().unwrap().kind(), std::io::ErrorKind::AddrInUse);
    d.shutdown();
}

/// An agent started in a pane keeps running when every client leaves, and a new client finds it
/// again through the shell's descendants (what the application uses to re-track the agent).
#[test]
fn agent_survit_a_la_fermeture_de_la_fenetre() {
    let base = tmp();
    let d = start(&base);
    let bin = base.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    // A program named `claude`: a link to `sleep`, or a script where `sleep` is busybox (Alpine), which picks its
    // applet from the name it is called by. Both show `…/claude 60` in the process list.
    if std::fs::canonicalize("/bin/sleep").is_ok_and(|p| p.ends_with("busybox")) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(bin.join("claude"), "#!/bin/sh\nsleep \"$1\"\n").unwrap();
        std::fs::set_permissions(bin.join("claude"), std::fs::Permissions::from_mode(0o755)).unwrap();
    } else {
        std::os::unix::fs::symlink("/bin/sleep", bin.join("claude")).unwrap();
    }
    let c = client(&base);
    let pane = c.create_session("agent", sh()).unwrap();
    c.attach(pane, 80, 24, 100).unwrap();
    c.input(pane, format!("{}/claude 60\n", bin.display()).as_bytes()).unwrap();
    let find = |c: &Client| {
        let t = c.tree("agent").unwrap();
        let shell = t.panes[0].pid;
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end {
            if let Some(l) = termira_mux::procs::descendant_cmdlines(shell).into_iter().find(|l| l.contains("/claude 60")) {
                return (shell, l);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("agent process not found under pid {shell}");
    };
    let (shell, _) = find(&c);
    drop(c); // the window closes
    std::thread::sleep(Duration::from_millis(300));
    assert!(alive(shell));
    let c2 = client(&base);
    let (shell2, cmd) = find(&c2);
    assert_eq!(shell, shell2);
    assert!(cmd.contains("/claude 60"));
    let snap = c2.attach(pane, 80, 24, 100).unwrap();
    assert!(!snap.readonly, "the pane is still live");
    d.shutdown();
}

#[test]
fn disposition_modifiee_et_conservee_au_rattachement() {
    use termira_mux::LayoutOp;
    let base = tmp();
    let d = start(&base);
    let c = client(&base);
    let p1 = c.create_session("s", sh()).unwrap();
    let p2 = c.split(p1, true, sh()).unwrap();
    let p3 = c.new_tab("s", 0, sh()).unwrap();
    c.layout("s", 0, LayoutOp::SetRatio { tab: 0, path: vec![], permille: 300 }).unwrap();
    c.layout("s", 0, LayoutOp::Rotate { pane: p1 }).unwrap();
    c.layout("s", 0, LayoutOp::Swap { a: p1, b: p2 }).unwrap();
    c.layout("s", 0, LayoutOp::ToggleZoom { tab: 0 }).unwrap();
    assert!(c.layout("s", 0, LayoutOp::Swap { a: p1, b: p3 }).is_err(), "different tabs");
    assert!(c.layout("s", 0, LayoutOp::SetRatio { tab: 7, path: vec![], permille: 500 }).is_err());
    assert!(c.layout("nope", 0, LayoutOp::Equalize { tab: 0 }).is_err());
    let before = c.tree("s").unwrap();
    // The client leaves, another one reattaches: same tree, same panes alive.
    drop(c);
    let c2 = client(&base);
    c2.attach(p2, 80, 24, 10).unwrap();
    c2.input(p2, b"echo encore-la\n").unwrap();
    wait_output(&c2, p2, "encore-la");
    let after = c2.tree("s").unwrap();
    assert_eq!(after.windows, before.windows);
    assert_eq!(after.windows[0].tabs.len(), 2);
    // Closing a tab kills its panes.
    c2.layout("s", 0, LayoutOp::CloseTab { tab: 1 }).unwrap();
    let t = c2.tree("s").unwrap();
    assert_eq!(t.windows[0].tabs.len(), 1);
    assert_eq!(t.panes.len(), 2);
    d.shutdown();
}

#[test]
fn deplacer_un_panneau_entre_onglets_et_sessions_garde_les_shells() {
    use termira_layout::Node;
    use termira_mux::{node_of, tree_items, LayoutOp, TreeItem, NEW_TAB};
    let base = tmp();
    let d = start(&base);
    let c = client(&base);
    let p1 = c.create_session("a", sh()).unwrap();
    let p2 = c.split(p1, true, sh()).unwrap();
    let p3 = c.new_tab("a", 0, sh()).unwrap();
    let ids = [p1, p2, p3];
    for p in ids {
        c.attach(p, 80, 24, 100).unwrap();
        c.input(p, format!("echo up-{p}\n").as_bytes()).unwrap();
        wait_output(&c, p, &format!("up-{p}"));
    }
    let win = |c: &Client, s: &str| c.tree(s).unwrap().windows;

    // Into another tab: the source tab keeps the other pane, the destination splits its focused pane.
    c.layout("a", 0, LayoutOp::MovePane { pane: p2, tab: 1, vertical: false }).unwrap();
    let w = win(&c, "a");
    assert_eq!(w[0].tabs.iter().map(|t| t.panes()).collect::<Vec<_>>(), vec![vec![p1], vec![p3, p2]]);
    // Into a new tab of its own, then back (the tab of a lone pane disappears).
    c.layout("a", 0, LayoutOp::MovePane { pane: p2, tab: NEW_TAB, vertical: false }).unwrap();
    assert_eq!(win(&c, "a")[0].tabs.len(), 3);
    c.layout("a", 0, LayoutOp::MovePane { pane: p2, tab: 0, vertical: true }).unwrap();
    let w = win(&c, "a");
    assert_eq!(w[0].tabs.iter().map(|t| t.panes()).collect::<Vec<_>>(), vec![vec![p1, p2], vec![p3]]);
    // Moves that change nothing are accepted; unknown targets are refused.
    c.layout("a", 0, LayoutOp::MovePane { pane: p2, tab: 0, vertical: true }).unwrap();
    c.layout("a", 0, LayoutOp::MovePane { pane: p3, tab: NEW_TAB, vertical: true }).unwrap();
    assert_eq!(win(&c, "a")[0].tabs.len(), 2);
    assert!(c.layout("a", 0, LayoutOp::MovePane { pane: 999, tab: 0, vertical: true }).is_err());
    assert!(c.layout("a", 0, LayoutOp::MovePane { pane: p1, tab: 9, vertical: true }).is_err());
    assert!(c.layout("a", 3, LayoutOp::MovePane { pane: p1, tab: 0, vertical: true }).is_err());
    assert!(c.layout("zz", 0, LayoutOp::MovePane { pane: p1, tab: 0, vertical: true }).is_err(), "no such session");
    assert!(c.layout("zz", 0, LayoutOp::MovePane { pane: p1, tab: NEW_TAB, vertical: true }).is_ok(), "creates it");
    assert!(c.layout("bad name", 0, LayoutOp::MovePane { pane: p2, tab: NEW_TAB, vertical: true }).is_err());
    assert_eq!(c.tree("zz").unwrap().windows[0].tabs[0].panes(), vec![p1]);

    // To another session: the old one loses the pane; a lone pane takes its whole session with it (the session is renamed).
    c.layout("b", 0, LayoutOp::MovePane { pane: p2, tab: NEW_TAB, vertical: false }).unwrap();
    c.layout("b", 0, LayoutOp::MovePane { pane: p3, tab: 0, vertical: false }).unwrap();
    assert_eq!(c.tree("b").unwrap().windows[0].tabs[0].panes(), vec![p2, p3]);
    assert!(c.tree("a").is_err(), "a is empty now");
    c.layout("zz", 0, LayoutOp::MovePane { pane: p2, tab: 0, vertical: false }).unwrap();
    assert_eq!(c.tree("zz").unwrap().windows[0].tabs[0].panes(), vec![p1, p2]);
    assert_eq!(c.tree("b").unwrap().windows[0].tabs[0].panes(), vec![p3]);
    let names: Vec<String> = c.list_sessions().unwrap().into_iter().map(|s| s.name).collect();
    assert_eq!(names, ["b", "zz"]);

    // Every shell is still the same live process.
    for p in ids {
        c.input(p, format!("echo still-{p}-$((6*7))\n").as_bytes()).unwrap();
        wait_output(&c, p, &format!("still-{p}-42"));
    }

    // SetTree: exact structure and ratios, only with the tab's own panes.
    let items = vec![TreeItem::Split { vertical: false, permille: 321 }, TreeItem::Pane(p2), TreeItem::Pane(p1)];
    c.layout("zz", 0, LayoutOp::SetTree { tab: 0, items: items.clone() }).unwrap();
    let t = c.tree("zz").unwrap();
    assert_eq!(tree_items(&t.windows[0].tabs[0].root), items);
    assert!(matches!(node_of(&items), Some(Node::Split { .. })));
    for bad in [
        vec![TreeItem::Split { vertical: false, permille: 500 }, TreeItem::Pane(p1), TreeItem::Pane(p3)],
        vec![TreeItem::Split { vertical: false, permille: 500 }, TreeItem::Pane(p1), TreeItem::Pane(p1)],
        vec![TreeItem::Pane(p1)],
        vec![TreeItem::Split { vertical: false, permille: 500 }, TreeItem::Pane(p1)],
        vec![TreeItem::Pane(p1), TreeItem::Pane(p2)],
    ] {
        assert!(c.layout("zz", 0, LayoutOp::SetTree { tab: 0, items: bad }).is_err());
    }
    assert!(c.layout("zz", 5, LayoutOp::SetTree { tab: 0, items: items.clone() }).is_err());
    assert_eq!(tree_items(&c.tree("zz").unwrap().windows[0].tabs[0].root), items, "refusals changed nothing");
    d.shutdown();
}
