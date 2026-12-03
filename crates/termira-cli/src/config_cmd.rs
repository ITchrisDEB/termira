//! `termira config ...`: declaration and dispatch of the configuration commands.
//!
//! Execution lives in the binary (`crates/termira/src/config_cmd.rs`), which knows `termira-config`.

use std::path::PathBuf;

use termira_args::{Error, ErrorKind, Matches};

use crate::build::{path, text};

#[derive(Debug, Clone)]
pub struct ConfigArgs {
    pub command: ConfigCmd,
}

#[derive(Debug, Clone)]
pub enum ConfigCmd {
    /// Validate the configuration file (exit status 2 when it is invalid).
    Validate,
    /// Print the configuration (`--effective`: defaults merged with the file).
    Show { effective: bool },
    /// Show how the configuration differs from the defaults.
    Diff,
    /// Print the value of one configuration key.
    Get { key: String },
    /// Set one configuration key, keeping the rest of the file.
    Set { key: String, value: String },
    /// List the monospace fonts installed on this system.
    ListFonts,
    /// List the built-in and configured themes.
    ListThemes,
    /// List every key binding with the action it triggers.
    ListKeys,
    /// Print the configuration file path.
    Path,
    /// Write a commented starter configuration (never overwrites).
    Init,
    /// Convert another terminal's configuration to TOML.
    Import { format: String, file: Option<PathBuf> },
    /// List the configured profiles.
    ListProfiles,
    /// List the configured layouts.
    ListLayouts,
    /// List every bindable action.
    ListActions,
}

impl ConfigCmd {
    /// Subcommand name on the command line.
    pub fn name(&self) -> &'static str {
        match self {
            ConfigCmd::Validate => "validate",
            ConfigCmd::Show { .. } => "show",
            ConfigCmd::Diff => "diff",
            ConfigCmd::Get { .. } => "get",
            ConfigCmd::Set { .. } => "set",
            ConfigCmd::ListFonts => "list-fonts",
            ConfigCmd::ListThemes => "list-themes",
            ConfigCmd::ListKeys => "list-keys",
            ConfigCmd::Path => "path",
            ConfigCmd::Init => "init",
            ConfigCmd::Import { .. } => "import",
            ConfigCmd::ListProfiles => "list-profiles",
            ConfigCmd::ListLayouts => "list-layouts",
            ConfigCmd::ListActions => "list-actions",
        }
    }
}

impl ConfigArgs {
    pub(crate) fn from_matches(m: &Matches) -> Result<Self, Error> {
        let (name, sm) = m
            .subcommand()
            .ok_or_else(|| Error::new(ErrorKind::SubcommandRequired, "error: `config` needs a subcommand\n".into()))?;
        let command = match name {
            "validate" => ConfigCmd::Validate,
            "show" => ConfigCmd::Show { effective: sm.flag("effective") },
            "diff" => ConfigCmd::Diff,
            "get" => ConfigCmd::Get { key: text(sm, "key")? },
            "set" => ConfigCmd::Set { key: text(sm, "key")?, value: text(sm, "value")? },
            "list-fonts" => ConfigCmd::ListFonts,
            "list-themes" => ConfigCmd::ListThemes,
            "list-keys" => ConfigCmd::ListKeys,
            "path" => ConfigCmd::Path,
            "init" => ConfigCmd::Init,
            "import" => ConfigCmd::Import { format: text(sm, "format")?, file: path(sm, "file") },
            "list-profiles" => ConfigCmd::ListProfiles,
            "list-layouts" => ConfigCmd::ListLayouts,
            "list-actions" => ConfigCmd::ListActions,
            other => return Err(Error::new(ErrorKind::UnknownSubcommand, format!("error: unrecognized subcommand '{other}'\n"))),
        };
        Ok(ConfigArgs { command })
    }
}

#[cfg(test)]
mod tests {
    use crate::{Cli, Sub};

    use super::*;

    fn config(args: &[&str]) -> ConfigArgs {
        let mut v = vec!["termira", "config"];
        v.extend_from_slice(args);
        match Cli::try_parse_from(v).unwrap().subcommand {
            Some(Sub::Config(c)) => c,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn routes_every_command() {
        assert!(matches!(config(&["validate"]).command, ConfigCmd::Validate));
        assert!(matches!(config(&["show", "--effective"]).command, ConfigCmd::Show { effective: true }));
        assert!(matches!(config(&["show"]).command, ConfigCmd::Show { effective: false }));
        assert!(matches!(config(&["diff"]).command, ConfigCmd::Diff));
        assert!(matches!(config(&["get", "a.b"]).command, ConfigCmd::Get { key } if key == "a.b"));
        let c = config(&["set", "a.b", "1"]);
        assert!(matches!(c.command, ConfigCmd::Set { key, value } if key == "a.b" && value == "1"));
        assert!(matches!(config(&["list-fonts"]).command, ConfigCmd::ListFonts));
        assert!(matches!(config(&["list-themes"]).command, ConfigCmd::ListThemes));
        assert!(matches!(config(&["list-keys"]).command, ConfigCmd::ListKeys));
        assert!(matches!(config(&["path"]).command, ConfigCmd::Path));
        assert!(matches!(config(&["init"]).command, ConfigCmd::Init));
        assert!(matches!(config(&["list-profiles"]).command, ConfigCmd::ListProfiles));
        assert!(matches!(config(&["list-layouts"]).command, ConfigCmd::ListLayouts));
        assert!(matches!(config(&["list-actions"]).command, ConfigCmd::ListActions));
        assert!(matches!(config(&["import", "ghostty"]).command, ConfigCmd::Import { file: None, .. }));
        assert!(matches!(config(&["import", "kitty", "/tmp/k.conf"]).command, ConfigCmd::Import { file: Some(_), .. }));
    }
}
