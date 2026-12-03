//! Keyboard and clipboard input: broadcast to the targeted panes, paste, copy.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use termira_ipc::BroadcastMode;

use super::App;
use crate::ui::{Cmd, Item, Overlay, Pending};

impl App {
    pub fn broadcast_targets(&self, focus: u64) -> Vec<u64> {
        let mut v: Vec<u64> = match self.broadcast {
            BroadcastMode::Off => vec![focus],
            BroadcastMode::All => self.ws.all_panes(),
            BroadcastMode::Tab => self.ws.find(focus).map(|t| self.ws.tabs[t].panes()).unwrap_or_default(),
            BroadcastMode::Group => match self.panes.get(&focus).and_then(|p| p.group.clone()) {
                Some(g) => self.panes.iter().filter(|(_, p)| p.group.as_deref() == Some(&g)).map(|(i, _)| *i).collect(),
                None => vec![focus],
            },
        };
        // Each pane exactly once (Terminator doubled input in some group setups).
        let mut seen = HashSet::new();
        v.retain(|i| seen.insert(*i));
        v.retain(|i| self.panes.get(i).is_some_and(|p| !p.readonly && p.exited.is_none() && !p.session.is_exited()));
        v
    }

    pub fn send_input(&mut self, bytes: &[u8]) {
        let Some(f) = self.focused_id() else { return };
        for id in self.broadcast_targets(f) {
            if let Some(p) = self.panes.get(&id) {
                #[cfg(unix)]
                if let Some(link) = &p.remote {
                    // Speculative echo: the prediction is made against the screen as the server last drew it.
                    link.predictor.lock().unwrap().on_input(bytes, &*p.session.term(), Instant::now());
                }
                p.session.write(bytes);
            }
        }
        self.blink_on = true;
        self.last_blink = Instant::now();
    }

    pub fn paste_text(&mut self, text: String, confirmed: bool) {
        if text.is_empty() {
            return;
        }
        let Some(f) = self.focused_id() else { return };
        let targets = self.broadcast_targets(f);
        let policy = self.cfg.broadcast.paste_confirm;
        // What is risky about the paste for each targeted pane (without bracketed paste, each line runs immediately).
        let mut warn = termira_term::input::PasteWarning::default();
        for id in &targets {
            if let Some(p) = self.panes.get(id) {
                let w = termira_term::input::sanitize_paste(&text, p.session.mode()).warning;
                warn.removed_controls = warn.removed_controls.max(w.removed_controls);
                warn.had_paste_end_marker |= w.had_paste_end_marker;
                warn.multiline_unbracketed |= w.multiline_unbracketed;
            }
        }
        if !confirmed && let Some(message) = paste_confirmation(policy, targets.len(), &text, &warn) {
            self.overlay = Overlay::Confirm { message, then: Pending::Paste(text) };
            self.request_redraw();
            return;
        }
        let stagger = self.cfg.broadcast.stagger_ms;
        for (n, id) in targets.iter().enumerate() {
            if let Some(p) = self.panes.get(id) {
                let mode = p.session.mode();
                p.session.write(&termira_term::input::paste_bytes(&text, mode));
            }
            if stagger > 0 && n + 1 < targets.len() {
                std::thread::sleep(Duration::from_millis(stagger as u64));
            }
        }
        if let Some(p) = self.panes.get_mut(&f) {
            let _ = p;
        }
        self.request_redraw();
    }

    // ---- selection / clipboard ---------------------------------------------------------

    pub fn copy_selection(&mut self) {
        let Some(id) = self.focused_id() else { return };
        if self.profile_of(id).copy_rich {
            self.copy_selection_html();
            return;
        }
        let text = self.panes.get(&id).and_then(|p| p.session.term().selection_to_string());
        if let Some(t) = text.filter(|t| !t.is_empty()) {
            self.clip.set(&t, false);
            self.remember_clip(t);
        }
    }

