//! `mux` subcommand: multiplexer daemon (`termira-mux`), proxy for SSH domains, session list,
//! and collaborative sharing (`share`, `peers`, `revoke`, `join`).

use std::io::{BufRead, Read, Write};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use termira_cli::{Cli, MuxCmd, TlsOpts};
use termira_mux::proto::{Msg, PeerInfo};
use termira_mux::roam::{RoamClient, RoamConfig, RoamEvent};
use termira_mux::share::ShareConfig;
use termira_mux::tls::{self, Identity, TlsDomain, TlsListen, Trust};
use termira_mux::{Client, Daemon, DaemonConfig, Domain, Paths, SshDomain};

use crate::EXIT_ERROR;

fn daemon_config(cli: &Cli, paths: Paths) -> DaemonConfig {
    let mut cfg = DaemonConfig::new(paths);
    let path = crate::config_path(cli);
    if let Ok(c) = termira_config::Config::load(&path) {
        cfg.share = ShareConfig {
            enabled: c.general.share,
            max_ttl: c.general.share_max_ttl_secs,
            max_guests: c.general.share_max_guests,
            history_lines: c.general.share_history_lines,
            ..ShareConfig::default()
        };
    }
    cfg
}

fn daemon(cli: &Cli, paths: Paths, listen_tls: Option<&str>, allow: &[String]) -> std::io::Result<()> {
    let mut cfg = daemon_config(cli, paths);
    // The command line wins; otherwise `general.mux_tls_listen` / `general.mux_tls_allow_clients` of the configuration file.
    let (conf_listen, conf_allow) = match termira_config::Config::load(&crate::config_path(cli)) {
        Ok(c) => (c.general.mux_tls_listen, c.general.mux_tls_allow_clients),
        Err(_) => (String::new(), Vec::new()),
    };
    let listen = listen_tls.map(str::to_string).or_else(|| (!conf_listen.is_empty()).then_some(conf_listen));
    let allow: Vec<String> = if allow.is_empty() { conf_allow } else { allow.to_vec() };
    if let Some(addr) = listen {
        cfg.tls = Some(TlsListen { addr, dir: None, allowed_clients: allow });
    } else if !allow.is_empty() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "--allow-client needs --listen-tls (or general.mux_tls_listen)"));
    }
    let d = Daemon::start(cfg)?;
    if let Some((addr, fp)) = d.tls_info() {
        eprintln!("termira: mux: TLS 1.3 listening on {addr}");
        eprintln!("termira: mux: server fingerprint {fp}");
        eprintln!("termira: mux: clients pin it with `--tls {addr} --pin {fp}`");
    }
    d.wait();
    Ok(())
}

fn tls_id(paths: &Paths, client: bool) -> std::io::Result<()> {
    let (name, cn) = if client { ("client", "termira-mux client") } else { ("server", "termira-mux") };
    let (id, created) = Identity::load_or_create(&tls::tls_dir(paths), name, cn)?;
    if created {
        eprintln!("termira: mux: created the {name} identity in {}", tls::tls_dir(paths).display());
    }
    println!("{}", id.fingerprint());
    Ok(())
}

fn tls_rotate(paths: &Paths, client: bool, revoke_old: bool) -> std::io::Result<()> {
    let (name, cn) = if client { ("client", "termira-mux client") } else { ("server", "termira-mux") };
    let dir = tls::tls_dir(paths);
    let (old, new) = tls::rotate(&dir, name, cn)?;
    if let Some(o) = &old {
        eprintln!("termira: mux: old {name} fingerprint {o}");
        if revoke_old {
            tls::revoke(&tls::revoked_path(&dir), o, "rotated")?;
            eprintln!("termira: mux: the old fingerprint is now revoked");
        }
    }
    if client {
        eprintln!("termira: mux: list the new fingerprint in the daemon's --allow-client / general.mux_tls_allow_clients");
    } else {
        eprintln!("termira: mux: clients must pin the new fingerprint; the daemon serves it from its next connection");
    }
    println!("{new}");
    Ok(())
}

