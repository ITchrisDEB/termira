//! Tool execution: policy, confirmation, audit log, then the call to the terminal.
//!
//! Guarantees:
//! - a tool absent from the allow list is never called;
//! - every write (input, open) goes through the confirmation function, with no exception and no automatic mode;
//! - output read from a pane is returned as data; this module never executes it, and input
//!   that copies it is flagged (and refused if `refuse_echoed_input`);
//! - if the audit log is active and writing the log fails, the action is refused.

use termira_json::Value;

use crate::audit::Audit;
use crate::backend::{Backend, BackendError, OpenKind, OpenSpec, Orientation, PaneInfo};
use crate::confirm::{escape_for_display, ConfirmRequest, Confirmer};
use crate::policy::{is_write_tool, Denial, Policy, ALL_TOOLS};

/// Maximum text size returned by a read tool.
pub const MAX_READ_BYTES: usize = 1 << 20;
/// Memory of what was read, to detect input that copies it.
const CORPUS_BYTES: usize = 256 << 10;

#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub text: String,
    pub structured: Option<Value>,
    pub is_error: bool,
}

impl Outcome {
    fn data(structured: Value) -> Outcome {
        Outcome { text: termira_json::to_string(&structured), structured: Some(structured), is_error: false }
    }
    fn error(text: impl Into<String>) -> Outcome {
        Outcome { text: text.into(), structured: None, is_error: true }
    }
}

enum Fail {
    Denied(String),
    Error(String),
}

impl From<Denial> for Fail {
    fn from(d: Denial) -> Fail {
        Fail::Denied(d.0)
    }
}
impl From<BackendError> for Fail {
    fn from(e: BackendError) -> Fail {
        Fail::Error(e.0)
    }
}
impl From<&str> for Fail {
    fn from(s: &str) -> Fail {
        Fail::Error(s.to_string())
    }
}
impl From<String> for Fail {
    fn from(s: String) -> Fail {
        Fail::Error(s)
    }
}

type Args = termira_json::Map;

pub struct Executor {
    backend: Box<dyn Backend + Send>,
    policy: Policy,
    audit: Audit,
    confirmer: Confirmer,
    corpus: String,
    writes: usize,
}

fn pane_json(p: &PaneInfo) -> Value {
    Value::object([
        ("id", Value::from(p.id)),
        ("tab", Value::from(p.tab)),
        ("title", p.title.as_str().into()),
        ("cwd", Value::from(p.cwd.clone())),
        ("group", Value::from(p.group.clone())),
        ("focused", Value::Bool(p.focused)),
        ("cols", Value::from(u32::from(p.size.0))),
        ("rows", Value::from(u32::from(p.size.1))),
        ("running", Value::Bool(p.running)),
        ("profile", p.profile.as_str().into()),
        ("rules", Value::Array(p.rules.iter().map(|r| r.as_str().into()).collect())),
        ("agent", Value::from(p.agent.clone())),
        ("tab_title", p.tab_title.as_str().into()),
    ])
}

fn last_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

