//! A client connection on the daemon side: handshake (peer, magic, version, token), then a
//! request/response loop. Any malformed input closes the connection cleanly, without a panic.
// `Msg` is the error reply of every handler; `ShareRequest` made it larger than clippy likes. Boxing it would touch every handler for no gain.
#![allow(clippy::result_large_err)]


use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::Ordering;
use std::sync::mpsc::sync_channel;
use std::sync::Arc;
use std::time::Duration;

use crate::codec::{read_frame, MAX_FRAME, MAX_PREAUTH_FRAME};
use crate::daemon::{now, Inner};
use crate::pane::{ClientHandle, Pane};
use crate::paths::token_eq;
use crate::proto::{negotiate, ErrCode, LayoutOp, Msg, Request, SpawnSpec};
use crate::share::{Consent, Grant, RESUME_PREFIX};
use crate::state::SessionNode;

/// Send-queue size per client (in frames).
const QUEUE: usize = 1024;

/// UID of the process at the other end of the socket (SO_PEERCRED).
#[cfg(not(any(target_os = "macos", target_os = "freebsd")))]
fn peer_uid(s: &UnixStream) -> io::Result<u32> {
    use std::os::fd::AsRawFd;
    let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: getsockopt writes at most `len` bytes into `cred`, which is valid for the call.
    let r = unsafe { libc::getsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, &mut cred as *mut _ as *mut libc::c_void, &mut len) };
    if r != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(cred.uid)
}

