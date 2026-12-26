//! The daemon's tab/split tree as the persistent layout (`general.persistence = "mux"`).
//!
//! Every persistent pane of a window is a pane of ONE daemon session (`termira-mux`, tree session > window > tab > split). The GUI stays the
//! master while it runs: tabs and splits it creates become `NewTab`/`Split` requests, and after any change of the workspace
//! [`App::mux_tree_sync`] compares it with the daemon's tree and sends what differs (`LayoutOp::SetRatio`, `Swap`, `Rotate`, `ToggleZoom`,
//! `MoveTab`, `FocusPane`), reusing the same `termira-layout` code on both sides. Closing a pane or a tab kills the daemon pane.
//! After a detach (the window closes, the application quits or crashes) or a restart, [`App::mux_tree_restore`] rebuilds the whole
//! workspace from the daemon's tree and attaches every pane to its live shell.
//!
//! Limits: the daemon cannot re-parent a pane, so moving a pane to another tab or another window is not mirrored (the tab is then left
//! out of the sync until the sets agree again); panes that are not persistent are not in the tree and are not restored.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Mutex;
use std::hash::{Hash, Hasher};
use std::io;

use termira_layout::{Node, Orientation, Tab, Workspace};
use termira_mux::{node_of, tree_items, Client, LayoutOp, NEW_TAB};
use termira_term::session::ExternalStream;

use super::mux_pane::{MuxHub, SpawnSpec};
use super::{App, DragKind, SpawnReq};
use crate::session_file::SavedSession;

/// The daemon session mirroring one window.
pub struct MuxTree {
    session: String,
    /// GUI pane id -> daemon pane id.
    ids: HashMap<u64, u64>,
    /// Fingerprint of the workspace at the last sync.
    synced: Option<u64>,
}

fn tree_name(id: u64) -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format!("termira-tree-{t:x}-{id}")
}

/// Where a new pane goes in the daemon: next to the nearest sibling that is already in the tree (the split's orientation and that pane).
fn place(n: &Node, id: u64, m: &dyn Fn(u64) -> Option<u64>) -> Option<(Orientation, u64)> {
    let Node::Split { orientation, a, b, .. } = n else { return None };
    let (mine, other) = if a.contains(id) {
        (a, b)
    } else if b.contains(id) {
        (b, a)
    } else {
        return None;
    };
    place(mine, id, m).or_else(|| other.panes().into_iter().find_map(m).map(|d| (*orientation, d)))
}

/// The node with every pane id translated; `None` if one is unknown.
fn map_node(n: &Node, f: &dyn Fn(u64) -> Option<u64>) -> Option<Node> {
    Some(match n {
        Node::Pane { id } => Node::Pane { id: f(*id)? },
        Node::Split { orientation, ratio, a, b } => Node::Split { orientation: *orientation, ratio: *ratio, a: Box::new(map_node(a, f)?), b: Box::new(map_node(b, f)?) },
    })
}

/// The GUI workspace for a daemon window (fresh GUI pane ids above `base`, the window's id range), and the daemon id -> GUI id map.
fn workspace_of(win: &Workspace, base: u64) -> (Workspace, HashMap<u64, u64>) {
    let mut ws = Workspace::with_id_base(base);
    ws.tabs.clear();
    let mut map: HashMap<u64, u64> = HashMap::new();
    for t in &win.tabs {
        for d in t.panes() {
            let g = ws.alloc();
            map.insert(d, g);
        }
        let (Some(root), Some(focus)) = (map_node(&t.root, &|d| map.get(&d).copied()), map.get(&t.focus).copied()) else { continue };
        let zoomed = t.zoomed.and_then(|z| map.get(&z).copied());
        ws.push_tab(Tab { root, focus, zoomed, title: t.title.clone(), floating: None, floating_from: None });
    }
    ws.active = win.active.min(ws.tabs.len().saturating_sub(1));
    (ws, map)
}

fn key(t: &Tab) -> u64 {
    t.panes().into_iter().min().unwrap_or(0)
}

fn fingerprint(ws: &Workspace, ids: &HashMap<u64, u64>) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    format!("{:?}", (&ws.tabs, ws.active)).hash(&mut h);
    ids.len().hash(&mut h);
    h.finish()
}

