//! Saving and restoring a window: tabs, splits, working directories, titles, groups and
//! (optionally) the text of the scrollback. Terminator only had layouts, which are templates;
//! this is the "restore terminal sessions" feature requested in issues #417, #563 and #1020.

use serde::{Deserialize, Serialize};
use termira_layout::Workspace;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedPane {
    pub id: u64,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub readonly: bool,
    /// Keeper session to re-attach (persistent panes).
    #[serde(default)]
    pub keeper: Option<String>,
    /// Plain text of the scrollback and screen at save time.
    #[serde(default)]
    pub scrollback: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedSession {
    pub version: u32,
    pub workspace: Workspace,
    #[serde(default)]
    pub panes: Vec<SavedPane>,
    /// Daemon session holding the tab/split tree (`general.persistence = "mux"`): the layout is restored from it.
    #[serde(default)]
    pub mux_tree: Option<String>,
}

impl SavedSession {
    pub fn to_toml(&self) -> Result<String, toml::ser::Error> {
        toml::to_string_pretty(self)
    }

    pub fn from_toml(s: &str) -> Result<SavedSession, toml::de::Error> {
        let mut v: SavedSession = toml::from_str(s)?;
        v.workspace.repair();
        Ok(v)
    }

    pub fn pane(&self, id: u64) -> Option<&SavedPane> {
        self.panes.iter().find(|p| p.id == id)
    }
}

/// Write atomically (temp file + rename) so a crash never leaves a half-written session.
pub fn write_atomic(path: &std::path::Path, data: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use termira_layout::Orientation;

    #[test]
    fn roundtrip() {
        let mut ws = Workspace::new();
        ws.split(Orientation::Vertical).unwrap();
        ws.new_tab();
        let s = SavedSession {
            version: 1,
            workspace: ws.clone(),
            mux_tree: None,
            panes: vec![SavedPane { id: 1, cwd: Some("/tmp".into()), title: Some("a \"quoted\" title".into()), scrollback: Some("line1\nline2\n".into()), ..Default::default() }],
        };
        let text = s.to_toml().unwrap();
        let back = SavedSession::from_toml(&text).unwrap();
        assert_eq!(back.workspace, ws);
        assert_eq!(back.pane(1).unwrap().scrollback.as_deref(), Some("line1\nline2\n"));
    }

    #[test]
    fn atomic_write() {
        let d = std::env::temp_dir().join(format!("termira-test-{}", std::process::id()));
        let p = d.join("s.toml");
        write_atomic(&p, "x = 1").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "x = 1");
        let _ = std::fs::remove_dir_all(d);
    }
}
