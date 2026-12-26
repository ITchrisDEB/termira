//! TLS transport tests: real daemon, real PTY shells, real TCP sockets on 127.0.0.1.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use termira_mux::proto::{Msg, Request};
use termira_mux::share::ShareConfig;
use termira_mux::tls::{self, Identity, TlsDomain, TlsListen, Trust};
use termira_mux::{Client, Daemon, DaemonConfig, Domain, Paths, SpawnSpec};

static N: AtomicU32 = AtomicU32::new(0);

fn tmp() -> PathBuf {
    let d = std::env::temp_dir().join(format!("trtls-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

fn start(base: &Path, tls: TlsListen, share: bool) -> (Daemon, String, String) {
    let mut cfg = DaemonConfig::new(Paths::in_dir(base));
    cfg.snapshot_interval = Duration::ZERO;
    cfg.share = ShareConfig { enabled: share, consent_timeout: 5, ..ShareConfig::default() };
    cfg.tls = Some(tls);
    let d = Daemon::start(cfg).unwrap();
    let (addr, fp) = d.tls_info().unwrap();
    (d, addr.to_string(), fp)
}

fn listen() -> TlsListen {
    TlsListen::new("127.0.0.1:0")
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

fn domain(addr: &str, fp: &str, token: &str) -> Domain {
    let mut d = TlsDomain::new(addr, Trust::Pin(fp.to_string()));
    d.token = token.to_string();
    d.connect_timeout = Duration::from_secs(5);
    Domain::Tls(d)
}

fn wait_output(c: &Client, pane: u64, needle: &str) {
    let end = Instant::now() + Duration::from_secs(60);
    let mut acc = String::new();
    while Instant::now() < end {
        if let Ok(Msg::Output { pane: p, data }) = c.next_event(Duration::from_millis(100)) {
            if p == pane {
                acc.push_str(&String::from_utf8_lossy(&data));
                if acc.contains(needle) {
                    return;
                }
            }
        }
    }
    panic!("`{needle}` never received, got {acc:?}");
}

/// TCP relay that records both directions, to look at what really crosses the network.
fn sniffer(target: String) -> (String, Arc<Mutex<Vec<u8>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s2 = seen.clone();
    thread::spawn(move || {
        for c in l.incoming() {
            let Ok(c) = c else { break };
            let Ok(up) = TcpStream::connect(&target) else { break };
            for (mut from, mut to) in [(c.try_clone().unwrap(), up.try_clone().unwrap()), (up, c)] {
                let seen = s2.clone();
                thread::spawn(move || {
                    let mut b = [0u8; 4096];
                    while let Ok(n) = from.read(&mut b) {
                        if n == 0 || to.write_all(&b[..n]).is_err() {
                            break;
                        }
                        seen.lock().unwrap().extend_from_slice(&b[..n]);
                    }
                    let _ = to.shutdown(std::net::Shutdown::Both);
                });
            }
        }
    });
    (addr, seen)
}

#[test]
fn poignee_de_main_et_aller_retour_pty_chiffre() {
    let base = tmp();
    let (d, addr, fp) = start(&base, listen(), false);
    let (relay, seen) = sniffer(addr);
    let c = Client::connect(&domain(&relay, &fp, d.token())).unwrap();
    assert!(c.server.starts_with("termira-mux"));
    c.ping().unwrap();
    let pane = c.create_session("tls", sh()).unwrap();
    c.attach(pane, 80, 24, 0).unwrap();
    c.input(pane, b"echo SECRET-$((20+22))-marker\n").unwrap();
    wait_output(&c, pane, "SECRET-42-marker");
    assert_eq!(c.list_sessions().unwrap().len(), 1);
    drop(c);
    let wire = seen.lock().unwrap().clone();
    assert!(wire.len() > 500);
    assert!(!wire.windows(6).any(|w| w == b"SECRET"), "plaintext visible on the wire");
    assert!(!wire.windows(d.token().len()).any(|w| w == d.token().as_bytes()), "token visible on the wire");
}

#[test]
fn mauvaise_empreinte_refusee() {
    let base = tmp();
    let (d, addr, _fp) = start(&base, listen(), false);
    let other = Identity::generate_default("x").unwrap().fingerprint();
    let e = Client::connect(&domain(&addr, &other, d.token())).err().expect("must be refused").to_string();
    assert!(e.contains("fingerprint"), "{e}");
    let e = Client::connect(&domain(&addr, "not-a-fingerprint", d.token())).err().unwrap().to_string();
    assert!(e.contains("invalid fingerprint"), "{e}");
}

#[test]
fn certificat_expire_ou_pas_encore_valide_refuse() {
    for (nb, na, word) in [(now() - 20_000, now() - 10_000, "Expired"), (now() + 10_000, now() + 20_000, "NotValidYet")] {
        let base = tmp();
        let dir = base.join("tlsdir");
        let id = Identity::generate("termira-mux", nb, na).unwrap();
        id.save(&dir, "server").unwrap();
        let mut l = listen();
        l.dir = Some(dir);
        let (d, addr, fp) = start(&base, l, false);
        // The pin is correct: only the validity period is wrong.
        assert_eq!(fp, id.fingerprint());
        let e = Client::connect(&domain(&addr, &fp, d.token())).err().expect("must be refused").to_string();
        assert!(e.contains(word), "{word}: {e}");
    }
}

#[test]
fn identite_creee_au_premier_lancement_et_stable() {
    let base = tmp();
    let (d, _, fp) = start(&base, listen(), false);
    let key = tls::tls_dir(d.paths()).join("server.key");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&key).unwrap().permissions().mode() & 0o777, 0o600);
    drop(d);
    let (_d2, _, fp2) = start(&base, listen(), false);
    assert_eq!(fp, fp2);
}

#[test]
fn tofu_et_known_hosts() {
    let base = tmp();
    let (d, addr, fp) = start(&base, listen(), false);
    let file = base.join("known_hosts");
    let mk = |accept_new| {
        let mut t = TlsDomain::new(&addr, Trust::KnownHosts { file: file.clone(), accept_new });
        t.token = d.token().to_string();
        Domain::Tls(t)
    };
    // Unknown and not allowed to learn: refused, nothing written.
    let e = Client::connect(&mk(false)).err().unwrap().to_string();
    assert!(e.contains("--accept-new"), "{e}");
    assert!(!file.exists());
    // First use: learned.
    Client::connect(&mk(true)).unwrap().ping().unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert_eq!(tls::parse_fingerprint(text.split_whitespace().nth(1).unwrap()), tls::parse_fingerprint(&fp));
    // Known: accepted without accept_new.
    Client::connect(&mk(false)).unwrap().ping().unwrap();
    // The entry now names another key (server replaced): refused, even with accept_new.
    std::fs::write(&file, format!("{addr} sha256:{}\n", "0".repeat(64))).unwrap();
    let e = Client::connect(&mk(true)).err().unwrap().to_string();
    assert!(e.contains("fingerprint"), "{e}");
}

#[test]
fn trafic_non_tls_ferme_sans_toucher_au_demon() {
    let base = tmp();
    let (d, addr, fp) = start(&base, listen(), false);
    let mut s = TcpStream::connect(&addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(b"TMX1 plain hello with a token\n\0\0\0\0\0\0\0\0\0\0").unwrap();
    let mut b = [0u8; 256];
    // Either an alert or a close, never a protocol answer.
    let n = s.read(&mut b).unwrap_or(0);
    assert!(n == 0 || b[0] == 0x15, "unexpected answer {:?}", &b[..n]);
    Client::connect(&domain(&addr, &fp, d.token())).unwrap().ping().unwrap();
}

#[test]
fn sans_jeton_refuse_et_mauvais_jeton_refuse() {
    let base = tmp();
    let (_d, addr, fp) = start(&base, listen(), false);
    let e = Client::connect(&domain(&addr, &fp, "")).err().unwrap().to_string();
    assert!(e.contains("Auth"), "{e}");
    let e = Client::connect(&domain(&addr, &fp, "deadbeef")).err().unwrap().to_string();
    assert!(e.contains("Auth"), "{e}");
}

#[test]
fn certificat_client_proprietaire_sans_jeton() {
    let base = tmp();
    let client = Identity::generate_default("client").unwrap();
    let stranger = Identity::generate_default("stranger").unwrap();
    let mut l = listen();
    l.allowed_clients = vec![client.fingerprint()];
    let (_d, addr, fp) = start(&base, l, false);
    let with = |id: Option<&Identity>| {
        let mut t = TlsDomain::new(&addr, Trust::Pin(fp.clone()));
        t.client_identity = id.cloned();
        t.connect_timeout = Duration::from_secs(5);
        Domain::Tls(t)
    };
    // The listed certificate is the owner: the empty token is replaced by the proxy.
    let c = Client::connect(&with(Some(&client))).unwrap();
    let pane = c.create_session("mtls", sh()).unwrap();
    c.attach(pane, 80, 24, 0).unwrap();
    c.input(pane, b"echo mtls-$((6*7))\n").unwrap();
    wait_output(&c, pane, "mtls-42");
    // No certificate, or an unlisted one: refused (the check happens after the client's handshake in TLS 1.3).
    assert!(Client::connect(&with(None)).is_err());
    assert!(Client::connect(&with(Some(&stranger))).is_err());
}

#[test]
fn invitation_invite_via_tls_avec_consentement() {
    let base = tmp();
    let (d, addr, fp) = start(&base, listen(), true);
    let host = Client::connect(&Domain::Unix(Paths::in_dir(&base))).unwrap();
    host.share_watch().unwrap();
    let pane = host.create_session("dev", sh()).unwrap();
    let inv = host.share_create("dev", false, 60, "tls").unwrap();
    let dom = domain(&addr, &fp, "");
    let tok = inv.token.clone();
    let g = thread::spawn(move || dom.connect_as_guest(&tok).and_then(Client::over));
    // Generous deadline (loaded CI machines, debug builds). A guest that fails is reported with its own error.
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        if g.is_finished() {
            let e = g.join().unwrap().err().expect("guest finished before the host answered");
            panic!("guest failed before the join request: {e}");
        }
        assert!(Instant::now() < end, "no join request within 60 s");
        if let Ok(Msg::ShareRequest { request, .. }) = host.next_event(Duration::from_millis(100)) {
            host.share_answer(request, true).unwrap();
            break;
        }
    }
    let guest = g.join().unwrap().unwrap();
    let snap = guest.attach(pane, 0, 0, 0).unwrap();
    assert!(snap.cols > 0);
    // The guest gate applies over TLS as well.
    assert!(guest.create_session("evil", sh()).is_err());
    drop(d);
}

/// A guest joins with `id` (or no certificate); returns what the host's prompt said (fingerprint, note) and the guest connection.
fn join_as(host: &Client, addr: &str, fp: &str, session: &str, id: Option<&Identity>) -> (String, String, Option<Client>) {
    let inv = host.share_create(session, false, 60, "t").unwrap();
    let mut t = TlsDomain::new(addr, Trust::Pin(fp.to_string()));
    t.client_identity = id.cloned();
    t.connect_timeout = Duration::from_secs(5);
    let dom = Domain::Tls(t);
    let tok = inv.token.clone();
    let g = thread::spawn(move || dom.connect_as_guest(&tok).and_then(Client::over));
    let end = Instant::now() + Duration::from_secs(60);
    let (mut fprint, mut note) = (String::new(), String::new());
    let mut answered = false;
    while !answered {
        if g.is_finished() {
            return (fprint, note, g.join().unwrap().ok());
        }
        assert!(Instant::now() < end, "no join request within 60 s");
        if let Ok(Msg::ShareRequest { request, fingerprint, note: n, .. }) = host.next_event(Duration::from_millis(100)) {
            (fprint, note) = (fingerprint, n);
            host.share_answer(request, true).unwrap();
            answered = true;
        }
    }
    (fprint, note, g.join().unwrap().ok())
}

#[test]
fn identite_des_invites_empreinte_notes_et_revocation() {
    let base = tmp();
    let (d, addr, fp) = start(&base, listen(), true);
    let host = Client::connect(&Domain::Unix(Paths::in_dir(&base))).unwrap();
    host.share_watch().unwrap();
    host.create_session("dev", sh()).unwrap();
    let (alice, mallory) = (Identity::generate_default("alice").unwrap(), Identity::generate_default("mallory").unwrap());

    // A guest with a certificate: the host sees the fingerprint the TLS handshake proved, and that the key is new.
    let (f, note, g) = join_as(&host, &addr, &fp, "dev", Some(&alice));
    assert_eq!(f, alice.fingerprint());
    assert!(note.starts_with("new guest key"), "{note}");
    assert!(g.is_some());
    // The guest list carries it too.
    let (_, peers) = host.share_list().unwrap();
    assert!(peers.iter().any(|p| p.fingerprint == alice.fingerprint()), "{peers:?}");

    // Same key again: a known guest.
    let (f, note, _g2) = join_as(&host, &addr, &fp, "dev", Some(&alice));
    assert_eq!(f, alice.fingerprint());
    assert!(note.starts_with("known "), "{note}");

    // Without a certificate: nothing proven, and the host is told so.
    let (f, note, _g3) = join_as(&host, &addr, &fp, "dev", None);
    assert!(f.is_empty());
    assert!(note.starts_with("no certificate"), "{note}");

    // The guest file is on disk and owner-only.
    let file = termira_mux::guests::guests_path(&tls::tls_dir(&Paths::in_dir(&base)));
    let known = termira_mux::guests::load(&file).unwrap();
    assert!(known.iter().any(|(f, _)| f == &alice.fingerprint()), "{known:?}");
    // A different key under the name that Alice used (the name comes from `client` in `Hello`, here the default one): flagged.
    let name = known[0].1.clone();
    let (_, note, _g4) = join_as(&host, &addr, &fp, "dev", Some(&mallory));
    if !name.is_empty() {
        assert!(note.starts_with("WARNING"), "{note}");
    }

    // A revoked key is refused at the TLS handshake and cannot come back as a guest either.
    let revoked = tls::revoked_path(&tls::tls_dir(&Paths::in_dir(&base)));
    assert!(tls::revoke(&revoked, &mallory.fingerprint(), "test").unwrap());
    let inv = host.share_create("dev", false, 60, "t").unwrap();
    let mut t = TlsDomain::new(&addr, Trust::Pin(fp.clone()));
    t.client_identity = Some(mallory.clone());
    t.connect_timeout = Duration::from_secs(5);
    assert!(Domain::Tls(t).connect_as_guest(&inv.token).and_then(Client::over).and_then(|c| c.list_sessions()).is_err());
    drop(d);
}

#[test]
fn un_pair_ne_peut_pas_attester_sa_propre_identite() {
    let base = tmp();
    let (_d, addr, fp) = start(&base, listen(), true);
    // Over TLS the first frame comes from the peer: an `Attest` is refused and the connection closed.
    let mut conn = domain(&addr, &fp, "").connect_as_guest("x").unwrap();
    let (ty, body) = Request::Attest { fingerprint: "SHA256:aa".into() }.encode();
    let _ = conn.writer.write_all(&termira_mux::codec::encode_frame(ty, 0, &body));
    let _ = conn.writer.flush();
    let mut buf = [0u8; 1];
    // The daemon never answers a forged attest: the stream ends.
    assert!(matches!(conn.reader.read(&mut buf), Ok(0) | Err(_)));
}

#[test]
fn certificat_client_revoque_refuse_sans_redemarrage() {
    let base = tmp();
    let client = Identity::generate_default("client").unwrap();
    let mut l = listen();
    l.allowed_clients = vec![client.fingerprint()];
    let (_d, addr, fp) = start(&base, l, false);
    let with = |id: &Identity| {
        let mut t = TlsDomain::new(&addr, Trust::Pin(fp.clone()));
        t.client_identity = Some(id.clone());
        t.connect_timeout = Duration::from_secs(5);
        Domain::Tls(t)
    };
    assert!(Client::connect(&with(&client)).unwrap().list_sessions().is_ok());
    // The daemon was not restarted: the list is read at the next handshake.
    let file = tls::revoked_path(&tls::tls_dir(&Paths::in_dir(&base)));
    assert!(tls::revoke(&file, &client.fingerprint(), "test").unwrap());
    assert!(Client::connect(&with(&client)).and_then(|c| c.list_sessions()).is_err());
}

#[test]
fn revocation_coupe_la_connexion_ouverte_sans_toucher_aux_autres() {
    let base = tmp();
    let (a, b) = (Identity::generate_default("a").unwrap(), Identity::generate_default("b").unwrap());
    let mut l = listen();
    l.allowed_clients = vec![a.fingerprint(), b.fingerprint()];
    let (d, addr, fp) = start(&base, l, false);
    let with = |id: &Identity| {
        let mut t = TlsDomain::new(&addr, Trust::Pin(fp.clone()));
        t.client_identity = Some(id.clone());
        t.connect_timeout = Duration::from_secs(5);
        Domain::Tls(t)
    };
    let (ca, cb) = (Client::connect(&with(&a)).unwrap(), Client::connect(&with(&b)).unwrap());
    let pane = cb.create_session("main", sh()).unwrap();
    ca.attach(pane, 80, 24, 100).unwrap();
    assert!(ca.list_sessions().is_ok() && cb.list_sessions().is_ok());
    let file = tls::revoked_path(&tls::tls_dir(&Paths::in_dir(&base)));
    let t0 = Instant::now();
    assert!(tls::revoke(&file, &a.fingerprint(), "test").unwrap());
    let mut cut = false;
    while t0.elapsed() < Duration::from_secs(5) {
        if ca.list_sessions().is_err() {
            cut = true;
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert!(cut, "revoked connection still alive after 5 s");
    assert!(t0.elapsed() < Duration::from_secs(3), "cut too late: {:?}", t0.elapsed());
    // B is untouched, A cannot come back, the daemon and its panes survive.
    assert!(cb.list_sessions().is_ok());
    assert!(Client::connect(&with(&a)).and_then(|c| c.list_sessions()).is_err());
    assert!(Client::connect(&with(&b)).unwrap().list_sessions().is_ok());
    assert!(d.is_running());
    assert!(cb.tree("main").is_ok());
    cb.attach(pane, 80, 24, 100).unwrap();
    cb.input(pane, b"echo alive$((1+1))\n").unwrap();
    wait_output(&cb, pane, "alive2");
}

#[test]
fn rotation_du_certificat_serveur_sans_redemarrage() {
    let base = tmp();
    let (d, addr, fp) = start(&base, listen(), false);
    let token = d.token().to_string();
    let dom = |fp: &str| domain(&addr, fp, &token);
    assert!(Client::connect(&dom(&fp)).is_ok());
    // A different mtime is needed on file systems with a coarse clock.
    thread::sleep(Duration::from_millis(1100));
    let (old, new) = tls::rotate(&tls::tls_dir(&Paths::in_dir(&base)), "server", "termira-mux").unwrap();
    assert_eq!(old.as_deref(), Some(fp.as_str()));
    assert_ne!(new, fp);
    // The old pin no longer matches, the new one does.
    assert!(Client::connect(&dom(&fp)).is_err());
    assert!(Client::connect(&dom(&new)).is_ok());
}

/// `cargo test -p termira-mux --release --test tls -- --ignored --nocapture handshake_timing`:
/// 200 full connections (TLS 1.3 handshake + `Hello`) to a local daemon, client and server in this process.
#[test]
#[ignore]
fn handshake_timing() {
    let base = tmp();
    let (d, addr, fp) = start(&base, listen(), false);
    let dom = domain(&addr, &fp, d.token());
    drop(Client::connect(&dom).unwrap());
    let t = Instant::now();
    for _ in 0..200 {
        drop(Client::connect(&dom).unwrap());
    }
    let per = t.elapsed() / 200;
    let t = Instant::now();
    for _ in 0..50 {
        Identity::generate_default("bench").unwrap();
    }
    eprintln!("TIMING: connect {per:?} each (200 runs); identity generation {:?} each (50 runs)", t.elapsed() / 50);
}
