//! Multiplexer protocol messages (version 1): client requests, server replies and
//! events, version negotiation.

use crate::codec::{Dec, Enc, Frame, ProtoError, MAX_ITEMS};

/// Pane identifier, global to the daemon.
pub type PaneId = u64;

pub const MAGIC: &[u8; 4] = b"TRMX";
pub const VERSION_MIN: u16 = 1;
pub const VERSION_MAX: u16 = 1;

/// Chosen version: the highest in common, or `None` if the ranges do not overlap.
pub fn negotiate(client_min: u16, client_max: u16) -> Option<u16> {
    let hi = client_max.min(VERSION_MAX);
    let lo = client_min.max(VERSION_MIN);
    (client_min <= client_max && lo <= hi).then_some(hi)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum ErrCode {
    Malformed = 1,
    Auth = 2,
    Version = 3,
    NotFound = 4,
    Exists = 5,
    Dead = 6,
    Io = 7,
    Unsupported = 8,
    Invalid = 9,
    Overloaded = 10,
    /// The connection is a guest and this is outside its grant.
    Forbidden = 11,
}

impl ErrCode {
    pub fn from_u16(v: u16) -> ErrCode {
        match v {
            1 => ErrCode::Malformed,
            2 => ErrCode::Auth,
            3 => ErrCode::Version,
            4 => ErrCode::NotFound,
            5 => ErrCode::Exists,
            6 => ErrCode::Dead,
            7 => ErrCode::Io,
            8 => ErrCode::Unsupported,
            10 => ErrCode::Overloaded,
            11 => ErrCode::Forbidden,
            _ => ErrCode::Invalid,
        }
    }
}

/// How to start the process of a new pane (empty argv = the user's shell).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SpawnSpec {
    pub argv: Vec<String>,
    pub cwd: Option<String>,
    pub env: Vec<(String, String)>,
    pub cols: u16,
    pub rows: u16,
}

impl SpawnSpec {
    fn enc(&self, e: &mut Enc) {
        e.u32(self.argv.len() as u32);
        for a in &self.argv {
            e.str(a);
        }
        e.opt_str(&self.cwd);
        e.u32(self.env.len() as u32);
        for (k, v) in &self.env {
            e.str(k).str(v);
        }
        e.u16(self.cols).u16(self.rows);
    }
    fn dec(d: &mut Dec) -> Result<SpawnSpec, ProtoError> {
        let n = d.count()?;
        let argv = (0..n).map(|_| d.str()).collect::<Result<Vec<_>, _>>()?;
        let cwd = d.opt_str()?;
        let n = d.count()?;
        let env = (0..n).map(|_| Ok((d.str()?, d.str()?))).collect::<Result<Vec<_>, ProtoError>>()?;
        Ok(SpawnSpec { argv, cwd, env, cols: d.u16()?, rows: d.u16()? })
    }
}

/// Operation on the layout of one window (tabs and splits), applied by the daemon with `termira_layout`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayoutOp {
    /// Divider at `path` (false = first child, true = second) gets `permille / 1000` of the space.
    SetRatio { tab: u32, path: Vec<bool>, permille: u16 },
    Equalize { tab: u32 },
    /// Flips the orientation of the split containing the pane.
    Rotate { pane: PaneId },
    Swap { a: PaneId, b: PaneId },
    /// Zoom of the tab's focused pane.
    ToggleZoom { tab: u32 },
    /// Panes of the closed tab are killed.
    CloseTab { tab: u32 },
    MoveTab { forward: bool },
    /// Moves `pane` (of any session) into tab `tab` of window `window` of the request's session, splitting that tab's focused pane
    /// (`NEW_TAB`: a new last tab). A session that does not exist is created with the pane as its only one (window 0, `NEW_TAB`).
    /// The pane keeps its shell and its history; the tab or session it leaves disappears if it was the last pane.
    MovePane { pane: PaneId, tab: u32, vertical: bool },
    /// Replaces the split tree of a tab by `items` (preorder, see [`TreeItem`]); the pane set must be the tab's exactly.
    SetTree { tab: u32, items: Vec<TreeItem> },
}

/// `LayoutOp::MovePane::tab` for a new tab.
pub const NEW_TAB: u32 = u32::MAX;

/// A node of a split tree in preorder: a pane, or a split followed by its two children. Ratios are in permille (exact on the wire).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeItem {
    Pane(PaneId),
    Split { vertical: bool, permille: u16 },
}

