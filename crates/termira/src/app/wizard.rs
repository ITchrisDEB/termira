//! First-run wizard: when no configuration file exists, three questions (theme, font,
//! shortcut style). Each answer is written to the file at once (template comments kept) and
//! reloaded, so the theme changes in front of you. Escape leaves at any time; the file then exists, so the wizard
//! does not come back. It can be opened later with the `setup-wizard` action.

use super::App;
use crate::ui::{Cmd, Item, Overlay};

/// Well-known ligature fonts (recognised by family name).
const LIGATURE_FONTS: &[&str] = &["fira code", "jetbrains mono", "cascadia code", "cascadia mono", "iosevka", "victor mono", "monaspace", "hasklig", "ibm plex mono"];

impl App {
    /// Call at startup: opens the wizard if this is the first time (no file, no `--config`).
    pub(crate) fn wizard_if_first_run(&mut self) {
        if self.cli.config.is_some() || std::env::var_os("TERMIRA_CONFIG").is_some() || self.cfg_path.exists() {
            return;
        }
        if let Some(d) = self.cfg_path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        // The commented template first: the answers are written into it while keeping its comments.
        if std::fs::write(&self.cfg_path, termira_config::EXAMPLE_CONFIG).is_err() {
            return;
        }
        // The panes do not exist yet: opening happens on the first loop turn that sees one.
        self.wizard_pending = true;
    }

    /// Opens the pending wizard as soon as a pane exists.
    pub(crate) fn wizard_tick(&mut self) {
        if self.wizard_pending && !self.panes.is_empty() && matches!(self.overlay, Overlay::None | Overlay::Message { .. }) {
            self.wizard_pending = false;
            self.wizard_open(1);
        }
    }

    /// Action `setup-wizard`.
    pub(crate) fn wizard_restart(&mut self) {
        if !self.cfg_path.exists()
            && let Some(d) = self.cfg_path.parent()
        {
            let _ = std::fs::create_dir_all(d);
            let _ = std::fs::write(&self.cfg_path, termira_config::EXAMPLE_CONFIG);
        }
        self.wizard_open(1);
    }

    fn wizard_palette(&mut self, title: &str, items: Vec<Item>) {
        let filtered: Vec<usize> = (0..items.len()).collect();
        self.overlay = Overlay::Palette { title: title.to_string(), query: String::new(), items, filtered, sel: 0 };
        self.request_redraw();
    }

    fn wizard_open(&mut self, step: u8) {
        match step {
            1 => {
                let items = termira_config::theme::BUILTIN.iter().map(|t| Item::new(*t, "theme", Cmd::Wizard(1, (*t).to_string()))).collect();
                self.wizard_palette("Welcome to termira (1/3) — choose a theme", items);
            }
            2 => {
                let mut names: Vec<String> = termira_font::discover::scan_dirs(&termira_font::discover::font_dirs()).into_iter().filter(|f| f.monospaced).map(|f| f.names.family).collect();
                names.sort();
                names.dedup();
                // Ligature fonts and Nerd Font first: those are the ones looked for most.
                let rank = |n: &str| {
                    let l = n.to_lowercase();
                    if LIGATURE_FONTS.iter().any(|f| l.contains(f)) {
                        0
                    } else if l.contains("nerd") {
                        1
                    } else {
                        2
                    }
                };
                names.sort_by_key(|n| rank(n));
                let mut items = vec![Item::new("(keep the default font)", "monospace", Cmd::Wizard(2, String::new()))];
                for n in names {
                    let l = n.to_lowercase();
                    let hint = match (LIGATURE_FONTS.iter().any(|f| l.contains(f)), l.contains("nerd")) {
                        (true, true) => "ligatures · Nerd Font",
                        (true, false) => "ligatures",
                        (false, true) => "Nerd Font (icons)",
                        _ => "",
                    };
                    items.push(Item::new(n.clone(), hint, Cmd::Wizard(2, n)));
                }
                self.wizard_palette("Welcome to termira (2/3) — choose a font", items);
            }
            _ => {
                let items = vec![
                    Item::new("Terminator-like (default): ctrl+shift+… shortcuts", "keep", Cmd::Wizard(3, "terminator".into())),
                    Item::new("tmux-like: leader ctrl+b, then c n p x - \\", "adds a [leader]", Cmd::Wizard(3, "tmux".into())),
                ];
                self.wizard_palette("Welcome to termira (3/3) — shortcut style", items);
            }
        }
    }

    /// Answer to a question: writes, reloads, moves on to the next one.
    pub(crate) fn wizard_answer(&mut self, step: u8, value: &str) {
        let path = self.cfg_path.clone();
        let set = |key: &str, v: &str| termira_config::edit_file::set_key(&path, key, v);
        let result: Result<(), String> = match (step, value) {
            (1, theme) => set("profiles.default.theme", &format!("\"{theme}\"")),
            (2, "") => Ok(()),
            (2, font) => set("profiles.default.font_family", &format!("\"{font}\"")),
            (_, "tmux") => (|| {
                set("leader.key", "\"ctrl+b\"")?;
                for (action, key) in [("new-tab", "leader+c"), ("next-tab", "leader+n"), ("prev-tab", "leader+p"), ("close-pane", "leader+x"), ("split-horizontal", "leader+minus"), ("split-vertical", "leader+backslash")] {
                    set(&format!("keybindings.{action}"), &format!("[\"{key}\"]"))?;
                }
                Ok(())
            })(),
            _ => Ok(()),
        };
        match result {
            Ok(()) => {
                self.reload_config(false);
                if step < 3 {
                    self.wizard_open(step + 1);
                } else {
                    self.toast("Setup done — ctrl+comma opens the preferences");
                }
            }
            Err(e) => self.toast(e.lines().next().unwrap_or("could not save").to_string()),
        }
    }
}
