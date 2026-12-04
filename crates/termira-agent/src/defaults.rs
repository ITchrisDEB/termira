//! Default patterns, in the same format as the user file.
//!
//! UNCERTAINTY: the Claude/OpenCode strings come from real runs; the Codex,
//! Gemini and Aider ones come from their open-source code; they change without notice. Check them
//! against the installed versions and correct them in the user's pattern
//! file. No reliable "done" pattern exists: the end of a turn is inferred
//! from OSC/`msg notice` hooks or from going idle after a silence
//! (`PaneAgent::tick`).

pub const DEFAULT_PATTERNS: &str = r#"
# Patterns shared by every agent (classic yes/no prompts).
[generic]
blocked = "(y/n)"
blocked = "[y/n]"
blocked = "[Y/n]"
blocked = "[y/N]"
blocked = "(yes/no)"
blocked = "press enter to continue"
blocked = "do you want to continue?"
error = "traceback (most recent call last)"
error = "panicked at"
error = "^fatal:"

# Claude Code: permission dialog "Do you want to proceed?" with
# options "Yes / Yes, and don't ask again / No, and tell Claude what to do
# differently (esc)". While working: "esc to interrupt". At idle:
# "? for shortcuts" (older versions). VERIFIED on a real Claude Code 2.1.332 (2026-11-28): at idle the screen shows "shift+tab to cycle"
# (mode line) and the "❯" prompt; "? for shortcuts" is no longer there. The "blocked" and "running" patterns are not verified (that would take a real turn).
[claude]
blocked = "do you want to proceed?"
blocked = "do you want to make this edit"
blocked = "do you want to create *"
blocked = "no, and tell claude what to do differently"
blocked = "yes, and don't ask again"
running = "esc to interrupt"
error = "^api error*"
error = "usage limit reached*"
idle = "? for shortcuts"
idle = "shift+tab to cycle"

# Codex CLI. Strings checked against the source of openai/codex (codex-rs/tui,
# main branch, 2026-12-01): bottom_pane/approval_overlay.rs ("Would you like to
# run the following command?", "Would you like to make the following edits?",
# "Would you like to grant these permissions?", "Yes, proceed", "No, and tell
# Codex what to do differently"), status_indicator_widget.rs ("Working (1s • esc
# to interrupt)") and bottom_pane/footer.rs ("100% context left", " for shortcuts").
# Not verified against a running Codex.
[codex]
blocked = "would you like to run the following command?"
blocked = "would you like to make the following edits?"
blocked = "would you like to grant these permissions?"
blocked = "yes, proceed"
blocked = "no, and tell codex what to do differently"
running = "working (*"
running = "esc to interrupt"
idle = "context left"
idle = "for shortcuts"

# Gemini CLI. Strings checked against the source of google-gemini/gemini-cli
# (packages/cli/src/ui/components, main branch, 2026-12-01): ToolConfirmationMessage.tsx
# ("Allow execution of", "Apply this change?", "Do you want to proceed?",
# "Allow once", "Allow for this session", "No, suggest changes (esc)"),
# LoadingIndicator.tsx ("(esc to cancel, 5s)") and InputPrompt.tsx
# ("Type your message or @path/to/file"). Not verified against a running Gemini CLI.
[gemini]
blocked = "allow execution of*"
blocked = "apply this change?"
blocked = "allow once"
blocked = "no, suggest changes"
blocked = "do you want to proceed?"
running = "(esc to cancel*"
idle = "type your message or @"

# OpenCode: permission dialog ("Allow once / Allow always / Reject",
# the least certain heading in the list). Working: "esc interrupt". VERIFIED on a real OpenCode 1.17.3 (2026-11-28): at idle the bottom bar
# shows "tab agents   ctrl+p commands"; the "blocked" and "running" patterns are not verified.
[opencode]
blocked = "permission required"
blocked = "allow once"
blocked = "allow always"
running = "esc interrupt"
idle = "ctrl+p commands"

# Aider (Aider-AI/aider). Strings checked against its source (main branch, 2026-12-04): io.py confirm_ask builds
# "QUESTION (Y)es/(N)o[/(A)ll][/(S)kip all][/(D)on't ask again] [Yes]: " (anchored at the line end, so an answered
# prompt "... [Yes]: y" no longer counts), get_input builds the prompt "> " or "<edit format>> " / "multi> ";
# waiting.py shows "Waiting for <model>" while the LLM answers. Aider is line-based: there is no full-screen dialog.
# Not verified against a running Aider.
[aider]
blocked = "(y)es/(n)o*]:$"
running = "waiting for *"
error = "empty response received from llm"
error = "has hit a token limit!"
error = "did not conform to the edit format"
idle = "^>$"
idle = "^> "
idle = "^ask>"
idle = "^architect>"
idle = "^code>"
idle = "^context>"
idle = "^help>"
idle = "^multi>"
"#;
