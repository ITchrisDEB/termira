//! Application state and related logic, split into submodules (`impl App` spread out).

mod actions;
mod agent_menu;
mod agents;
mod assistant;
mod auto_profile;
mod blocks_ui;
mod command_done;
mod broadcast;
mod connections;
mod global_search;
mod hints;
mod ipc;
mod launcher;
mod palette;
#[cfg(unix)]
mod sharing;
mod plugins;
mod scripting;
pub(crate) use scripting::{plugin_dir, plugin_limits};
mod preferences;
mod settings;
mod replay;
mod a11y;
#[cfg(unix)]
mod mux_pane;
#[cfg(unix)]
mod mux_tree;
mod file_transfer;
mod worktree;
mod panes;
mod dragdrop;
mod search;
mod sessions;
mod shortcuts;
mod state;
mod status_bar;
mod templates;
mod tmux;
mod wizard;
pub(crate) mod triggers;
mod triggers_run;
mod translucency;
pub(crate) use templates::CwdForm;
pub(crate) use translucency::effective_contrast;

pub use state::*;
pub use global_search::GsKey;

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::launcher::parse_ssh_hosts;

    use super::*;

    #[test]
    fn ssh_hosts_skip_patterns() {
        let cfg = "Host web1 web2\n  HostName x\nHost *\n  User me\nHost db-?\nHost !bad ok\n# Host commented\nhost lower\n";
        assert_eq!(parse_ssh_hosts(cfg), vec!["lower", "ok", "web1", "web2"]);
    }

    #[test]
    fn tilde() {
        assert_eq!(expand_tilde("/a/b"), PathBuf::from("/a/b"));
    }
}
