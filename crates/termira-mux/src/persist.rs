//! Persistence on disk: `layout.json` (tree + pane descriptions) and one VT
//! snapshot per pane (`pane-N.snap`). Atomic writes (temporary file then rename), mode 0600.

use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use serde::{Deserialize, Serialize};
use termira_layout::Workspace;

use crate::paths::{ensure_private_dir, Paths};
use crate::proto::PaneId;
use crate::state::PaneInfo;

const SNAP_MAGIC: &[u8; 5] = b"TMRA1";
const LAYOUT_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
pub struct StoredSession {
    pub name: String,
    pub created: u64,
    pub windows: Vec<Workspace>,
}

#[derive(Serialize, Deserialize)]
pub struct StoredLayout {
    pub version: u32,
    pub next_pane: PaneId,
    pub sessions: Vec<StoredSession>,
    pub panes: Vec<PaneInfo>,
}

impl StoredLayout {
    pub fn new(next_pane: PaneId, sessions: Vec<StoredSession>, panes: Vec<PaneInfo>) -> StoredLayout {
        StoredLayout { version: LAYOUT_VERSION, next_pane, sessions, panes }
    }
}

fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    let _ = fs::remove_file(&tmp);
    let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
    f.write_all(data)?;
    f.sync_all()?;
    drop(f);
    fs::rename(tmp, path)
}

/// Writes the layout and snapshots, then deletes files of panes that are gone.
pub fn save(paths: &Paths, layout: &StoredLayout, snaps: &[(PaneId, u16, u16, Vec<u8>)]) -> io::Result<()> {
    ensure_private_dir(&paths.state)?;
    for (id, cols, rows, data) in snaps {
        let mut v = Vec::with_capacity(data.len() + 9);
        v.extend_from_slice(SNAP_MAGIC);
        v.extend_from_slice(&cols.to_le_bytes());
        v.extend_from_slice(&rows.to_le_bytes());
        v.extend_from_slice(data);
        write_atomic(&paths.pane_file(*id), &v)?;
    }
    let json = serde_json::to_vec_pretty(layout).map_err(io::Error::other)?;
    write_atomic(&paths.layout_file(), &json)?;
    if let Ok(rd) = fs::read_dir(&paths.state) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let id = name.strip_prefix("pane-").and_then(|s| s.strip_suffix(".snap")).and_then(|s| s.parse::<u64>().ok());
            if let Some(id) = id {
                if !layout.panes.iter().any(|p| p.id == id) {
                    let _ = fs::remove_file(e.path());
                }
            }
        }
    }
    Ok(())
}

/// Reads a pane snapshot; `None` if it is missing or corrupt.
pub fn load_snapshot(paths: &Paths, id: PaneId) -> Option<(u16, u16, Vec<u8>)> {
    let b = fs::read(paths.pane_file(id)).ok()?;
    if b.len() < 9 || &b[..5] != SNAP_MAGIC {
        return None;
    }
    Some((u16::from_le_bytes([b[5], b[6]]), u16::from_le_bytes([b[7], b[8]]), b[9..].to_vec()))
}

/// Reads the layout; `Ok(None)` if there is none, an error if it is unreadable.
pub fn load_layout(paths: &Paths) -> io::Result<Option<StoredLayout>> {
    let b = match fs::read(paths.layout_file()) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let l: StoredLayout = serde_json::from_slice(&b).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if l.version != LAYOUT_VERSION {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "version de mise en page inconnue"));
    }
    Ok(Some(l))
}