/// UID of the peer on macOS and FreeBSD: `getpeereid`.
#[cfg(any(target_os = "macos", target_os = "freebsd"))]
fn peer_uid(s: &UnixStream) -> io::Result<u32> {
    use std::os::fd::AsRawFd;
    let (mut uid, mut gid): (libc::uid_t, libc::gid_t) = (0, 0);
    // SAFETY: getpeereid writes one uid and one gid through valid pointers.
    if unsafe { libc::getpeereid(s.as_raw_fd(), &mut uid, &mut gid) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(uid)
}

fn reply(h: &ClientHandle, req: u32, m: Msg) {
    h.send(m.to_frame(req));
}

pub(crate) fn serve(inner: Arc<Inner>, stream: UnixStream) {
    let _ = serve_inner(&inner, stream);
}

fn serve_inner(inner: &Arc<Inner>, stream: UnixStream) -> io::Result<()> {
    // SAFETY: getuid has no preconditions.
    if peer_uid(&stream)? != unsafe { libc::getuid() } {
        return Ok(());
    }
    let mut rd = stream.try_clone()?;
    let mut wr = stream.try_clone()?;
    let closer = Arc::new(stream);
    let (tx, rx) = sync_channel::<Vec<u8>>(QUEUE);
    let id = inner.next_client.fetch_add(1, Ordering::Relaxed);
    let me = ClientHandle::new(id, tx, closer.clone());
    std::thread::Builder::new().name(format!("mux-write-{id}")).spawn(move || {
        while let Ok(f) = rx.recv() {
            if wr.write_all(&f).is_err() {
                break;
            }
        }
        let _ = wr.shutdown(std::net::Shutdown::Both);
    })?;

    // Handshake: short timeout and tiny frames until the client is authenticated.
    closer.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut hello = read_frame(&mut rd, MAX_PREAUTH_FRAME)?;
    // A trusted proxy may put the verified certificate fingerprint of the peer in front of `Hello`.
    let mut attested = String::new();
    if let Ok(Request::Attest { fingerprint }) = Request::decode(&hello) {
        attested = crate::share::sanitize(&fingerprint, 128);
        hello = read_frame(&mut rd, MAX_PREAUTH_FRAME)?;
    }
    let (min, max, token, client_name) = match Request::decode(&hello) {
        Ok(Request::Hello { min, max, token, client }) => (min, max, token, client),
        Ok(_) => {
            reply(&me, hello.req, Msg::err(ErrCode::Auth, "Hello expected first"));
            return Ok(());
        }
        Err(e) => {
            reply(&me, hello.req, Msg::err(ErrCode::Malformed, e.to_string()));
            return Ok(());
        }
    };
    let Some(version) = negotiate(min, max) else {
        reply(&me, hello.req, Msg::err(ErrCode::Version, format!("server versions: {}..{}", crate::proto::VERSION_MIN, crate::proto::VERSION_MAX)));
        return Ok(());
    };
    let hello_ok = Msg::HelloOk { version, server: format!("termira-mux {}", env!("CARGO_PKG_VERSION")) };
    let mut guest: Option<Grant> = None;
    let mut granted: Option<Msg> = None;
    if token_eq(&token, &inner.token) {
        // Owner.
    } else if let Some(secret) = token.strip_prefix(RESUME_PREFIX).filter(|_| inner.cfg.share.enabled) {
        match inner.share.resume(secret, id) {
            Some((g, expires, old)) => {
                if let Some(c) = old.and_then(|o| inner.clients.lock().unwrap().get(&o).cloned()) {
                    c.close();
                }
                granted = Some(Msg::Granted { peer: g.peer, session: g.session.clone(), writable: g.writable, resume: secret.to_string(), expires });
                guest = Some(g);
            }
            None => {
                reply(&me, hello.req, Msg::err(ErrCode::Auth, "token rejected"));
                return Ok(());
            }
        }
    } else {
        // Invite: the host decides. The wait is bounded by `consent_timeout`.
        let who = client_name;
        let guests_file = crate::guests::guests_path(&crate::tls::tls_dir(&inner.cfg.paths));
        let note = crate::guests::note_for(&crate::guests::load(&guests_file).unwrap_or_default(), &attested, &who);
        let outcome = inner.share.request_consent(&inner.cfg.share, &token, &who, id, &attested, |watchers, request, inv, name| {
            let f = Msg::ShareRequest { request, who: name.to_string(), session: inv.session.clone(), writable: inv.writable, label: inv.label.clone(), fingerprint: attested.clone(), note: note.clone() }.to_frame(0);
            let clients = inner.clients.lock().unwrap();
            watchers.iter().filter(|w| clients.get(w).is_some_and(|c| c.send(f.clone()))).count()
        });
        match outcome {
            Consent::Granted { grant, resume, expires } => {
                let _ = crate::guests::remember(&guests_file, &attested, &who, now());
                granted = Some(Msg::Granted { peer: grant.peer, session: grant.session.clone(), writable: grant.writable, resume, expires });
                guest = Some(grant);
            }
            Consent::Denied(m) => {
                let (code, m) = if m == "invite rejected" || m == "sharing is disabled" { (ErrCode::Auth, "token rejected".to_string()) } else { (ErrCode::Forbidden, m) };
                reply(&me, hello.req, Msg::err(code, m));
                return Ok(());
            }
        }
    }
    closer.set_read_timeout(None)?;
    reply(&me, hello.req, hello_ok);
    inner.clients.lock().unwrap().insert(id, me.clone());
    if let Some(g) = granted {
        reply(&me, 0, g);
        inner.notify_shares();
    }

    loop {
        let f = match read_frame(&mut rd, MAX_FRAME) {
            Ok(f) => f,
            Err(e) => {
                if e.kind() == io::ErrorKind::InvalidData {
                    reply(&me, 0, Msg::err(ErrCode::Malformed, e.to_string()));
                }
                break;
            }
        };
        match Request::decode(&f) {
            Ok(mut req) => {
                let mut replied = false;
                let r = match guest.as_ref().map(|g| guest_gate(inner, g, &mut req)) {
                    Some(Err(m)) => m,
                    _ => handle(inner, &me, guest.as_ref(), f.req, req, &mut replied),
                };
                if f.req != 0 && !replied {
                    reply(&me, f.req, r);
                } else if let Msg::Err { .. } = r {
                    // Request with no reply (Input): the error is ignored.
                }
            }
            Err(e) => {
                reply(&me, f.req, Msg::err(ErrCode::Malformed, e.to_string()));
                break;
            }
        }
        if inner.stop.load(Ordering::Acquire) {
            break;
        }
    }
    inner.remove_client(id);
    me.close();
    Ok(())
}

pub(crate) fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 64 && n.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) && !n.starts_with('.')
}

