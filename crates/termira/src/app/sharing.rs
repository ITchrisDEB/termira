//! Collaborative sessions, host side: consent prompt for each guest, guests attached (tab bar and pane title), revocation;
//! and the state of the link of remote panes. The protocol and the policy are in `termira_mux::share`; here is the window.

use std::collections::VecDeque;
use std::sync::Arc;

use super::mux_pane::{MuxHub, ShareReq};
use super::{App, UserEvent};
use crate::ui::{Cmd, HubKey, Item, Overlay, Pending};

fn role(writable: bool) -> &'static str {
    if writable { "read-write" } else { "read-only" }
}

/// Text of the consent prompt. `who` was cleaned by the daemon (no control characters) but it is only what the guest declared about itself:
/// the invite, not this name, is what proves the guest was invited.
/// `SHA256:aa:bb:cc:dd:...:ww:xx:yy:zz` for the screen: the first and last bytes are enough to compare out loud.
pub(super) fn short_fingerprint(fp: &str) -> String {
    let parts: Vec<&str> = fp.split(':').collect();
    if parts.len() > 10 { format!("{}:{}...{}", parts[0], parts[1..5].join(":"), parts[parts.len() - 4..].join(":")) } else { fp.to_string() }
}

pub(super) fn consent_text(r: &ShareReq) -> String {
    let mut m = format!("A guest asks to join the session `{}` as {}.\n\nGuest name (declared by the guest): {}", r.session, role(r.writable), r.who);
    if !r.fingerprint.is_empty() {
        m.push_str(&format!("\nGuest key: {}", short_fingerprint(&r.fingerprint)));
    }
    if !r.note.is_empty() {
        m.push_str(&format!("\n{}", r.note));
    }
    if !r.label.is_empty() {
        m.push_str(&format!("\nInvite label: {}", r.label));
    }
    if r.writable {
        m.push_str("\n\nA read-write guest types in your shell.");
    }
    m
}

/// Toast after the host's decision: success only when the daemon accepted the answer.
fn answer_toast(allow: bool, r: &std::io::Result<()>) -> String {
    match r {
        Ok(()) => if allow { "Guest admitted" } else { "Guest refused" }.to_string(),
        Err(e) => format!("Could not answer the join request (expired or already answered?): {e}"),
    }
}

/// Summary for the tab bar: guests currently connected and how many may type.
pub(super) fn summary(peers: &[termira_mux::proto::PeerInfo]) -> Option<String> {
    let on: Vec<_> = peers.iter().filter(|p| p.connected).collect();
    if on.is_empty() {
        return None;
    }
    let rw = on.iter().filter(|p| p.writable).count();
    let n = on.len();
    Some(format!("SHARED {n} guest{} ({} read-only, {rw} read-write)", if n == 1 { "" } else { "s" }, n - rw))
}

/// Per-window state of the join-request prompts. Every window has its own connection to the daemon, hence its own copy of each
/// request: `Multi::share_sync` makes only one window show it and removes it everywhere once it is answered.
pub(crate) struct ShareSync {
    /// This window may show the prompts (the focused window, otherwise the first one).
    pub host: bool,
    /// Requests answered in this window, to be forgotten by the others.
    pub answered: Vec<(HubKey, u64)>,
}

impl Default for ShareSync {
    fn default() -> Self {
        ShareSync { host: true, answered: Vec::new() }
    }
}

/// Removes request `request` from a queue; true if it was there.
fn prune(q: &mut VecDeque<ShareReq>, request: u64) -> bool {
    let n = q.len();
    q.retain(|r| r.request != request);
    q.len() != n
}

impl App {
    /// The request this window is asking about, if its overlay is a join prompt.
    pub(crate) fn share_shown(&self) -> Option<(HubKey, u64)> {
        match &self.overlay {
            Overlay::Confirm { then: Pending::ShareJoin(k, r), .. } => Some((k.clone(), *r)),
            _ => None,
        }
    }

    pub(crate) fn share_take_answered(&mut self) -> Vec<(HubKey, u64)> {
        std::mem::take(&mut self.share_sync.answered)
    }

    pub(crate) fn share_set_host(&mut self, host: bool) {
        self.share_sync.host = host;
    }

    /// Forgets a join request: out of the queue of this window, and (`close`) its prompt closed if it is showing it.
    pub(crate) fn share_forget(&mut self, key: &HubKey, request: u64, close: bool) {
        if let Some(h) = self.hub(key) {
            prune(&mut h.state.share.lock().unwrap().requests, request);
        }
        if close && self.share_shown().is_some_and(|(k, r)| &k == key && r == request) {
            self.overlay = Overlay::None;
            self.request_redraw();
        }
    }

