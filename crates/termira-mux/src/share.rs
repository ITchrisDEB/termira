//! Collaborative session sharing: invites, guests, host consent, expiry, revocation.
//!
//! The owner (a connection that presented the daemon token) creates an *invite*: a random
//! 256-bit secret bound to one session and one role (read-only viewer or read-write), valid
//! for a short time and usable once. A guest connects with that secret in `Hello`; the daemon
//! then asks every *watcher* (an owner connection that sent `ShareWatch`, typically the UI)
//! for an explicit decision. With no watcher, or no answer in time, the guest is refused:
//! there is no silent sharing. See `docs/SHARING.md` for the threat model.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::daemon::now;
use crate::paths::token_eq;
use crate::proto::{InviteInfo, PeerInfo};

/// How long a guest that lost its connection can resume without a new consent prompt.
pub const RESUME_GRACE: Duration = Duration::from_secs(300);
/// Prefix of a resume secret in `Hello`.
pub const RESUME_PREFIX: &str = "resume:";
/// Maximum number of consent prompts waiting at the same time.
const MAX_PENDING: usize = 8;

/// Limits and switches (from the `general.share*` options).
#[derive(Debug, Clone)]
pub struct ShareConfig {
    pub enabled: bool,
    /// Longest validity of an invite and of a guest session, in seconds.
    pub max_ttl: u32,
    /// Guests (connected or resumable) at the same time.
    pub max_guests: u32,
    /// How long the host has to answer, in seconds.
    pub consent_timeout: u32,
    /// History lines a guest receives in a snapshot, beyond the visible screen.
    pub history_lines: u32,
}

impl Default for ShareConfig {
    fn default() -> Self {
        ShareConfig { enabled: false, max_ttl: 3600, max_guests: 4, consent_timeout: 30, history_lines: 0 }
    }
}

/// What a guest connection may do.
#[derive(Debug, Clone)]
pub struct Grant {
    pub peer: u64,
    pub session: String,
    pub writable: bool,
}

struct Invite {
    info: InviteInfo,
    token: String,
    deadline: Instant,
}

struct Peer {
    info: PeerInfo,
    resume: String,
    deadline: Instant,
    conn: Option<u64>,
    gone_since: Option<Instant>,
}

struct Pending {
    tx: Sender<bool>,
}

#[derive(Default)]
struct Inner {
    next_id: u64,
    invites: Vec<Invite>,
    peers: Vec<Peer>,
    pending: HashMap<u64, Pending>,
    watchers: HashSet<u64>,
    /// Client connection -> peer.
    conns: HashMap<u64, u64>,
}

#[derive(Default)]
pub struct Shares {
    inner: Mutex<Inner>,
}

/// Outcome of a consent request.
pub enum Consent {
    Granted { grant: Grant, resume: String, expires: u64 },
    Denied(String),
}

fn random_hex() -> std::io::Result<String> {
    crate::paths::generate_token()
}

/// Strips control characters (terminal escapes) and bounds the length of a text that comes from
/// a guest before it is shown to the host.
pub fn sanitize(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}

impl Shares {
    pub fn watch(&self, client: u64) {
        self.inner.lock().unwrap().watchers.insert(client);
    }

    pub fn grant_of(&self, client: u64) -> Option<Grant> {
        let g = self.inner.lock().unwrap();
        let pid = *g.conns.get(&client)?;
        let p = g.peers.iter().find(|p| p.info.id == pid)?;
        Some(Grant { peer: pid, session: p.info.session.clone(), writable: p.info.writable })
    }

    /// Session a connection is limited to (`None` for an owner).
    pub fn session_of_client(&self, client: u64) -> Option<String> {
        self.grant_of(client).map(|g| g.session)
    }

    pub fn create_invite(&self, cfg: &ShareConfig, session: &str, writable: bool, ttl: u32, label: &str) -> Result<InviteInfo, String> {
        if !cfg.enabled {
            return Err("sharing is disabled (set `general.share = true`)".into());
        }
        let ttl = ttl.clamp(1, cfg.max_ttl.max(1));
        let token = random_hex().map_err(|e| e.to_string())?;
        let mut g = self.inner.lock().unwrap();
        g.next_id += 1;
        let info = InviteInfo {
            id: g.next_id,
            session: session.to_string(),
            writable,
            label: sanitize(label, 64),
            expires: now() + ttl as u64,
            token: token.clone(),
        };
        g.invites.push(Invite { info: info.clone(), token, deadline: Instant::now() + Duration::from_secs(ttl as u64) });
        Ok(info)
    }