fn find_pane(inner: &Inner, id: u64) -> Result<Arc<Pane>, Msg> {
    inner.state.lock().unwrap().panes.get(&id).cloned().ok_or_else(|| Msg::err(ErrCode::NotFound, format!("unknown pane {id}")))
}

/// Starts a pane and registers it; `place` inserts it into the tree under the state lock.
fn spawn_into(
    inner: &Arc<Inner>,
    spec: &SpawnSpec,
    place: impl FnOnce(&mut crate::daemon::State, u64) -> Result<String, Msg>,
) -> Msg {
    let id = inner.alloc_pane();
    let pane = match Pane::spawn(id, spec, inner.cfg.scrollback, None, inner.exit_hook()) {
        Ok(p) => p,
        Err(e) => return Msg::err(ErrCode::Io, format!("cannot start: {e}")),
    };
    let placed = {
        let mut st = inner.state.lock().unwrap();
        match place(&mut st, id) {
            Ok(s) => {
                st.panes.insert(id, pane.clone());
                Ok(s)
            }
            Err(m) => Err(m),
        }
    };
    match placed {
        Ok(session) => {
            inner.notify_tree(&session);
            Msg::Created { pane: id }
        }
        Err(m) => {
            pane.kill();
            m
        }
    }
}

fn close_clients(inner: &Inner, ids: Vec<u64>) {
    let clients = inner.clients.lock().unwrap();
    for id in ids {
        if let Some(c) = clients.get(&id) {
            c.close();
        }
    }
}

/// What a guest may ask for: attach, detach, input (read-write only) on the panes of its session.
/// Everything else is refused. Mutates `Attach` so that a guest never resizes a pane or pulls the history.
fn guest_gate(inner: &Arc<Inner>, g: &Grant, req: &mut Request) -> Result<(), Msg> {
    let forbidden = |m: &str| Msg::err(ErrCode::Forbidden, m);
    let in_session = |pane: u64| inner.session_of(pane).as_deref() == Some(g.session.as_str());
    match req {
        Request::Ping | Request::ListSessions => Ok(()),
        Request::GetTree { session } if *session == g.session => Ok(()),
        Request::GetTree { .. } => Err(not_found("session")),
        Request::Detach { .. } => Ok(()),
        Request::Attach { pane, cols, rows, max_lines } => {
            if !in_session(*pane) {
                return Err(forbidden("pane outside the shared session"));
            }
            (*cols, *rows) = (0, 0);
            *max_lines = (*max_lines).min(inner.cfg.share.history_lines);
            Ok(())
        }
        Request::Input { pane, .. } => {
            if !g.writable {
                Err(forbidden("read-only guest"))
            } else if !in_session(*pane) {
                Err(forbidden("pane outside the shared session"))
            } else {
                Ok(())
            }
        }
        _ => Err(forbidden("not allowed for a guest")),
    }
}

fn not_found(what: &str) -> Msg {
    Msg::err(ErrCode::NotFound, format!("{what} not found"))
}

