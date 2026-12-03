//! `[[triggers]]` rules: a regular expression applied to the lines a pane has just produced,
//! and the action to run when it matches.
//!
//! This module only holds the description (TOML decoding, structural validation). Compiling
//! the expression (`termira_term::minire`) and running it live in the application
//! (`termira/src/app/triggers*.rs`).
//!
//! Safety: no action can run a command built from the output. The text sent (`send`) is static,
//! written by the user in their configuration, and asks for on-screen confirmation when it
//! contains a newline (unless `confirm = false` is explicit). Destructive actions, or actions
//! that type text whose origin may be elsewhere, are refused for `run-action` (see [`action_allowed`]).

use crate::keys::Action;
use crate::theme::Rgb;

/// What a rule does when its regex matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TriggerAction {
    /// Highlight the matched text (`fg`/`bg` optional).
    #[default]
    Highlight,
    /// Show a temporary message (`message`, `{match}`, `{name}`).
    Notify,
    /// Run a termira action (`run = "zoom-pane"`).
    RunAction,
    /// Send static text to the pane (`text`).
    Send,
    /// Change the pane title (`message`, `{match}`, `{name}`).
    Title,
    /// Play the pane's visual bell.
    Bell,
    /// Keep the whole line in the pane's captured outputs (action `captured-outputs`).
    Capture,
}

termira_toml::toml_enum!(TriggerAction {
    Highlight = "highlight", Notify = "notify", RunAction = "run-action", Send = "send", Title = "title", Bell = "bell", Capture = "capture",
});

pub const DEFAULT_COOLDOWN_MS: u32 = 1000;
pub const DEFAULT_MAX_PER_MINUTE: u32 = 30;

/// One `[[triggers]]` rule.
#[derive(Debug, Clone, PartialEq)]
pub struct TriggerRule {
    pub name: String,
    /// Regular expression (`minire` engine), applied to each logical line.
    pub regex: String,
    pub action: TriggerAction,
    pub enabled: bool,
    /// Applies only to panes of this profile (every pane when absent).
    pub profile: Option<String>,
    /// Highlight colours (`#rrggbb`).
    pub fg: Option<String>,
    pub bg: Option<String>,
    /// Text of `notify` and `title`: `{match}` = matched text, `{name}` = rule name.
    pub message: Option<String>,
    /// Text of `send` (escapes `\n`, `\t`, `\e`, `\xNN`): never built from the output.
    pub text: Option<String>,
    /// Action name for `run-action` (see `termira config list-actions`).
    pub run: Option<String>,
    /// Ask for confirmation before `send`. Default: yes when the text contains a newline.
    pub confirm: Option<bool>,
    /// Minimum delay between two firings on the same pane (except `highlight`).
    pub cooldown_ms: u32,
    /// Maximum firings per minute and per pane (except `highlight`).
    pub max_per_minute: u32,
}

termira_toml::toml_struct!(TriggerRule {
    name: String, regex: String, action: TriggerAction = TriggerAction::Highlight, enabled: bool = true,
    profile: Option<String>, fg: Option<String>, bg: Option<String>, message: Option<String>,
    text: Option<String>, run: Option<String>, confirm: Option<bool>,
    cooldown_ms: u32 = DEFAULT_COOLDOWN_MS, max_per_minute: u32 = DEFAULT_MAX_PER_MINUTE,
});

impl TriggerRule {
    /// Minimal rule; the other fields take their default value.
    pub fn new(name: &str, regex: &str, action: TriggerAction) -> TriggerRule {
        TriggerRule {
            name: name.into(),
            regex: regex.into(),
            action,
            enabled: true,
            profile: None,
            fg: None,
            bg: None,
            message: None,
            text: None,
            run: None,
            confirm: None,
            cooldown_ms: DEFAULT_COOLDOWN_MS,
            max_per_minute: DEFAULT_MAX_PER_MINUTE,
        }
    }

    /// Is on-screen confirmation required before sending the text?
    pub fn needs_confirm(&self) -> bool {
        let text = self.text.as_deref().unwrap_or("");
        self.confirm.unwrap_or_else(|| text.contains("\\n") || text.contains("\\r") || text.contains('\n') || text.contains('\r'))
    }

    /// Action of `run-action`, when the name is valid and allowed.
    pub fn run_action(&self) -> Option<Action> {
        self.run.as_deref().and_then(Action::parse).filter(|a| action_allowed(*a))
    }
}

/// Actions refused for `run-action`: those that destroy data, close or launch programs,
/// or type into the terminal text whose origin may be the output
/// (clipboard, pane title).
pub fn action_allowed(a: Action) -> bool {
    use Action::*;
    !matches!(
        a,
        Quit | CloseTab | ClosePane | ClearScrollback | ResetTerminal | NewWindow | OpenConfig | RespawnPane | Launcher
            | AttachSession | Paste | PasteSelection | ClipboardHistory | InsertPaneName | InsertNumber | InsertPaddedNumber
    )
}

