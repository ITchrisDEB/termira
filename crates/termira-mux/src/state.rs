//! Persistent tree sessions > windows > tabs > panes. Windows are
//! `termira_layout::Workspace` values (tabs and splits); pane identifiers are assigned by
//! the daemon, globally.

use serde::{Deserialize, Serialize};
use termira_layout::{Orientation, Tab, Workspace};

use crate::proto::{LayoutOp, PaneId};

/// Description of a pane, as seen by clients and written to disk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaneInfo {
    pub id: PaneId,
    #[serde(default)]
    pub title: Option<String>,
    /// No process left: read-only (restored from disk or exited).
    #[serde(default)]
    pub dead: bool,
    #[serde(default)]
    pub exit: Option<i32>,
    pub cols: u16,
    pub rows: u16,
    #[serde(default)]
    pub pid: u32,
    #[serde(default)]
    pub argv: Vec<String>,
    #[serde(default)]
    pub cwd: Option<String>,
}

/// Complete view of a session, exchanged as JSON (`Msg::Tree`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionTree {
    pub name: String,
    pub created: u64,
    pub windows: Vec<Workspace>,
    pub panes: Vec<PaneInfo>,
}

/// Session on the daemon side (without the panes themselves).
#[derive(Debug, Clone)]
pub struct SessionNode {
    pub name: String,
    pub created: u64,
    pub windows: Vec<Workspace>,
}

fn workspace_with(pane: PaneId) -> Workspace {
    let mut ws = Workspace::empty();
    ws.push_tab(Tab::new(pane));
    ws
}

impl SessionNode {
    pub fn new(name: &str, created: u64, first: PaneId) -> SessionNode {
        SessionNode { name: name.to_string(), created, windows: vec![workspace_with(first)] }
    }

    pub fn panes(&self) -> Vec<PaneId> {
        self.windows.iter().flat_map(|w| w.tabs.iter().flat_map(|t| t.panes())).collect()
    }

    pub fn contains(&self, pane: PaneId) -> bool {
        self.windows.iter().any(|w| w.find(pane).is_some())
    }

    pub fn new_window(&mut self, pane: PaneId) -> usize {
        self.windows.push(workspace_with(pane));
        self.windows.len() - 1
    }

    pub fn new_tab(&mut self, window: usize, pane: PaneId) -> bool {
        match self.windows.get_mut(window) {
            Some(w) => {
                w.push_tab(Tab::new(pane));
                true
            }
            None => false,
        }
    }

    /// Splits `target`; the new pane takes focus.
    pub fn split(&mut self, target: PaneId, vertical: bool, new_id: PaneId) -> bool {
        let o = if vertical { Orientation::Vertical } else { Orientation::Horizontal };
        for w in &mut self.windows {
            if let Some(i) = w.find(target) {
                let ok = w.tabs[i].split(target, o, new_id, false);
                if ok {
                    w.active = i;
                }
                return ok;
            }
        }
        false
    }

    /// Removes a pane; returns true if the session is now empty.
    pub fn remove_pane(&mut self, id: PaneId) -> bool {
        for w in &mut self.windows {
            if w.find(id).is_some() {
                w.close_pane(id);
            }
        }
        self.windows.retain(|w| !w.tabs.is_empty());
        self.windows.is_empty()
    }

    pub fn focus_pane(&mut self, id: PaneId) -> bool {
        for w in &mut self.windows {
            if let Some(i) = w.find(id) {
                w.active = i;
                w.tabs[i].focus = id;
                return true;
            }
        }
        false
    }

    /// Applies a layout operation to one window. Returns the panes that left the tree (closed tab).
    pub fn layout(&mut self, window: usize, op: &LayoutOp) -> Result<Vec<PaneId>, &'static str> {
        let w = self.windows.get_mut(window).ok_or("window")?;
        let ok = |b: bool, what| if b { Ok(Vec::new()) } else { Err(what) };
        match op {
            LayoutOp::SetRatio { tab, path, permille } => {
                let t = w.tabs.get_mut(*tab as usize).ok_or("tab")?;
                ok(t.set_ratio(path, f32::from(*permille) / 1000.0), "split")
            }
            LayoutOp::Equalize { tab } => {
                w.tabs.get_mut(*tab as usize).ok_or("tab")?.equalize();
                Ok(Vec::new())
            }
            LayoutOp::Rotate { pane } => {
                let i = w.find(*pane).ok_or("pane")?;
                ok(w.tabs[i].rotate(*pane), "split")
            }
            LayoutOp::Swap { a, b } => {
                let i = w.find(*a).ok_or("pane")?;
                if w.find(*b) != Some(i) {
                    return Err("pane");
                }
                w.tabs[i].swap(*a, *b);
                Ok(Vec::new())
            }
            LayoutOp::ToggleZoom { tab } => {
                w.tabs.get_mut(*tab as usize).ok_or("tab")?.toggle_zoom();
                Ok(Vec::new())
            }
            LayoutOp::CloseTab { tab } => {
                let gone = w.tabs.get(*tab as usize).ok_or("tab")?.panes();
                w.close_tab(*tab as usize);
                Ok(gone)
            }
            LayoutOp::MoveTab { forward } => {
                w.move_tab(*forward);
                Ok(Vec::new())
            }
            // Handled by the connection (the pane may come from another session): see `reparent::move_pane`.
            LayoutOp::MovePane { .. } => Err("pane"),
            LayoutOp::SetTree { tab, items } => {
                let t = w.tabs.get_mut(*tab as usize).ok_or("tab")?;
                ok(crate::reparent::set_tree(t, items), "tree")
            }
        }
    }

    pub fn select_tab(&mut self, window: usize, tab: usize) -> bool {
        match self.windows.get_mut(window) {
            Some(w) if tab < w.tabs.len() => {
                w.active = tab;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arbre() {
        let mut s = SessionNode::new("a", 0, 1);
        assert!(s.split(1, true, 2));
        assert!(s.new_tab(0, 3));
        let w = s.new_window(4);
        assert_eq!(w, 1);
        assert_eq!(s.panes(), vec![1, 2, 3, 4]);
        assert!(s.focus_pane(2));
        assert!(!s.split(99, true, 5));
        assert!(!s.remove_pane(2));
        assert!(!s.remove_pane(3));
        assert!(!s.remove_pane(4));
        assert!(s.remove_pane(1));
        // JSON round trip
        let t = SessionTree { name: "a".into(), created: 0, windows: SessionNode::new("a", 0, 1).windows, panes: vec![] };
        let j = serde_json::to_string(&t).unwrap();
        assert_eq!(serde_json::from_str::<SessionTree>(&j).unwrap(), t);
    }
}