/// Moves the panes between daemon tabs until each GUI tab's panes are together in one daemon tab (`LayoutOp::MovePane`; a pane of
/// another session, e.g. a tab handed over by another window, is brought in the same way).
fn sync_membership(client: &Client, session: &str, ids: &HashMap<u64, u64>, ws: &Workspace) -> io::Result<()> {
    let to_d = |g: u64| ids.get(&g).copied();
    let total: usize = ws.tabs.iter().map(|t| t.panes().into_iter().filter_map(to_d).count()).sum();
    for _ in 0..total * 2 + 4 {
        let tree = client.tree(session)?;
        let Some(d) = tree.windows.first() else { return Ok(()) };
        // Each GUI tab claims the daemon tab holding most of its panes (first come, first served).
        let mut claimed: Vec<usize> = Vec::new();
        let mut todo: Option<(u64, u32)> = None;
        for gt in &ws.tabs {
            let panes: Vec<u64> = gt.panes().into_iter().filter_map(to_d).collect();
            let mut best: Option<(usize, usize)> = None;
            for (di, dt) in d.tabs.iter().enumerate() {
                if claimed.contains(&di) {
                    continue;
                }
                let n = panes.iter().filter(|p| dt.root.contains(**p)).count();
                if n > 0 && best.is_none_or(|(_, bn)| n > bn) {
                    best = Some((di, n));
                }
            }
            let dest = best.map(|(di, _)| di);
            if let Some(di) = dest {
                claimed.push(di);
            }
            if todo.is_none() {
                todo = panes.iter().find(|p| dest.is_none() || d.find(**p) != dest).map(|p| (*p, dest.map_or(NEW_TAB, |di| di as u32)));
            }
        }
        let Some((pane, tab)) = todo else { return Ok(()) };
        client.layout(session, 0, LayoutOp::MovePane { pane, tab, vertical: false })?;
    }
    Ok(())
}

/// Brings the daemon's window 0 in line with `ws`: which panes are in which tab, the tab order, every split tree (structure, orientation,
/// order and ratios, exactly: `LayoutOp::SetTree`), zoom and focus.
fn sync_tree(client: &Client, session: &str, ids: &HashMap<u64, u64>, ws: &Workspace) -> io::Result<()> {
    sync_membership(client, session, ids, ws)?;
    let tree = client.tree(session)?;
    let Some(mut d) = tree.windows.into_iter().next() else { return Ok(()) };
    let to_d = |g: u64| ids.get(&g).copied();
    // GUI tab index, its root in daemon ids: only the tabs that hold the same panes on both sides.
    let mut mirrored: Vec<(usize, Node)> = Vec::new();
    for (gi, gt) in ws.tabs.iter().enumerate() {
        let Some(node) = map_node(&gt.root, &to_d) else { continue };
        let Some(di) = node.panes().first().and_then(|p| d.find(*p)) else { continue };
        let (mut a, mut b) = (node.panes(), d.tabs[di].panes());
        a.sort_unstable();
        b.sort_unstable();
        if a == b {
            mirrored.push((gi, node));
        }
    }
    // Tab order.
    let want: Vec<u64> = mirrored.iter().map(|(gi, _)| ws.tabs[*gi].panes().into_iter().filter_map(to_d).min().unwrap_or(0)).collect();
    for k in 0..want.len() {
        for _ in 0..d.tabs.len() {
            let cur: Vec<u64> = d.tabs.iter().map(key).filter(|x| want.contains(x)).collect();
            if cur.get(k) == Some(&want[k]) {
                break;
            }
            let Some(j) = d.tabs.iter().position(|t| key(t) == want[k]) else { break };
            if j == 0 {
                break;
            }
            client.select_tab(session, 0, j as u32)?;
            client.layout(session, 0, LayoutOp::MoveTab { forward: false })?;
            d.active = j;
            d.move_tab(false);
        }
    }
    for (gi, node) in &mirrored {
        let Some(di) = node.panes().first().and_then(|p| d.find(*p)) else { continue };
        let items = tree_items(node);
        if tree_items(&d.tabs[di].root) != items {
            client.layout(session, 0, LayoutOp::SetTree { tab: di as u32, items: items.clone() })?;
            if let Some(root) = node_of(&items) {
                d.tabs[di].root = root;
            }
        }
        let gt = &ws.tabs[*gi];
        if gt.zoomed.is_some() != d.tabs[di].zoomed.is_some() {
            if let Some(f) = to_d(gt.focus) {
                client.focus_pane(f)?;
                d.tabs[di].focus = f;
            }
            client.layout(session, 0, LayoutOp::ToggleZoom { tab: di as u32 })?;
            d.tabs[di].toggle_zoom();
        }
    }
    // Focus: every tab's focused pane, the active tab last (FocusPane also selects its tab).
    let mut order: Vec<&(usize, Node)> = mirrored.iter().collect();
    order.sort_by_key(|(gi, _)| *gi == ws.active);
    for (gi, node) in order {
        let (Some(f), Some(di)) = (to_d(ws.tabs[*gi].focus), node.panes().first().and_then(|p| d.find(*p))) else { continue };
        if d.tabs[di].focus != f || (*gi == ws.active && d.active != di) {
            client.focus_pane(f)?;
            d.tabs[di].focus = f;
            d.active = di;
        }
    }
    Ok(())
}

