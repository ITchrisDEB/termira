//! Layout operations that re-parent panes or replace a whole split tree: `LayoutOp::MovePane` and `LayoutOp::SetTree`.
//! Everything goes through `termira_layout` (`Tab::split`, `Workspace::close_pane`, `Workspace::push_tab`), like the other layout ops.

use std::sync::Arc;

use termira_layout::{Node, Orientation, Tab, MIN_RATIO};

use crate::daemon::{now, Inner};
use crate::proto::{ErrCode, Msg, PaneId, TreeItem, NEW_TAB};
use crate::state::SessionNode;

const MAX_DEPTH: usize = 128;

fn permille(r: f32) -> u16 {
    (r * 1000.0).round().clamp(MIN_RATIO * 1000.0, (1.0 - MIN_RATIO) * 1000.0) as u16
}

/// The split tree in preorder, with ratios in permille (what `LayoutOp::SetTree` carries and what compares two trees exactly).
pub fn tree_items(n: &Node) -> Vec<TreeItem> {
    fn go(n: &Node, out: &mut Vec<TreeItem>) {
        match n {
            Node::Pane { id } => out.push(TreeItem::Pane(*id)),
            Node::Split { orientation, ratio, a, b } => {
                out.push(TreeItem::Split { vertical: *orientation == Orientation::Vertical, permille: permille(*ratio) });
                go(a, out);
                go(b, out);
            }
        }
    }
    let mut v = Vec::new();
    go(n, &mut v);
    v
}

/// The tree of `items`; `None` if it is malformed (missing or extra items, too deep, duplicate panes).
pub fn node_of(items: &[TreeItem]) -> Option<Node> {
    fn go(it: &mut std::slice::Iter<TreeItem>, depth: usize) -> Option<Node> {
        if depth > MAX_DEPTH {
            return None;
        }
        Some(match it.next()? {
            TreeItem::Pane(id) => Node::Pane { id: *id },
            TreeItem::Split { vertical, permille } => {
                let o = if *vertical { Orientation::Vertical } else { Orientation::Horizontal };
                let ratio = (f32::from(*permille) / 1000.0).clamp(MIN_RATIO, 1.0 - MIN_RATIO);
                Node::Split { orientation: o, ratio, a: Box::new(go(it, depth + 1)?), b: Box::new(go(it, depth + 1)?) }
            }
        })
    }
    let mut it = items.iter();
    let n = go(&mut it, 0)?;
    if it.next().is_some() {
        return None;
    }
    let mut p = n.panes();
    p.sort_unstable();
    p.windows(2).all(|w| w[0] != w[1]).then_some(n)
}

/// `LayoutOp::SetTree`: false if the items are malformed or do not hold exactly the tab's panes.
pub(crate) fn set_tree(t: &mut Tab, items: &[TreeItem]) -> bool {
    let Some(root) = node_of(items) else { return false };
    let (mut a, mut b) = (root.panes(), t.panes());
    a.sort_unstable();
    b.sort_unstable();
    if a != b {
        return false;
    }
    t.root = root;
    true
}

/// Removes `pane` from its tab (a tab or window left empty goes away).
fn detach(s: &mut SessionNode, pane: PaneId) {
    for w in &mut s.windows {
        if w.find(pane).is_some() {
            w.close_pane(pane);
        }
    }
    s.windows.retain(|w| !w.tabs.is_empty());
}

fn err(code: ErrCode, m: &str) -> Msg {
    Msg::err(code, m)
}

/// `LayoutOp::MovePane`. Returns the reply and the session that disappeared (its last pane left), if any.
pub(crate) fn move_pane(inner: &Arc<Inner>, session: &str, window: u32, pane: PaneId, tab: u32, vertical: bool) -> (Msg, Option<String>) {
    let notfound = |w: &str| (err(ErrCode::NotFound, &format!("{w} not found")), None);
    let o = if vertical { Orientation::Vertical } else { Orientation::Horizontal };
    let mut gone = None;
    let src;
    {
        let mut st = inner.state.lock().unwrap();
        let Some((name, sw, tab_panes, n_in_session)) = st.sessions.values().find(|s| s.contains(pane)).and_then(|s| {
            let (sw, w) = s.windows.iter().enumerate().find(|(_, w)| w.find(pane).is_some())?;
            let i = w.find(pane)?;
            Some((s.name.clone(), sw, w.tabs[i].panes(), s.panes().len()))
        }) else {
            return notfound("pane");
        };
        src = name;
        if !st.sessions.contains_key(session) {
            if !crate::conn::valid_name(session) {
                return (err(ErrCode::Invalid, "invalid session name"), None);
            }
            if window != 0 || tab != NEW_TAB {
                return notfound("session");
            }
            if n_in_session == 1 {
                // The whole session is that pane: it is renamed.
                let mut node = st.sessions.remove(&src).expect("found");
                node.name = session.to_string();
                st.sessions.insert(session.to_string(), node);
            } else {
                if let Some(s) = st.sessions.get_mut(&src) {
                    detach(s, pane);
                }
                st.sessions.insert(session.to_string(), SessionNode::new(session, now(), pane));
            }
        } else {
            let same = src == session;
            let Some(dw) = st.sessions[session].windows.get(window as usize) else { return notfound("window") };
            let anchor = match tab {
                NEW_TAB => None,
                t => match dw.tabs.get(t as usize) {
                    Some(t) => Some(t.focus),
                    None => return notfound("tab"),
                },
            };
            if same && (anchor.is_some_and(|a| tab_panes.contains(&a)) || (anchor.is_none() && tab_panes.len() == 1)) {
                // Already in that tab, or alone in a tab and asked for a tab of its own.
                return (Msg::Ok, None);
            }
            let src_window_empties = tab_panes.len() == 1 && st.sessions[&src].windows[sw].tabs.len() == 1;
            if !same && n_in_session == 1 {
                st.sessions.remove(&src);
                gone = Some(src.clone());
            } else if let Some(s) = st.sessions.get_mut(&src) {
                detach(s, pane);
            }
            let dest = st.sessions.get_mut(session).expect("checked");
            // A window that emptied before the destination one shifts it down.
            let wi = if same && src_window_empties && sw < window as usize { window as usize - 1 } else { window as usize };
            let w = &mut dest.windows[wi];
            match anchor.and_then(|a| w.find(a)) {
                Some(i) => {
                    let f = w.tabs[i].focus;
                    w.tabs[i].split(f, o, pane, false);
                    w.active = i;
                }
                None => w.push_tab(Tab::new(pane)),
            }
        }
    }
    if src != session {
        inner.notify_tree(&src);
    }
    inner.notify_tree(session);
    (Msg::Ok, gone)
}
