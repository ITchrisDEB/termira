//! `[agents]` section: optional tracking of command-line agents (crate `termira-agent`).
//!
//! Everything is off by default (`enabled = false`): while the option is false, the application
//! installs no callback on terminal output and analyses nothing. No LLM, no network.

/// Agent-tracking settings.
#[derive(Debug, Clone, PartialEq)]
pub struct Agents {
    /// Master switch (false by default).
    pub enabled: bool,
    /// Desktop notification through `notify-send` (when the program exists) while the window is not focused.
    pub desktop_notifications: bool,
    /// Also notify for the focused pane while the window is active (default: no).
    pub notify_focused_pane: bool,
    /// Notify when a long command ends (OSC 133 D) while the window is not focused.
    pub command_done_notify: bool,
    /// Minimum duration, in seconds, for a command end to be notified.
    pub command_done_min_secs: u32,
    /// Minimum delay between two screen scans of a pane, in milliseconds.
    pub scan_interval_ms: u32,
    /// Silence, in milliseconds, after which a working agent is considered idle.
    pub idle_after_ms: u32,
    /// Show the agent sidebar at start (action `toggle-agent-sidebar`).
    pub sidebar: bool,
    /// A single click on the shell input line (OSC 133) moves the shell cursor with arrow keys.
    pub click_move_cursor: bool,
    /// User pattern file (see docs/AGENTS.md); empty = built-in patterns only.
    pub patterns_file: String,
    /// With `general.persistence = "mux"`: a pane started directly with an agent command keeps running in the
    /// multiplexer daemon when the window closes (default: no).
    pub persist: bool,
}

impl Default for Agents {
    fn default() -> Self {
        Agents {
            enabled: false,
            desktop_notifications: true,
            notify_focused_pane: false,
            command_done_notify: true,
            command_done_min_secs: 30,
            scan_interval_ms: 500,
            idle_after_ms: 8000,
            sidebar: false,
            click_move_cursor: true,
            patterns_file: String::new(),
            persist: false,
        }
    }
}

impl Agents {
    /// Check the bounds.
    pub fn check(&self) -> Result<(), String> {
        if !(50..=60_000).contains(&self.scan_interval_ms) {
            return Err("agents.scan_interval_ms must be between 50 and 60000".into());
        }
        if !(500..=3_600_000).contains(&self.idle_after_ms) {
            return Err("agents.idle_after_ms must be between 500 and 3600000".into());
        }
        Ok(())
    }
}

termira_toml::toml_struct_default!(Agents {
    enabled: bool, desktop_notifications: bool, notify_focused_pane: bool, command_done_notify: bool,
    command_done_min_secs: u32, scan_interval_ms: u32, idle_after_ms: u32, sidebar: bool,
    click_move_cursor: bool, patterns_file: String, persist: bool,
});

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    #[test]
    fn disabled_by_default() {
        assert!(!Agents::default().enabled);
        assert!(!Config::default().agents.enabled);
    }

    #[test]
    fn parses_section() {
        let c = Config::parse("[agents]\nenabled = true\ncommand_done_min_secs = 5\n").unwrap();
        assert!(c.agents.enabled);
        assert_eq!(c.agents.command_done_min_secs, 5);
        assert!(c.agents.click_move_cursor);
    }

    #[test]
    fn unknown_key_rejected() {
        assert!(Config::parse("[agents]\nenabeld = true\n").is_err());
    }

    #[test]
    fn bounds_checked() {
        assert!(Agents { scan_interval_ms: 1, ..Agents::default() }.check().is_err());
        assert!(Agents::default().check().is_ok());
    }
}
