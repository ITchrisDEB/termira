//! Keyboard: translate winit events into terminal chords and keys, shortcuts, and sending to panes.

use std::time::{Duration, Instant};

use termira_config::keys::{Chord, Mods as CMods};
use termira_term::input::{self, Key as TKey, Mods as TMods, Named};
use termira_term::term::TermMode;
use winit::event::{ElementState, KeyEvent};
use winit::keyboard::{Key, NamedKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

use crate::app::App;
use crate::ui::Overlay;

/// Time allowed for the next key of a chained shortcut (`ctrl+a>c`); once this delay passes the chain is abandoned.
const CHAIN_TIMEOUT: Duration = Duration::from_secs(2);

impl App {
    /// Abandons the implicit table of a chained shortcut whose deadline has passed. Returns the remaining deadline, if there is one.
    pub fn expire_chain(&mut self, now: Instant) -> Option<Instant> {
        let until = self.chain_until?;
        let in_chain = self.table_stack.last().is_some_and(|t| t.starts_with(termira_config::keys::CHAIN_PREFIX));
        if !in_chain {
            self.chain_until = None;
            return None;
        }
        if until <= now {
            self.table_stack.pop();
            self.chain_until = None;
            self.request_redraw();
            return None;
        }
        Some(until)
    }
}

fn chord_key(ev: &KeyEvent) -> Option<String> {
    Some(match ev.key_without_modifiers() {
        Key::Character(s) => {
            let c = s.chars().next()?;
            match c {
                '+' => "plus".into(),
                '-' => "minus".into(),
                '=' => "equal".into(),
                ',' => "comma".into(),
                '.' => "period".into(),
                '/' => "slash".into(),
                '\\' => "backslash".into(),
                ';' => "semicolon".into(),
                '\'' => "apostrophe".into(),
                '`' => "grave".into(),
                '[' => "bracketleft".into(),
                ']' => "bracketright".into(),
                c => c.to_lowercase().to_string(),
            }
        }
        Key::Named(n) => match n {
            NamedKey::Enter => "enter".into(),
            NamedKey::Tab => "tab".into(),
            NamedKey::Space => "space".into(),
            NamedKey::Escape => "escape".into(),
            NamedKey::Backspace => "backspace".into(),
            NamedKey::Delete => "delete".into(),
            NamedKey::Insert => "insert".into(),
            NamedKey::Home => "home".into(),
            NamedKey::End => "end".into(),
            NamedKey::PageUp => "pageup".into(),
            NamedKey::PageDown => "pagedown".into(),
            NamedKey::ArrowUp => "up".into(),
            NamedKey::ArrowDown => "down".into(),
            NamedKey::ArrowLeft => "left".into(),
            NamedKey::ArrowRight => "right".into(),
            NamedKey::F1 => "f1".into(),
            NamedKey::F2 => "f2".into(),
            NamedKey::F3 => "f3".into(),
            NamedKey::F4 => "f4".into(),
            NamedKey::F5 => "f5".into(),
            NamedKey::F6 => "f6".into(),
            NamedKey::F7 => "f7".into(),
            NamedKey::F8 => "f8".into(),
            NamedKey::F9 => "f9".into(),
            NamedKey::F10 => "f10".into(),
            NamedKey::F11 => "f11".into(),
            NamedKey::F12 => "f12".into(),
            _ => return None,
        },
        _ => return None,
    })
}

fn named_of(ev: &KeyEvent) -> Option<Named> {
    Some(match &ev.logical_key {
        Key::Named(n) => match n {
            NamedKey::Enter => Named::Enter,
            NamedKey::Tab => Named::Tab,
            NamedKey::Backspace => Named::Backspace,
            NamedKey::Escape => Named::Escape,
            NamedKey::ArrowUp => Named::Up,
            NamedKey::ArrowDown => Named::Down,
            NamedKey::ArrowLeft => Named::Left,
            NamedKey::ArrowRight => Named::Right,
            NamedKey::Home => Named::Home,
            NamedKey::End => Named::End,
            NamedKey::PageUp => Named::PageUp,
            NamedKey::PageDown => Named::PageDown,
            NamedKey::Insert => Named::Insert,
            NamedKey::Delete => Named::Delete,
            NamedKey::F1 => Named::F(1),
            NamedKey::F2 => Named::F(2),
            NamedKey::F3 => Named::F(3),
            NamedKey::F4 => Named::F(4),
            NamedKey::F5 => Named::F(5),
            NamedKey::F6 => Named::F(6),
            NamedKey::F7 => Named::F(7),
            NamedKey::F8 => Named::F(8),
            NamedKey::F9 => Named::F(9),
            NamedKey::F10 => Named::F(10),
            NamedKey::F11 => Named::F(11),
            NamedKey::F12 => Named::F(12),
            _ => return None,
        },
        _ => return None,
    })
}

impl App {
    pub(super) fn cmods(&self) -> u8 {
        let m = self.mods;
        m.control_key() as u8 | (m.shift_key() as u8) << 1 | (m.alt_key() as u8) << 2 | (m.super_key() as u8) << 3
    }

    /// Key to forward to the program (text or named key), or `None`.
    fn term_key(&self, ev: &KeyEvent) -> Option<TKey> {
        if let Some(n) = named_of(ev) {
            return Some(TKey::Named(n));
        }
        if self.cmods() & CMods::CTRL != 0 {
            return match ev.key_without_modifiers() {
                Key::Character(s) => Some(TKey::Text(s.to_string())),
                Key::Named(NamedKey::Space) => Some(TKey::Text(" ".into())),
                _ => None,
            };
        }
        if let Some(t) = &ev.text {
            return Some(TKey::Text(t.to_string()));
        }
        matches!(ev.logical_key, Key::Named(NamedKey::Space)).then(|| TKey::Text(" ".into()))
    }

    /// Full keyboard event for the Kitty protocol (press, repeat, release).
    fn kitty_event(&self, ev: &KeyEvent, key: TKey, action: input::KeyAction) -> input::KeyEvent {
        let mut e = input::KeyEvent::new(key, TMods(self.cmods())).with_action(action);
        if let Key::Character(s) = ev.key_without_modifiers()
            && let Some(c) = s.chars().next() {
                e = e.with_unshifted(c.to_lowercase().next().unwrap_or(c));
            }
        e
    }

    pub(super) fn on_key(&mut self, ev: KeyEvent) {
        if ev.state != ElementState::Pressed {
            // The release is forwarded only if the program asked for it (Kitty keyboard protocol).
            if let Some(fid) = self.focused_id()
                && matches!(self.overlay, Overlay::None) {
                    let mode = self.panes.get(&fid).map(|p| p.session.mode()).unwrap_or(TermMode::NONE);
                    if mode.contains(TermMode::REPORT_EVENT_TYPES)
                        && let Some(k) = self.term_key(&ev) {
                            let e = self.kitty_event(&ev, k, input::KeyAction::Release);
                            if let Some(b) = input::encode_key_event(&e, mode) {
                                self.send_input(&b);
                            }
                        }
                }
            return;
        }
        self.blink_on = true;
        self.last_blink = Instant::now();
        // Any key press resumes screen-reader output paused by OSC 200 (spec #13666).
        for p in self.panes.values() {
            p.session.term().sr_paused = false;
        }
        if !matches!(self.overlay, Overlay::None)
            && self.overlay_key(&ev) {
                self.request_redraw();
                return;
            }
        let Some(fid) = self.focused_id() else { return };
        // Exited pane waiting for a key.
        if self.panes.get(&fid).is_some_and(|p| p.exited.is_some()) {
            if matches!(ev.logical_key, Key::Named(NamedKey::Enter) | Key::Named(NamedKey::Escape)) {
                self.remove_pane(fid);
            }
            return;
        }
        if self.panes.get(&fid).is_some_and(|p| p.search.is_some()) && self.search_key(fid, &ev) {
            self.request_redraw();
            return;
        }
        let vi = self.panes.get(&fid).is_some_and(|p| p.session.term().mode().contains(TermMode::VI));
        let m = self.cmods();
        if vi && self.vi_key(fid, &ev) {
            self.request_redraw();
            return;
        }
        // Passthrough: only the key that leaves the mode is interpreted by the terminal.
        if self.passthrough
            && let Some(k) = chord_key(&ev)
        {
            let chord = Chord { mods: CMods(m), key: k };
            if self.keymap.lookup(&chord) == Some(termira_config::keys::Action::TogglePassthrough) {
                self.do_action(termira_config::keys::Action::TogglePassthrough);
                return;
            }
        }
        if let Some(k) = chord_key(&ev).filter(|_| !self.passthrough) {
            use termira_config::keys::Bound;
            let now = Instant::now();
            if self.leader_until.is_some_and(|t| t <= now) {
                self.leader_until = None;
            }
            self.expire_chain(now);
            // Inside a key table: only the table's bindings apply (Escape always leaves).
            if let Some(table) = self.table_stack.last().cloned() {
                let chord = Chord { mods: CMods(m), key: k.clone() };
                // Implicit table of a chained shortcut (`ctrl+a>c`): single use, left as soon as the next key arrives.
                let chain = table.starts_with(termira_config::keys::CHAIN_PREFIX);
                if chain {
                    self.table_stack.pop();
                }
                match self.keymap.lookup_bound(Some(&table), &chord) {
                    Some(Bound::Action(a)) => self.do_action(a),
                    Some(Bound::Table(t)) => {
                        if t.starts_with(termira_config::keys::CHAIN_PREFIX) {
                            self.chain_until = Some(now + CHAIN_TIMEOUT);
                        }
                        self.table_stack.push(t)
                    }
                    Some(Bound::Pop) => {
                        if !chain {
                            self.table_stack.pop();
                        }
                    }
                    Some(Bound::Send(t)) => self.send_input(termira_cli::unescape(&t).as_bytes()),
                    Some(Bound::Spawn(c)) => self.run_cmd(crate::ui::Cmd::Run { command: c, cwd: None, profile: None, persistent: false }),
                    Some(Bound::Run(c)) => self.run_plugin(&c),
                    Some(Bound::SplitRight(c)) => self.split_run(false, c),
                    Some(Bound::SplitDown(c)) => self.split_run(true, c),
                    None => {
                        if k == "escape" && !chain {
                            self.table_stack.pop();
                        }
                    }
                }
                self.request_redraw();
                return;
            }
            let mut lookup_mods = m;
            if let Some(l) = self.cfg.leader.clone() {
                if self.leader_until.is_some() {
                    lookup_mods |= CMods::LEADER;
                    self.leader_until = None;
                } else if Chord::parse(&l.key).is_ok_and(|c| c.mods.0 == m && c.key == k) {
                    self.leader_until = Some(now + Duration::from_millis(l.timeout_ms as u64));
                    self.request_redraw();
                    return;
                }
            }
            let chord = Chord { mods: CMods(lookup_mods), key: k };
            match self.keymap.lookup_bound(None, &chord) {
                Some(Bound::Action(a)) => {
                    self.do_action(a);
                    self.request_redraw();
                    return;
                }
                Some(Bound::Table(t)) => {
                    if t.starts_with(termira_config::keys::CHAIN_PREFIX) {
                        self.chain_until = Some(now + CHAIN_TIMEOUT);
                    }
                    self.table_stack.push(t);
                    self.request_redraw();
                    return;
                }
                Some(Bound::Send(t)) => {
                    self.send_input(termira_cli::unescape(&t).as_bytes());
                    self.request_redraw();
                    return;
                }
                Some(Bound::Run(c)) => {
                    self.run_plugin(&c);
                    return;
                }
                Some(Bound::Spawn(c)) => {
                    self.run_cmd(crate::ui::Cmd::Run { command: c, cwd: None, profile: None, persistent: false });
                    self.request_redraw();
                    return;
                }
                Some(Bound::SplitRight(c)) => {
                    self.split_run(false, c);
                    self.request_redraw();
                    return;
                }
                Some(Bound::SplitDown(c)) => {
                    self.split_run(true, c);
                    self.request_redraw();
                    return;
                }
                Some(Bound::Pop) => {
                    self.request_redraw();
                    return;
                }
                None => {
                    if lookup_mods & CMods::LEADER != 0 {
                        // an unbound key after the leader is swallowed
                        self.request_redraw();
                        return;
                    }
                }
            }
        }
        // Plain input to the terminal.
        let mode = self.panes.get(&fid).map(|p| p.session.mode()).unwrap_or(TermMode::NONE);
        let tm = TMods(m);
        let key = if let Some(n) = named_of(&ev) {
            Some(TKey::Named(n))
        } else if m & (CMods::CTRL) != 0 {
            match ev.key_without_modifiers() {
                Key::Character(s) => Some(TKey::Text(s.to_string())),
                Key::Named(NamedKey::Space) => Some(TKey::Text(" ".into())),
                _ => None,
            }
        } else if let Some(t) = &ev.text {
            Some(TKey::Text(t.to_string()))
        } else if let Key::Named(NamedKey::Space) = ev.logical_key {
            Some(TKey::Text(" ".into()))
        } else {
            None
        };
        if let Some(k) = key {
            if let TKey::Text(t) = &k {
                self.last_text_sent = Some((t.clone(), Instant::now()));
            }
            let action = if ev.repeat { input::KeyAction::Repeat } else { input::KeyAction::Press };
            let _ = tm;
            let kev = self.kitty_event(&ev, k, action);
            if let Some(bytes) = input::encode_key_event(&kev, mode) {
                if self.profile_of(fid).scroll_on_keystroke
                    && let Some(p) = self.panes.get(&fid) {
                        let mut t = p.session.term();
                        if t.grid().display_offset() > 0 {
                            t.scroll_display(termira_term::grid::Scroll::Bottom);
                        }
                    }
                self.send_input(&bytes);
            }
        }
        self.request_redraw();
    }

    pub(super) fn typed_text(&self, ev: &KeyEvent) -> Option<String> {
        if self.mods.control_key() || self.mods.alt_key() || self.mods.super_key() {
            return None;
        }
        ev.text.as_ref().map(|t| t.to_string()).filter(|t| t.chars().all(|c| !c.is_control()))
    }
}