impl App {
    /// Name of the daemon session holding this window's tree, for the saved session.
    pub(super) fn mux_tree_name(&self) -> Option<String> {
        self.mux_tree.as_ref().map(|t| t.session.clone())
    }

    /// A new persistent pane `id` (already placed in `self.ws`): creates its daemon pane in the tree (or attaches `attach`) and opens its stream.
    pub(super) fn mux_tree_stream(&mut self, id: u64, spec: SpawnSpec, scrollback: u32, attach: Option<u64>) -> Result<(ExternalStream, bool), String> {
        let err = |e: io::Error| format!("multiplexer daemon: {e}");
        let hub = self.mux.clone().ok_or("multiplexer daemon is not running")?;
        let client = hub.client().map_err(err)?;
        let name = self.mux_tree.as_ref().map_or_else(|| tree_name(id), |t| t.session.clone());
        let (cols, rows) = (spec.cols, spec.rows);
        let pane = match attach {
            Some(p) => p,
            None => {
                let ids = self.mux_tree.as_ref().map(|t| &t.ids);
                let near = self.ws.find(id).zip(ids).and_then(|(ti, ids)| place(&self.ws.tabs[ti].root, id, &|g| ids.get(&g).copied()));
                match near.and_then(|(o, d)| client.split(d, o == Orientation::Vertical, spec.clone()).ok()) {
                    Some(p) => p,
                    None if client.tree(&name).is_ok() => client.new_tab(&name, 0, spec).map_err(err)?,
                    None => client.create_session(&name, spec).map_err(err)?,
                }
            }
        };
        let stream = hub.open_pane(&format!("{name}#{pane}"), pane, cols, rows, scrollback).map_err(err)?;
        self.mux_tree.get_or_insert_with(|| MuxTree { session: name, ids: HashMap::new(), synced: None }).ids.insert(id, pane);
        Ok((stream, attach.is_some()))
    }

    /// Pane `id` left the window on purpose: its daemon pane ends (a no-op if the shell already ended it).
    pub(super) fn mux_tree_release(&mut self, id: u64) {
        let Some(d) = self.mux_tree.as_mut().and_then(|t| t.ids.remove(&id)) else { return };
        if let Some(c) = self.mux.as_ref().and_then(|h| h.client().ok()) {
            let _ = c.kill_pane(d);
        }
    }

    /// Mirrors the workspace in the daemon when it changed (called by the event loop, not during a drag).
    pub(crate) fn mux_tree_sync(&mut self) {
        self.mux_tree_adopt();
        let Some(t) = &self.mux_tree else { return };
        if !matches!(self.mouse.drag, DragKind::None) {
            return;
        }
        let fp = fingerprint(&self.ws, &t.ids);
        if t.synced == Some(fp) {
            return;
        }
        let Some(client) = self.mux.as_ref().and_then(|h| h.client().ok()) else { return };
        if let Err(e) = sync_tree(&client, &t.session, &t.ids, &self.ws) {
            eprintln!("termira: cannot mirror the layout in the daemon: {e}");
        }
        if let Some(t) = &mut self.mux_tree {
            t.synced = Some(fp);
        }
    }

