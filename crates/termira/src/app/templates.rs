//! Values of the template variables (`termira_config::template`) for a pane: titles, tab titles, the status bar and badges all
//! go through [`App::expand_template`], so `{cwd}` or `{git_branch}` mean the same everywhere.

use std::time::{Instant, SystemTime, UNIX_EPOCH};

use termira_blocks::{BlockStatus, Blocks};
use termira_config::auto_profile::Context;
use termira_config::template;

use super::App;

/// How `{cwd}` is written: its last component (titles, where space is short) or the full path (badges, status bar).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CwdForm {
    Last,
    Full,
}

impl App {
    /// Milliseconds since the epoch: the fixed test clock when set, else the real one.
    pub(crate) fn now_ms(&self) -> u64 {
        self.clock_ms.unwrap_or_else(|| SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0))
    }

    /// Title of pane `id` before any template: the one set by the program, else `command — directory`, else the directory.
    pub(crate) fn raw_title(&self, id: u64) -> String {
        let Some(p) = self.panes.get(&id) else { return String::new() };
        if !p.title.is_empty() {
            return p.title.clone();
        }
        let cwd = self.pane_cwd(id, CwdForm::Last);
        match p.session.foreground().unwrap_or_default() {
            cmd if cmd.is_empty() => cwd,
            cmd => format!("{cmd} — {cwd}"),
        }
    }

    fn pane_cwd(&self, id: u64, form: CwdForm) -> String {
        let Some(c) = self.panes.get(&id).and_then(|p| p.session.cwd()) else { return String::new() };
        match form {
            CwdForm::Full => c.display().to_string(),
            CwdForm::Last => c.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_else(|| "/".into()),
        }
    }

    /// Value of template variable `name` for pane `id` (`None` = no such variable or no pane).
    pub(crate) fn template_value(&self, id: u64, name: &str, form: CwdForm) -> Option<String> {
        let p = self.panes.get(&id)?;
        let tab = self.ws.tabs.iter().position(|t| t.contains(id));
        Some(match name {
            "title" => self.raw_title(id),
            "cwd" => self.pane_cwd(id, form),
            "command" => p.session.foreground().unwrap_or_default(),
            "id" => id.to_string(),
            "host" | "user" => {
                let ctx = Context::from_command_line(&p.session.foreground_cmdline().unwrap_or_default());
                match name {
                    "host" => ctx.host.unwrap_or_default(),
                    _ => ctx.user.or_else(|| std::env::var("USER").ok()).unwrap_or_default(),
                }
            }
            "git_branch" => {
                let dir = p.session.cwd()?;
                self.git.borrow_mut().get(&dir, Instant::now()).unwrap_or_default()
            }
            "exit" => {
                let t = p.session.term();
                let blocks = Blocks::new(&*t);
                match blocks.last_command().map(|b| b.status) {
                    Some(BlockStatus::Succeeded) => "0".into(),
                    Some(BlockStatus::Failed(c)) => c.to_string(),
                    _ => String::new(),
                }
            }
            "profile" => p.profile.clone(),
            "index" => tab.map(|i| (i + 1).to_string()).unwrap_or_default(),
            "panes" => tab.map(|i| self.ws.tabs[i].root.count().to_string()).unwrap_or_default(),
            "time" => termira_blocks::clock::local_hms(self.now_ms())[..5].to_string(),
            "date" => termira_blocks::clock::local_date(self.now_ms()),
            _ => return None,
        })
    }

    /// Label of tab `t`, the same in the tab bar, the palette, the global search and for screen readers: a title given by hand
    /// (`rename-tab`, `msg set-tab-title`, a layout), else `window.tab_title_template` for its focused pane, else the title of
    /// that pane.
    pub(crate) fn tab_label(&self, t: &termira_layout::Tab) -> String {
        if let Some(title) = &t.title {
            return title.clone();
        }
        let tpl = &self.cfg.window.tab_title_template;
        if tpl.is_empty() {
            return self.display_title(t.focus);
        }
        let shown = self.display_title(t.focus);
        template::expand(tpl, |n| match n {
            "title" => Some(shown.clone()),
            _ => self.template_value(t.focus, n, CwdForm::Last),
        })
    }

    /// `template` filled with the values of pane `id`.
    pub(crate) fn expand_template(&self, id: u64, template: &str, form: CwdForm) -> String {
        template::expand(template, |name| self.template_value(id, name, form))
    }
}
