//! Connection manager: SSH, serial and commands saved in `connections.toml` (next to the
//! configuration), plus the serial ports detected on the machine. A choice opens in a new tab: SSH and
//! commands in a PTY, a serial port shown like a shell. SFTP launches the system's `sftp` (no SFTP
//! protocol is reimplemented). Building the `ssh` command line never goes through a shell (see `termira-conn`).

use termira_conn::model::{Connection, Kind, Launch, SerialSpec};
use termira_conn::serial::SerialConfig;

use super::{App, SpawnReq};
use crate::ui::{Cmd, Item, Overlay};

impl App {
    fn connections_file(&self) -> std::path::PathBuf {
        self.cfg_path.parent().map(|d| d.join("connections.toml")).unwrap_or_else(|| "connections.toml".into())
    }

    /// Action `connections`.
    pub(crate) fn connections_open(&mut self) {
        let mut conns: Vec<Connection> = match termira_conn::store::load(&self.connections_file()) {
            Ok(c) => c,
            Err(e) => return self.toast(e.lines().next().unwrap_or("connections.toml: invalid").to_string()),
        };
        conns.sort_by(|a, b| (a.group.as_deref().unwrap_or(""), a.name.as_str()).cmp(&(b.group.as_deref().unwrap_or(""), b.name.as_str())));
        let mut items: Vec<Item> = Vec::new();
        for c in &conns {
            let (kind, detail) = match &c.kind {
                Kind::Ssh(s) => ("ssh", format!("{}{}", s.user.as_ref().map(|u| format!("{u}@")).unwrap_or_default(), s.host)),
                Kind::Serial(s) => ("serial", format!("{} @ {}", s.device, s.config.baud)),
                Kind::Command(a) => ("command", a.join(" ")),
            };
            let group = c.group.as_ref().map(|g| format!("{g} / ")).unwrap_or_default();
            if let Ok(l) = c.launch() {
                items.push(Item::new(format!("{group}{}", c.name), format!("{kind} · {detail}"), Cmd::Connect(c.name.clone(), l)));
            }
            if let Ok(cl) = c.sftp() {
                let mut argv = vec![cl.program.clone()];
                argv.extend(cl.args.iter().cloned());
                items.push(Item::new(format!("{group}{} (sftp)", c.name), format!("sftp · {detail}"), Cmd::Connect(format!("{} (sftp)", c.name), Launch::Process(argv))));
            }
        }
        for p in termira_conn::detect::detect_ports() {
            let device = p.by_id.clone().unwrap_or_else(|| p.path.clone()).display().to_string();
            let spec = SerialSpec { device: p.path.display().to_string(), config: SerialConfig::default() };
            items.push(Item::new(format!("serial {}", p.path.display()), format!("detected · 115200 8N1 · {device}"), Cmd::Connect(p.path.display().to_string(), Launch::Serial(spec))));
        }
        if items.is_empty() {
            return self.toast(format!("No connection: describe them in {} (see docs/CONNECTIONS.md)", self.connections_file().display()));
        }
        let filtered: Vec<usize> = (0..items.len()).collect();
        self.overlay = Overlay::Palette { title: "Connections".into(), query: String::new(), items, filtered, sel: 0 };
        self.request_redraw();
    }

    /// `msg connect ID [--sftp]`.
    pub(crate) fn connect_by_id(&mut self, id: &str, sftp: bool) -> Result<(), String> {
        let conns = termira_conn::store::load(&self.connections_file())?;
        let c = conns.iter().find(|c| c.id == id).ok_or_else(|| format!("no connection `{id}` in {}", self.connections_file().display()))?;
        if sftp {
            let cl = c.sftp().map_err(|e| e.to_string())?;
            let mut argv = vec![cl.program.clone()];
            argv.extend(cl.args.iter().cloned());
            self.connect(format!("{} (sftp)", c.name), Launch::Process(argv));
        } else {
            let l = c.launch().map_err(|e| e.to_string())?;
            self.connect(c.name.clone(), l);
        }
        Ok(())
    }

    pub(crate) fn connect(&mut self, title: String, launch: Launch) {
        let req = match launch {
            Launch::Process(argv) => SpawnReq { argv: Some(argv), title: Some(title), ..Default::default() },
            Launch::Serial(spec) => SpawnReq { serial: Some(spec), title: Some(title), persistent: Some(false), ..Default::default() },
        };
        self.new_tab(req);
    }
}
