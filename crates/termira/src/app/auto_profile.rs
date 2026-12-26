//! Automatic profile change: the `[[auto_profile]]` rules (SSH host, user, directory,
//! foreground command, machine, system, day and time) choose a profile and overrides for each pane. The context is reread
//! when the directory (OSC 7) or the foreground command changes, at most twice a second per pane, and at each new minute
//! when a rule uses `days` or `hours`.
//! Settings that change the font are applied only to the active pane's profile (see `apply_font`).

use std::time::{Duration, Instant};

use termira_config::auto_profile::{self, Context};

use super::App;

const MIN_INTERVAL: Duration = Duration::from_millis(500);

impl App {
    /// Skipped evaluations to redo: call on every loop turn. Returns the time of the next one.
    pub(crate) fn auto_profile_tick(&mut self, now: Instant) -> Option<Instant> {
        let mut next: Option<Instant> = None;
        // Rules on the clock: every pane is evaluated again when the minute changes.
        if self.auto_rules.iter().any(|r| r.uses_clock()) {
            let ms = self.now_ms();
            let minute = ms / 60_000;
            if minute != self.auto_minute {
                self.auto_minute = minute;
                let ids: Vec<u64> = self.panes.keys().copied().collect();
                for id in ids {
                    self.auto_profile_check(id);
                }
            }
            let at = now + Duration::from_millis(60_000 - ms % 60_000 + 5);
            next = Some(at);
        }
        let due: Vec<u64> = self
            .panes
            .iter()
            .filter(|(_, p)| p.auto_pending)
            .filter_map(|(id, p)| {
                let at = p.auto_checked.map_or(now, |t| t + MIN_INTERVAL);
                if at <= now {
                    Some(*id)
                } else {
                    next = Some(next.map_or(at, |n| n.min(at)));
                    None
                }
            })
            .collect();
        for id in due {
            self.auto_profile_check(id);
        }
        next
    }

    /// Re-evaluates the profile of pane `id` if its context has changed.
    pub(crate) fn auto_profile_check(&mut self, id: u64) {
        if self.auto_rules.is_empty() {
            return;
        }
        let Some(p) = self.panes.get_mut(&id) else { return };
        let now = Instant::now();
        if p.auto_checked.is_some_and(|t| now.duration_since(t) < MIN_INTERVAL) {
            p.auto_pending = true;
            return;
        }
        p.auto_pending = false;
        p.auto_checked = Some(now);
        let cwd = p.session.cwd().map(|c| c.display().to_string()).unwrap_or_default();
        let cmd = p.session.foreground_cmdline().unwrap_or_default();
        let clock = self.auto_rules.iter().any(|r| r.uses_clock());
        let ms = self.clock_ms.unwrap_or_else(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0));
        let minute = if clock { ms / 60_000 } else { 0 };
        let Some(p) = self.panes.get_mut(&id) else { return };
        if p.auto_seen.as_ref().is_some_and(|(c, m, t)| *c == cwd && *m == cmd && *t == minute) {
            return;
        }
        p.auto_seen = Some((cwd.clone(), cmd.clone(), minute));
        let mut ctx = Context::from_command_line(&cmd);
        ctx.cwd = Some(cwd).filter(|c| !c.is_empty());
        ctx.home = std::env::var("HOME").ok();
        if ctx.user.is_none() {
            ctx.user = std::env::var("USER").ok();
        }
        ctx.local_host = local_host();
        ctx.os = Some(auto_profile::current_os().to_string());
        if clock {
            let (day, min) = termira_blocks::clock::local_day_minute(ms);
            ctx.weekday = Some(day);
            ctx.minute = Some(min);
        }
        let base = p.profile.clone();
        let before = p.auto_profile.clone();
        let resolved = match auto_profile::resolve_profile(&self.cfg, &self.auto_rules, &ctx, Some(&base)) {
            Ok(r) if !r.matched.is_empty() => Some(r),
            Ok(_) => None,
            Err(e) => {
                eprintln!("termira: auto_profile: {e}");
                None
            }
        };
        let Some(p) = self.panes.get_mut(&id) else { return };
        p.auto_profile = resolved.as_ref().map(|r| r.profile.clone());
        p.auto_matched = resolved.as_ref().map(|r| r.matched.clone()).unwrap_or_default();
        if p.auto_profile == before {
            return;
        }
        if let Some(r) = resolved {
            self.toast(format!("Profile {} ({})", r.profile_name, r.matched.join(", ")));
        }
        self.refresh_theme();
        self.request_redraw();
    }
}

/// Name of this machine (`gethostname`), read once.
fn local_host() -> Option<String> {
    static NAME: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    NAME.get_or_init(|| {
        #[cfg(unix)]
        {
            let mut buf = [0u8; 256];
            // SAFETY: `buf` is valid for `buf.len()` bytes; the name is NUL-terminated when it fits.
            if unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) } != 0 {
                return None;
            }
            let n = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            Some(String::from_utf8_lossy(&buf[..n]).into_owned()).filter(|s| !s.is_empty())
        }
        #[cfg(not(unix))]
        {
            std::env::var("COMPUTERNAME").ok()
        }
    })
    .clone()
}
