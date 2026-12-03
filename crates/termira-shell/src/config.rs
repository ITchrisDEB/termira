//! Shell integration settings, visible and able to be turned off.

use crate::detect::ShellKind;

/// Environment variable that disables everything (`0`, `false`, `off`, `non`): useful without touching the configuration.
pub const ENV_DISABLE: &str = "TERMIRA_SHELL_INTEGRATION";

/// `[shell_integration]` section of the configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellIntegrationConfig {
    /// Master switch (default: enabled).
    pub enabled: bool,
    /// Shells that must never be injected (names from [`ShellKind::name`]).
    pub disabled_shells: Vec<String>,
    /// Emit OSC 7 (current directory).
    pub cwd: bool,
    /// Emit the title (directory at the prompt, command in progress).
    pub title: bool,
    /// Inject OSC 133 marks even if the shell already emits them (diagnostic; produces duplicates).
    pub force_marks: bool,
    /// Set TERM, COLORTERM, TERM_PROGRAM, TERM_PROGRAM_VERSION.
    pub set_env: bool,
    /// TERM value: `None` = "termira" if the terminfo is installed, otherwise "xterm-256color".
    pub term: Option<String>,
}

impl Default for ShellIntegrationConfig {
    fn default() -> Self {
        ShellIntegrationConfig { enabled: true, disabled_shells: Vec::new(), cwd: true, title: true, force_marks: false, set_env: true, term: None }
    }
}

impl ShellIntegrationConfig {
    /// True if integration should be attempted for this shell.
    pub fn allows(&self, kind: ShellKind) -> bool {
        self.enabled && !self.env_disabled() && !self.disabled_shells.iter().any(|s| s.eq_ignore_ascii_case(kind.name()))
    }

    fn env_disabled(&self) -> bool {
        match std::env::var(ENV_DISABLE) {
            Ok(v) => matches!(v.to_ascii_lowercase().as_str(), "0" | "false" | "off" | "non" | "no"),
            Err(_) => false,
        }
    }

    /// Feature list passed to the scripts (`TERMIRA_FEATURES`).
    pub fn features(&self) -> String {
        let mut f = Vec::new();
        if self.cwd {
            f.push("cwd");
        }
        if self.title {
            f.push("title");
        }
        f.join(",")
    }

    /// Reads key/value pairs from a TOML section already parsed by the caller.
    /// Keys: `enabled`, `cwd`, `title`, `set_env` (booleans), `term` (text), `disabled_shells` (comma-separated list).
    pub fn from_pairs<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut c = Self::default();
        let b = |v: &str| !matches!(v.trim(), "false" | "0" | "off" | "non");
        for (k, v) in pairs {
            let v = v.trim().trim_matches('"');
            match k {
                "enabled" => c.enabled = b(v),
                "cwd" => c.cwd = b(v),
                "title" => c.title = b(v),
                "set_env" => c.set_env = b(v),
                "force_marks" => c.force_marks = b(v),
                "term" if !v.is_empty() => c.term = Some(v.to_string()),
                "disabled_shells" => c.disabled_shells = v.split(',').map(|s| s.trim().trim_matches('"').to_string()).filter(|s| !s.is_empty()).collect(),
                _ => {}
            }
        }
        c
    }

    /// Commented TOML section matching the current settings (to paste into the configuration).
    pub fn to_toml(&self) -> String {
        let shells = self.disabled_shells.iter().map(|s| format!("\"{s}\"")).collect::<Vec<_>>().join(", ");
        format!(
            "[shell_integration]\n\
             # Automatic OSC 133 / OSC 7 injection, without modifying ~/.bashrc, ~/.zshrc, or config.fish.\n\
             enabled = {}\n\
             # Shells to exclude: bash, zsh, fish, nushell, elvish, xonsh.\n\
             disabled_shells = [{}]\n\
             cwd = {}\n\
             title = {}\n\
             # Re-inject OSC 133 marks even if the shell already emits them (diagnostic).\n\
             force_marks = {}\n\
             # TERM, COLORTERM, TERM_PROGRAM, TERM_PROGRAM_VERSION.\n\
             set_env = {}\n\
             {}",
            self.enabled,
            shells,
            self.cwd,
            self.title,
            self.force_marks,
            self.set_env,
            match &self.term {
                Some(t) => format!("term = \"{t}\"\n"),
                None => "# term = \"termira\"  # default: termira if installed, otherwise xterm-256color\n".into(),
            }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaut_et_exclusion() {
        let mut c = ShellIntegrationConfig::default();
        assert!(c.allows(ShellKind::Bash));
        c.disabled_shells.push("zsh".into());
        assert!(!c.allows(ShellKind::Zsh));
        assert!(c.allows(ShellKind::Fish));
        c.enabled = false;
        assert!(!c.allows(ShellKind::Fish));
    }

    #[test]
    fn lecture_et_toml() {
        let c = ShellIntegrationConfig::from_pairs([("enabled", "true"), ("title", "false"), ("disabled_shells", "\"fish\", zsh"), ("term", "\"xterm-256color\"")]);
        assert!(!c.title && c.cwd);
        assert_eq!(c.disabled_shells, ["fish", "zsh"]);
        assert_eq!(c.features(), "cwd");
        assert!(c.to_toml().contains("title = false"));
    }
}
