//! Hints: detect URLs and paths in the grid and activate them.

use std::path::PathBuf;

use termira_term::hints::Hint;

use super::App;
use crate::ui::Overlay;

impl App {
    pub fn open_hints(&mut self) {
        let Some(id) = self.focused_id() else { return };
        self.refresh_hints(id, true);
        let hints = self.panes.get(&id).map(|p| p.hints.clone()).unwrap_or_default();
        if hints.is_empty() {
            self.toast("Nothing to open on screen");
            return;
        }
        let labels = crate::ui::hint_labels(hints.len());
        self.overlay = Overlay::Hints { hints: labels.into_iter().zip(hints).collect(), typed: String::new() };
        self.request_redraw();
    }

    pub fn refresh_hints(&mut self, id: u64, force: bool) {
        let enabled = self.cfg.hints.enabled;
        let Some(p) = self.panes.get_mut(&id) else { return };
        if !enabled {
            p.hints.clear();
            return;
        }
        if !p.hints_stale && !force {
            return;
        }
        let cwd = p.session.cwd();
        p.hints = self.detector.detect(&*p.session.term(), cwd.as_deref());
        p.hints_stale = false;
    }

    pub fn activate_hint(&mut self, h: &Hint, copy: bool) {
        use termira_term::hints::HintKind;
        if copy {
            self.clip.set(&h.text, false);
            self.toast(format!("Copied {}", h.text));
            return;
        }
        let opener = if self.cfg.hints.opener.is_empty() { (if cfg!(target_os = "macos") { "open" } else { "xdg-open" }).to_string() } else { self.cfg.hints.opener.clone() };
        match &h.kind {
            HintKind::Custom(name) => {
                if let Some(rule) = self.cfg.hints.rules.iter().find(|r| &r.name == name) {
                    // The text comes from a program's output: it is quoted so it cannot add commands.
                    let cmd = rule.command.replace("{}", &crate::clipboard::shell_quote(&h.text));
                    let _ = std::process::Command::new("sh").arg("-c").arg(cmd).spawn();
                }
            }
            HintKind::Email => {
                let uri = format!("mailto:{}", h.text);
                match termira_term::hints::check_openable(&uri) {
                    Ok(()) => {
                        let _ = std::process::Command::new(&opener).arg(uri).spawn();
                    }
                    Err(why) => self.toast(format!("Link not opened: {why}")),
                }
            }
            HintKind::Path => {
                let (file, _, _) = termira_term::hints::strip_line_col(&h.text);
                let base = self.focused_pane().and_then(|p| p.session.cwd());
                let path = if let Some(rest) = file.strip_prefix("~/") {
                    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(rest)).unwrap_or_else(|| PathBuf::from(file))
                } else if file.starts_with('/') {
                    PathBuf::from(file)
                } else {
                    base.unwrap_or_default().join(file)
                };
                // A relative path that started with `-` would be read as an option of the opener program.
                let path = if path.is_relative() { PathBuf::from("./").join(path) } else { path };
                let _ = std::process::Command::new(&opener).arg(path).spawn();
            }
            HintKind::Hash | HintKind::Ip => {
                self.clip.set(&h.text, false);
                self.toast(format!("Copied {}", h.text));
            }
            HintKind::Url | HintKind::Hyperlink => match termira_term::hints::check_openable(&h.text) {
                Ok(()) => {
                    let _ = std::process::Command::new(&opener).arg(&h.text).spawn();
                }
                Err(why) => self.toast(format!("Link not opened: {why}")),
            },
        }
    }

    // ---- layouts, sessions -------------------------------------------------------------
}