fn handle(inner: &Arc<Inner>, me: &ClientHandle, guest: Option<&Grant>, req: u32, r: Request, replied: &mut bool) -> Msg {
    match r {
        Request::Hello { .. } => Msg::err(ErrCode::Invalid, "Hello already received"),
        Request::Attest { .. } => Msg::err(ErrCode::Invalid, "Attest is only valid before Hello"),
        Request::Ping => Msg::Pong,
        Request::ListSessions => Msg::Sessions(inner.list().into_iter().filter(|s| guest.is_none_or(|g| g.session == s.name)).collect()),
        Request::GetTree { session } => match inner.tree(&session) {
            Some(t) => Msg::Tree(serde_json::to_string(&t).unwrap_or_default()),
            None => not_found("session"),
        },
        Request::CreateSession { name, spawn } => {
            if !valid_name(&name) {
                return Msg::err(ErrCode::Invalid, "invalid session name");
            }
            spawn_into(inner, &spawn, |st, id| {
                if st.sessions.contains_key(&name) {
                    return Err(Msg::err(ErrCode::Exists, "the session already exists"));
                }
                st.sessions.insert(name.clone(), SessionNode::new(&name, now(), id));
                Ok(name.clone())
            })
        }
        Request::NewWindow { session, spawn } => spawn_into(inner, &spawn, |st, id| {
            st.sessions.get_mut(&session).ok_or_else(|| not_found("session"))?.new_window(id);
            Ok(session.clone())
        }),
        Request::NewTab { session, window, spawn } => spawn_into(inner, &spawn, |st, id| {
            let s = st.sessions.get_mut(&session).ok_or_else(|| not_found("session"))?;
            if s.new_tab(window as usize, id) { Ok(session.clone()) } else { Err(not_found("window")) }
        }),
        Request::Split { pane, vertical, spawn } => spawn_into(inner, &spawn, |st, id| {
            let s = st.sessions.values_mut().find(|s| s.contains(pane)).ok_or_else(|| not_found("pane"))?;
            if s.split(pane, vertical, id) { Ok(s.name.clone()) } else { Err(not_found("pane")) }
        }),
        Request::KillPane { pane } => {
            let p = match find_pane(inner, pane) {
                Ok(p) => p,
                Err(m) => return m,
            };
            if let Some(s) = inner.remove_pane(pane) {
                inner.notify_tree(&s);
            }
            p.kill();
            Msg::Ok
        }
        Request::KillSession { name } => {
            let ids = match inner.state.lock().unwrap().sessions.get(&name) {
                Some(s) => s.panes(),
                None => return not_found("session"),
            };
            for id in ids {
                let p = inner.state.lock().unwrap().panes.get(&id).cloned();
                inner.remove_pane(id);
                if let Some(p) = p {
                    p.kill();
                }
            }
            inner.notify_tree(&name);
            close_clients(inner, inner.share.revoke_session(&name));
            inner.notify_shares();
            Msg::Ok
        }
        Request::FocusPane { pane } => {
            let ok = inner.state.lock().unwrap().sessions.values_mut().find(|s| s.contains(pane)).map(|s| (s.focus_pane(pane), s.name.clone()));
            match ok {
                Some((true, name)) => {
                    inner.notify_tree(&name);
                    Msg::Ok
                }
                _ => not_found("pane"),
            }
        }
        Request::SelectTab { session, window, tab } => {
            let ok = inner.state.lock().unwrap().sessions.get_mut(&session).map(|s| s.select_tab(window as usize, tab as usize));
            match ok {
                Some(true) => {
                    inner.notify_tree(&session);
                    Msg::Ok
                }
                Some(false) => not_found("tab"),
                None => not_found("session"),
            }
        }
        Request::Layout { session, window, op } => {
            if let LayoutOp::MovePane { pane, tab, vertical } = op {
                let (m, gone) = crate::reparent::move_pane(inner, &session, window, pane, tab, vertical);
                if let Some(n) = gone {
                    close_clients(inner, inner.share.revoke_session(&n));
                    inner.notify_shares();
                }
                return m;
            }
            if let LayoutOp::CloseTab { tab } = op {
                // Closing a tab kills its panes; the tree follows through `remove_pane`.
                let ids = {
                    let st = inner.state.lock().unwrap();
                    let Some(s) = st.sessions.get(&session) else { return not_found("session") };
                    match s.windows.get(window as usize).and_then(|w| w.tabs.get(tab as usize)) {
                        Some(t) => t.panes(),
                        None => return not_found("tab"),
                    }
                };
                for id in ids {
                    let p = inner.state.lock().unwrap().panes.get(&id).cloned();
                    inner.remove_pane(id);
                    if let Some(p) = p {
                        p.kill();
                    }
                }
                inner.notify_tree(&session);
                return Msg::Ok;
            }
            let res = inner.state.lock().unwrap().sessions.get_mut(&session).map(|s| s.layout(window as usize, &op));
            match res {
                Some(Ok(_)) => {
                    inner.notify_tree(&session);
                    Msg::Ok
                }
                Some(Err(what)) => not_found(what),
                None => not_found("session"),
            }
        }
        Request::Attach { pane, cols, rows, max_lines } => {
            let p = match find_pane(inner, pane) {
                Ok(p) => p,
                Err(m) => return m,
            };
            if cols > 0 && rows > 0 && !p.is_dead() {
                p.resize(cols, rows, 8, 16);
            }
            // The reply (snapshot) is sent by `attach`, under the pane lock.
            *replied = true;
            if p.attach(me, req, max_lines as usize) {
                // Snapshot already sent: nothing to add.
                Msg::Ok
            } else {
                Msg::err(ErrCode::Overloaded, "client trop lent")
            }
        }
        Request::Detach { pane } => {
            if let Ok(p) = find_pane(inner, pane) {
                p.detach(me.id);
            }
            Msg::Ok
        }
        Request::Input { pane, data } => match find_pane(inner, pane) {
            Ok(p) => match p.input(&data) {
                Ok(()) => Msg::Ok,
                Err(_) => Msg::err(ErrCode::Dead, "pane exited"),
            },
            Err(m) => m,
        },
        Request::Resize { pane, cols, rows, cell_w, cell_h } => match find_pane(inner, pane) {
            Ok(p) => {
                p.resize(cols, rows, cell_w, cell_h);
                Msg::Ok
            }
            Err(m) => m,
        },
        Request::Respawn { pane, mut spawn } => {
            let old = match find_pane(inner, pane) {
                Ok(p) => p,
                Err(m) => return m,
            };
            if !old.is_dead() {
                return Msg::err(ErrCode::Invalid, "the pane is alive");
            }
            let info = old.info();
            if spawn.argv.is_empty() {
                spawn.argv = info.argv.clone();
            }
            if spawn.cwd.is_none() {
                spawn.cwd = info.cwd.clone();
            }
            let hist = old.snapshot(usize::MAX).data;
            match Pane::spawn(pane, &spawn, inner.cfg.scrollback, Some(&hist), inner.exit_hook()) {
                Ok(np) => {
                    inner.state.lock().unwrap().panes.insert(pane, np);
                    if let Some(s) = inner.session_of(pane) {
                        inner.notify_tree(&s);
                    }
                    Msg::Ok
                }
                Err(e) => Msg::err(ErrCode::Io, format!("cannot start: {e}")),
            }
        }
        Request::SaveNow => match inner.save() {
            Ok(()) => Msg::Ok,
            Err(e) => Msg::err(ErrCode::Io, e.to_string()),
        },
        Request::ShareCreate { session, writable, ttl_secs, label } => {
            if inner.tree(&session).is_none() {
                return not_found("session");
            }
            match inner.share.create_invite(&inner.cfg.share, &session, writable, ttl_secs, &label) {
                Ok(i) => {
                    inner.notify_shares();
                    Msg::ShareInvite(i)
                }
                Err(m) => Msg::err(ErrCode::Forbidden, m),
            }
        }
        Request::ShareWatch => {
            inner.share.watch(me.id);
            Msg::Ok
        }
        Request::ShareList => {
            let (invites, peers) = inner.share.snapshot();
            Msg::Shares { invites, peers }
        }
        Request::ShareRevoke { id } => {
            let (found, conn) = inner.share.revoke(id);
            close_clients(inner, conn.into_iter().collect());
            inner.notify_shares();
            if found { Msg::Ok } else { not_found("invite or guest") }
        }
        Request::ShareAnswer { request, allow } => {
            if inner.share.answer(request, allow) { Msg::Ok } else { not_found("request") }
        }
        Request::Shutdown => {
            let inner = inner.clone();
            std::thread::spawn(move || crate::daemon::shutdown(&inner));
            Msg::Ok
        }
    }
}
