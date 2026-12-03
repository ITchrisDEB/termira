//! `ask-assistant`: optional built-in assistant (crate `termira-assistant`).
//!
//! Flow: explicit action, then a confirmation showing where it goes and a preview of what leaves (redacted, bounded), then
//! the request runs on a worker thread; the answer opens in a read-only overlay. Nothing is sent
//! otherwise, nothing from the answer is ever executed.

use std::time::Duration;

use termira_assistant::{ask, prepare_context, Provider, Settings};
use termira_blocks::Blocks;
use termira_config::assistant::AssistantProvider;

use super::state::UserEvent;
use super::App;
use crate::ui::{Overlay, Pending};

impl App {
    fn assistant_settings(&self) -> Settings {
        let a = &self.cfg.assistant;
        Settings {
            provider: match a.provider {
                AssistantProvider::Ollama => Provider::Ollama,
                AssistantProvider::OpenAiCompatible => Provider::OpenAi,
            },
            endpoint: a.endpoint.clone(),
            model: a.model.clone(),
            api_key_env: a.api_key_env.clone(),
            timeout: Duration::from_secs(u64::from(a.timeout_secs)),
        }
    }

    /// The selection, or else the last command block with its output (needs the shell integration).
    fn assistant_context(&self, id: u64) -> Option<String> {
        let p = self.panes.get(&id)?;
        let t = p.session.term();
        let raw = match t.selection_to_string().filter(|s| !s.is_empty()) {
            Some(s) => s,
            None => {
                let blocks = Blocks::new(&*t);
                let bid = blocks.last_command()?.id;
                let o = termira_blocks::ExportOptions { include_output: true, max_output_lines: Some(self.cfg.assistant.max_lines as usize), include_meta: false, include_notes: false };
                blocks.export_markdown(bid, Some(&p.block_book), &o).ok()?
            }
        };
        Some(prepare_context(&raw, self.cfg.assistant.max_lines as usize))
    }

    /// `ask-assistant` action: preview and confirmation.
    pub(crate) fn assistant_ask(&mut self) {
        if !self.cfg.assistant.enabled {
            return self.toast("The assistant is off: set [assistant] enabled = true (docs/ASSISTANT.md)");
        }
        let settings = self.assistant_settings();
        if let Err(e) = termira_assistant::check(&settings) {
            return self.toast(e.to_string());
        }
        let Some(id) = self.focused_id() else { return };
        let Some(ctx) = self.assistant_context(id).filter(|c| !c.trim().is_empty()) else {
            return self.toast("Nothing to send: select some text, or enable the shell integration for the last block");
        };
        let lines: Vec<&str> = ctx.lines().collect();
        let preview: String = lines.iter().take(8).map(|l| l.chars().take(100).collect::<String>()).collect::<Vec<_>>().join("\n");
        let more = if lines.len() > 8 { format!("\n... {} more line(s)", lines.len() - 8) } else { String::new() };
        let key = if settings.api_key_env.is_empty() { String::new() } else { format!(" (key from ${})", settings.api_key_env) };
        self.overlay = Overlay::Confirm {
            message: format!("Send {} line(s), {} bytes, to {} at {}{}?\nModel: {}. Secrets are masked best-effort. Preview of the first lines below; the whole text is sent.\n{preview}{more}", lines.len(), ctx.len(), settings.provider.label(), settings.endpoint, key, settings.model),
            then: Pending::AskAssistant(id, ctx),
        };
        self.request_redraw();
    }

    /// "Yes" to the confirmation: the request leaves, on its own thread.
    pub(crate) fn assistant_send(&mut self, id: u64, ctx: &str) {
        let settings = self.assistant_settings();
        let (proxy, ctx) = (self.proxy.clone(), ctx.to_string());
        self.toast("Asking the assistant...");
        let spawned = std::thread::Builder::new().name("assistant".into()).spawn(move || {
            let r = ask(&settings, "Explain this terminal output and suggest what to do next.", &ctx).map_err(|e| e.to_string());
            let _ = proxy.send_event(UserEvent::Assistant(id, r));
        });
        if spawned.is_err() {
            self.toast("Cannot start the assistant thread");
        }
    }

    /// The answer (or the error) arrives: read-only overlay.
    pub(crate) fn assistant_done(&mut self, result: Result<String, String>) {
        let (title, text) = match result {
            Ok(t) => ("Assistant (suggestions only, nothing is run)".to_string(), t),
            Err(e) => ("Assistant error".to_string(), e),
        };
        let lines = wrap(&text, 100);
        self.overlay = Overlay::Answer { title, lines, scroll: 0 };
        self.request_redraw();
    }
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    for l in text.lines() {
        let chars: Vec<char> = l.chars().collect();
        if chars.is_empty() {
            out.push(String::new());
        }
        for c in chars.chunks(width) {
            out.push(c.iter().collect());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn wrap_splits_long_lines_and_keeps_blank_ones() {
        assert_eq!(super::wrap("abcd\n\nef", 3), vec!["abc", "d", "", "ef"]);
    }
}