    /// Copy the selection as plain text plus a styled `text/html` version (theme colours, bold, italic, underline).
    pub fn copy_selection_html(&mut self) {
        let Some(id) = self.focused_id() else { return };
        let prof = self.profile_of(id);
        let th = self.theme_for(&prof);
        let Some(p) = self.panes.get(&id) else { return };
        let (text, html) = {
            let term = p.session.term();
            let (bright, fg, bg) = (prof.bold_is_bright, th.foreground, th.background);
            let resolve = |c, bold| {
                let r = crate::render::resolve(c, term.colors(), &th, bright, bold);
                [r.0, r.1, r.2]
            };
            (term.selection_to_string(), term.selection_to_html([fg.0, fg.1, fg.2], [bg.0, bg.1, bg.2], &resolve))
        };
        if let Some(t) = text.filter(|t| !t.is_empty()) {
            match html {
                Some(h) => self.clip.set_html(&t, &h, false),
                None => self.clip.set(&t, false),
            }
            self.remember_clip(t);
        }
    }

    pub fn remember_clip(&mut self, t: String) {
        self.clip_history.retain(|c| *c != t);
        self.clip_history.push_front(t);
        self.clip_history.truncate(20);
    }

    // ---- search ------------------------------------------------------------------------

    pub fn set_broadcast(&mut self, m: BroadcastMode) {
        self.broadcast = if self.broadcast == m && m != BroadcastMode::Off { BroadcastMode::Off } else { m };
        self.request_redraw();
    }

    // ---- sessions, launcher, navigation (WezTerm-style) --------------------------------------
}

/// Should confirmation be asked before this paste, and with what message? `None`: paste directly.
/// `never` never asks; `always` always asks; `multiline` (the default) asks for a multi-line broadcast to several
/// terminals, for a multi-line paste into a terminal without bracketed paste, and whenever dangerous text had to be neutralised.
pub(crate) fn paste_confirmation(policy: termira_config::PasteConfirm, targets: usize, text: &str, w: &termira_term::input::PasteWarning) -> Option<String> {
    use termira_config::PasteConfirm;
    let lines = text.lines().count().max(1);
    let multi = text.contains('\n') || text.contains('\r');
    let mut notes = Vec::new();
    if w.removed_controls > 0 {
        notes.push(format!("{} control character(s) will be removed", w.removed_controls));
    }
    if w.had_paste_end_marker {
        notes.push("it contains an escape sequence that tries to end the paste early".to_string());
    }
    if w.multiline_unbracketed {
        notes.push(format!("this terminal does not use bracketed paste, so each of the {lines} lines will run immediately"));
    }
    let head = if targets > 1 { format!("Paste {lines} line(s) to {targets} terminals?") } else { format!("Paste {lines} line(s)?") };
    let with_notes = |h: String| if notes.is_empty() { h } else { format!("{h}\n\n{}.", notes.join(";\n")) };
    match policy {
        PasteConfirm::Never => None,
        PasteConfirm::Always => Some(with_notes(head)),
        PasteConfirm::Multiline => ((targets > 1 && multi) || !notes.is_empty()).then(|| with_notes(head)),
    }
}

impl App {
    /// Groups of the window's panes, by name, with their number of panes.
    pub(crate) fn group_names(&self) -> Vec<(String, usize)> {
        let mut m: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        for g in self.panes.values().filter_map(|p| p.group.clone()) {
            *m.entry(g).or_default() += 1;
        }
        m.into_iter().collect()
    }