fn tls_revoke(paths: &Paths, fingerprint: Option<&str>, reason: &str) -> std::io::Result<()> {
    let file = tls::revoked_path(&tls::tls_dir(paths));
    match fingerprint {
        Some(fp) => {
            if tls::revoke(&file, fp, reason)? {
                eprintln!("termira: mux: revoked; refused from the next TLS handshake; a running daemon closes the open connection within about a second");
            } else {
                eprintln!("termira: mux: already revoked");
            }
        }
        None => {
            for fp in tls::load_revoked(&file)? {
                println!("{fp}");
            }
        }
    }
    Ok(())
}

/// `owner`: present the client certificate (when asked for) and `TERMIRA_MUX_TOKEN`; a guest presents neither.
fn tls_domain(o: &TlsOpts, paths: &Paths, owner: bool) -> std::io::Result<Domain> {
    let dir = tls::tls_dir(paths);
    let trust = match &o.pin {
        Some(fp) => Trust::Pin(fp.clone()),
        None => Trust::KnownHosts { file: dir.join("known_hosts"), accept_new: o.accept_new },
    };
    let mut d = TlsDomain::new(&o.addr, trust);
    if owner {
        if o.client_cert {
            d.client_identity = Some(Identity::load(&dir, "client")?);
        }
        d.token = std::env::var("TERMIRA_MUX_TOKEN").unwrap_or_default();
    } else {
        // A guest shows a persistent key of its own: the host's prompt tells a returning guest from a stranger.
        d.client_identity = Some(Identity::load_or_create(&dir, "guest", "termira-guest")?.0);
    }
    Ok(Domain::Tls(d))
}

pub(crate) fn mux_cmd(cmd: &MuxCmd, cli: &Cli) -> ExitCode {
    let paths = Paths::default_for_user();
    let result = match cmd {
        MuxCmd::Daemon { listen_tls, allow_clients } => daemon(cli, paths, listen_tls.as_deref(), allow_clients),
        MuxCmd::Proxy { guest } => termira_mux::run_stdio_proxy_as(&paths, *guest),
        MuxCmd::TlsId { client } => tls_id(&paths, *client),
        MuxCmd::TlsRotate { client, revoke_old } => tls_rotate(&paths, *client, *revoke_old),
        MuxCmd::TlsRevoke { fingerprint, reason } => tls_revoke(&paths, fingerprint.as_deref(), reason),
        MuxCmd::List { tls } => {
            let list = match tls {
                Some(o) => tls_domain(o, &paths, true),
                None => Ok(Domain::local()),
            }
            .and_then(|d| Client::connect(&d))
            .and_then(|c| c.list_sessions());
            match list {
                Ok(sessions) if sessions.is_empty() => {
                    eprintln!("no session");
                    Ok(())
                }
                Ok(sessions) => {
                    println!("{:20} {:>8} {:>7} {:>9}", "SESSION", "WINDOWS", "PANES", "ATTACHED");
                    for s in sessions {
                        println!("{:20} {:>8} {:>7} {:>9}", s.name, s.windows, s.panes, s.attached);
                    }
                    Ok(())
                }
                Err(e) => Err(e),
            }
        }
        MuxCmd::Share { session, writable, ttl_secs, label } => share(session, *writable, *ttl_secs, label),
        MuxCmd::Peers => peers(),
        MuxCmd::Revoke { id } => Client::connect(&Domain::local()).and_then(|c| c.share_revoke(*id)),
        MuxCmd::Join { token, ssh, tls } => join(token, ssh.as_deref(), tls.as_ref(), &paths),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("termira: mux: {e}");
            ExitCode::from(EXIT_ERROR)
        }
    }
}

fn role(writable: bool) -> &'static str {
    if writable { "read-write" } else { "read-only" }
}

