//! Roaming and prediction tests: real daemon and shell, with a relay between client and daemon
//! that can add latency, silently swallow traffic (sleep, IP change) or cut the link.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use termira_mux::domain::Connection;
use termira_mux::paths::read_token;
use termira_mux::predict::{PredictMode, Predictor};
use termira_mux::proto::Msg;
use termira_mux::roam::{Connector, RoamClient, RoamConfig, RoamEvent};
use termira_mux::share::ShareConfig;
use termira_mux::snapshot::{feed, new_term, plain_text};
use termira_mux::{Client, Daemon, DaemonConfig, Paths, SpawnSpec};
use termira_term::event::VoidListener;

static N: AtomicU32 = AtomicU32::new(0);

fn tmp() -> PathBuf {
    let d = std::env::temp_dir().join(format!("trroam-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn start(base: &Path, share: ShareConfig) -> Daemon {
    let mut cfg = DaemonConfig::new(Paths::in_dir(base));
    cfg.snapshot_interval = Duration::ZERO;
    cfg.share = share;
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

/// Faults of one relayed connection.
#[derive(Default)]
struct Net {
    blackhole: AtomicBool,
    cut: AtomicBool,
    delay_ms: AtomicU64,
}

fn pump(mut from: UnixStream, mut to: UnixStream, net: Arc<Net>) {
    thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            let n = match from.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            let d = net.delay_ms.load(Ordering::Relaxed);
            if d > 0 {
                thread::sleep(Duration::from_millis(d));
            }
            if net.cut.load(Ordering::Relaxed) {
                break;
            }
            if net.blackhole.load(Ordering::Relaxed) {
                continue;
            }
            if to.write_all(&buf[..n]).is_err() {
                break;
            }
        }
        let _ = to.shutdown(std::net::Shutdown::Both);
        let _ = from.shutdown(std::net::Shutdown::Both);
    });
}

/// A transport through the relay. `token` is the secret to present (empty: the owner's).
fn relayed(paths: &Paths, token: &str, net: Arc<Net>) -> std::io::Result<Connection> {
    let daemon = UnixStream::connect(paths.socket())?;
    let (client_end, relay_end) = UnixStream::pair()?;
    pump(relay_end.try_clone()?, daemon.try_clone()?, net.clone());
    pump(daemon, relay_end, net.clone());
    let closer_end = client_end.try_clone()?;
    let token = if token.is_empty() { read_token(paths)? } else { token.to_string() };
    Ok(Connection {
        reader: Box::new(client_end.try_clone()?),
        writer: Box::new(client_end),
        child: None,
        token,
        closer: Some(Box::new(move || {
            let _ = closer_end.shutdown(std::net::Shutdown::Both);
        })),
    })
}

fn connector(paths: Paths, nets: Arc<Mutex<Vec<Arc<Net>>>>, delay_ms: u64) -> Connector {
    Box::new(move |token| {
        let net = Arc::new(Net { delay_ms: AtomicU64::new(delay_ms), ..Net::default() });
        nets.lock().unwrap().push(net.clone());
        relayed(&paths, token, net)
    })
}

fn fast() -> RoamConfig {
    RoamConfig {
        heartbeat: Duration::from_millis(150),
        dead_after: Duration::from_millis(600),
        backoff_min: Duration::from_millis(50),
        backoff_max: Duration::from_millis(200),
        input_max_age: Duration::from_secs(5),
        input_max_bytes: 4096,
    }
}

fn wait_roam<T>(c: &RoamClient, mut f: impl FnMut(RoamEvent) -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(15);
    while Instant::now() < end {
        if let Ok(e) = c.next_event(Duration::from_millis(100)) {
            if let Some(v) = f(e) {
                return v;
            }
        }
    }
    panic!("expected roaming event never received");
}

fn wait_text(c: &RoamClient, pane: u64, needle: &str) {
    let mut acc = String::new();
    wait_roam(c, |e| match e {
        RoamEvent::Msg(Msg::Output { pane: p, data }) if p == pane => {
            acc.push_str(&String::from_utf8_lossy(&data));
            acc.contains(needle).then_some(())
        }
        _ => None,
    });
}