/// Check the rules (fields required by the action, colours, action names, and profile names).
/// The regex itself is checked by the application, which owns the engine.
pub fn validate(rules: &[TriggerRule], profiles: &[String]) -> Result<(), String> {
    let mut names = std::collections::HashSet::new();
    for r in rules {
        let who = format!("[[triggers]] `{}`", r.name);
        if r.name.is_empty() {
            return Err("every [[triggers]] entry needs a name".into());
        }
        if !names.insert(r.name.as_str()) {
            return Err(format!("{who}: duplicate name"));
        }
        if r.regex.is_empty() {
            return Err(format!("{who}: empty regex"));
        }
        if let Some(p) = r.profile.as_ref().filter(|p| !profiles.contains(p)) {
            return Err(format!("{who}: profile `{p}` is not defined in [profiles]"));
        }
        for (k, c) in [("fg", &r.fg), ("bg", &r.bg)] {
            if let Some(c) = c.as_ref().filter(|c| Rgb::parse(c).is_none()) {
                return Err(format!("{who}: {k} `{c}` is not a #rrggbb colour"));
            }
        }
        if r.max_per_minute == 0 {
            return Err(format!("{who}: max_per_minute must be greater than 0"));
        }
        match r.action {
            TriggerAction::Notify | TriggerAction::Title if r.message.as_deref().is_none_or(str::is_empty) => {
                return Err(format!("{who}: this action needs a message"));
            }
            TriggerAction::Send if r.text.as_deref().is_none_or(str::is_empty) => {
                return Err(format!("{who}: action `send` needs a text"));
            }
            TriggerAction::RunAction => {
                let Some(name) = r.run.as_deref() else { return Err(format!("{who}: action `run-action` needs `run = \"action-name\"`")) };
                match Action::parse(name) {
                    None => return Err(format!("{who}: unknown action `{name}` (run `termira config list-actions`)")),
                    Some(a) if !action_allowed(a) => return Err(format!("{who}: action `{name}` is not allowed from a trigger")),
                    Some(_) => {}
                }
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    fn parse(t: &str) -> Config {
        Config::parse(t).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn decode_defaults() {
        let c = parse("[[triggers]]\nname = \"err\"\nregex = \"error\"\n");
        let r = &c.triggers[0];
        assert_eq!(r.action, TriggerAction::Highlight);
        assert!(r.enabled);
        assert_eq!((r.cooldown_ms, r.max_per_minute), (DEFAULT_COOLDOWN_MS, DEFAULT_MAX_PER_MINUTE));
        c.validate().unwrap();
    }

    #[test]
    fn roundtrip_all_fields() {
        let src = "[[triggers]]\nname = \"a\"\nregex = \"x+\"\naction = \"notify\"\nmessage = \"hi {match}\"\nprofile = \"default\"\nfg = \"#fff\"\ncooldown_ms = 5\nmax_per_minute = 2\n\n[[triggers]]\nname = \"b\"\nregex = \"y\"\naction = \"run-action\"\nrun = \"zoom-pane\"\n";
        let c = parse(src);
        assert_eq!(parse(&c.to_toml()), c);
        c.validate().unwrap();
    }

    #[test]
    fn unknown_key_rejected() {
        let e = Config::parse("[[triggers]]\nname = \"a\"\nregex = \"b\"\nregx = \"c\"\n").unwrap_err();
        assert!(e.to_string().contains("regx"), "{e}");
    }

    #[test]
    fn validation_errors() {
        let bad = |t: &str| parse(t).validate().unwrap_err().to_string();
        assert!(bad("[[triggers]]\nname = \"a\"\nregex = \"\"\n").contains("empty regex"));
        assert!(bad("[[triggers]]\nname = \"a\"\nregex = \"x\"\naction = \"notify\"\n").contains("needs a message"));
        assert!(bad("[[triggers]]\nname = \"a\"\nregex = \"x\"\naction = \"send\"\n").contains("needs a text"));
        assert!(bad("[[triggers]]\nname = \"a\"\nregex = \"x\"\naction = \"run-action\"\nrun = \"nope\"\n").contains("unknown action"));
        assert!(bad("[[triggers]]\nname = \"a\"\nregex = \"x\"\naction = \"run-action\"\nrun = \"quit\"\n").contains("not allowed"));
        assert!(bad("[[triggers]]\nname = \"a\"\nregex = \"x\"\nfg = \"red\"\n").contains("colour"));
        assert!(bad("[[triggers]]\nname = \"a\"\nregex = \"x\"\nprofile = \"zz\"\n").contains("profile"));
        assert!(bad("[[triggers]]\nname = \"a\"\nregex = \"x\"\n[[triggers]]\nname = \"a\"\nregex = \"y\"\n").contains("duplicate"));
        assert!(bad("[[triggers]]\nname = \"a\"\nregex = \"x\"\nmax_per_minute = 0\n").contains("max_per_minute"));
    }

    #[test]
    fn send_confirmation_rules() {
        let mut r = TriggerRule::new("s", "x", TriggerAction::Send);
        r.text = Some("y".into());
        assert!(!r.needs_confirm());
        r.text = Some("rm -x\\n".into());
        assert!(r.needs_confirm());
        r.confirm = Some(false);
        assert!(!r.needs_confirm());
        r.text = Some("y".into());
        r.confirm = Some(true);
        assert!(r.needs_confirm());
    }

    #[test]
    fn dangerous_actions_refused() {
        for a in [Action::Quit, Action::Paste, Action::ClosePane, Action::InsertPaneName, Action::ResetTerminal] {
            assert!(!action_allowed(a), "{}", a.name());
        }
        assert!(action_allowed(Action::ZoomPane));
        assert!(action_allowed(Action::GlobalSearch));
    }
}