fn print_peers(peers: &[PeerInfo]) {
    if peers.is_empty() {
        eprintln!("[sharing] no guest attached");
    }
    for p in peers {
        eprintln!("[sharing] #{} {:?} {}on {} ({}) {}", p.id, p.name, if p.fingerprint.is_empty() { String::new() } else { format!("[{}] ", p.fingerprint) }, p.session, role(p.writable), if p.connected { "attached" } else { "disconnected, may resume" });
    }
}

fn peers() -> std::io::Result<()> {
    let (invites, peers) = Client::connect(&Domain::local())?.share_list()?;
    for i in &invites {
        println!("invite #{} session {} ({}) until {} {}", i.id, i.session, role(i.writable), i.expires, i.label);
    }
    for p in &peers {
        println!("guest  #{} {:?} {}session {} ({}) since {} until {} {}", p.id, p.name, if p.fingerprint.is_empty() { String::new() } else { format!("key {} ", p.fingerprint) }, p.session, role(p.writable), p.since, p.expires, if p.connected { "attached" } else { "disconnected" });
    }
    if invites.is_empty() && peers.is_empty() {
        eprintln!("no invite, no guest");
    }
    Ok(())
}

/// Host side: creates the invite, then asks about every join request until interrupted.
fn share(session: &str, writable: bool, ttl: u32, label: &str) -> std::io::Result<()> {
    let c = Client::connect(&Domain::local())?;
    c.share_watch()?;
    let inv = c.share_create(session, writable, ttl, label)?;
    eprintln!("Invite for session `{session}` ({}), valid {ttl} s. Anyone who has this secret can ask to join; you decide here.", role(writable));
    eprintln!("  same machine : termira mux join -   (secret read from stdin or $TERMIRA_JOIN_SECRET)");
    eprintln!("  over SSH     : termira mux join - --ssh HOST   (see docs/SHARING.md for a restricted SSH key)");
    eprintln!("Waiting for join requests (Ctrl+C stops asking; guests already accepted stay until they expire or you `revoke` them).");
    println!("{}", inv.token);
    let stdin = std::io::stdin();
    loop {
        match c.next_event(Duration::from_secs(1)) {
            Ok(Msg::ShareRequest { request, who, session, writable, label, fingerprint, note }) => {
                if !fingerprint.is_empty() {
                    eprintln!("\nguest key {fingerprint}");
                }
                if !note.is_empty() {
                    eprintln!("{note}");
                }
                eprint!("{:?} asks to join session `{session}` as {} {}. Allow? [y/N] ", who, role(writable), if label.is_empty() { String::new() } else { format!("({label})") });
                let _ = std::io::stderr().flush();
                let mut line = String::new();
                let _ = stdin.lock().read_line(&mut line);
                let allow = matches!(line.trim(), "y" | "Y" | "yes");
                c.share_answer(request, allow)?;
                eprintln!("{}", if allow { "accepted" } else { "refused" });
            }
            Ok(Msg::Shares { peers, .. }) => print_peers(&peers),
            Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => return Err(std::io::Error::new(std::io::ErrorKind::ConnectionAborted, "the daemon closed the connection")),
        }
    }
}

/// Puts the terminal in raw mode until dropped.
struct Raw(Option<libc::termios>);

impl Raw {
    fn enter() -> Raw {
        // SAFETY: termios calls on stdin with a zeroed struct that tcgetattr fills.
        unsafe {
            if libc::isatty(0) == 0 {
                return Raw(None);
            }
            let mut t: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(0, &mut t) != 0 {
                return Raw(None);
            }
            let old = t;
            libc::cfmakeraw(&mut t);
            libc::tcsetattr(0, libc::TCSANOW, &t);
            Raw(Some(old))
        }
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        if let Some(t) = &self.0 {
            // SAFETY: restores the attributes read in `enter`.
            unsafe { libc::tcsetattr(0, libc::TCSANOW, t) };
        }
    }
}