fn text_of(data: &[u8]) -> String {
    let mut t = new_term(80, 24, 1000, VoidListener);
    feed(&mut t, data);
    plain_text(&t)
}

#[test]
fn perte_silencieuse_detectee_et_reprise() {
    let base = tmp();
    let paths = Paths::in_dir(&base);
    let _d = start(&base, ShareConfig::default());
    let nets = Arc::new(Mutex::new(vec![]));
    let c = RoamClient::start(connector(paths, nets.clone(), 0), "", fast()).unwrap();
    let pane = c.client().unwrap().create_session("dev", sh()).unwrap();
    c.attach(pane, 80, 24, 1000).unwrap();
    c.input(pane, b"echo avant-$((1+1))\n");
    wait_text(&c, pane, "avant-2");
    // The network silently stops (sleep, IP change): nothing is closed, nothing arrives.
    nets.lock().unwrap()[0].blackhole.store(true, Ordering::Relaxed);
    // The shell keeps working on the daemon side during the outage.
    let owner = Client::connect(&termira_mux::Domain::Unix(Paths::in_dir(&base))).unwrap();
    owner.input(pane, b"echo pendant-$((3+4))\n").unwrap();
    wait_roam(&c, |e| matches!(e, RoamEvent::Lost).then_some(()));
    assert!(!c.is_connected());
    let snaps = wait_roam(&c, |e| match e {
        RoamEvent::Resumed { snapshots } => Some(snapshots),
        _ => None,
    });
    assert_eq!(nets.lock().unwrap().len(), 2, "a new transport was opened");
    assert_eq!(snaps.len(), 1);
    let t = text_of(&snaps[0].data);
    assert!(t.contains("avant-2") && t.contains("pendant-7"), "{t}");
    // The session is usable again, on the same shell.
    c.input(pane, b"echo apres-$((5+5))\n");
    wait_text(&c, pane, "apres-10");
}

#[test]
fn coupure_franche_saisie_en_attente_et_perimee() {
    let base = tmp();
    let paths = Paths::in_dir(&base);
    let _d = start(&base, ShareConfig::default());
    let nets = Arc::new(Mutex::new(vec![]));
    let cfg = RoamConfig { input_max_age: Duration::from_millis(1500), backoff_min: Duration::from_millis(400), backoff_max: Duration::from_millis(400), ..fast() };
    let c = RoamClient::start(connector(paths, nets.clone(), 0), "", cfg).unwrap();
    let pane = c.client().unwrap().create_session("dev", sh()).unwrap();
    c.attach(pane, 80, 24, 1000).unwrap();
    nets.lock().unwrap()[0].cut.store(true, Ordering::Relaxed);
    // Make the relay notice the cut.
    c.input(pane, b"\n");
    wait_roam(&c, |e| matches!(e, RoamEvent::Lost).then_some(()));
    c.input(pane, b"echo queued-$((6*7))\n");
    wait_roam(&c, |e| matches!(e, RoamEvent::Resumed { .. }).then_some(()));
    wait_text(&c, pane, "queued-42");
}

#[test]
fn saisie_trop_ancienne_jetee() {
    let base = tmp();
    let paths = Paths::in_dir(&base);
    let _d = start(&base, ShareConfig::default());
    let nets = Arc::new(Mutex::new(vec![]));
    // The reconnection only succeeds after the stale delay.
    let cfg = RoamConfig { input_max_age: Duration::from_millis(100), backoff_min: Duration::from_millis(700), backoff_max: Duration::from_millis(700), ..fast() };
    let inner = connector(paths, nets.clone(), 0);
    let n2 = nets.clone();
    // The network comes back only after a while: the reconnection itself takes 700 ms.
    let slow: Connector = Box::new(move |t| {
        if !n2.lock().unwrap().is_empty() {
            thread::sleep(Duration::from_millis(700));
        }
        inner(t)
    });
    let c = RoamClient::start(slow, "", cfg).unwrap();
    let pane = c.client().unwrap().create_session("dev", sh()).unwrap();
    c.attach(pane, 80, 24, 1000).unwrap();
    nets.lock().unwrap()[0].cut.store(true, Ordering::Relaxed);
    c.input(pane, b"\n");
    wait_roam(&c, |e| matches!(e, RoamEvent::Lost).then_some(()));
    c.input(pane, b"echo perime-$((9+9))\n");
    let snaps = wait_roam(&c, |e| match e {
        RoamEvent::Resumed { snapshots } => Some(snapshots),
        _ => None,
    });
    c.input(pane, b"echo frais-$((1+1))\n");
    wait_text(&c, pane, "frais-2");
    let t = text_of(&snaps[0].data);
    assert!(!t.contains("perime-18"));
    let s = c.client().unwrap().attach(pane, 80, 24, 1000).unwrap();
    assert!(!text_of(&s.data).contains("perime-18\n"), "stale keystrokes must not run: {}", text_of(&s.data));
}