fn truncate_bytes(s: &str, max: usize) -> (&str, bool) {
    if s.len() <= max {
        return (s, false);
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    (&s[..end], true)
}

fn preview(text: &str) -> Value {
    let (p, cut) = truncate_bytes(text, 200);
    Value::object([("len", Value::from(text.len())), ("preview", escape_for_display(p).into()), ("cut", Value::Bool(cut))])
}

impl Executor {
    pub fn new(backend: Box<dyn Backend + Send>, policy: Policy, audit: Audit, confirmer: Confirmer) -> Executor {
        Executor { backend, policy, audit, confirmer, corpus: String::new(), writes: 0 }
    }

    pub fn policy(&self) -> &Policy {
        &self.policy
    }

    /// Records an event outside a tool call (session start…).
    pub fn audit_event(&mut self, event: &str, detail: Value) {
        let _ = self.audit.record(event, "-", None, detail);
    }

    /// Runs a tool. `None`: unknown name (protocol error, not a tool).
    pub fn call(&mut self, name: &str, args: &Value) -> Option<Outcome> {
        let name = ALL_TOOLS.iter().copied().find(|t| *t == name)?;
        let detail = if name == "send_input" || name == "open_pane" { redact(args) } else { args.clone() };
        if let Err(e) = self.audit.record("call", name, None, detail) {
            return Some(Outcome::error(format!("audit log unavailable, action denied: {e}")));
        }
        let result = if !self.policy.tool_enabled(name) {
            let why = if is_write_tool(name) && self.policy.rule(name).is_some() {
                "the policy is read-only (allow_write is absent)"
            } else {
                "tool not in the allow list"
            };
            Err(Fail::Denied(format!("\"{name}\": {why}")))
        } else {
            self.dispatch(name, args)
        };
        Some(match result {
            Ok(o) => {
                let _ = self.audit.record("result", name, None, Value::object([("is_error", Value::Bool(o.is_error))]));
                o
            }
            Err(Fail::Denied(m)) => {
                let _ = self.audit.record("denied", name, None, Value::object([("reason", m.as_str().into())]));
                Outcome::error(format!("denied: {m}"))
            }
            Err(Fail::Error(m)) => {
                let _ = self.audit.record("error", name, None, Value::object([("message", m.as_str().into())]));
                Outcome::error(m)
            }
        })
    }

    fn dispatch(&mut self, name: &str, args: &Value) -> Result<Outcome, Fail> {
        let map = match args {
            Value::Null => Args::new(),
            Value::Object(o) => o.clone(),
            _ => return Err(Fail::Error("\"arguments\" must be an object".into())),
        };
        let allowed: &[&str] = match name {
            "list_panes" | "get_state" => &[],
            "read_screen" | "read_last_output" => &["pane"],
            "read_lines" => &["pane", "lines"],
            "send_input" => &["pane", "text"],
            _ => &["kind", "orientation", "pane", "cwd", "command", "title"],
        };
        if let Some(k) = map.keys().find(|k| !allowed.contains(&k.as_str())) {
            return Err(Fail::Error(format!("unknown argument \"{k}\"")));
        }
        match name {
            "list_panes" => self.list_panes(),
            "get_state" => self.get_state(),
            "read_screen" => self.read(name, &map, false, None),
            "read_lines" => {
                let n = opt_u64(&map, "lines")?.ok_or("argument \"lines\" is required")? as usize;
                if n == 0 || n > self.policy.max_read_lines {
                    return Err(Fail::Error(format!("\"lines\" must be between 1 and {}", self.policy.max_read_lines)));
                }
                self.read(name, &map, true, Some(n))
            }
            "read_last_output" => self.read_last(&map),
            "send_input" => self.send_input(&map),
            _ => self.open_pane(&map),
        }
    }

    fn visible_panes(&mut self, tool: &str) -> Result<Vec<PaneInfo>, Fail> {
        let all = self.backend.list_panes()?;
        Ok(all.into_iter().filter(|p| self.policy.pane_visible(tool, p)).collect())
    }

    fn list_panes(&mut self) -> Result<Outcome, Fail> {
        let panes = self.visible_panes("list_panes")?;
        Ok(Outcome::data(Value::object([("panes", Value::Array(panes.iter().map(pane_json).collect()))])))
    }

    fn get_state(&mut self) -> Result<Outcome, Fail> {
        let version = self.backend.version()?;
        let panes = self.visible_panes("get_state")?;
        let mut tabs: Vec<usize> = panes.iter().map(|p| p.tab).collect();
        tabs.sort_unstable();
        tabs.dedup();
        let focused = panes.iter().find(|p| p.focused).map(|p| p.id);
        // Status bar text, only when the focused pane is visible to this session and the bar is shown.
        let status = panes.iter().find(|p| p.focused).and_then(|p| p.status.clone());
        let status = status.map_or(Value::Null, |(l, r)| Value::object([("left", l.into()), ("right", r.into())]));
        let tools: Vec<Value> = self.policy.enabled_tools().into_iter().map(Value::from).collect();
        Ok(Outcome::data(Value::object([
            ("version", Value::from(version)),
            ("panes", Value::from(panes.len())),
            ("tabs", Value::from(tabs.len())),
            ("focused", Value::from(focused)),
            ("status", status),
            (
                "permissions",
                Value::object([
                    ("tools", Value::Array(tools)),
                    ("allow_write", Value::Bool(self.policy.allow_write)),
                    ("writes_used", Value::from(self.writes)),
                    ("max_writes", Value::from(self.policy.max_writes)),
                ]),
            ),
        ])))
    }

    /// Requested pane (or the focused one), checked against the policy.
    fn resolve(&mut self, tool: &str, map: &Args) -> Result<PaneInfo, Fail> {
        let wanted = opt_u64(map, "pane")?;
        let panes = self.backend.list_panes()?;
        let pane = match wanted {
            Some(id) => panes.into_iter().find(|p| p.id == id).ok_or_else(|| Fail::Error(format!("pane {id} not found")))?,
            None => panes.into_iter().find(|p| p.focused).ok_or("no pane has focus; specify \"pane\"")?,
        };
        self.policy.check(tool, Some(&pane))?;
        Ok(pane)
    }

    fn remember(&mut self, text: &str) {
        self.corpus.push('\n');
        self.corpus.push_str(text);
        if self.corpus.len() > CORPUS_BYTES {
            let mut cut = self.corpus.len() - CORPUS_BYTES;
            while !self.corpus.is_char_boundary(cut) {
                cut += 1;
            }
            self.corpus.drain(..cut);
        }
    }

    fn data_result(&mut self, pane: &PaneInfo, text: String) -> Outcome {
        let (cut, truncated) = truncate_bytes(&text, MAX_READ_BYTES);
        let cut = cut.to_string();
        self.remember(&cut);
        Outcome::data(Value::object([
            ("pane", Value::from(pane.id)),
            ("text", cut.into()),
            ("truncated", Value::Bool(truncated)),
            ("untrusted", Value::Bool(true)),
        ]))
    }

    fn read(&mut self, tool: &str, map: &Args, scrollback: bool, lines: Option<usize>) -> Result<Outcome, Fail> {
        let pane = self.resolve(tool, map)?;
        let mut text = self.backend.read_text(pane.id, scrollback, lines)?;
        if let Some(n) = lines {
            text = last_lines(&text, n);
        }
        Ok(self.data_result(&pane, text))
    }

    fn read_last(&mut self, map: &Args) -> Result<Outcome, Fail> {
        let pane = self.resolve("read_last_output", map)?;
        let text = self.backend.last_output(pane.id)?;
        Ok(self.data_result(&pane, text))
    }

    /// Does the text copy (at least 4 characters of) something read earlier?
    fn echoes_output(&self, text: &str) -> bool {
        let long = |s: &str| s.trim().chars().count() >= 4;
        if self.corpus.is_empty() {
            return false;
        }
        std::iter::once(text).chain(text.lines()).any(|c| long(c) && self.corpus.contains(c.trim()))
    }

    /// Mandatory path for every write: cap, output echo, log, confirmation.
    fn authorize_write(&mut self, tool: &str, pane: Option<&PaneInfo>, summary: String, text: Option<&str>) -> Result<(), Fail> {
        if self.writes >= self.policy.max_writes {
            return Err(Fail::Denied(format!("limit of {} writes reached for this session", self.policy.max_writes)));
        }
        let echoed = text.is_some_and(|t| self.echoes_output(t));
        if echoed && self.policy.refuse_echoed_input {
            return Err(Fail::Denied(
                "the text copies a program's output; it is never executed implicitly (refuse_echoed_input)".into(),
            ));
        }
        let pane_id = pane.map(|p| p.id);
        self.audit
            .record("confirm_request", tool, pane_id, Value::object([("echoed", Value::Bool(echoed)), ("text", text.map_or(Value::Null, preview))]))
            .map_err(|e| Fail::Error(format!("audit log unavailable, action denied: {e}")))?;
        let req = ConfirmRequest {
            tool: tool.to_string(),
            pane: pane.cloned(),
            summary,
            text: text.map(str::to_string),
            echoed_from_output: echoed,
        };
        if !(self.confirmer)(&req) {
            let _ = self.audit.record("declined", tool, pane_id, Value::Null);
            return Err(Fail::Denied("the user denied the action".into()));
        }
        self.audit
            .record("approved", tool, pane_id, Value::Null)
            .map_err(|e| Fail::Error(format!("audit log unavailable, action denied: {e}")))?;
        self.writes += 1;
        Ok(())
    }

    fn send_input(&mut self, map: &Args) -> Result<Outcome, Fail> {
        let text = req_str(map, "text")?;
        if text.is_empty() {
            return Err(Fail::Error("\"text\" cannot be empty".into()));
        }
        if text.len() > self.policy.max_input_bytes {
            return Err(Fail::Error(format!("\"text\" exceeds {} bytes", self.policy.max_input_bytes)));
        }
        let pane = self.resolve("send_input", map)?;
        let summary = format!("write {} bytes into pane {} (\"{}\")", text.len(), pane.id, pane.title);
        self.authorize_write("send_input", Some(&pane), summary, Some(&text))?;
        self.backend.send_text(pane.id, &text)?;
        let _ = self.audit.record("executed", "send_input", Some(pane.id), Value::Null);
        Ok(Outcome::data(Value::object([("pane", Value::from(pane.id)), ("sent_bytes", Value::from(text.len()))])))
    }

    fn open_pane(&mut self, map: &Args) -> Result<Outcome, Fail> {
        let kind = req_str(map, "kind")?;
        let command = opt_str(map, "command")?;
        let (cwd, title) = (opt_str(map, "cwd")?, opt_str(map, "title")?);
        let (pane, spec_kind) = match kind.as_str() {
            "tab" => {
                self.policy.check("open_pane", None)?;
                (None, OpenKind::Tab)
            }
            "split" => {
                let pane = self.resolve("open_pane", map)?;
                let orientation = match opt_str(map, "orientation")?.as_deref() {
                    None | Some("horizontal") => Orientation::Horizontal,
                    Some("vertical") => Orientation::Vertical,
                    Some(o) => return Err(Fail::Error(format!("unknown orientation \"{o}\""))),
                };
                let target = pane.id;
                (Some(pane), OpenKind::Split { target, orientation })
            }
            other => return Err(Fail::Error(format!("unknown kind \"{other}\" (tab or split)"))),
        };
        let what = if pane.is_some() { "split a pane" } else { "open a tab" };
        let summary = match &command {
            Some(c) => format!("{what} and run a command there ({} bytes)", c.len()),
            None => what.to_string(),
        };
        self.authorize_write("open_pane", pane.as_ref(), summary, command.as_deref())?;
        let id = self.backend.open(&OpenSpec { kind: spec_kind, cwd, command, title })?;
        let _ = self.audit.record("executed", "open_pane", Some(id), Value::Null);
        Ok(Outcome::data(Value::object([("id", Value::from(id))])))
    }
}

/// Log: the input and the command are not copied in the clear (truncated preview only).
fn redact(args: &Value) -> Value {
    let Some(o) = args.as_object() else { return args.clone() };
    let mut out = o.clone();
    for k in ["text", "command"] {
        if let Some(s) = o.get(k).and_then(Value::as_str) {
            out.insert(k.into(), preview(s));
        }
    }
    Value::Object(out)
}

fn opt_u64(map: &Args, key: &str) -> Result<Option<u64>, Fail> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_u64().map(Some).ok_or_else(|| Fail::Error(format!("\"{key}\": positive integer expected"))),
    }
}

fn opt_str(map: &Args, key: &str) -> Result<Option<String>, Fail> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(Fail::Error(format!("\"{key}\": string expected"))),
    }
}

fn req_str(map: &Args, key: &str) -> Result<String, Fail> {
    opt_str(map, key)?.ok_or_else(|| Fail::Error(format!("argument \"{key}\" is required")))
}
