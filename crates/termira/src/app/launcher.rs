//! Launcher for profiles and SSH hosts (reads `~/.ssh/config`).

use std::path::PathBuf;


use super::App;
use crate::ui::{Item, Cmd, Overlay};

impl App {
    /// Hosts of `~/.ssh/config` (no wildcards), for the launcher.
    pub fn ssh_hosts() -> Vec<String> {
        let Some(h) = std::env::var_os("HOME") else { return vec![] };
        let Ok(text) = std::fs::read_to_string(PathBuf::from(h).join(".ssh/config")) else { return vec![] };
        parse_ssh_hosts(&text)
    }

    pub fn open_launcher(&mut self) {
        let mut items: Vec<Item> = self
            .cfg
            .launch_menu
            .iter()
            .map(|e| Item::new(e.name.clone(), e.command.clone(), Cmd::Run { command: e.command.clone(), cwd: e.cwd.clone(), profile: e.profile.clone(), persistent: e.persistent }))
            .collect();
        for d in &self.cfg.domains {
            let who = d.user.as_ref().map_or(d.host.clone(), |u| format!("{u}@{}", d.host));
            items.push(Item::new(format!("domain: {} (mux over ssh)", d.name), who, Cmd::Domain(d.name.clone())));
        }
        if self.cfg.ssh_hosts_in_launcher {
            for h in Self::ssh_hosts() {
                items.push(Item::new(format!("ssh: {h}"), "", Cmd::Run { command: format!("ssh {}", crate::clipboard::shell_quote(&h)), cwd: None, profile: None, persistent: false }));
                let name: String = h.chars().filter(|c| c.is_ascii_alphanumeric() || "._-".contains(*c)).collect();
                items.push(Item::new(
                    format!("ssh: {h} (persistent, needs termira there)"),
                    "",
                    Cmd::Run {
                        command: format!("ssh -t {} 'termira keeper attach --create ssh-{name}'", crate::clipboard::shell_quote(&h)),
                        cwd: None,
                        profile: None,
                        persistent: false,
                    },
                ));
                items.push(Item::new(
                    format!("ssh: {h} (install the terminfo into the host's ~/.terminfo, without termira there)"),
                    "",
                    Cmd::Run {
                        command: format!("ssh -t {} {}", crate::clipboard::shell_quote(&h), crate::clipboard::shell_quote(&termira_shell::ssh::terminfo_via_tic_then("exec \"${SHELL:-sh}\" -l"))),
                        cwd: None,
                        profile: None,
                        persistent: false,
                    },
                ));
            }
        }
        for n in self.cfg.layouts.keys() {
            items.push(Item::new(format!("layout: {n}"), "", Cmd::Layout(n.clone())));
        }
        for n in self.cfg.profiles.keys() {
            items.push(Item::new(format!("new tab: profile {n}"), "", Cmd::NewTabProfile(n.clone())));
        }
        let filtered = (0..items.len()).collect();
        self.overlay = Overlay::Palette { title: "Launch".into(), query: String::new(), items, filtered, sel: 0 };
        self.request_redraw();
    }

    // ---- palette / menus / hints -------------------------------------------------------
}

/// Hosts named in `Host` lines of an OpenSSH client configuration, skipping patterns.
pub fn parse_ssh_hosts(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let l = line.trim();
        let Some(rest) = l.strip_prefix("Host ").or_else(|| l.strip_prefix("Host\t")).or_else(|| l.strip_prefix("host ")) else { continue };
        for h in rest.split_whitespace() {
            if !h.contains(['*', '?', '!']) && !out.iter().any(|x| x == h) {
                out.push(h.to_string());
            }
        }
    }
    out.sort();
    out
}