    fn hubs(&self) -> Vec<(HubKey, Arc<MuxHub>)> {
        self.mux.iter().map(|h| (HubKey::Local, h.clone())).chain(self.mux_domains.iter().map(|(n, h)| (HubKey::Domain(n.clone()), h.clone()))).collect()
    }

    fn hub(&self, key: &HubKey) -> Option<Arc<MuxHub>> {
        match key {
            HubKey::Local => self.mux.clone(),
            HubKey::Domain(n) => self.mux_domains.get(n).cloned(),
        }
    }

    /// Registers the wake-up of a new connection to a daemon, and watches the sharing events when `general.share` is on.
    pub(crate) fn adopt_hub(&self, hub: MuxHub) -> Arc<MuxHub> {
        let hub = Arc::new(hub);
        let proxy = self.proxy.clone();
        hub.set_wake(Arc::new(move || {
            let _ = proxy.send_event(UserEvent::Mux);
        }));
        if self.cfg.general.share {
            let _ = hub.watch_share();
        }
        hub
    }

    /// A connection changed state: show the next join request, redraw the indicators.
    pub(crate) fn on_mux_event(&mut self) {
        self.share_show_ask();
        self.request_redraw();
    }

    /// Shows the next join request if nothing else is displayed (the request stays queued meanwhile; the daemon times it out).
    pub(crate) fn share_show_ask(&mut self) {
        if !self.share_sync.host || !matches!(self.overlay, Overlay::None) {
            return;
        }
        for (key, h) in self.hubs() {
            let next = h.state.share.lock().unwrap().requests.pop_front();
            if let Some(r) = next {
                self.overlay = Overlay::Confirm { message: consent_text(&r), then: Pending::ShareJoin(key, r.request) };
                self.request_redraw();
                return;
            }
        }
    }

    /// The host's decision on a join request, sent only to the daemon that asked. The other windows are told through `share_sync.answered`
    /// (they close their prompt); if one answered first anyway, the daemon reports the request as gone, and that is what the toast says.
    pub(crate) fn share_answer(&mut self, hub: HubKey, request: u64, allow: bool) {
        let r = match self.hub(&hub) {
            Some(h) => h.share_answer(request, allow),
            None => Err(std::io::Error::new(std::io::ErrorKind::NotConnected, "the daemon is no longer connected")),
        };
        self.toast(answer_toast(allow, &r));
        self.share_sync.answered.push((hub, request));
        self.share_show_ask();
    }

    /// Guests listed by `open_share_guests` belong to the local daemon: only that one is asked to remove them.
    pub(crate) fn share_revoke(&mut self, id: u64) {
        let r = match &self.mux {
            Some(h) => h.share_revoke(id),
            None => Err(std::io::Error::new(std::io::ErrorKind::NotConnected, "no daemon connection")),
        };
        self.toast(match r {
            Ok(()) => "Guest removed".to_string(),
            Err(e) => format!("Could not remove the guest: {e}"),
        });
    }

    /// Tab bar label: guests attached to the sessions of the local daemon.
    pub(crate) fn share_summary(&self) -> Option<String> {
        let h = self.mux.as_ref()?;
        summary(&h.state.share.lock().unwrap().peers)
    }

    /// Pane title badge: guests attached to the session this pane shows.
    pub(crate) fn pane_share_badge(&self, id: u64) -> Option<String> {
        let name = self.panes.get(&id)?.session.keeper_name()?.to_string();
        let h = self.mux.as_ref()?;
        let g = h.state.share.lock().unwrap();
        let on: Vec<_> = g.peers.iter().filter(|p| p.connected && p.session == name).collect();
        if on.is_empty() {
            return None;
        }
        let rw = on.iter().filter(|p| p.writable).count();
        Some(format!("{} guest{}{}", on.len(), if on.len() == 1 { "" } else { "s" }, if rw > 0 { format!(", {rw} rw") } else { ", ro".into() }))
    }

    /// Link state of a remote pane: text and whether it is healthy.
    pub(crate) fn link_badge(&self, id: u64) -> Option<(String, bool)> {
        let l = self.panes.get(&id)?.remote.as_ref()?;
        Some(match (l.state.refused(), l.state.connected()) {
            (Some(_), _) => ("REFUSED".to_string(), false),
            (None, true) => ("CONNECTED".to_string(), true),
            (None, false) => ("RECONNECTING".to_string(), false),
        })
    }