    /// Rebuilds the workspace from the daemon's tree of the saved session and attaches every pane. `false` if there is nothing to restore
    /// that way (the caller then restores from the session file).
    pub(super) fn mux_tree_restore(&mut self, saved: &SavedSession) -> bool {
        let Some(name) = saved.mux_tree.clone() else { return false };
        // The keeper of a pane is `session#pane`; the session part is the one the pane was created in (a moved pane keeps it).
        let pane_of = |k: &str| k.rsplit_once('#').and_then(|(_, p)| p.parse::<u64>().ok());
        if saved.panes.is_empty() || !saved.panes.iter().all(|p| p.keeper.as_deref().and_then(pane_of).is_some()) {
            return false;
        }
        if self.mux.is_none() {
            let Ok(hub) = MuxHub::connect() else { return false };
            self.mux = Some(self.adopt_hub(hub));
        }
        let Some(tree) = self.mux.as_ref().and_then(|h| h.client().ok()).and_then(|c| c.tree(&name).ok()) else { return false };
        let Some(win) = tree.windows.first() else { return false };
        let (ws, map) = workspace_of(win, self.window_index * super::ID_SLICE);
        if ws.tabs.is_empty() {
            return false;
        }
        self.ws = ws;
        self.mux_tree = Some(MuxTree { session: name, ids: HashMap::new(), synced: None });
        self.layout();
        let mut panes: Vec<(u64, u64)> = map.into_iter().collect();
        panes.sort_unstable();
        for (d, g) in panes {
            let sp = saved.panes.iter().find(|p| p.keeper.as_deref().and_then(pane_of) == Some(d)).cloned().unwrap_or_default();
            let req = SpawnReq {
                profile: sp.profile.clone(),
                title: sp.title.clone(),
                group: sp.group.clone(),
                readonly: sp.readonly,
                persistent: Some(true),
                mux_attach: Some(d),
                ..Default::default()
            };
            if let Err(e) = self.spawn_pane(g, req) {
                eprintln!("termira: {e}");
                self.ws.close_pane(g);
            }
        }
        if self.ws.tabs.is_empty() {
            self.mux_tree = None;
            return false;
        }
        self.layout();
        true
    }

    /// Window 0 restored its tree: the other windows saved by the last run are queued; the event loop opens them one after the other
    /// (each new window takes the next one in [`App::mux_tree_take_pending`], and the last of the chain asks for none).
    pub(super) fn mux_tree_queue_windows(&mut self, own: &str) {
        let found = scan_windows(&self.session_path(), own);
        if !found.is_empty() {
            self.new_window_request = Some(None);
        }
        PENDING.lock().unwrap_or_else(|e| e.into_inner()).extend(found);
    }

    /// The saved window this new window must restore, if the last run had one left.
    pub(super) fn mux_tree_take_pending() -> Option<SavedSession> {
        PENDING.lock().unwrap_or_else(|e| e.into_inner()).pop_front()
    }

    /// First pane of a window opened to restore a saved one: restores it instead of opening a shell. `true` if it did.
    pub(super) fn mux_tree_restore_pending(&mut self) -> bool {
        let Some(saved) = self.pending_restore.take() else { return false };
        if !PENDING.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            self.new_window_request = Some(None);
        }
        if self.mux_tree_restore(&saved) {
            return true;
        }
        self.ws = Workspace::with_id_base(self.window_index * super::ID_SLICE);
        false
    }

    /// The panes of `ids` leave this window with their tab (`detach-tab`): the receiving window finds them in [`MOVED`].
    pub(super) fn mux_tree_handoff(&mut self, ids: &[u64]) {
        let Some(t) = &mut self.mux_tree else { return };
        let mut moved = MOVED.lock().unwrap_or_else(|e| e.into_inner());
        for id in ids {
            if let Some(d) = t.ids.remove(id) {
                moved.insert(*id, d);
            }
        }
        t.synced = None;
    }

    /// A window that received a tab: its panes are daemon panes of another session; they move into a session of this window.
    fn mux_tree_adopt(&mut self) {
        // A window that already mirrors a session: a pane handed over by another window joins its ids, and the next sync moves the
        // daemon pane into the right tab (`sync_membership`).
        if let Some(t) = &mut self.mux_tree {
            let mut moved = MOVED.lock().unwrap_or_else(|e| e.into_inner());
            if moved.is_empty() {
                return;
            }
            for g in self.ws.all_panes() {
                if !t.ids.contains_key(&g)
                    && let Some(d) = moved.remove(&g)
                {
                    t.ids.insert(g, d);
                    t.synced = None;
                }
            }
            return;
        }
        if self.cfg.general.persistence != termira_config::PersistenceBackend::Mux {
            return;
        }
        let mine: Vec<(u64, u64)> = {
            let moved = MOVED.lock().unwrap_or_else(|e| e.into_inner());
            if moved.is_empty() {
                return;
            }
            self.ws.all_panes().into_iter().filter_map(|g| moved.get(&g).map(|d| (g, *d))).collect()
        };
        let Some(&(first, _)) = mine.first() else { return };
        let hub = match self.mux.clone() {
            Some(h) => h,
            None => {
                let Ok(hub) = MuxHub::connect() else { return };
                let hub = self.adopt_hub(hub);
                self.mux = Some(hub.clone());
                hub
            }
        };
        let Ok(client) = hub.client() else { return };
        let name = tree_name(first);
        let mut ids = HashMap::new();
        for (i, (g, d)) in mine.iter().enumerate() {
            let tab = if i == 0 { NEW_TAB } else { 0 };
            if client.layout(&name, 0, LayoutOp::MovePane { pane: *d, tab, vertical: false }).is_ok() {
                ids.insert(*g, *d);
            }
        }
        {
            let mut moved = MOVED.lock().unwrap_or_else(|e| e.into_inner());
            for g in ids.keys() {
                moved.remove(g);
            }
        }
        if !ids.is_empty() {
            self.mux_tree = Some(MuxTree { session: name, ids, synced: None });
        }
    }
}