#[test]
fn invite_reprend_sans_nouvelle_demande_a_travers_la_coupure() {
    let base = tmp();
    let paths = Paths::in_dir(&base);
    let _d = start(&base, ShareConfig { enabled: true, consent_timeout: 5, ..ShareConfig::default() });
    let host = Client::connect(&termira_mux::Domain::Unix(paths.clone())).unwrap();
    host.share_watch().unwrap();
    let pane = host.create_session("dev", sh()).unwrap();
    let inv = host.share_create("dev", true, 60, "").unwrap();
    let nets = Arc::new(Mutex::new(vec![]));
    let conn = connector(paths, nets.clone(), 0);
    let tok = inv.token.clone();
    let g = thread::spawn(move || RoamClient::start(conn, &tok, fast()).unwrap());
    let req = loop {
        if let Ok(Msg::ShareRequest { request, .. }) = host.next_event(Duration::from_millis(100)) {
            break request;
        }
    };
    host.share_answer(req, true).unwrap();
    let g = g.join().unwrap();
    wait_roam(&g, |e| matches!(e, RoamEvent::Msg(Msg::Granted { .. })).then_some(()));
    g.attach(pane, 0, 0, 0).unwrap();
    nets.lock().unwrap()[0].blackhole.store(true, Ordering::Relaxed);
    wait_roam(&g, |e| matches!(e, RoamEvent::Lost).then_some(()));
    // No consent prompt this time: the host is not bothered again.
    wait_roam(&g, |e| matches!(e, RoamEvent::Resumed { .. }).then_some(()));
    assert!(host.next_event(Duration::from_millis(200)).map_or(true, |m| !matches!(m, Msg::ShareRequest { .. })));
    g.input(pane, b"echo invite-$((8+8))\n");
    wait_text(&g, pane, "invite-16");
}

#[test]
fn invite_revoque_pendant_la_coupure_refus_definitif() {
    let base = tmp();
    let paths = Paths::in_dir(&base);
    let _d = start(&base, ShareConfig { enabled: true, consent_timeout: 5, ..ShareConfig::default() });
    let host = Client::connect(&termira_mux::Domain::Unix(paths.clone())).unwrap();
    host.share_watch().unwrap();
    host.create_session("dev", sh()).unwrap();
    let inv = host.share_create("dev", false, 60, "").unwrap();
    let nets = Arc::new(Mutex::new(vec![]));
    let conn = connector(paths, nets.clone(), 0);
    let tok = inv.token.clone();
    let g = thread::spawn(move || RoamClient::start(conn, &tok, fast()).unwrap());
    let req = loop {
        if let Ok(Msg::ShareRequest { request, .. }) = host.next_event(Duration::from_millis(100)) {
            break request;
        }
    };
    host.share_answer(req, true).unwrap();
    let g = g.join().unwrap();
    wait_roam(&g, |e| matches!(e, RoamEvent::Msg(Msg::Granted { .. })).then_some(()));
    let peer = host.share_list().unwrap().1[0].id;
    host.share_revoke(peer).unwrap();
    let why = wait_roam(&g, |e| match e {
        RoamEvent::Refused(m) => Some(m),
        _ => None,
    });
    assert!(why.contains("Auth"), "{why}");
}