    /// Action `share-guests`: palette of the guests of the local daemon; choosing one removes it.
    pub fn open_share_guests(&mut self) {
        let Some(h) = self.mux.clone() else {
            self.toast("No multiplexer daemon connection (general.persistence = \"mux\" and general.share = true)");
            return;
        };
        let _ = h.watch_share();
        let peers = h.state.share.lock().unwrap().peers.clone();
        if peers.is_empty() {
            self.toast("No guest on the shared sessions");
            return;
        }
        let items: Vec<Item> = peers
            .iter()
            .map(|p| {
                let st = if p.connected { "connected" } else { "disconnected (can resume)" };
                Item::new(format!("{}  —  {}  —  {}  —  {st}", p.name, p.session, role(p.writable)), "Enter: remove", Cmd::ShareRevoke(p.id))
            })
            .collect();
        let filtered = (0..items.len()).collect();
        self.overlay = Overlay::Palette { title: "Guests (Enter removes the guest)".into(), query: String::new(), items, filtered, sel: 0 };
        self.request_redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use termira_mux::proto::PeerInfo;

    fn peer(id: u64, writable: bool, connected: bool) -> PeerInfo {
        PeerInfo { id, name: format!("g{id}"), session: "s".into(), writable, since: 0, expires: 0, connected, fingerprint: String::new() }
    }

    fn req(n: u64) -> ShareReq {
        ShareReq { request: n, who: "a".into(), session: "s".into(), writable: false, label: String::new(), fingerprint: String::new(), note: String::new() }
    }

    #[test]
    fn answered_request_leaves_every_queue() {
        let mut a: VecDeque<_> = [req(1), req(2)].into();
        let mut b: VecDeque<_> = [req(1)].into();
        assert!(prune(&mut a, 1) && prune(&mut b, 1));
        assert_eq!(a.iter().map(|r| r.request).collect::<Vec<_>>(), vec![2]);
        assert!(b.is_empty());
        assert!(!prune(&mut b, 1), "second answer finds nothing");
    }

    #[test]
    fn default_window_may_host() {
        let s = ShareSync::default();
        assert!(s.host && s.answered.is_empty());
    }

    #[test]
    fn indicator_counts_connected_guests_by_role() {
        assert_eq!(summary(&[]), None);
        assert_eq!(summary(&[peer(1, true, false)]), None);
        assert_eq!(summary(&[peer(1, false, true)]).unwrap(), "SHARED 1 guest (1 read-only, 0 read-write)");
        assert_eq!(summary(&[peer(1, false, true), peer(2, true, true), peer(3, true, false)]).unwrap(), "SHARED 2 guests (1 read-only, 1 read-write)");
    }

    #[test]
    fn toast_reports_the_daemon_result() {
        assert_eq!(answer_toast(true, &Ok(())), "Guest admitted");
        assert_eq!(answer_toast(false, &Ok(())), "Guest refused");
        let e = Err(std::io::Error::other("no such request"));
        let t = answer_toast(true, &e);
        assert!(t.contains("no such request") && !t.contains("admitted"));
    }

    #[test]
    fn consent_prompt_shows_who_and_role() {
        let r = ShareReq { request: 1, who: "alice".into(), session: "dev".into(), writable: true, label: "pairing".into(), fingerprint: String::new(), note: String::new() };
        let t = consent_text(&r);
        assert!(t.contains("alice") && t.contains("`dev`") && t.contains("read-write") && t.contains("pairing"));
        let r = ShareReq { writable: false, label: String::new(), ..r };
        let t = consent_text(&r);
        assert!(t.contains("read-only") && !t.contains("types in your shell"));
    }

    #[test]
    fn consent_prompt_shows_the_guest_key_and_the_note() {
        let fp = "SHA256:00:11:22:33:44:55:66:77:88:99:aa:bb:cc:dd:ee:ff:00:11:22:33:44:55:66:77:88:99:aa:bb:cc:dd:ee:ff";
        let r = ShareReq { request: 1, who: "alice".into(), session: "dev".into(), writable: false, label: String::new(), fingerprint: fp.into(), note: "WARNING: the name \"alice\" was approved before for a different key".into() };
        let t = consent_text(&r);
        assert!(t.contains("Guest key: SHA256:00:11:22:33...cc:dd:ee:ff"), "{t}");
        assert!(t.contains("WARNING"), "{t}");
        assert_eq!(short_fingerprint("SHA256:aa:bb"), "SHA256:aa:bb");
    }
}