    /// Consumes the invite that matches `token` (single use, even if the host then refuses).
    fn take_invite(&self, token: &str) -> Option<InviteInfo> {
        let mut g = self.inner.lock().unwrap();
        let t = Instant::now();
        g.invites.retain(|i| i.deadline > t);
        let mut found = None;
        for (n, i) in g.invites.iter().enumerate() {
            // No early exit: constant work whatever the position of the match.
            if token_eq(token, &i.token) {
                found = Some(n);
            }
        }
        found.map(|n| g.invites.remove(n).info)
    }

    /// Asks the watchers. `send` delivers the prompt frame to the watchers and returns how many
    /// received it. Blocks until the answer, the timeout or the end of the guest.
    pub fn request_consent(
        &self,
        cfg: &ShareConfig,
        token: &str,
        guest_name: &str,
        client: u64,
        fingerprint: &str,
        send: impl FnOnce(&[u64], u64, &InviteInfo, &str) -> usize,
    ) -> Consent {
        if !cfg.enabled {
            return Consent::Denied("sharing is disabled".into());
        }
        let Some(inv) = self.take_invite(token) else { return Consent::Denied("invite rejected".into()) };
        let (req, rx, watchers) = {
            let mut g = self.inner.lock().unwrap();
            if g.peers.len() + g.pending.len() >= cfg.max_guests as usize {
                return Consent::Denied("too many guests".into());
            }
            if g.pending.len() >= MAX_PENDING {
                return Consent::Denied("too many pending requests".into());
            }
            g.next_id += 1;
            let req = g.next_id;
            let (tx, rx) = channel();
            g.pending.insert(req, Pending { tx });
            (req, rx, g.watchers.iter().copied().collect::<Vec<_>>())
        };
        let name = sanitize(guest_name, 64);
        let delivered = send(&watchers, req, &inv, &name);
        let answer = if delivered == 0 { Err("no host is available to approve") } else { rx.recv_timeout(Duration::from_secs(cfg.consent_timeout.max(1) as u64)).map_err(|_| "the host did not answer") };
        self.inner.lock().unwrap().pending.remove(&req);
        match answer {
            Ok(true) => {
                let Ok(resume) = random_hex() else { return Consent::Denied("no randomness".into()) };
                let mut g = self.inner.lock().unwrap();
                g.next_id += 1;
                let id = g.next_id;
                // The guest session ends when the invite would have: the TTL bounds the access.
                let remaining = inv.expires.saturating_sub(now());
                let deadline = Instant::now() + Duration::from_secs(remaining);
                let info = PeerInfo { id, name, session: inv.session.clone(), writable: inv.writable, since: now(), expires: inv.expires, connected: true, fingerprint: sanitize(fingerprint, 128) };
                g.peers.push(Peer { info, resume: resume.clone(), deadline, conn: Some(client), gone_since: None });
                g.conns.insert(client, id);
                Consent::Granted { grant: Grant { peer: id, session: inv.session, writable: inv.writable }, resume, expires: inv.expires }
            }
            Ok(false) => Consent::Denied("the host declined".into()),
            Err(m) => Consent::Denied(m.into()),
        }
    }

    /// The host's decision. False if the request is unknown (already answered or expired).
    pub fn answer(&self, request: u64, allow: bool) -> bool {
        match self.inner.lock().unwrap().pending.remove(&request) {
            Some(p) => p.tx.send(allow).is_ok(),
            None => false,
        }
    }

    /// Resumption of a guest that already had the host's consent. Returns the previous connection, if any.
    pub fn resume(&self, secret: &str, client: u64) -> Option<(Grant, u64, Option<u64>)> {
        let mut g = self.inner.lock().unwrap();
        let t = Instant::now();
        let mut found = None;
        for (n, p) in g.peers.iter().enumerate() {
            if token_eq(secret, &p.resume) && p.deadline > t {
                found = Some(n);
            }
        }
        let n = found?;
        let old = g.peers[n].conn.replace(client);
        g.peers[n].gone_since = None;
        g.peers[n].info.connected = true;
        let (id, expires, grant) = (g.peers[n].info.id, g.peers[n].info.expires, Grant { peer: g.peers[n].info.id, session: g.peers[n].info.session.clone(), writable: g.peers[n].info.writable });
        if let Some(o) = old {
            g.conns.remove(&o);
        }
        g.conns.insert(client, id);
        Some((grant, expires, old))
    }

    pub fn resume_secret(&self, peer: u64) -> Option<String> {
        self.inner.lock().unwrap().peers.iter().find(|p| p.info.id == peer).map(|p| p.resume.clone())
    }