/// The windows (after the first) saved by the last run, other than `own` and without duplicates; their files are renumbered 1..k (the
/// indices the restored windows will have) and the stale ones removed.
fn scan_windows(first: &std::path::Path, own: &str) -> Vec<SavedSession> {
    let mut found: Vec<SavedSession> = Vec::new();
    let mut seen = vec![own.to_string()];
    for n in 1..=MAX_WINDOWS {
        let Ok(text) = std::fs::read_to_string(window_session_path(first, n)) else { continue };
        let Ok(s) = SavedSession::from_toml(&text) else { continue };
        if s.workspace.tabs.is_empty() || s.mux_tree.as_ref().is_none_or(|t| seen.contains(t)) {
            continue;
        }
        seen.extend(s.mux_tree.clone());
        found.push(s);
    }
    for n in 1..=MAX_WINDOWS {
        let path = window_session_path(first, n);
        match found.get(n as usize - 1).and_then(|s| s.to_toml().ok()) {
            Some(t) => {
                let _ = crate::session_file::write_atomic(&path, &t);
            }
            None => {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    found
}

/// Windows of a run that can be saved and restored (besides the first).
const MAX_WINDOWS: u64 = 32;

/// GUI pane id -> daemon pane id of the panes that left a window with a detached tab, until the new window takes them.
static MOVED: Mutex<BTreeMap<u64, u64>> = Mutex::new(BTreeMap::new());

/// Saved windows (after the first) waiting for their window.
static PENDING: Mutex<VecDeque<SavedSession>> = Mutex::new(VecDeque::new());

/// Where window `index` of the process records its session: `session.toml` for the first, `session-N.toml` for the others.
pub(super) fn window_session_path(first: &std::path::Path, index: u64) -> std::path::PathBuf {
    if index == 0 {
        return first.to_path_buf();
    }
    let stem = first.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "session".into());
    let ext = first.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    first.with_file_name(format!("{stem}-{index}{ext}"))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use termira_layout::Orientation;
    use termira_mux::domain::Domain;
    use termira_mux::{Daemon, DaemonConfig, Msg, Paths};

    use super::*;

    fn tmp() -> PathBuf {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let d = std::env::temp_dir().join(format!("trtree-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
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

    /// Creates the daemon pane of GUI pane `id` the way `mux_tree_stream` does.
    fn create(c: &Client, ws: &Workspace, ids: &mut HashMap<u64, u64>, id: u64) {
        let near = ws.find(id).and_then(|ti| place(&ws.tabs[ti].root, id, &|g| ids.get(&g).copied()));
        let p = match near.and_then(|(o, d)| c.split(d, o == Orientation::Vertical, sh()).ok()) {
            Some(p) => p,
            None if c.tree("t").is_ok() => c.new_tab("t", 0, sh()).unwrap(),
            None => c.create_session("t", sh()).unwrap(),
        };
        ids.insert(id, p);
    }

    #[test]
    fn the_gui_layout_is_mirrored_and_restored_with_live_shells() {
        let base = tmp();
        let mut cfg = DaemonConfig::new(Paths::in_dir(&base));
        cfg.snapshot_interval = Duration::ZERO;
        let daemon = Daemon::start(cfg).unwrap();
        let c = client(&base);

        // The GUI: tab 1 = three panes (a split of a split), tab 2 = two panes, tab 3 = one.
        let mut ws = Workspace::empty();
        let mut ids = HashMap::new();
        let a = ws.alloc();
        ws.push_tab(Tab::new(a));
        create(&c, &ws, &mut ids, a);
        for (target, o) in [(a, Orientation::Vertical), (a, Orientation::Horizontal)] {
            let n = ws.alloc();
            assert!(ws.tabs[0].split(target, o, n, false));
            create(&c, &ws, &mut ids, n);
        }
        let b = ws.alloc();
        ws.push_tab(Tab::new(b));
        create(&c, &ws, &mut ids, b);
        let b2 = ws.alloc();
        assert!(ws.tabs[1].split(b, Orientation::Horizontal, b2, false));
        create(&c, &ws, &mut ids, b2);
        let t3 = ws.alloc();
        ws.push_tab(Tab::new(t3));
        create(&c, &ws, &mut ids, t3);
        let before = c.tree("t").unwrap();
        assert_eq!(before.windows[0].tabs.len(), 3, "tabs are tabs of the daemon's window");
        assert_eq!(before.panes.len(), 6);

        // Things done in the GUI: ratios, swap, rotate, zoom, tab order, focus.
        let panes0 = ws.tabs[0].panes();
        ws.tabs[0].set_ratio(&[], 0.3);
        ws.tabs[0].set_ratio(&[false], 0.7);
        ws.tabs[0].swap(panes0[0], panes0[2]);
        ws.tabs[1].rotate(b);
        ws.tabs[1].focus = b2;
        ws.tabs[1].toggle_zoom();
        ws.active = 1;
        ws.move_tab(false);
        assert_eq!(ws.active, 0);
        ws.tabs[1].set_ratio(&[], 0.5);
        ws.active = 2;
        ws.tabs[2].focus = t3;
        sync_tree(&c, "t", &ids, &ws).unwrap();

        // The application goes away; a new one finds the tree and rebuilds the same workspace.
        drop(c);
        let c2 = client(&base);
        let tree = c2.tree("t").unwrap();
        let (restored, map) = workspace_of(&tree.windows[0], 0);
        let d_of_g: HashMap<u64, u64> = ids.clone();
        let g_of_d: HashMap<u64, u64> = map.iter().map(|(d, g)| (*d, *g)).collect();
        let norm = |w: &Workspace, via: &dyn Fn(u64) -> u64| -> Vec<(Node, u64, bool)> {
            w.tabs.iter().map(|t| (map_node(&t.root, &|p| Some(via(p))).unwrap(), via(t.focus), t.zoomed.is_some())).collect()
        };
        let want = norm(&ws, &|g| d_of_g[&g]);
        let got = norm(&restored, &|g| *g_of_d.iter().find(|(_, v)| **v == g).map(|(d, _)| d).unwrap());
        assert_eq!(want, got, "tabs, splits, ratios, orientation, focus and zoom come back");
        assert_eq!(restored.active, ws.active);

        // Every shell is still alive and answers.
        for (&g, &d) in &ids {
            c2.attach(d, 80, 24, 100).unwrap();
            c2.input(d, format!("echo alive-{g}-$((6*7))\n").as_bytes()).unwrap();
            let want = format!("alive-{g}-42");
            let end = Instant::now() + Duration::from_secs(10);
            let mut acc = String::new();
            while !acc.contains(&want) && Instant::now() < end {
                if let Ok(Msg::Output { pane, data }) = c2.next_event(Duration::from_millis(200))
                    && pane == d
                {
                    acc.push_str(&String::from_utf8_lossy(&data));
                }
            }
            assert!(acc.contains(&want), "pane {g}: {acc:?}");
        }

        // Closing a pane in the GUI kills the daemon pane and the tree follows.
        c2.kill_pane(ids[&t3]).unwrap();
        assert_eq!(c2.tree("t").unwrap().windows[0].tabs.len(), 2);
        daemon.shutdown();
    }

    /// Every GUI tab is a daemon tab with the same panes, the same split tree (shape, orientation, order, ratios) and the same order.
    fn assert_mirrored(c: &Client, session: &str, ws: &Workspace, ids: &HashMap<u64, u64>) {
        let d = c.tree(session).unwrap().windows.into_iter().next().unwrap();
        assert_eq!(d.tabs.len(), ws.tabs.len(), "same number of tabs");
        for (gt, dt) in ws.tabs.iter().zip(&d.tabs) {
            let node = map_node(&gt.root, &|g| ids.get(&g).copied()).unwrap();
            assert_eq!(tree_items(&node), tree_items(&dt.root), "same tree");
        }
    }

    fn alive(c: &Client, panes: impl IntoIterator<Item = u64>) {
        for d in panes {
            c.attach(d, 80, 24, 100).unwrap();
            c.input(d, format!("echo alive-{d}-$((6*7))\n").as_bytes()).unwrap();
            let want = format!("alive-{d}-42");
            let end = Instant::now() + Duration::from_secs(10);
            let mut acc = String::new();
            while !acc.contains(&want) && Instant::now() < end {
                if let Ok(Msg::Output { pane, data }) = c.next_event(Duration::from_millis(200))
                    && pane == d
                {
                    acc.push_str(&String::from_utf8_lossy(&data));
                }
            }
            assert!(acc.contains(&want), "pane {d}: {acc:?}");
        }
    }

    #[test]
    fn every_window_records_its_own_session_file() {
        let dir = tmp();
        let first = dir.join("session.toml");
        assert_eq!(window_session_path(&first, 0), first);
        assert_eq!(window_session_path(&first, 3), dir.join("session-3.toml"));
        let save = |n: u64, tree: Option<&str>| {
            let mut ws = Workspace::with_id_base(n * 1000);
            ws.new_tab();
            let s = SavedSession { version: 1, workspace: ws, panes: vec![], mux_tree: tree.map(str::to_string) };
            crate::session_file::write_atomic(&window_session_path(&first, n), &s.to_toml().unwrap()).unwrap();
        };
        // Windows 1 and 4 survived (2 and 3 were closed for good), 5 repeats window 4, 6 is the first window's own tree, 7 has no tree.
        save(1, Some("w1"));
        save(4, Some("w4"));
        save(5, Some("w4"));
        save(6, Some("w0"));
        save(7, None);
        let found = scan_windows(&first, "w0");
        assert_eq!(found.iter().map(|s| s.mux_tree.clone().unwrap()).collect::<Vec<_>>(), ["w1", "w4"]);
        // Renumbered 1..2, the rest removed.
        let on_disk: Vec<u64> = (1..=8).filter(|n| window_session_path(&first, *n).exists()).collect();
        assert_eq!(on_disk, [1, 2]);
        let second = SavedSession::from_toml(&std::fs::read_to_string(window_session_path(&first, 2)).unwrap()).unwrap();
        assert_eq!(second.mux_tree.as_deref(), Some("w4"));
    }

    #[test]
    fn a_nested_grid_is_mirrored_exactly() {
        use termira_layout::Spec;
        let base = tmp();
        let mut cfg = DaemonConfig::new(Paths::in_dir(&base));
        cfg.snapshot_interval = Duration::ZERO;
        let daemon = Daemon::start(cfg).unwrap();
        let c = client(&base);

        // A 3x3 grid as `open_layout` builds it, panes created one by one (each next to its nearest sibling), then odd ratios.
        let mut ws = Workspace::empty();
        let mut ids = HashMap::new();
        let (node, _) = {
            let mut it: Vec<u64> = (0..9).map(|_| ws.alloc()).collect();
            it.reverse();
            Spec::grid(3, 3).build(&mut || it.pop().unwrap())
        };
        ws.push_tab(Tab::from_node(node));
        let first = ws.tabs[0].panes()[0];
        // Daemon panes appear in the order the GUI spawns them: the first alone, then each next to a pane already there.
        let mut spawned = vec![first];
        create(&c, &Workspace::empty(), &mut ids, first);
        for g in ws.tabs[0].panes().into_iter().skip(1) {
            let near = place(&ws.tabs[0].root, g, &|x| ids.get(&x).filter(|_| spawned.contains(&x)).copied());
            let (o, d) = near.unwrap();
            ids.insert(g, c.split(d, o == Orientation::Vertical, sh()).unwrap());
            spawned.push(g);
        }
        let mut path_ratio = 0.2f32;
        let mut paths: Vec<Vec<bool>> = vec![vec![]];
        let mut k = 0;
        while k < paths.len() {
            let p = paths[k].clone();
            if ws.tabs[0].set_ratio(&p, path_ratio) {
                path_ratio = if path_ratio > 0.75 { 0.25 } else { path_ratio + 0.113 };
                for b in [false, true] {
                    let mut q = p.clone();
                    q.push(b);
                    paths.push(q);
                }
            }
            k += 1;
        }
        let t2 = ws.alloc();
        ws.push_tab(Tab::new(t2));
        create(&c, &ws, &mut ids, t2);
        let p = ws.tabs[0].panes();
        ws.tabs[0].swap(p[0], p[8]);
        ws.tabs[0].rotate(p[4]);

        sync_tree(&c, "t", &ids, &ws).unwrap();
        assert_mirrored(&c, "t", &ws, &ids);
        sync_tree(&c, "t", &ids, &ws).unwrap();
        assert_mirrored(&c, "t", &ws, &ids);

        // And it comes back the same after a restart of the GUI.
        let (restored, map) = workspace_of(&c.tree("t").unwrap().windows[0], 0);
        let g_of_d: HashMap<u64, u64> = map.clone();
        let back: HashMap<u64, u64> = ids.iter().map(|(g, d)| (*g, g_of_d[d])).collect();
        for (gt, rt) in ws.tabs.iter().zip(&restored.tabs) {
            let a = map_node(&gt.root, &|g| Some(back[&g])).unwrap();
            assert_eq!(tree_items(&a), tree_items(&rt.root));
        }
        alive(&c, ids.values().copied());
        daemon.shutdown();
    }

    #[test]
    fn a_pane_moved_to_another_tab_or_window_is_mirrored_and_restored() {
        let base = tmp();
        let mut cfg = DaemonConfig::new(Paths::in_dir(&base));
        cfg.snapshot_interval = Duration::ZERO;
        let daemon = Daemon::start(cfg).unwrap();
        let c = client(&base);

        let mut ws = Workspace::empty();
        let mut ids = HashMap::new();
        let a = ws.alloc();
        ws.push_tab(Tab::new(a));
        create(&c, &ws, &mut ids, a);
        let a2 = ws.alloc();
        assert!(ws.tabs[0].split(a, Orientation::Vertical, a2, false));
        create(&c, &ws, &mut ids, a2);
        let a3 = ws.alloc();
        assert!(ws.tabs[0].split(a2, Orientation::Horizontal, a3, false));
        create(&c, &ws, &mut ids, a3);
        let b = ws.alloc();
        ws.push_tab(Tab::new(b));
        create(&c, &ws, &mut ids, b);
        sync_tree(&c, "t", &ids, &ws).unwrap();
        assert_mirrored(&c, "t", &ws, &ids);

        // `move_pane_to_new_tab`: a3 gets a tab of its own right after tab 0.
        assert!(ws.tabs[0].close(a3));
        ws.tabs.insert(1, Tab::new(a3));
        ws.active = 1;
        sync_tree(&c, "t", &ids, &ws).unwrap();
        let tree = c.tree("t").unwrap();
        assert_eq!(tree.panes.len(), 4, "no pane was lost or restarted");
        assert_mirrored(&c, "t", &ws, &ids);
        assert_eq!(tree.windows[0].tabs.len(), 3);

        // A pane moved into another existing tab, with a ratio set after the move.
        assert!(ws.tabs[0].close(a2));
        assert!(ws.tabs[2].split(b, Orientation::Vertical, a2, false));
        ws.tabs[2].set_ratio(&[], 0.35);
        ws.active = 2;
        sync_tree(&c, "t", &ids, &ws).unwrap();
        assert_mirrored(&c, "t", &ws, &ids);

        // A tab handed to another window: its panes move to a session of their own (the way `mux_tree_adopt` does) and the old
        // window's tree follows.
        let handed = ws.tabs.remove(1);
        ws.active = 0;
        let moved: Vec<u64> = handed.panes();
        let mut ids2 = HashMap::new();
        for (i, g) in moved.iter().enumerate() {
            let d = ids.remove(g).unwrap();
            c.layout("t2", 0, LayoutOp::MovePane { pane: d, tab: if i == 0 { termira_mux::NEW_TAB } else { 0 }, vertical: false }).unwrap();
            ids2.insert(*g, d);
        }
        let mut ws2 = Workspace::with_id_base(1000);
        ws2.tabs = vec![handed];
        sync_tree(&c, "t", &ids, &ws).unwrap();
        sync_tree(&c, "t2", &ids2, &ws2).unwrap();
        assert_mirrored(&c, "t", &ws, &ids);
        assert_mirrored(&c, "t2", &ws2, &ids2);
        assert_eq!(c.list_sessions().unwrap().len(), 2);

        // Both windows are rebuilt from the daemon, every shell alive.
        drop(c);
        let c2 = client(&base);
        for (name, w, m) in [("t", &ws, &ids), ("t2", &ws2, &ids2)] {
            let (restored, map) = workspace_of(&c2.tree(name).unwrap().windows[0], 1000);
            assert_eq!(restored.tabs.len(), w.tabs.len());
            let back: HashMap<u64, u64> = m.iter().map(|(g, d)| (*g, map[d])).collect();
            for (gt, rt) in w.tabs.iter().zip(&restored.tabs) {
                let n = map_node(&gt.root, &|g| Some(back[&g])).unwrap();
                assert_eq!(tree_items(&n), tree_items(&rt.root));
            }
            assert!(restored.all_panes().iter().all(|p| *p > 1000), "ids in the window's range");
        }
        alive(&c2, ids.values().chain(ids2.values()).copied());
        daemon.shutdown();
    }
}