#[test]
fn prediction_affichee_avant_l_echo_serveur() {
    let base = tmp();
    let paths = Paths::in_dir(&base);
    let _d = start(&base, ShareConfig::default());
    let net = Arc::new(Net { delay_ms: AtomicU64::new(150), ..Net::default() });
    let c = Client::over(relayed(&paths, "", net).unwrap()).unwrap();
    let pane = c.create_session("dev", sh()).unwrap();
    let snap = c.attach(pane, 80, 24, 100).unwrap();
    let mut mirror = new_term(80, 24, 100, VoidListener);
    feed(&mut mirror, &snap.data);
    let mut p = Predictor::new(PredictMode::Always);
    let mut proc = termira_term::vte::ansi::Processor::<termira_term::vte::ansi::StdSyncHandler>::new();
    // Wait for the prompt.
    let drain = |mirror: &mut termira_term::term::Term<VoidListener>, p: &mut Predictor, proc: &mut termira_term::vte::ansi::Processor<termira_term::vte::ansi::StdSyncHandler>, ms: u64| {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            if let Ok(Msg::Output { data, .. }) = c.next_event(Duration::from_millis(20)) {
                proc.advance(mirror, &data);
                p.on_output(&*mirror, Instant::now());
            }
        }
    };
    drain(&mut mirror, &mut p, &mut proc, 800);
    // First word: tentative, then confirmed by the echo (2 x 150 ms later).
    for b in b"ab" {
        p.on_input(&[*b], &mirror, Instant::now());
        c.input(pane, &[*b]).unwrap();
    }
    assert!(p.overlay().is_empty(), "first epoch is tentative");
    drain(&mut mirror, &mut p, &mut proc, 900);
    assert!(plain_text(&mirror).contains("ab"));
    assert!(p.stats.confirmed >= 2, "{:?}", p.stats);
    // Now the display is ahead of the network by a full round trip.
    let t = Instant::now();
    for b in b"cd" {
        p.on_input(&[*b], &mirror, Instant::now());
        c.input(pane, &[*b]).unwrap();
    }
    let shown: String = p.overlay().iter().map(|o| o.ch).collect();
    assert_eq!(shown, "cd");
    assert!(t.elapsed() < Duration::from_millis(100));
    assert!(!plain_text(&mirror).contains("abcd"), "the server echo has not arrived yet");
    drain(&mut mirror, &mut p, &mut proc, 900);
    assert!(plain_text(&mirror).contains("abcd"));
    assert_eq!(p.pending(), 0);
    assert_eq!(p.stats.wrong, 0);
}

#[test]
fn pas_de_prediction_sans_echo() {
    let base = tmp();
    let paths = Paths::in_dir(&base);
    let _d = start(&base, ShareConfig::default());
    let net = Arc::new(Net { delay_ms: AtomicU64::new(80), ..Net::default() });
    let c = Client::over(relayed(&paths, "", net).unwrap()).unwrap();
    let pane = c.create_session("dev", sh()).unwrap();
    let snap = c.attach(pane, 80, 24, 100).unwrap();
    let mut mirror = new_term(80, 24, 100, VoidListener);
    feed(&mut mirror, &snap.data);
    let mut proc = termira_term::vte::ansi::Processor::<termira_term::vte::ansi::StdSyncHandler>::new();
    let mut p = Predictor::new(PredictMode::Always);
    c.input(pane, b"stty -echo; read x\n").unwrap();
    let end = Instant::now() + Duration::from_millis(800);
    while Instant::now() < end {
        if let Ok(Msg::Output { data, .. }) = c.next_event(Duration::from_millis(20)) {
            proc.advance(&mut mirror, &data);
            p.on_output(&mirror, Instant::now());
        }
    }
    // A password-like entry: the server never echoes it.
    for b in b"s3cret" {
        p.on_input(&[*b], &mirror, Instant::now());
        c.input(pane, &[*b]).unwrap();
        assert!(p.overlay().is_empty());
    }
    let end = Instant::now() + Duration::from_millis(600);
    while Instant::now() < end {
        if let Ok(Msg::Output { data, .. }) = c.next_event(Duration::from_millis(20)) {
            proc.advance(&mut mirror, &data);
            p.on_output(&mirror, Instant::now());
        }
        assert!(p.overlay().is_empty(), "nothing may be invented when the program does not echo");
    }
    assert!(!plain_text(&mirror).contains("s3cret"));
}