    /// A connection ends: its guest becomes resumable for a grace period.
    pub fn on_disconnect(&self, client: u64) -> bool {
        let mut g = self.inner.lock().unwrap();
        g.watchers.remove(&client);
        let mut changed = false;
        if let Some(pid) = g.conns.remove(&client) {
            if let Some(p) = g.peers.iter_mut().find(|p| p.info.id == pid && p.conn == Some(client)) {
                p.conn = None;
                p.gone_since = Some(Instant::now());
                p.info.connected = false;
                changed = true;
            }
        }
        changed
    }

    /// Removes an invite or a guest. Returns the connection to close, and whether something existed.
    pub fn revoke(&self, id: u64) -> (bool, Option<u64>) {
        let mut g = self.inner.lock().unwrap();
        let before = g.invites.len();
        g.invites.retain(|i| i.info.id != id);
        if g.invites.len() != before {
            return (true, None);
        }
        if let Some(n) = g.peers.iter().position(|p| p.info.id == id) {
            let p = g.peers.remove(n);
            if let Some(c) = p.conn {
                g.conns.remove(&c);
            }
            return (true, p.conn);
        }
        (false, None)
    }

    /// Drops expired invites and guests. Returns the connections to close.
    /// A session ended: its guests lose their access (a new session with the same name is not theirs).
    pub fn revoke_session(&self, session: &str) -> Vec<u64> {
        let mut g = self.inner.lock().unwrap();
        let mut close = vec![];
        g.invites.retain(|i| i.info.session != session);
        g.peers.retain(|p| {
            let hit = p.info.session == session;
            if hit {
                close.extend(p.conn);
            }
            !hit
        });
        for c in &close {
            g.conns.remove(c);
        }
        close
    }

    pub fn sweep(&self) -> (Vec<u64>, bool) {
        let mut g = self.inner.lock().unwrap();
        let t = Instant::now();
        g.invites.retain(|i| i.deadline > t);
        let mut close = vec![];
        let mut changed = false;
        g.peers.retain(|p| {
            let dead = p.deadline <= t || p.gone_since.is_some_and(|s| t.duration_since(s) > RESUME_GRACE);
            if dead {
                if let Some(c) = p.conn {
                    close.push(c);
                }
                changed = true;
            }
            !dead
        });
        for c in &close {
            g.conns.remove(c);
        }
        (close, changed)
    }

    pub fn snapshot(&self) -> (Vec<InviteInfo>, Vec<PeerInfo>) {
        let g = self.inner.lock().unwrap();
        // The token is a secret: it is only returned when the invite is created.
        (g.invites.iter().map(|i| InviteInfo { token: String::new(), ..i.info.clone() }).collect(), g.peers.iter().map(|p| p.info.clone()).collect())
    }

    pub fn watchers(&self) -> Vec<u64> {
        self.inner.lock().unwrap().watchers.iter().copied().collect()
    }

    pub fn conn_of_peer(&self, peer: u64) -> Option<u64> {
        self.inner.lock().unwrap().peers.iter().find(|p| p.info.id == peer).and_then(|p| p.conn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> ShareConfig {
        ShareConfig { enabled: true, consent_timeout: 1, ..ShareConfig::default() }
    }

    #[test]
    fn invite_desactive_par_defaut() {
        let s = Shares::default();
        assert!(s.create_invite(&ShareConfig::default(), "a", false, 60, "").is_err());
    }

    #[test]
    fn invite_usage_unique_et_sans_hote() {
        let s = Shares::default();
        let inv = s.create_invite(&cfg(), "a", false, 60, "x\x1b[31m").unwrap();
        assert!(!inv.label.contains('\x1b'));
        // No watcher: refused, and the invite is burned.
        let r = s.request_consent(&cfg(), &inv.token, "g", 7, "", |_, _, _, _| 0);
        assert!(matches!(r, Consent::Denied(_)));
        let r = s.request_consent(&cfg(), &inv.token, "g", 7, "", |_, _, _, _| 1);
        assert!(matches!(r, Consent::Denied(m) if m.contains("rejected")));
    }

    #[test]
    fn expiration_et_listing_sans_secret() {
        let s = Shares::default();
        let inv = s.create_invite(&cfg(), "a", true, 1, "").unwrap();
        let (l, _) = s.snapshot();
        assert_eq!(l.len(), 1);
        assert!(l[0].token.is_empty());
        std::thread::sleep(Duration::from_millis(1100));
        s.sweep();
        assert!(s.snapshot().0.is_empty());
        assert!(matches!(s.request_consent(&cfg(), &inv.token, "g", 1, "", |_, _, _, _| 1), Consent::Denied(_)));
    }

    #[test]
    fn nettoyage_des_noms() {
        assert_eq!(sanitize("a\x1b]0;x\x07b\n", 10), "a]0;xb");
        assert_eq!(sanitize("abcdef", 3), "abc");
    }
}
