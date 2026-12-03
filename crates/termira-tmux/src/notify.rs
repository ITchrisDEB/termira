//! Control-mode notifications: a `%name args…` line outside a reply block.
//!
//! The list comes from the tmux(1) manual page (CONTROL MODE) and the "Control Mode" wiki.
//! An unknown notification becomes [`Notification::Unknown`] (future tmux versions will add
//! some); a known notification that is malformed is a [`NotifyError`]: the caller ignores the
//! line, with no effect on state.

use crate::ids::{PaneId, SessionId, WindowId};
use crate::limits::Limits;
use crate::octal::decode_output;

/// Parse error for a `%…` line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotifyError {
    /// The line does not start with `%`.
    NotNotification,
    /// Missing arguments, invalid identifiers, and so on.
    Malformed(&'static str),
}

/// An asynchronous notification from tmux.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notification {
    Output { pane: PaneId, data: Vec<u8> },
    ExtendedOutput { pane: PaneId, age_ms: u64, data: Vec<u8> },
    LayoutChange { window: WindowId, layout: String, visible_layout: String, flags: String },
    WindowAdd(WindowId),
    WindowClose(WindowId),
    WindowRenamed { window: WindowId, name: String },
    UnlinkedWindowAdd(WindowId),
    UnlinkedWindowClose(WindowId),
    UnlinkedWindowRenamed { window: WindowId, name: String },
    WindowPaneChanged { window: WindowId, pane: PaneId },
    SessionChanged { session: SessionId, name: String },
    SessionRenamed { name: String },
    SessionWindowChanged { session: SessionId, window: WindowId },
    SessionsChanged,
    ClientSessionChanged { client: String, session: SessionId, name: String },
    ClientDetached { client: String },
    PaneModeChanged(PaneId),
    Pause(PaneId),
    Continue(PaneId),
    /// `args`: arguments between the name and `:` (session, window, index, pane, …), `value`: after `:`.
    SubscriptionChanged { name: String, args: Vec<String>, value: String },
    PasteBufferChanged(String),
    PasteBufferDeleted(String),
    Message(String),
    ConfigError(String),
    Exit(Option<String>),
    /// Notification unknown to this version (name without the `%`).
    Unknown(String),
}