    /// `group-pane`: list of the existing groups (type to filter; a name that is not in the list creates the group).
    pub(crate) fn open_group_picker(&mut self) {
        let cur = self.focused_pane().and_then(|p| p.group.clone());
        let mut items: Vec<Item> = self
            .group_names()
            .into_iter()
            .map(|(g, n)| {
                let hint = if cur.as_deref() == Some(g.as_str()) { format!("current · {n} pane(s)") } else { format!("{n} pane(s)") };
                Item::new(g.clone(), hint, Cmd::SetGroup(Some(g)))
            })
            .collect();
        items.push(Item::new(crate::ui::NEW_GROUP_LABEL, "", Cmd::NewGroup(String::new())));
        if cur.is_some() {
            items.push(Item::new("No group", "leave the current group", Cmd::SetGroup(None)));
        }
        let filtered = crate::ui::palette_filter("", &mut items);
        let sel = cur.as_ref().and_then(|c| filtered.iter().position(|i| matches!(&items[*i].cmd, Some(Cmd::SetGroup(Some(g))) if g == c))).unwrap_or(0);
        self.overlay = Overlay::Palette { title: "Group (type to filter or name a new group)".into(), query: String::new(), items, filtered, sel };
        self.request_redraw();
    }

    /// Puts the focused pane in group `g` (or out of any group) and says how to broadcast to it.
    pub(crate) fn set_focused_group(&mut self, g: Option<String>) {
        let Some(f) = self.focused_id() else { return };
        if let Some(p) = self.panes.get_mut(&f) {
            p.group = g.clone();
        }
        match g {
            Some(g) => {
                let n = self.panes.values().filter(|p| p.group.as_deref() == Some(g.as_str())).count();
                let how = if matches!(self.broadcast, BroadcastMode::Group) {
                    "broadcast to the group is on".to_string()
                } else {
                    let k = self.chords(termira_config::keys::Action::BroadcastGroup);
                    if k.is_empty() { "broadcast to it: Broadcast ▸ To the group".into() } else { format!("broadcast to it: {k}") }
                };
                self.toast(format!("Group {g}: {n} pane(s) — {how}"));
            }
            None => self.toast("Pane out of its group"),
        }
        self.request_redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::paste_confirmation;
    use termira_config::PasteConfirm::{Always, Multiline, Never};
    use termira_term::input::PasteWarning;

    fn w() -> PasteWarning {
        PasteWarning::default()
    }

    #[test]
    fn collage_simple_dans_un_terminal_ne_demande_rien() {
        assert_eq!(paste_confirmation(Multiline, 1, "ls -la", &w()), None);
        assert_eq!(paste_confirmation(Multiline, 1, "one line\n", &w()), None);
        // Several lines but with bracketed paste (no warning): safe.
        assert_eq!(paste_confirmation(Multiline, 1, "a\nb\nc", &w()), None);
    }

    #[test]
    fn diffusion_de_plusieurs_lignes_demande() {
        let m = paste_confirmation(Multiline, 3, "a\nb", &w()).unwrap();
        assert!(m.contains("2 line(s) to 3 terminals"), "{m}");
        assert_eq!(paste_confirmation(Multiline, 3, "only one", &w()), None);
    }

    #[test]
    fn multiligne_sans_mode_crochets_demande_meme_pour_un_seul_terminal() {
        let warn = PasteWarning { multiline_unbracketed: true, ..w() };
        let m = paste_confirmation(Multiline, 1, "rm a\nrm b", &warn).unwrap();
        assert!(m.contains("each of the 2 lines will run immediately"), "{m}");
    }

    #[test]
    fn caracteres_de_controle_et_fin_de_collage_demandent() {
        let warn = PasteWarning { removed_controls: 2, removed_escapes: 1, had_paste_end_marker: true, ..w() };
        let m = paste_confirmation(Multiline, 1, "x", &warn).unwrap();
        assert!(m.contains("2 control character(s)") && m.contains("end the paste early"), "{m}");
    }

    #[test]
    fn les_reglages_never_et_always() {
        let warn = PasteWarning { removed_controls: 1, ..w() };
        assert_eq!(paste_confirmation(Never, 5, "a\nb", &warn), None);
        assert!(paste_confirmation(Always, 1, "x", &w()).is_some());
    }
}