/// `-` reads the invite secret from `$TERMIRA_JOIN_SECRET`, else from one line of stdin: an argument shows in `ps`.
fn read_secret(arg: &str) -> std::io::Result<String> {
    if arg != "-" {
        eprintln!("Warning: a secret given as an argument is visible to other users in `ps`; prefer `termira mux join -`.");
        return Ok(arg.to_string());
    }
    if let Some(v) = std::env::var("TERMIRA_JOIN_SECRET").ok().filter(|v| !v.trim().is_empty()) {
        return Ok(v.trim().to_string());
    }
    eprint!("Invite secret: ");
    let mut l = String::new();
    std::io::stdin().read_line(&mut l)?;
    let l = l.trim().to_string();
    if l.is_empty() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "no secret given"));
    }
    Ok(l)
}

/// Guest side: shows the shared pane in this terminal; a read-write guest's keys go to the host's shell.
fn join(token: &str, ssh: Option<&str>, tls: Option<&TlsOpts>, paths: &Paths) -> std::io::Result<()> {
    let token = &read_secret(token)?;
    let domain = match (ssh, tls) {
        (Some(h), _) => Domain::Ssh(SshDomain::new(h)),
        (None, Some(o)) => tls_domain(o, paths, false)?,
        (None, None) => Domain::local(),
    };
    eprintln!("Waiting for the host to accept...");
    let connector: termira_mux::roam::Connector = Box::new(move |t| domain.connect_as_guest(t));
    let c = RoamClient::start(connector, token, RoamConfig::default())?;
    let (session, writable) = loop {
        match c.next_event(Duration::from_secs(60)) {
            Ok(RoamEvent::Msg(Msg::Granted { session, writable, .. })) => break (session, writable),
            Ok(RoamEvent::Refused(m)) => return Err(std::io::Error::other(m)),
            Ok(_) => {}
            Err(_) => return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "no answer")),
        }
    };
    let tree = c.client().ok_or_else(|| std::io::Error::other("disconnected"))?.tree(&session)?;
    let pane = tree.panes.iter().find(|p| !p.dead).or(tree.panes.first()).map(|p| p.id).ok_or_else(|| std::io::Error::other("empty session"))?;
    let snap = c.attach(pane, 0, 0, 0)?;
    eprintln!("Joined `{session}` as {} (Ctrl+] leaves). The pane is {}x{}.", role(writable), snap.cols, snap.rows);
    let out = std::io::stdout();
    out.lock().write_all(&snap.data)?;
    out.lock().flush()?;
    let c = Arc::new(c);
    let done = Arc::new(AtomicBool::new(false));
    let _raw = Raw::enter();
    {
        let (c, done) = (c.clone(), done.clone());
        std::thread::spawn(move || {
            let mut buf = [0u8; 1024];
            let mut stdin = std::io::stdin().lock();
            while let Ok(n) = stdin.read(&mut buf) {
                if n == 0 || buf[..n].contains(&0x1d) {
                    break;
                }
                if writable {
                    c.input(pane, &buf[..n]);
                }
            }
            done.store(true, Ordering::Release);
        });
    }
    while !done.load(Ordering::Acquire) {
        match c.next_event(Duration::from_millis(100)) {
            Ok(RoamEvent::Msg(Msg::Output { pane: p, data })) if p == pane => {
                let mut o = out.lock();
                o.write_all(&data)?;
                o.flush()?;
            }
            Ok(RoamEvent::Msg(Msg::PaneExit { .. })) => break,
            Ok(RoamEvent::Resumed { snapshots }) => {
                let mut o = out.lock();
                for s in snapshots.iter().filter(|s| s.pane == pane) {
                    o.write_all(&s.data)?;
                }
                o.flush()?;
            }
            Ok(RoamEvent::Lost) => eprint!("\r\n[connection lost, reconnecting]\r\n"),
            Ok(RoamEvent::Refused(m)) => return Err(std::io::Error::other(format!("access ended: {m}"))),
            _ => {}
        }
    }
    Ok(())
}