/// Next token separated by spaces; `rest` advances past the separator.
fn token<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
    if rest.is_empty() {
        return None;
    }
    match rest.iter().position(|&b| b == b' ') {
        Some(p) => {
            let t = &rest[..p];
            *rest = &rest[p + 1..];
            Some(t)
        }
        None => {
            let t = *rest;
            *rest = &[];
            Some(t)
        }
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn tok_str(rest: &mut &[u8], what: &'static str) -> Result<String, NotifyError> {
    token(rest).map(text).ok_or(NotifyError::Malformed(what))
}

fn pane(rest: &mut &[u8]) -> Result<PaneId, NotifyError> {
    let t = token(rest).ok_or(NotifyError::Malformed("missing pane"))?;
    PaneId::parse(&text(t)).ok_or(NotifyError::Malformed("invalid pane"))
}
fn window(rest: &mut &[u8]) -> Result<WindowId, NotifyError> {
    let t = token(rest).ok_or(NotifyError::Malformed("missing window"))?;
    WindowId::parse(&text(t)).ok_or(NotifyError::Malformed("invalid window"))
}
fn session(rest: &mut &[u8]) -> Result<SessionId, NotifyError> {
    let t = token(rest).ok_or(NotifyError::Malformed("missing session"))?;
    SessionId::parse(&text(t)).ok_or(NotifyError::Malformed("invalid session"))
}

/// Parses a line (without a trailing `\n` or `\r`).
pub fn parse_notification(line: &[u8], limits: &Limits) -> Result<Notification, NotifyError> {
    let body = line.strip_prefix(b"%").ok_or(NotifyError::NotNotification)?;
    let mut rest = body;
    let name = token(&mut rest).ok_or(NotifyError::Malformed("empty name"))?;
    let name = text(name);
    let tail = |r: &[u8]| text(r);
    Ok(match name.as_str() {
        "output" => {
            let p = pane(&mut rest)?;
            let mut data = Vec::new();
            decode_output(rest, &mut data, limits.max_line);
            Notification::Output { pane: p, data }
        }
        "extended-output" => {
            let p = pane(&mut rest)?;
            let age = tok_str(&mut rest, "missing age")?;
            let age_ms = age.parse::<u64>().map_err(|_| NotifyError::Malformed("invalid age"))?;
            // Future arguments up to the first isolated ":", ignored (tmux manual).
            loop {
                let t = token(&mut rest).ok_or(NotifyError::Malformed("missing ':'"))?;
                if t == b":" {
                    break;
                }
            }
            let mut data = Vec::new();
            decode_output(rest, &mut data, limits.max_line);
            Notification::ExtendedOutput { pane: p, age_ms, data }
        }
        "layout-change" => {
            let w = window(&mut rest)?;
            let layout = tok_str(&mut rest, "missing layout")?;
            let visible_layout = tok_str(&mut rest, "missing visible layout")?;
            let flags = tok_str(&mut rest, "missing flags").unwrap_or_default();
            Notification::LayoutChange { window: w, layout, visible_layout, flags }
        }
        "window-add" => Notification::WindowAdd(window(&mut rest)?),
        "window-close" => Notification::WindowClose(window(&mut rest)?),
        "window-renamed" => {
            let w = window(&mut rest)?;
            Notification::WindowRenamed { window: w, name: tail(rest) }
        }
        "unlinked-window-add" => Notification::UnlinkedWindowAdd(window(&mut rest)?),
        "unlinked-window-close" => Notification::UnlinkedWindowClose(window(&mut rest)?),
        "unlinked-window-renamed" => {
            let w = window(&mut rest)?;
            Notification::UnlinkedWindowRenamed { window: w, name: tail(rest) }
        }
        "window-pane-changed" => {
            let w = window(&mut rest)?;
            Notification::WindowPaneChanged { window: w, pane: pane(&mut rest)? }
        }
        "session-changed" => {
            let s = session(&mut rest)?;
            Notification::SessionChanged { session: s, name: tail(rest) }
        }
        "session-renamed" => Notification::SessionRenamed { name: tail(rest) },
        "session-window-changed" => {
            let s = session(&mut rest)?;
            Notification::SessionWindowChanged { session: s, window: window(&mut rest)? }
        }
        "sessions-changed" => Notification::SessionsChanged,
        "client-session-changed" => {
            let client = tok_str(&mut rest, "missing client")?;
            let s = session(&mut rest)?;
            Notification::ClientSessionChanged { client, session: s, name: tail(rest) }
        }
        "client-detached" => Notification::ClientDetached { client: tail(rest) },
        "pane-mode-changed" => Notification::PaneModeChanged(pane(&mut rest)?),
        "pause" => Notification::Pause(pane(&mut rest)?),
        "continue" => Notification::Continue(pane(&mut rest)?),
        "subscription-changed" => {
            let sub = tok_str(&mut rest, "missing subscription name")?;
            let mut args = Vec::new();
            loop {
                let t = token(&mut rest).ok_or(NotifyError::Malformed("missing ':'"))?;
                if t == b":" {
                    break;
                }
                if args.len() >= 16 {
                    return Err(NotifyError::Malformed("too many arguments"));
                }
                args.push(text(t));
            }
            Notification::SubscriptionChanged { name: sub, args, value: tail(rest) }
        }
        "paste-buffer-changed" => Notification::PasteBufferChanged(tail(rest)),
        "paste-buffer-deleted" => Notification::PasteBufferDeleted(tail(rest)),
        "message" => Notification::Message(tail(rest)),
        "config-error" => Notification::ConfigError(tail(rest)),
        "exit" => Notification::Exit(if rest.is_empty() { None } else { Some(tail(rest)) }),
        _ => Notification::Unknown(name),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Result<Notification, NotifyError> {
        parse_notification(s.as_bytes(), &Limits::default())
    }

    #[test]
    fn exemples_reels() {
        assert_eq!(p("%window-add @1"), Ok(Notification::WindowAdd(WindowId(1))));
        assert_eq!(p("%sessions-changed"), Ok(Notification::SessionsChanged));
        assert_eq!(
            p("%session-changed $0 0"),
            Ok(Notification::SessionChanged { session: SessionId(0), name: "0".into() })
        );
        assert_eq!(
            p("%window-renamed @0 a b  c"),
            Ok(Notification::WindowRenamed { window: WindowId(0), name: "a b  c".into() })
        );
        assert_eq!(
            p("%window-pane-changed @0 %1"),
            Ok(Notification::WindowPaneChanged { window: WindowId(0), pane: PaneId(1) })
        );
        match p("%layout-change @0 8205,80x24,0,0{40x24,0,0,0,39x24,41,0,1} 8205,80x24,0,0{40x24,0,0,0,39x24,41,0,1} *") {
            Ok(Notification::LayoutChange { window, flags, .. }) => {
                assert_eq!(window, WindowId(0));
                assert_eq!(flags, "*");
            }
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn output_decode() {
        assert_eq!(
            p("%output %1 hi\\015\\012"),
            Ok(Notification::Output { pane: PaneId(1), data: b"hi\r\n".to_vec() })
        );
        assert_eq!(
            p("%extended-output %0 1234 : abc\\134"),
            Ok(Notification::ExtendedOutput { pane: PaneId(0), age_ms: 1234, data: b"abc\\".to_vec() })
        );
        // Future arguments before ":" are ignored.
        assert!(matches!(p("%extended-output %0 5 futur x : z"), Ok(Notification::ExtendedOutput { .. })));
    }

    #[test]
    fn divers() {
        assert_eq!(p("%exit"), Ok(Notification::Exit(None)));
        assert_eq!(p("%exit server exited"), Ok(Notification::Exit(Some("server exited".into()))));
        assert_eq!(p("%pause %3"), Ok(Notification::Pause(PaneId(3))));
        assert_eq!(p("%continue %3"), Ok(Notification::Continue(PaneId(3))));
        assert!(matches!(p("%subscription-changed s $1 @2 1 %3 : val ue"),
            Ok(Notification::SubscriptionChanged { ref args, ref value, .. }) if args.len() == 4 && value == "val ue"));
        assert_eq!(p("%futur-truc 1 2"), Ok(Notification::Unknown("futur-truc".into())));
    }

    #[test]
    fn malformees() {
        for s in ["%output", "%output pane x", "%output %x y", "%window-add 3", "%window-close", "%pause",
            "%extended-output %0 abc : x", "%extended-output %0 1 sans-deux-points", "%session-changed 0 x", "%"] {
            assert!(p(s).is_err(), "{s}");
        }
        assert_eq!(p("no percent"), Err(NotifyError::NotNotification));
    }
}
