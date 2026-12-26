//! Explicit allow list: anything that is not listed is denied.
//!
//! File format (JSON, strict: any unknown key is an error, so a typo opens nothing):
//!
//! ```json
//! {
//!   "allow_write": false,
//!   "max_read_lines": 2000,
//!   "max_input_bytes": 4096,
//!   "max_writes": 100,
//!   "refuse_echoed_input": true,
//!   "tools": {
//!     "list_panes":     { "panes": ["*"] },
//!     "read_screen":    { "panes": ["id:3", "title:build", "group:ci"] },
//!     "send_input":     { "panes": ["id:3"] },
//!     "open_pane":      { "panes": ["id:3"], "new_tab": true }
//!   }
//! }
//! ```

use std::fmt;
use std::path::Path;

use termira_json::Value;

use crate::backend::PaneInfo;

/// Exposed tools. The last two modify the terminal.
pub const ALL_TOOLS: &[&str] =
    &["list_panes", "get_state", "read_screen", "read_lines", "read_last_output", "send_input", "open_pane"];
pub const WRITE_TOOLS: &[&str] = &["send_input", "open_pane"];

pub fn is_write_tool(name: &str) -> bool {
    WRITE_TOOLS.contains(&name)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selector {
    Any,
    Id(u64),
    Title(String),
    Group(String),
}

impl Selector {
    pub fn parse(s: &str) -> Result<Selector, String> {
        if s == "*" {
            return Ok(Selector::Any);
        }
        match s.split_once(':') {
            Some(("id", n)) => n.parse().map(Selector::Id).map_err(|_| format!("invalid identifier in \"{s}\"")),
            Some(("title", t)) if !t.is_empty() => Ok(Selector::Title(t.to_string())),
            Some(("group", g)) if !g.is_empty() => Ok(Selector::Group(g.to_string())),
            _ => Err(format!("unknown selector \"{s}\" (expected: *, id:N, title:T, group:G)")),
        }
    }

    pub fn matches(&self, p: &PaneInfo) -> bool {
        match self {
            Selector::Any => true,
            Selector::Id(i) => p.id == *i,
            Selector::Title(t) => p.title == *t,
            Selector::Group(g) => p.group.as_deref() == Some(g.as_str()),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolRule {
    pub panes: Vec<Selector>,
    /// `open_pane`: allows creating a tab (which is not tied to an existing pane).
    pub new_tab: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Denial(pub String);

impl fmt::Display for Denial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Policy {
    tools: std::collections::BTreeMap<String, ToolRule>,
    /// Without `allow_write: true`, write tools are denied even if they are listed.
    pub allow_write: bool,
    pub max_read_lines: usize,
    pub max_input_bytes: usize,
    pub max_writes: usize,
    /// Refuses input that repeats text read earlier in a program's output.
    pub refuse_echoed_input: bool,
}

impl Default for Policy {
    /// Denies everything.
    fn default() -> Self {
        Policy {
            tools: Default::default(),
            allow_write: false,
            max_read_lines: 2000,
            max_input_bytes: 4096,
            max_writes: 100,
            refuse_echoed_input: true,
        }
    }
}

impl Policy {
    pub fn deny_all() -> Policy {
        Policy::default()
    }

    /// Read-only on every pane (convenience: the binary's `--read-only` option, tests).
    pub fn read_only_all() -> Policy {
        let mut p = Policy::default();
        for t in ALL_TOOLS.iter().filter(|t| !is_write_tool(t)) {
            p.tools.insert((*t).to_string(), ToolRule { panes: vec![Selector::Any], new_tab: false });
        }
        p
    }

    /// Allows a tool (useful for building a policy in code).
    pub fn allow(mut self, tool: &str, rule: ToolRule) -> Policy {
        self.tools.insert(tool.to_string(), rule);
        self
    }

    pub fn load(path: &Path) -> Result<Policy, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
        Policy::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn parse(text: &str) -> Result<Policy, String> {
        let v = termira_json::parse(text).map_err(|e| format!("invalid JSON: {e}"))?;
        let obj = v.as_object().ok_or("a JSON object is expected")?;
        let mut p = Policy::default();
        for (k, val) in obj {
            match k.as_str() {
                "allow_write" => p.allow_write = val.as_bool().ok_or("allow_write: boolean expected")?,
                "refuse_echoed_input" => p.refuse_echoed_input = val.as_bool().ok_or("refuse_echoed_input: boolean expected")?,
                "max_read_lines" => p.max_read_lines = usize_field(k, val)?,
                "max_input_bytes" => p.max_input_bytes = usize_field(k, val)?,
                "max_writes" => p.max_writes = usize_field(k, val)?,
                "tools" => {
                    let tools = val.as_object().ok_or("tools: object expected")?;
                    for (name, rule) in tools {
                        if !ALL_TOOLS.contains(&name.as_str()) {
                            return Err(format!("unknown tool \"{name}\""));
                        }
                        p.tools.insert(name.clone(), parse_rule(name, rule)?);
                    }
                }
                other => return Err(format!("unknown key \"{other}\"")),
            }
        }
        Ok(p)
    }

    pub fn rule(&self, tool: &str) -> Option<&ToolRule> {
        self.tools.get(tool)
    }

    /// Tools allowed at least in principle (listed; writing also requires `allow_write`).
    pub fn enabled_tools(&self) -> Vec<&str> {
        ALL_TOOLS.iter().copied().filter(|t| self.tool_enabled(t)).collect()
    }

    pub fn tool_enabled(&self, tool: &str) -> bool {
        self.tools.contains_key(tool) && (self.allow_write || !is_write_tool(tool))
    }

    /// Is the pane visible for this tool (filter for `list_panes` and `get_state`)?
    pub fn pane_visible(&self, tool: &str, pane: &PaneInfo) -> bool {
        self.tool_enabled(tool) && self.tools[tool].panes.iter().any(|s| s.matches(pane))
    }

    /// Checks use of `tool` on `pane` (`None`: an action with no pane, such as a new tab).
    pub fn check(&self, tool: &str, pane: Option<&PaneInfo>) -> Result<(), Denial> {
        let Some(rule) = self.tools.get(tool) else {
            return Err(Denial(format!("tool \"{tool}\" is not in the allow list")));
        };
        if is_write_tool(tool) && !self.allow_write {
            return Err(Denial(format!("\"{tool}\" writes to the terminal while the policy is read-only")));
        }
        match pane {
            Some(p) if rule.panes.iter().any(|s| s.matches(p)) => Ok(()),
            Some(p) => Err(Denial(format!("pane {} is not allowed for \"{tool}\"", p.id))),
            None if tool == "open_pane" && rule.new_tab => Ok(()),
            None => Err(Denial(format!("\"{tool}\" without a pane is not allowed (new_tab is absent)"))),
        }
    }
}

fn usize_field(name: &str, v: &Value) -> Result<usize, String> {
    v.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or_else(|| format!("{name}: positive integer expected"))
}

fn parse_rule(tool: &str, v: &Value) -> Result<ToolRule, String> {
    let obj = v.as_object().ok_or_else(|| format!("tools.{tool}: object expected"))?;
    let mut rule = ToolRule::default();
    for (k, val) in obj {
        match k.as_str() {
            "panes" => {
                let arr = val.as_array().ok_or_else(|| format!("tools.{tool}.panes: array expected"))?;
                for s in arr {
                    let sel = match (s.as_str(), s.as_u64()) {
                        (Some(text), _) => Selector::parse(text),
                        (None, Some(id)) => Ok(Selector::Id(id)),
                        _ => Err("string or integer expected".to_string()),
                    };
                    rule.panes.push(sel.map_err(|e| format!("tools.{tool}.panes: {e}"))?);
                }
            }
            "new_tab" => rule.new_tab = val.as_bool().ok_or_else(|| format!("tools.{tool}.new_tab: boolean expected"))?,
            other => return Err(format!("tools.{tool}: unknown key \"{other}\"")),
        }
    }
    Ok(rule)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane(id: u64, title: &str, group: Option<&str>) -> PaneInfo {
        PaneInfo { id, tab: 0, title: title.into(), cwd: None, group: group.map(Into::into), focused: false, size: (80, 24), running: true, profile: String::new(), rules: vec![], agent: None, tab_title: String::new(), status: None }
    }

    #[test]
    fn default_denies_everything() {
        let p = Policy::deny_all();
        assert!(p.enabled_tools().is_empty());
        assert!(p.check("read_screen", Some(&pane(1, "a", None))).is_err());
    }

    #[test]
    fn parse_and_check() {
        let p = Policy::parse(
            r#"{"allow_write":true,"tools":{"read_screen":{"panes":["id:1","title:build","group:ci"]},
                "send_input":{"panes":[2]},"open_pane":{"new_tab":true}}}"#,
        )
        .unwrap();
        assert!(p.check("read_screen", Some(&pane(1, "x", None))).is_ok());
        assert!(p.check("read_screen", Some(&pane(9, "build", None))).is_ok());
        assert!(p.check("read_screen", Some(&pane(9, "x", Some("ci")))).is_ok());
        assert!(p.check("read_screen", Some(&pane(9, "x", None))).is_err());
        assert!(p.check("send_input", Some(&pane(2, "x", None))).is_ok());
        assert!(p.check("send_input", Some(&pane(1, "x", None))).is_err());
        assert!(p.check("open_pane", None).is_ok());
        assert!(p.check("list_panes", None).is_err());
    }

    #[test]
    fn write_needs_allow_write() {
        let p = Policy::parse(r#"{"tools":{"send_input":{"panes":["*"]}}}"#).unwrap();
        assert!(!p.tool_enabled("send_input"));
        assert!(p.check("send_input", Some(&pane(1, "x", None))).unwrap_err().0.contains("read-only"));
    }

    #[test]
    fn strict_parsing() {
        for bad in [
            "[]", "{\"nope\":1}", "{\"tools\":{\"rm\":{}}}", "{\"tools\":{\"read_screen\":{\"pane\":[]}}}",
            "{\"tools\":{\"read_screen\":{\"panes\":[\"all\"]}}}", "{\"allow_write\":\"yes\"}", "{\"max_writes\":-1}", "nope",
        ] {
            assert!(Policy::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn visibility_filters_panes() {
        let p = Policy::read_only_all();
        assert!(p.pane_visible("list_panes", &pane(1, "x", None)));
        assert!(!p.pane_visible("send_input", &pane(1, "x", None)));
    }
}