impl LayoutOp {
    fn enc(&self, e: &mut Enc) {
        match self {
            LayoutOp::SetRatio { tab, path, permille } => {
                e.u8(0).u32(*tab).u16(*permille).u32(path.len() as u32);
                for b in path {
                    e.bool(*b);
                }
            }
            LayoutOp::Equalize { tab } => {
                e.u8(1).u32(*tab);
            }
            LayoutOp::Rotate { pane } => {
                e.u8(2).u64(*pane);
            }
            LayoutOp::Swap { a, b } => {
                e.u8(3).u64(*a).u64(*b);
            }
            LayoutOp::ToggleZoom { tab } => {
                e.u8(4).u32(*tab);
            }
            LayoutOp::CloseTab { tab } => {
                e.u8(5).u32(*tab);
            }
            LayoutOp::MoveTab { forward } => {
                e.u8(6).bool(*forward);
            }
            LayoutOp::MovePane { pane, tab, vertical } => {
                e.u8(7).u64(*pane).u32(*tab).bool(*vertical);
            }
            LayoutOp::SetTree { tab, items } => {
                e.u8(8).u32(*tab).u32(items.len() as u32);
                for i in items {
                    match i {
                        TreeItem::Pane(p) => e.u8(0).u64(*p),
                        TreeItem::Split { vertical, permille } => e.u8(1).bool(*vertical).u16(*permille),
                    };
                }
            }
        }
    }
    fn dec(d: &mut Dec) -> Result<LayoutOp, ProtoError> {
        Ok(match d.u8()? {
            0 => {
                let tab = d.u32()?;
                let permille = d.u16()?;
                let n = d.count()?;
                LayoutOp::SetRatio { tab, permille, path: (0..n).map(|_| d.bool()).collect::<Result<_, _>>()? }
            }
            1 => LayoutOp::Equalize { tab: d.u32()? },
            2 => LayoutOp::Rotate { pane: d.u64()? },
            3 => LayoutOp::Swap { a: d.u64()?, b: d.u64()? },
            4 => LayoutOp::ToggleZoom { tab: d.u32()? },
            5 => LayoutOp::CloseTab { tab: d.u32()? },
            6 => LayoutOp::MoveTab { forward: d.bool()? },
            7 => LayoutOp::MovePane { pane: d.u64()?, tab: d.u32()?, vertical: d.bool()? },
            8 => {
                let tab = d.u32()?;
                let n = d.count()?;
                let mut items = Vec::with_capacity(n);
                for _ in 0..n {
                    items.push(match d.u8()? {
                        0 => TreeItem::Pane(d.u64()?),
                        1 => TreeItem::Split { vertical: d.bool()?, permille: d.u16()? },
                        _ => return Err(ProtoError::BadValue("tree item")),
                    });
                }
                LayoutOp::SetTree { tab, items }
            }
            _ => return Err(ProtoError::BadValue("layout op")),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// First request of every connection. Empty token: the SSH proxy replaces it.
    Hello { min: u16, max: u16, token: String, client: String },
    ListSessions,
    GetTree { session: String },
    CreateSession { name: String, spawn: SpawnSpec },
    NewWindow { session: String, spawn: SpawnSpec },
    NewTab { session: String, window: u32, spawn: SpawnSpec },
    Split { pane: PaneId, vertical: bool, spawn: SpawnSpec },
    KillPane { pane: PaneId },
    KillSession { name: String },
    FocusPane { pane: PaneId },
    SelectTab { session: String, window: u32, tab: u32 },
    /// Changes the layout of a window; the tree is then re-broadcast (`Msg::TreeChanged`).
    Layout { session: String, window: u32, op: LayoutOp },
    /// Subscribes the connection to the pane: snapshot (at most `max_lines` lines) then the stream.
    Attach { pane: PaneId, cols: u16, rows: u16, max_lines: u32 },
    Detach { pane: PaneId },
    /// No reply if `req == 0`.
    Input { pane: PaneId, data: Vec<u8> },
    Resize { pane: PaneId, cols: u16, rows: u16, cell_w: u16, cell_h: u16 },
    /// Restarts a shell in a dead pane (the history is kept).
    Respawn { pane: PaneId, spawn: SpawnSpec },
    Ping,
    /// Forces a save of the snapshots to disk.
    SaveNow,
    Shutdown,
    /// Owner: creates an invite for a session (guests need the host's consent on top).
    ShareCreate { session: String, writable: bool, ttl_secs: u32, label: String },
    /// Owner: the connection receives consent prompts and share changes.
    ShareWatch,
    /// Owner: invites and guests.
    ShareList,
    /// Owner: removes an invite or disconnects and removes a guest.
    ShareRevoke { id: u64 },
    /// Owner: answers a consent prompt.
    ShareAnswer { request: u64, allow: bool },
    /// Sent by a trusted proxy before `Hello`: the fingerprint of the client certificate that the TLS layer verified
    /// (the peer proved it owns the key). Ignored once the handshake is over; a guest cannot forge it on a TLS
    /// connection because the proxy refuses an `Attest` that comes from the peer.
    Attest { fingerprint: String },
}

mod rq {
    pub const HELLO: u8 = 1;
    pub const LIST: u8 = 2;
    pub const TREE: u8 = 3;
    pub const CREATE: u8 = 4;
    pub const NEW_WINDOW: u8 = 5;
    pub const NEW_TAB: u8 = 6;
    pub const SPLIT: u8 = 7;
    pub const KILL_PANE: u8 = 8;
    pub const KILL_SESSION: u8 = 9;
    pub const FOCUS: u8 = 10;
    pub const SELECT_TAB: u8 = 11;
    pub const ATTACH: u8 = 12;
    pub const DETACH: u8 = 13;
    pub const INPUT: u8 = 14;
    pub const RESIZE: u8 = 15;
    pub const RESPAWN: u8 = 16;
    pub const PING: u8 = 17;
    pub const SAVE: u8 = 18;
    pub const SHUTDOWN: u8 = 19;
    pub const SHARE_CREATE: u8 = 20;
    pub const SHARE_WATCH: u8 = 21;
    pub const SHARE_LIST: u8 = 22;
    pub const SHARE_REVOKE: u8 = 23;
    pub const SHARE_ANSWER: u8 = 24;
    pub const LAYOUT: u8 = 25;
    pub const ATTEST: u8 = 26;
}

impl Request {
    pub fn encode(&self) -> (u8, Vec<u8>) {
        let mut e = Enc::new();
        let ty = match self {
            Request::Hello { min, max, token, client } => {
                e.0.extend_from_slice(MAGIC);
                e.u16(*min).u16(*max).str(token).str(client);
                rq::HELLO
            }
            Request::ListSessions => rq::LIST,
            Request::GetTree { session } => {
                e.str(session);
                rq::TREE
            }
            Request::CreateSession { name, spawn } => {
                e.str(name);
                spawn.enc(&mut e);
                rq::CREATE
            }
            Request::NewWindow { session, spawn } => {
                e.str(session);
                spawn.enc(&mut e);
                rq::NEW_WINDOW
            }
            Request::NewTab { session, window, spawn } => {
                e.str(session).u32(*window);
                spawn.enc(&mut e);
                rq::NEW_TAB
            }
            Request::Split { pane, vertical, spawn } => {
                e.u64(*pane).bool(*vertical);
                spawn.enc(&mut e);
                rq::SPLIT
            }
            Request::KillPane { pane } => {
                e.u64(*pane);
                rq::KILL_PANE
            }
            Request::KillSession { name } => {
                e.str(name);
                rq::KILL_SESSION
            }
            Request::FocusPane { pane } => {
                e.u64(*pane);
                rq::FOCUS
            }
            Request::SelectTab { session, window, tab } => {
                e.str(session).u32(*window).u32(*tab);
                rq::SELECT_TAB
            }
            Request::Layout { session, window, op } => {
                e.str(session).u32(*window);
                op.enc(&mut e);
                rq::LAYOUT
            }
            Request::Attach { pane, cols, rows, max_lines } => {
                e.u64(*pane).u16(*cols).u16(*rows).u32(*max_lines);
                rq::ATTACH
            }
            Request::Detach { pane } => {
                e.u64(*pane);
                rq::DETACH
            }
            Request::Input { pane, data } => {
                e.u64(*pane).bytes(data);
                rq::INPUT
            }
            Request::Resize { pane, cols, rows, cell_w, cell_h } => {
                e.u64(*pane).u16(*cols).u16(*rows).u16(*cell_w).u16(*cell_h);
                rq::RESIZE
            }
            Request::Respawn { pane, spawn } => {
                e.u64(*pane);
                spawn.enc(&mut e);
                rq::RESPAWN
            }
            Request::Ping => rq::PING,
            Request::SaveNow => rq::SAVE,
            Request::Shutdown => rq::SHUTDOWN,
            Request::ShareCreate { session, writable, ttl_secs, label } => {
                e.str(session).bool(*writable).u32(*ttl_secs).str(label);
                rq::SHARE_CREATE
            }
            Request::ShareWatch => rq::SHARE_WATCH,
            Request::ShareList => rq::SHARE_LIST,
            Request::ShareRevoke { id } => {
                e.u64(*id);
                rq::SHARE_REVOKE
            }
            Request::ShareAnswer { request, allow } => {
                e.u64(*request).bool(*allow);
                rq::SHARE_ANSWER
            }
            Request::Attest { fingerprint } => {
                e.str(fingerprint);
                rq::ATTEST
            }
        };
        (ty, e.0)
    }

    pub fn decode(f: &Frame) -> Result<Request, ProtoError> {
        let mut d = Dec::new(&f.body);
        let r = match f.ty {
            rq::HELLO => {
                let mut magic = [0u8; 4];
                for b in magic.iter_mut() {
                    *b = d.u8()?;
                }
                if &magic != MAGIC {
                    return Err(ProtoError::BadValue("magie"));
                }
                Request::Hello { min: d.u16()?, max: d.u16()?, token: d.str()?, client: d.str()? }
            }
            rq::LIST => Request::ListSessions,
            rq::TREE => Request::GetTree { session: d.str()? },
            rq::CREATE => Request::CreateSession { name: d.str()?, spawn: SpawnSpec::dec(&mut d)? },
            rq::NEW_WINDOW => Request::NewWindow { session: d.str()?, spawn: SpawnSpec::dec(&mut d)? },
            rq::NEW_TAB => Request::NewTab { session: d.str()?, window: d.u32()?, spawn: SpawnSpec::dec(&mut d)? },
            rq::SPLIT => Request::Split { pane: d.u64()?, vertical: d.bool()?, spawn: SpawnSpec::dec(&mut d)? },
            rq::KILL_PANE => Request::KillPane { pane: d.u64()? },
            rq::KILL_SESSION => Request::KillSession { name: d.str()? },
            rq::FOCUS => Request::FocusPane { pane: d.u64()? },
            rq::SELECT_TAB => Request::SelectTab { session: d.str()?, window: d.u32()?, tab: d.u32()? },
            rq::LAYOUT => Request::Layout { session: d.str()?, window: d.u32()?, op: LayoutOp::dec(&mut d)? },
            rq::ATTACH => Request::Attach { pane: d.u64()?, cols: d.u16()?, rows: d.u16()?, max_lines: d.u32()? },
            rq::DETACH => Request::Detach { pane: d.u64()? },
            rq::INPUT => Request::Input { pane: d.u64()?, data: d.bytes()?.to_vec() },
            rq::RESIZE => Request::Resize { pane: d.u64()?, cols: d.u16()?, rows: d.u16()?, cell_w: d.u16()?, cell_h: d.u16()? },
            rq::RESPAWN => Request::Respawn { pane: d.u64()?, spawn: SpawnSpec::dec(&mut d)? },
            rq::PING => Request::Ping,
            rq::SAVE => Request::SaveNow,
            rq::SHUTDOWN => Request::Shutdown,
            rq::SHARE_CREATE => Request::ShareCreate { session: d.str()?, writable: d.bool()?, ttl_secs: d.u32()?, label: d.str()? },
            rq::SHARE_WATCH => Request::ShareWatch,
            rq::SHARE_LIST => Request::ShareList,
            rq::SHARE_REVOKE => Request::ShareRevoke { id: d.u64()? },
            rq::SHARE_ANSWER => Request::ShareAnswer { request: d.u64()?, allow: d.bool()? },
            rq::ATTEST => Request::Attest { fingerprint: d.str()? },
            t => return Err(ProtoError::UnknownType(t)),
        };
        d.finish()?;
        Ok(r)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    pub name: String,
    pub windows: u32,
    pub panes: u32,
    /// Connections subscribed to at least one pane of the session.
    pub attached: u32,
    pub created: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotMsg {
    pub pane: PaneId,
    pub cols: u16,
    pub rows: u16,
    /// Pane with no process (restored from disk or exited): read-only.
    pub readonly: bool,
    pub exit: Option<i32>,
    /// VT stream that rebuilds the history and the screen in a blank terminal of `cols`x`rows`.
    pub data: Vec<u8>,
}

/// A pending invite, as listed to the owner (the secret is only in the reply to its creation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviteInfo {
    pub id: u64,
    pub session: String,
    pub writable: bool,
    pub label: String,
    /// Unix time.
    pub expires: u64,
    /// Secret; empty in listings.
    pub token: String,
}

/// A guest that the host accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerInfo {
    pub id: u64,
    pub name: String,
    pub session: String,
    pub writable: bool,
    /// Unix time of the consent.
    pub since: u64,
    /// Unix time at which the access ends.
    pub expires: u64,
    pub connected: bool,
    /// `SHA256:..` fingerprint of the certificate the guest proved it owns (TLS client certificate); empty when the transport
    /// carries no certificate (the name is then self-declared).
    pub fingerprint: String,
}

/// Server replies (req != 0) and events (req == 0).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Msg {
    HelloOk { version: u16, server: String },
    Ok,
    Err { code: ErrCode, message: String },
    Sessions(Vec<SessionInfo>),
    /// Tree of a session as JSON (see `state::SessionTree`).
    Tree(String),
    Created { pane: PaneId },
    Snapshot(SnapshotMsg),
    Pong,
    Output { pane: PaneId, data: Vec<u8> },
    PaneExit { pane: PaneId, code: Option<i32> },
    TreeChanged { session: String },
    Title { pane: PaneId, title: String },
    /// Reply to `ShareCreate`.
    ShareInvite(InviteInfo),
    /// Reply to `ShareList`, and event to the watchers when a guest comes, goes or is removed.
    Shares { invites: Vec<InviteInfo>, peers: Vec<PeerInfo> },
    /// Event to the watchers: a guest asks to join. Answer with `ShareAnswer`.
    ShareRequest {
        request: u64,
        who: String,
        session: String,
        writable: bool,
        label: String,
        /// Certificate fingerprint of the guest (empty: none).
        fingerprint: String,
        /// What the host should know about this guest: new key, known guest, a name already used by another key, no certificate.
        note: String,
    },
    /// Event to a guest right after `HelloOk`: what it may do, and the secret to resume.
    Granted { peer: u64, session: String, writable: bool, resume: String, expires: u64 },
}

mod mt {
    pub const HELLO_OK: u8 = 128;
    pub const OK: u8 = 129;
    pub const ERR: u8 = 130;
    pub const SESSIONS: u8 = 131;
    pub const TREE: u8 = 132;
    pub const CREATED: u8 = 133;
    pub const SNAPSHOT: u8 = 134;
    pub const PONG: u8 = 135;
    pub const OUTPUT: u8 = 160;
    pub const PANE_EXIT: u8 = 161;
    pub const TREE_CHANGED: u8 = 162;
    pub const TITLE: u8 = 163;
    pub const SHARE_INVITE: u8 = 170;
    pub const SHARES: u8 = 171;
    pub const SHARE_REQUEST: u8 = 172;
    pub const GRANTED: u8 = 173;
}

fn enc_invite(e: &mut Enc, i: &InviteInfo) {
    e.u64(i.id).str(&i.session).bool(i.writable).str(&i.label).u64(i.expires).str(&i.token);
}

fn dec_invite(d: &mut Dec) -> Result<InviteInfo, ProtoError> {
    Ok(InviteInfo { id: d.u64()?, session: d.str()?, writable: d.bool()?, label: d.str()?, expires: d.u64()?, token: d.str()? })
}

impl Msg {
    pub fn err(code: ErrCode, message: impl Into<String>) -> Msg {
        Msg::Err { code, message: message.into() }
    }

    pub fn encode(&self) -> (u8, Vec<u8>) {
        let mut e = Enc::new();
        let ty = match self {
            Msg::HelloOk { version, server } => {
                e.u16(*version).str(server);
                mt::HELLO_OK
            }
            Msg::Ok => mt::OK,
            Msg::Err { code, message } => {
                e.u16(*code as u16).str(message);
                mt::ERR
            }
            Msg::Sessions(v) => {
                e.u32(v.len() as u32);
                for s in v {
                    e.str(&s.name).u32(s.windows).u32(s.panes).u32(s.attached).u64(s.created);
                }
                mt::SESSIONS
            }
            Msg::Tree(j) => {
                e.str(j);
                mt::TREE
            }
            Msg::Created { pane } => {
                e.u64(*pane);
                mt::CREATED
            }
            Msg::Snapshot(s) => {
                e.u64(s.pane).u16(s.cols).u16(s.rows).bool(s.readonly).opt_i32(s.exit).bytes(&s.data);
                mt::SNAPSHOT
            }
            Msg::Pong => mt::PONG,
            Msg::Output { pane, data } => {
                e.u64(*pane).bytes(data);
                mt::OUTPUT
            }
            Msg::PaneExit { pane, code } => {
                e.u64(*pane).opt_i32(*code);
                mt::PANE_EXIT
            }
            Msg::TreeChanged { session } => {
                e.str(session);
                mt::TREE_CHANGED
            }
            Msg::Title { pane, title } => {
                e.u64(*pane).str(title);
                mt::TITLE
            }
            Msg::ShareInvite(i) => {
                enc_invite(&mut e, i);
                mt::SHARE_INVITE
            }
            Msg::Shares { invites, peers } => {
                e.u32(invites.len() as u32);
                for i in invites {
                    enc_invite(&mut e, i);
                }
                e.u32(peers.len() as u32);
                for p in peers {
                    e.u64(p.id).str(&p.name).str(&p.session).bool(p.writable).u64(p.since).u64(p.expires).bool(p.connected).str(&p.fingerprint);
                }
                mt::SHARES
            }
            Msg::ShareRequest { request, who, session, writable, label, fingerprint, note } => {
                e.u64(*request).str(who).str(session).bool(*writable).str(label).str(fingerprint).str(note);
                mt::SHARE_REQUEST
            }
            Msg::Granted { peer, session, writable, resume, expires } => {
                e.u64(*peer).str(session).bool(*writable).str(resume).u64(*expires);
                mt::GRANTED
            }
        };
        (ty, e.0)
    }

    pub fn decode(f: &Frame) -> Result<Msg, ProtoError> {
        let mut d = Dec::new(&f.body);
        let m = match f.ty {
            mt::HELLO_OK => Msg::HelloOk { version: d.u16()?, server: d.str()? },
            mt::OK => Msg::Ok,
            mt::ERR => Msg::Err { code: ErrCode::from_u16(d.u16()?), message: d.str()? },
            mt::SESSIONS => {
                let n = d.count()?.min(MAX_ITEMS);
                let v = (0..n)
                    .map(|_| Ok(SessionInfo { name: d.str()?, windows: d.u32()?, panes: d.u32()?, attached: d.u32()?, created: d.u64()? }))
                    .collect::<Result<Vec<_>, ProtoError>>()?;
                Msg::Sessions(v)
            }
            mt::TREE => Msg::Tree(d.str()?),
            mt::CREATED => Msg::Created { pane: d.u64()? },
            mt::SNAPSHOT => Msg::Snapshot(SnapshotMsg {
                pane: d.u64()?,
                cols: d.u16()?,
                rows: d.u16()?,
                readonly: d.bool()?,
                exit: d.opt_i32()?,
                data: d.bytes()?.to_vec(),
            }),
            mt::PONG => Msg::Pong,
            mt::OUTPUT => Msg::Output { pane: d.u64()?, data: d.bytes()?.to_vec() },
            mt::PANE_EXIT => Msg::PaneExit { pane: d.u64()?, code: d.opt_i32()? },
            mt::TREE_CHANGED => Msg::TreeChanged { session: d.str()? },
            mt::TITLE => Msg::Title { pane: d.u64()?, title: d.str()? },
            mt::SHARE_INVITE => Msg::ShareInvite(dec_invite(&mut d)?),
            mt::SHARES => {
                let n = d.count()?.min(MAX_ITEMS);
                let invites = (0..n).map(|_| dec_invite(&mut d)).collect::<Result<Vec<_>, _>>()?;
                let n = d.count()?.min(MAX_ITEMS);
                let peers = (0..n)
                    .map(|_| Ok(PeerInfo { id: d.u64()?, name: d.str()?, session: d.str()?, writable: d.bool()?, since: d.u64()?, expires: d.u64()?, connected: d.bool()?, fingerprint: d.str()? }))
                    .collect::<Result<Vec<_>, ProtoError>>()?;
                Msg::Shares { invites, peers }
            }
            mt::SHARE_REQUEST => Msg::ShareRequest { request: d.u64()?, who: d.str()?, session: d.str()?, writable: d.bool()?, label: d.str()?, fingerprint: d.str()?, note: d.str()? },
            mt::GRANTED => Msg::Granted { peer: d.u64()?, session: d.str()?, writable: d.bool()?, resume: d.str()?, expires: d.u64()? },
            t => return Err(ProtoError::UnknownType(t)),
        };
        d.finish()?;
        Ok(m)
    }

    /// Frame ready to write.
    pub fn to_frame(&self, req: u32) -> Vec<u8> {
        let (ty, body) = self.encode();
        crate::codec::encode_frame(ty, req, &body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negociation() {
        assert_eq!(negotiate(1, 1), Some(1));
        assert_eq!(negotiate(1, 9), Some(1));
        assert_eq!(negotiate(2, 9), None);
        assert_eq!(negotiate(3, 1), None);
    }

    #[test]
    fn aller_retour() {
        let spawn = SpawnSpec { argv: vec!["sh".into()], cwd: Some("/".into()), env: vec![("A".into(), "b".into())], cols: 80, rows: 24 };
        let reqs = vec![
            Request::Hello { min: 1, max: 1, token: "t".into(), client: "x".into() },
            Request::Attest { fingerprint: "SHA256:aa".into() },
            Request::Split { pane: 3, vertical: true, spawn: spawn.clone() },
            Request::Input { pane: 1, data: vec![1, 2, 3] },
            Request::Attach { pane: 1, cols: 80, rows: 24, max_lines: 100 },
            Request::ShareCreate { session: "s".into(), writable: true, ttl_secs: 60, label: "l".into() },
            Request::ShareAnswer { request: 4, allow: true },
            Request::ShareRevoke { id: 2 },
            Request::Layout { session: "s".into(), window: 1, op: LayoutOp::SetRatio { tab: 0, path: vec![true, false], permille: 300 } },
            Request::Layout { session: "s".into(), window: 0, op: LayoutOp::Swap { a: 1, b: 2 } },
            Request::Layout { session: "s".into(), window: 0, op: LayoutOp::MoveTab { forward: true } },
            Request::Layout { session: "s".into(), window: 0, op: LayoutOp::MovePane { pane: 4, tab: NEW_TAB, vertical: true } },
            Request::Layout {
                session: "s".into(),
                window: 0,
                op: LayoutOp::SetTree { tab: 1, items: vec![TreeItem::Split { vertical: true, permille: 300 }, TreeItem::Pane(1), TreeItem::Pane(2)] },
            },
        ];
        for r in reqs {
            let (ty, body) = r.encode();
            assert_eq!(Request::decode(&Frame { ty, req: 1, body }).unwrap(), r);
        }
        let inv = InviteInfo { id: 1, session: "s".into(), writable: false, label: "l".into(), expires: 9, token: "t".into() };
        let msgs = vec![
            Msg::Snapshot(SnapshotMsg { pane: 1, cols: 2, rows: 3, readonly: true, exit: Some(-1), data: b"x".to_vec() }),
            Msg::ShareInvite(inv.clone()),
            Msg::Shares { invites: vec![inv], peers: vec![PeerInfo { id: 2, name: "n".into(), session: "s".into(), writable: true, since: 1, expires: 2, connected: true, fingerprint: "SHA256:aa".into() }] },
            Msg::ShareRequest { request: 3, who: "w".into(), session: "s".into(), writable: false, label: String::new(), fingerprint: "SHA256:bb".into(), note: "new guest key".into() },
            Msg::Granted { peer: 1, session: "s".into(), writable: true, resume: "r".into(), expires: 5 },
        ];
        for m in msgs {
            let (ty, body) = m.encode();
            assert_eq!(Msg::decode(&Frame { ty, req: 1, body }).unwrap(), m);
        }
    }

    #[test]
    fn rejets() {
        for ty in 0..=255u8 {
            for len in 0..12usize {
                let f = Frame { ty, req: 1, body: vec![0xff; len] };
                let _ = Request::decode(&f);
                let _ = Msg::decode(&f);
            }
        }
        // Huge counter: rejected without allocation.
        let mut e = Enc::new();
        e.u32(u32::MAX);
        assert!(Request::decode(&Frame { ty: 4, req: 1, body: e.0 }).is_err());
    }
}
