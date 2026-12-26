//! Key chords, actions and the key map. Several chords per action are supported.

use std::collections::{BTreeMap, HashMap};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Mods(pub u8);

impl Mods {
    pub const CTRL: u8 = 1;
    pub const SHIFT: u8 = 2;
    pub const ALT: u8 = 4;
    pub const SUPER: u8 = 8;
    /// Pseudo modifier: the leader key was pressed just before (WezTerm-style).
    pub const LEADER: u8 = 16;
    pub fn has(self, m: u8) -> bool {
        self.0 & m != 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Chord {
    pub mods: Mods,
    /// Normalised lower-case key name, e.g. `e`, `enter`, `pageup`, `f11`, `plus`.
    pub key: String,
}

const NAMED: &[&str] = &[
    "enter", "tab", "escape", "space", "backspace", "delete", "insert", "home", "end", "pageup", "pagedown", "up", "down",
    "left", "right", "plus", "minus", "equal", "comma", "period", "slash", "backslash", "semicolon", "apostrophe",
    "grave", "bracketleft", "bracketright",
];

fn normalise_key(k: &str) -> Option<String> {
    let l = k.to_lowercase();
    let alias = match l.as_str() {
        "return" => "enter",
        "esc" => "escape",
        "pgup" | "page_up" | "prior" => "pageup",
        "pgdn" | "pgdown" | "page_down" | "next" => "pagedown",
        "del" => "delete",
        "ins" => "insert",
        "+" => "plus",
        "-" => "minus",
        "=" => "equal",
        "," => "comma",
        "." => "period",
        "/" => "slash",
        "\\" => "backslash",
        ";" => "semicolon",
        "'" => "apostrophe",
        "`" => "grave",
        "[" => "bracketleft",
        "]" => "bracketright",
        other => other,
    };
    let ok = (alias.chars().count() == 1 && alias.chars().next().is_some_and(|c| !c.is_whitespace() && !c.is_control()))
        || NAMED.contains(&alias)
        || (alias.starts_with('f') && alias[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)));
    ok.then(|| alias.to_string())
}

/// Prefix of the implicit key tables created for chained shortcuts (`ctrl+a>c`).
pub const CHAIN_PREFIX: &str = "_chain:";

/// Split a chained shortcut `a>b>c` into its keys; `None` when it is not a chain. A `>` preceded by `+` is the key itself
/// (`ctrl+>`) and does not split.
pub fn split_chain(s: &str) -> Option<Vec<String>> {
    let bytes = s.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0;
    for i in 0..bytes.len() {
        if bytes[i] == b'>' && i > start && i + 1 < bytes.len() && bytes[i - 1] != b'+' {
            parts.push(s[start..i].trim().to_string());
            start = i + 1;
        }
    }
    if parts.is_empty() {
        return None;
    }
    parts.push(s[start..].trim().to_string());
    Some(parts)
}

impl Chord {
    pub fn parse(s: &str) -> Result<Chord, String> {
        let s = s.trim();
        if s.is_empty() {
            return Err("empty key chord".into());
        }
        // "ctrl++" => ctrl + plus
        let (head, last) = if let Some(h) = s.strip_suffix("++") {
            (h.to_string(), "+".to_string())
        } else if s == "+" {
            (String::new(), "+".to_string())
        } else {
            match s.rsplit_once('+') {
                Some((h, l)) => (h.to_string(), l.to_string()),
                None => (String::new(), s.to_string()),
            }
        };
        let mut mods = 0u8;
        for m in head.split('+').filter(|m| !m.is_empty()) {
            mods |= match m.to_lowercase().as_str() {
                "ctrl" | "control" | "primary" => Mods::CTRL,
                "shift" => Mods::SHIFT,
                "alt" | "meta" | "option" => Mods::ALT,
                "super" | "win" | "logo" | "cmd" => Mods::SUPER,
                "leader" => Mods::LEADER,
                other => return Err(format!("unknown modifier `{other}` in `{s}`")),
            };
        }
        let key = normalise_key(&last).ok_or_else(|| format!("unknown key `{last}` in `{s}`"))?;
        Ok(Chord { mods: Mods(mods), key })
    }
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.mods.has(Mods::LEADER) {
            write!(f, "leader+")?;
        }
        if self.mods.has(Mods::CTRL) {
            write!(f, "ctrl+")?;
        }
        if self.mods.has(Mods::SHIFT) {
            write!(f, "shift+")?;
        }
        if self.mods.has(Mods::ALT) {
            write!(f, "alt+")?;
        }
        if self.mods.has(Mods::SUPER) {
            write!(f, "super+")?;
        }
        write!(f, "{}", self.key)
    }
}

macro_rules! actions {
    ($($variant:ident => $name:literal, $doc:literal;)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Action { $($variant,)* GotoTab(u8) }

        impl Action {
            pub const ALL: &'static [Action] = &[$(Action::$variant,)*];
            pub fn name(self) -> String {
                match self { $(Action::$variant => $name.to_string(),)* Action::GotoTab(n) => format!("goto-tab-{n}") }
            }
            pub fn doc(self) -> &'static str {
                match self { $(Action::$variant => $doc,)* Action::GotoTab(_) => "Switch to tab N (goto-tab-1 .. goto-tab-9)" }
            }
            pub fn parse(s: &str) -> Option<Action> {
                if let Some(n) = s.strip_prefix("goto-tab-") {
                    return n.parse::<u8>().ok().filter(|n| (1..=9).contains(n)).map(Action::GotoTab);
                }
                match s { $($name => Some(Action::$variant),)* _ => None }
            }
        }
    };
}

actions! {
    NewWindow => "new-window", "Open a new window in this process";
    DetachTab => "detach-tab", "Move the active tab, with its running programs, into a new window";
    NewTab => "new-tab", "Open a new tab";
    CloseTab => "close-tab", "Close the current tab";
    ClosePane => "close-pane", "Close the focused pane";
    SplitHorizontal => "split-horizontal", "Split the focused pane top/bottom";
    SplitVertical => "split-vertical", "Split the focused pane left/right";
    FocusNext => "focus-next", "Focus the next pane";
    FocusPrev => "focus-prev", "Focus the previous pane";
    FocusUp => "focus-up", "Focus the pane above";
    FocusDown => "focus-down", "Focus the pane below";
    FocusLeft => "focus-left", "Focus the pane on the left";
    FocusRight => "focus-right", "Focus the pane on the right";
    ResizeUp => "resize-up", "Move the divider up";
    ResizeDown => "resize-down", "Move the divider down";
    ResizeLeft => "resize-left", "Move the divider left";
    ResizeRight => "resize-right", "Move the divider right";
    EqualizePanes => "equalize-panes", "Give every pane of the tab the same size";
    SwapPaneNext => "swap-pane-next", "Swap the focused pane with the next one";
    SwapPanePrev => "swap-pane-prev", "Swap the focused pane with the previous one";
    RotateSplit => "rotate-split", "Switch the enclosing split between horizontal and vertical";
    ZoomPane => "zoom-pane", "Toggle zoom (maximise) of the focused pane inside its tab";
    NextTab => "next-tab", "Switch to the next tab";
    PrevTab => "prev-tab", "Switch to the previous tab";
    MoveTabLeft => "move-tab-left", "Move the tab to the left";
    MoveTabRight => "move-tab-right", "Move the tab to the right";
    Copy => "copy", "Copy the selection to the clipboard";
    CopyHtml => "copy-html", "Copy the selection as plain text and styled HTML (colours, bold, italic, underline)";
    Paste => "paste", "Paste the clipboard";
    PasteSelection => "paste-selection", "Paste the primary selection";
    SelectAll => "select-all", "Select the whole scrollback";
    KeyboardSelect => "keyboard-select", "Mouse-less selection mode (hjkl/arrows, v, y)";
    Search => "search", "Open the search bar (all matches are highlighted)";
    SearchNext => "search-next", "Go to the next match";
    SearchPrev => "search-prev", "Go to the previous match";
    ClearScrollback => "clear-scrollback", "Clear the scrollback";
    ResetTerminal => "reset-terminal", "Reset the terminal state";
    ScrollPageUp => "scroll-page-up", "Scroll one page up";
    ScrollPageDown => "scroll-page-down", "Scroll one page down";
    ScrollLineUp => "scroll-line-up", "Scroll one line up";
    ScrollLineDown => "scroll-line-down", "Scroll one line down";
    ScrollTop => "scroll-top", "Scroll to the top of the scrollback";
    ScrollBottom => "scroll-bottom", "Scroll to the bottom";
    PrevPrompt => "prev-prompt", "Scroll to the previous shell prompt (needs OSC 133 shell integration)";
    NextPrompt => "next-prompt", "Scroll to the next shell prompt";
    CopyLastOutput => "copy-last-output", "Copy the output of the last command (needs OSC 133)";
    FontBigger => "font-bigger", "Increase the font size";
    FontSmaller => "font-smaller", "Decrease the font size";
    FontReset => "font-reset", "Reset the font size";
    ToggleFullscreen => "toggle-fullscreen", "Toggle full screen";
    ToggleTabBar => "toggle-tab-bar", "Show/hide the tab bar";
    ToggleStatusBar => "toggle-status-bar", "Show/hide the status bar ([window.status_bar])";
    ToggleTitlebars => "toggle-titlebars", "Show/hide pane title bars";
    ToggleReadonly => "toggle-readonly", "Make the focused pane read-only (ignore keyboard input)";
    BroadcastAll => "broadcast-all", "Broadcast typed input to all panes of the window";
    BroadcastTab => "broadcast-tab", "Broadcast typed input to all panes of the tab";
    BroadcastGroup => "broadcast-group", "Broadcast typed input to the panes of the focused pane's group";
    BroadcastOff => "broadcast-off", "Stop broadcasting";
    GroupPane => "group-pane", "Put the focused pane in a group chosen from the list (typing a new name creates it)";
    UngroupPane => "ungroup-pane", "Remove the focused pane from its group";
    RenamePane => "rename-pane", "Rename the focused pane";
    RenameTab => "rename-tab", "Rename the tab";
    InsertPaneName => "insert-pane-name", "Type the pane name into the terminal";
    CommandPalette => "command-palette", "Open the command palette";
    TmuxAttach => "tmux-attach", "Attach a tmux session in control mode: each tmux window becomes a tab";
    InstantReplay => "instant-replay", "Look back at the previous states of the pane screen (snapshots taken while output arrives)";
    Plugins => "plugins", "Open the plugins palette: commands from [[plugins]] run in the background with the pane context";
    Connections => "connections", "Open the connection manager: saved SSH, serial and command connections, detected serial ports";
    SetupWizard => "setup-wizard", "Run the first-launch setup again: theme, font, shortcut style";
    KeysEditor => "keys-editor", "Open the shortcut editor: every action with its keys, conflicts detected";
    Preferences => "preferences", "Open the settings window: pages, check boxes, lists and arrows, search, saved into the file with its comments kept";
    Hints => "hints", "Label every URL/path/hash on screen and open or copy one by typing its label";
    LayoutLauncher => "layout-launcher", "Open the layout launcher";
    SaveSession => "save-session", "Save the current session now";
    AttachSession => "attach-session", "Attach a persistent session (keeper) in a new tab";
    RespawnPane => "respawn-pane", "Restart the program of an exited pane";
    CopyLastCommand => "copy-last-command", "Copy the text of the last command (needs the shell integration)";
    ExportLastBlock => "export-last-block", "Copy the last command and its output as Markdown (needs the shell integration)";
    ToggleAgentSidebar => "toggle-agent-sidebar", "Show/hide the agent sidebar (needs [agents] enabled = true)";
    LayoutSave => "layout-save", "Save the current tabs and splits as a named layout (layouts/NAME.toml, reusable from the layout launcher)";
    AgentWorktreeNew => "agent-worktree-new", "Create a git worktree and branch for a task (asks for a name, then for confirmation) and open it in a new tab";
    AgentWorktreeDiff => "agent-worktree-diff", "Show the diff of the git worktree of this pane against HEAD in a new tab (read-only)";
    AgentWorktreeRemove => "agent-worktree-remove", "Remove the git worktree of this pane (after confirmation; refuses if it has uncommitted changes)";
    ShareGuests => "share-guests", "List the guests attached to the shared sessions (read-only or read-write) and revoke one";
    AskAssistant => "ask-assistant", "Ask the built-in assistant about the selection or the last command block, after a confirmation showing where it goes and a preview of the text (needs [assistant] enabled = true)";
    SendBlockToAgent => "send-block-to-agent", "Type the last command block of this pane into an agent pane, after a preview and a confirmation (never runs it)";
    BlockPrev => "block-prev", "Select and show the previous command block (needs the shell integration)";
    BlockNext => "block-next", "Select and show the next command block";
    BlockPrevFailed => "block-prev-failed", "Select the previous failed command block";
    BlockNextFailed => "block-next-failed", "Select the next failed command block";
    BlockFold => "block-fold", "Fold the output of the selected command block";
    BlockUnfold => "block-unfold", "Unfold the output of the selected command block";
    BlockFoldAll => "block-fold-all", "Fold the output of every finished command block";
    BlockUnfoldAll => "block-unfold-all", "Unfold every folded command block";
    BlockFilter => "block-filter", "List the command blocks, filter them by text or regex (prefix re: ), Enter goes to the block";
    BlockLabel => "block-label", "Set the label of the selected command block";
    BlockNote => "block-note", "Add a note to the selected command block";
    BlockMarker => "block-marker", "Toggle the bookmark of the selected command block";
    BlockCopyCommand => "block-copy-command", "Copy the command of the selected block";
    BlockCopyOutput => "block-copy-output", "Copy the output of the selected block";
    BlockCopyBoth => "block-copy-both", "Copy the command and the output of the selected block";
    BlockCopyMarkdown => "block-copy-markdown", "Copy the selected block as Markdown";
    BlockToggleGutter => "block-toggle-gutter", "Show or hide the command-block gutter";
    BlockToggleTimes => "block-toggle-times", "Show or hide the arrival time of each command block";
    ToggleLineTimes => "toggle-line-times", "Show or hide the time each line was written, in the right margin";
    ToggleHorizontalScroll => "toggle-horizontal-scroll", "Switch the pane to a no-wrap view wider than the window, scrolled sideways (Shift+wheel, actions scroll-left and scroll-right)";
    ScrollLeft => "scroll-left", "Scroll the no-wrap view of the pane to the left";
    ScrollRight => "scroll-right", "Scroll the no-wrap view of the pane to the right";
    TogglePassthrough => "toggle-passthrough", "Send every key to the program in the pane, with no terminal shortcut (for Neovim or tmux key conflicts), until toggled again";
    ToggleScrollbar => "toggle-scrollbar", "Cycle the scrollbar: auto, always, never";
    ContextMenu => "context-menu", "Open the context menu of the focused pane (keyboard access to the right-click menu: arrows, Right/Left for submenus, Enter, Esc)";
    RenameWindow => "rename-window", "Set the window title";
    GroupAll => "group-all", "Put every pane of the window in the group `all`";
    GroupTab => "group-tab", "Put the panes of the tab in a group named after the tab";
    UngroupAll => "ungroup-all", "Remove every pane of the window from its group";
    UngroupTab => "ungroup-tab", "Remove the panes of the tab from their groups";
    InsertNumber => "insert-number", "Type the number of the pane (1, 2, 3...)";
    InsertPaddedNumber => "insert-padded-number", "Type the number of the pane padded to two digits (01, 02...)";
    NextProfile => "next-profile", "Switch the focused pane to the next profile";
    PrevProfile => "prev-profile", "Switch the focused pane to the previous profile";
    Help => "help", "List the key bindings and run one";
    LastTab => "last-tab", "Switch back to the previously active tab";
    ClipboardHistory => "clipboard-history", "Pick one of the last copied texts and paste it";
    PaneSelect => "pane-select", "Label every pane; type its label to focus it";
    PaneSwapSelect => "pane-swap-select", "Label every pane; type its label to swap it with the focused one";
    TabNavigator => "tab-navigator", "Search the tabs by title and jump to one";
    Launcher => "launcher", "Open the launcher: configured commands and SSH hosts";
    MovePaneToNewTab => "move-pane-to-new-tab", "Move the focused pane into a tab of its own";
    MovePaneToNextWindow => "move-pane-to-next-window", "Move the focused pane, with its running program, into the active tab of the next window";
    MovePaneToPrevWindow => "move-pane-to-prev-window", "Move the focused pane, with its running program, into the active tab of the previous window";
    ReloadConfig => "reload-config", "Reload the configuration file";
    IncreaseOpacity => "increase-opacity", "Make the window more opaque by 5 % (profile opacity, written to the file)";
    DecreaseOpacity => "decrease-opacity", "Make the window more transparent by 5 % (profile opacity, written to the file)";
    ResetOpacity => "reset-opacity", "Profile opacity back to its default (opaque)";
    OpenConfig => "open-config", "Open the configuration file in the default editor";
    ToggleWindow => "toggle-window", "Show or hide the window (drop-down mode)";
    GlobalSearch => "global-search", "Search the scrollback of every pane of every tab and jump to a result";
    ToggleTriggers => "toggle-triggers", "Enable or disable the [[triggers]] rules";
    CapturedOutputs => "captured-outputs", "List the lines kept by `capture` triggers and copy one";
    Quit => "quit", "Quit";
}

fn defaults() -> Vec<(Action, Vec<&'static str>)> {
    let mut v: Vec<(Action, Vec<&'static str>)> = base_defaults().into_iter().map(|(a, c)| (a, c.to_vec())).collect();
    if cfg!(target_os = "macos") {
        apply_macos(&mut v);
    }
    v
}

/// macOS defaults: Cmd (`super`) shortcuts as in Terminal.app and iTerm2, added to the common ones. The chords that Cmd takes
/// (`super+g/t/1/0`, which group panes and insert numbers elsewhere) move to `super+ctrl+...`. Written, not run on a Mac;
/// the logic itself is tested on every platform.
fn apply_macos(v: &mut Vec<(Action, Vec<&'static str>)>) {
    use Action::*;
    let moved: [(Action, &'static str); 6] = [
        (GroupAll, "super+ctrl+g"),
        (UngroupAll, "super+ctrl+shift+g"),
        (GroupTab, "super+ctrl+t"),
        (UngroupTab, "super+ctrl+shift+t"),
        (InsertNumber, "super+ctrl+1"),
        (InsertPaddedNumber, "super+ctrl+0"),
    ];
    for (a, c) in moved {
        if let Some(e) = v.iter_mut().find(|(x, _)| *x == a) {
            e.1 = vec![c];
        }
    }
    let mac: Vec<(Action, Vec<&'static str>)> = vec![
        (Copy, vec!["super+c"]),
        (Paste, vec!["super+v"]),
        (SelectAll, vec!["super+a"]),
        (NewTab, vec!["super+t"]),
        (NewWindow, vec!["super+n"]),
        (ClosePane, vec!["super+w"]),
        (CloseTab, vec!["super+shift+w"]),
        (Search, vec!["super+f"]),
        (ClearScrollback, vec!["super+k"]),
        (Quit, vec!["super+q"]),
        (SplitVertical, vec!["super+d"]),
        (SplitHorizontal, vec!["super+shift+d"]),
        (FontBigger, vec!["super+plus"]),
        (FontSmaller, vec!["super+minus"]),
        (FontReset, vec!["super+0"]),
        (Preferences, vec!["super+comma"]),
        (NextTab, vec!["super+shift+bracketright"]),
        (PrevTab, vec!["super+shift+bracketleft"]),
        (FocusNext, vec!["super+bracketright"]),
        (FocusPrev, vec!["super+bracketleft"]),
        (ToggleFullscreen, vec!["super+ctrl+f"]),
        (CommandPalette, vec!["super+shift+p"]),
        (ZoomPane, vec!["super+shift+enter"]),
    ];
    let goto: Vec<(Action, Vec<&'static str>)> = ["super+1", "super+2", "super+3", "super+4", "super+5", "super+6", "super+7", "super+8", "super+9"]
        .into_iter()
        .enumerate()
        .map(|(i, c)| (GotoTab(i as u8 + 1), vec![c]))
        .collect();
    for (a, chords) in mac.into_iter().chain(goto) {
        match v.iter_mut().find(|(x, _)| *x == a) {
            Some(e) => {
                for c in chords {
                    if !e.1.contains(&c) {
                        e.1.push(c);
                    }
                }
            }
            None => v.push((a, chords)),
        }
    }
}

fn base_defaults() -> Vec<(Action, &'static [&'static str])> {
    use Action::*;
    vec![
        (NewWindow, &["ctrl+shift+i"]),
        (NewTab, &["ctrl+shift+t"]),
        (CloseTab, &["ctrl+shift+delete"]),
        (ClosePane, &["ctrl+shift+w"]),
        (SplitHorizontal, &["ctrl+shift+o"]),
        (SplitVertical, &["ctrl+shift+e"]),
        (FocusNext, &["ctrl+shift+n", "ctrl+tab"]),
        (FocusPrev, &["ctrl+shift+p", "ctrl+shift+tab"]),
        (FocusUp, &["alt+up"]),
        (FocusDown, &["alt+down"]),
        (FocusLeft, &["alt+left"]),
        (FocusRight, &["alt+right"]),
        (ResizeUp, &["ctrl+shift+up"]),
        (ResizeDown, &["ctrl+shift+down"]),
        (ResizeLeft, &["ctrl+shift+left"]),
        (ResizeRight, &["ctrl+shift+right"]),
        (SwapPaneNext, &["ctrl+shift+f10"]),
        (RotateSplit, &["super+r"]),
        (ZoomPane, &["ctrl+shift+x", "ctrl+shift+z"]),
        (NextTab, &["ctrl+pagedown"]),
        (PrevTab, &["ctrl+pageup"]),
        (MoveTabRight, &["ctrl+shift+pagedown"]),
        (MoveTabLeft, &["ctrl+shift+pageup"]),
        (Copy, &["ctrl+shift+c", "ctrl+insert"]),
        (Paste, &["ctrl+shift+v", "shift+insert"]),
        (SelectAll, &["ctrl+shift+a"]),
        (KeyboardSelect, &["ctrl+shift+k"]),
        (Search, &["ctrl+shift+f"]),
        (SearchNext, &["f3"]),
        (SearchPrev, &["shift+f3", "ctrl+shift+h"]),
        (ClearScrollback, &["ctrl+shift+g", "ctrl+shift+l"]),
        (ScrollPageUp, &["shift+pageup"]),
        (ScrollPageDown, &["shift+pagedown"]),
        (ScrollTop, &["shift+home"]),
        (ScrollBottom, &["shift+end"]),
        (PrevPrompt, &["ctrl+shift+bracketleft"]),
        (NextPrompt, &["ctrl+shift+bracketright"]),
        (CopyLastCommand, &["ctrl+alt+y"]),
        (ExportLastBlock, &["ctrl+alt+m"]),
        (BlockPrev, &["ctrl+alt+up"]),
        (BlockNext, &["ctrl+alt+down"]),
        (BlockPrevFailed, &["ctrl+alt+shift+up"]),
        (BlockNextFailed, &["ctrl+alt+shift+down"]),
        (BlockFold, &["ctrl+alt+left"]),
        (BlockUnfold, &["ctrl+alt+right"]),
        (BlockFoldAll, &["ctrl+alt+shift+left"]),
        (BlockUnfoldAll, &["ctrl+alt+shift+right"]),
        (BlockFilter, &["ctrl+alt+shift+f"]),
        (BlockLabel, &["ctrl+alt+l"]),
        (BlockNote, &["ctrl+alt+n"]),
        (BlockMarker, &["ctrl+alt+b"]),
        (BlockCopyCommand, &["ctrl+alt+c"]),
        (BlockCopyOutput, &["ctrl+alt+o"]),
        (BlockCopyBoth, &["ctrl+alt+shift+c"]),
        (BlockCopyMarkdown, &["ctrl+alt+shift+m"]),
        (BlockToggleGutter, &["ctrl+alt+g"]),
        (BlockToggleTimes, &["ctrl+alt+t"]),
        (ToggleLineTimes, &["ctrl+alt+shift+l"]),
        (ToggleHorizontalScroll, &["ctrl+alt+h"]),
        (ScrollLeft, &["shift+alt+left"]),
        (ScrollRight, &["shift+alt+right"]),
        (CopyLastOutput, &["ctrl+shift+y"]),
        (FontBigger, &["ctrl+plus", "ctrl+equal"]),
        (FontSmaller, &["ctrl+minus"]),
        (FontReset, &["ctrl+0"]),
        (ToggleFullscreen, &["f11"]),
        (ToggleTitlebars, &["ctrl+shift+alt+s"]),
        (BroadcastAll, &["alt+a"]),
        (BroadcastGroup, &["alt+g"]),
        (BroadcastOff, &["alt+o"]),
        (GroupPane, &["ctrl+shift+f9"]),
        (RenamePane, &["ctrl+alt+x", "ctrl+shift+f2"]),
        (RenameTab, &["ctrl+alt+a", "ctrl+shift+f3"]),
        (InsertPaneName, &["ctrl+shift+f4"]),
        (CommandPalette, &["ctrl+shift+period"]),
        (Hints, &["ctrl+shift+u"]),
        (LayoutLauncher, &["alt+l"]),
        (AttachSession, &["ctrl+shift+f8"]),
        (ResetTerminal, &["ctrl+shift+r"]),
        (ToggleScrollbar, &["ctrl+shift+s"]),
        (ContextMenu, &["shift+f10"]),
        (TogglePassthrough, &["ctrl+alt+shift+p"]),
        (DetachTab, &["ctrl+alt+shift+t"]),
        (AgentWorktreeNew, &["ctrl+alt+shift+n"]),
        (AgentWorktreeDiff, &["ctrl+alt+shift+d"]),
        (AgentWorktreeRemove, &["ctrl+alt+shift+w"]),
        (RenameWindow, &["ctrl+alt+w"]),
        (ToggleWindow, &["ctrl+shift+alt+a"]),
        (GroupAll, &["super+g"]),
        (UngroupAll, &["super+shift+g"]),
        (GroupTab, &["super+t"]),
        (UngroupTab, &["super+shift+t"]),
        (InsertNumber, &["super+1"]),
        (InsertPaddedNumber, &["super+0"]),
        (Help, &["f1"]),
        (LastTab, &["alt+0"]),
        (RespawnPane, &["ctrl+shift+backspace"]),
        (ClipboardHistory, &["ctrl+alt+v"]),
        (PaneSelect, &["ctrl+shift+f6"]),
        (TabNavigator, &["ctrl+shift+f7"]),
        (Launcher, &["ctrl+shift+f1"]),
        (MovePaneToNewTab, &["ctrl+shift+d"]),
        (ReloadConfig, &["ctrl+shift+f5"]),
        (GlobalSearch, &["ctrl+alt+f"]),
        (InstantReplay, &["ctrl+alt+r"]),
        (Preferences, &["ctrl+comma"]),
        (Quit, &["ctrl+shift+q"]),
        (GotoTab(1), &["alt+1"]),
        (GotoTab(2), &["alt+2"]),
        (GotoTab(3), &["alt+3"]),
        (GotoTab(4), &["alt+4"]),
        (GotoTab(5), &["alt+5"]),
        (GotoTab(6), &["alt+6"]),
        (GotoTab(7), &["alt+7"]),
        (GotoTab(8), &["alt+8"]),
        (GotoTab(9), &["alt+9"]),
    ]
}

/// What a chord does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Bound {
    Action(Action),
    /// Enter a key table (modal bindings, like WezTerm's key tables).
    Table(String),
    /// Leave the current key table.
    Pop,
    /// Type text into the terminal (`send:ls\n`; escapes `\n \t \e \xNN`), like WezTerm's SendString.
    Send(String),
    /// Open a new tab running a command (`spawn:htop`), like WezTerm's SpawnCommandInNewTab.
    Spawn(String),
    /// Run a command in the background, with no terminal (`run:COMMAND`), using the focused pane's context.
    Run(String),
    /// Split the focused pane and run a command in the new pane, on the right (`split-right:claude`), in the focused pane's directory.
    SplitRight(String),
    /// Same, in a new pane below (`split-down:COMMAND`).
    SplitDown(String),
}

/// What a binding text means (`new-tab`, `run:COMMAND`, `spawn:COMMAND`...), as in `[keybindings]`.
pub fn parse_binding(name: &str) -> Result<Bound, String> {
    parse_bound(name)
}

fn parse_bound(name: &str) -> Result<Bound, String> {
    if name == "pop-table" {
        return Ok(Bound::Pop);
    }
    if let Some(t) = name.strip_prefix("send:") {
        return Ok(Bound::Send(t.to_string()));
    }
    if let Some(t) = name.strip_prefix("spawn:") {
        if t.is_empty() {
            return Err("`spawn:` needs a command".into());
        }
        return Ok(Bound::Spawn(t.to_string()));
    }
    if let Some(t) = name.strip_prefix("run:") {
        if t.is_empty() {
            return Err("`run:` needs a command".into());
        }
        return Ok(Bound::Run(t.to_string()));
    }
    for (prefix, down) in [("split-right:", false), ("split-down:", true)] {
        if let Some(t) = name.strip_prefix(prefix) {
            if t.is_empty() {
                return Err(format!("`{prefix}` needs a command"));
            }
            return Ok(if down { Bound::SplitDown(t.to_string()) } else { Bound::SplitRight(t.to_string()) });
        }
    }
    if let Some(t) = name.strip_prefix("table:") {
        if t.is_empty() {
            return Err("`table:` needs a table name".into());
        }
        return Ok(Bound::Table(t.to_string()));
    }
    Action::parse(name)
        .map(Bound::Action)
        .ok_or_else(|| format!("unknown action `{name}` (run `termira config list-actions`; `table:NAME`, `pop-table`, `send:TEXT`, `spawn:COMMAND`, `split-right:COMMAND`, `split-down:COMMAND` and `run:COMMAND` are also valid)"))
}

/// Special key name in a table: any unbound key.
pub const CATCH_ALL: &str = "catch_all";

#[derive(Debug, Clone, Default)]
pub struct KeyMap {
    map: HashMap<Chord, Bound>,
    tables: HashMap<String, HashMap<Chord, Bound>>,
    /// `catch_all` binding of each table.
    catch_all: HashMap<String, Bound>,
}

impl KeyMap {
    pub fn defaults() -> KeyMap {
        KeyMap::build(&BTreeMap::new()).expect("built-in key bindings are valid")
    }

    /// Apply user overrides (`action -> [chords]`) on top of the defaults. An empty list unbinds.
    pub fn build(overrides: &BTreeMap<String, Vec<String>>) -> Result<KeyMap, String> {
        Self::build_with_tables(overrides, &BTreeMap::new())
    }

    pub fn build_with_tables(overrides: &BTreeMap<String, Vec<String>>, tables: &BTreeMap<String, BTreeMap<String, Vec<String>>>) -> Result<KeyMap, String> {
        let mut by_action: BTreeMap<String, (Bound, Vec<String>)> = BTreeMap::new();
        for (a, ch) in defaults() {
            // The placeholder bindings that do not parse are dropped.
            let ch: Vec<String> = ch.iter().filter(|c| Chord::parse(c).is_ok()).map(|c| c.to_string()).collect();
            by_action.insert(a.name(), (Bound::Action(a), ch));
        }
        let mut claimed: HashMap<Chord, String> = HashMap::new();
        // Chained shortcuts (`ctrl+a>c`): handled separately, then desugared into implicit key tables.
        let mut chains: Vec<(String, Bound, Vec<String>)> = Vec::new();
        for (name, chords) in overrides {
            let bound = parse_bound(name).map_err(|e| format!("[keybindings] {e}"))?;
            for c in chords {
                if let Some(parts) = split_chain(c) {
                    for p in &parts {
                        Chord::parse(p).map_err(|e| format!("[keybindings] {name}: {e}"))?;
                    }
                    chains.push((name.clone(), bound.clone(), parts));
                    continue;
                }
                let parsed = Chord::parse(c).map_err(|e| format!("[keybindings] {name}: {e}"))?;
                if let Some(other) = claimed.insert(parsed.clone(), name.clone()) {
                    if &other != name {
                        return Err(format!("chord `{parsed}` is bound to both `{other}` and `{name}`"));
                    }
                }
            }
            by_action.insert(name.clone(), (bound, chords.iter().filter(|c| split_chain(c).is_none()).cloned().collect()));
        }
        let mut map = HashMap::new();
        // User chords win over defaults.
        for (name, (b, chords)) in &by_action {
            if overrides.contains_key(name) {
                for c in chords {
                    map.insert(Chord::parse(c)?, b.clone());
                }
            }
        }
        for (name, (b, chords)) in &by_action {
            if !overrides.contains_key(name) {
                for c in chords {
                    map.entry(Chord::parse(c)?).or_insert_with(|| b.clone());
                }
            }
        }
        let mut out_tables = HashMap::new();
        let mut catch: HashMap<String, Bound> = HashMap::new();
        for (tname, entries) in tables {
            let mut t: HashMap<Chord, Bound> = HashMap::new();
            for (name, chords) in entries {
                let bound = parse_bound(name).map_err(|e| format!("[key_tables.{tname}] {e}"))?;
                for c in chords {
                    // `catch_all`: any unbound key in this table (as in Ghostty).
                    if c == CATCH_ALL {
                        if let Some(prev) = catch.insert(tname.clone(), bound.clone()) {
                            if prev != bound {
                                return Err(format!("[key_tables.{tname}] catch_all is bound twice"));
                            }
                        }
                        continue;
                    }
                    let parsed = Chord::parse(c).map_err(|e| format!("[key_tables.{tname}] {name}: {e}"))?;
                    if let Some(prev) = t.insert(parsed.clone(), bound.clone()) {
                        if prev != bound {
                            return Err(format!("[key_tables.{tname}] chord `{parsed}` is bound twice"));
                        }
                    }
                }
            }
            out_tables.insert(tname.clone(), t);
        }
        for (name, bound, parts) in &chains {
            let chords: Vec<Chord> = parts.iter().map(|p| Chord::parse(p)).collect::<Result<_, _>>()?;
            let tname = |k: usize| format!("{CHAIN_PREFIX}{}", parts[..=k].join(">"));
            let shown = parts.join(">");
            let first_target = Bound::Table(tname(0));
            match map.get(&chords[0]) {
                Some(b) if *b == first_target => {}
                Some(other) => {
                    return Err(format!("[keybindings] `{}` is bound to {other:?} and is also the start of the chained shortcut `{shown}` ({name}); unbind one of them", chords[0]));
                }
                None => {
                    map.insert(chords[0].clone(), first_target);
                }
            }
            for k in 0..chords.len() - 1 {
                let value = if k + 2 == chords.len() { bound.clone() } else { Bound::Table(tname(k + 1)) };
                let table = out_tables.entry(tname(k)).or_default();
                if let Some(prev) = table.insert(chords[k + 1].clone(), value.clone()) {
                    if prev != value {
                        return Err(format!("[keybindings] chained shortcut `{shown}` ({name}) conflicts with another shortcut starting the same way"));
                    }
                }
            }
        }
        for m in map.values().chain(out_tables.values().flat_map(|t| t.values())) {
            if let Bound::Table(n) = m {
                if !out_tables.contains_key(n) {
                    return Err(format!("`table:{n}` is used but no [key_tables.{n}] exists"));
                }
            }
        }
        for (n, b) in &catch {
            if let Bound::Table(t) = b {
                if !out_tables.contains_key(t) {
                    return Err(format!("`table:{t}` is used but no [key_tables.{t}] exists"));
                }
            }
            let _ = n;
        }
        Ok(KeyMap { map, tables: out_tables, catch_all: catch })
    }

    /// Plain action bound to a chord in the main map.
    pub fn lookup(&self, chord: &Chord) -> Option<Action> {
        match self.map.get(chord) {
            Some(Bound::Action(a)) => Some(*a),
            _ => None,
        }
    }

    /// Full lookup: in the main map or, when `table` is set, in that key table.
    pub fn lookup_bound(&self, table: Option<&str>, chord: &Chord) -> Option<Bound> {
        match table {
            None => self.map.get(chord).cloned(),
            Some(t) => self
                .tables
                .get(t)
                .and_then(|m| m.get(chord))
                .cloned()
                // Escape always leaves the table, unless it is bound explicitly.
                .or_else(|| if chord.mods.0 == 0 && chord.key == "escape" { None } else { self.catch_all.get(t).cloned() }),
        }
    }

    pub fn has_table(&self, name: &str) -> bool {
        self.tables.contains_key(name)
    }

    pub fn chords_for(&self, a: Action) -> Vec<String> {
        let mut v: Vec<String> = self.map.iter().filter(|(_, x)| **x == Bound::Action(a)).map(|(c, _)| c.to_string()).collect();
        v.sort();
        v
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_chords() {
        let c = Chord::parse("Ctrl+Shift+E").unwrap();
        assert_eq!(c.mods.0, Mods::CTRL | Mods::SHIFT);
        assert_eq!(c.key, "e");
        assert_eq!(Chord::parse("ctrl++").unwrap().key, "plus");
        assert_eq!(Chord::parse("alt+PgUp").unwrap().key, "pageup");
        assert!(Chord::parse("ctrl+shift+").is_err());
        assert!(Chord::parse("hyper+x").is_err());
        assert_eq!(Chord::parse("ctrl+shift+e").unwrap().to_string(), "ctrl+shift+e");
    }

    #[test]
    fn macos_defaults_are_valid_and_unique() {
        let mut v: Vec<(Action, Vec<&'static str>)> = base_defaults().into_iter().map(|(a, c)| (a, c.to_vec())).collect();
        apply_macos(&mut v);
        let mut seen = std::collections::HashSet::new();
        for (a, chords) in &v {
            for c in chords {
                let p = Chord::parse(c).unwrap_or_else(|e| panic!("{c}: {e}"));
                assert!(seen.insert(p), "duplicate macOS default chord {c} ({})", a.name());
            }
        }
        let has = |a: Action, c: &str| v.iter().any(|(x, ch)| *x == a && ch.contains(&c));
        assert!(has(Action::Copy, "super+c") && has(Action::Paste, "super+v") && has(Action::GotoTab(3), "super+3"));
        assert!(has(Action::GroupTab, "super+ctrl+t") && !has(Action::GroupTab, "super+t"));
    }

    #[test]
    fn defaults_are_valid_and_unique() {
        let km = KeyMap::defaults();
        assert_eq!(km.lookup(&Chord::parse("ctrl+shift+e").unwrap()), Some(Action::SplitVertical));
        assert_eq!(km.lookup(&Chord::parse("alt+3").unwrap()), Some(Action::GotoTab(3)));
        // No default chord is bound twice.
        let mut seen = std::collections::HashSet::new();
        for (_, chords) in defaults() {
            for c in chords {
                if let Ok(p) = Chord::parse(c) {
                    assert!(seen.insert(p), "duplicate default chord {c}");
                }
            }
        }
    }

    #[test]
    fn multiple_binds_and_override() {
        let mut o = BTreeMap::new();
        o.insert("split-vertical".to_string(), vec!["ctrl+alt+v".to_string(), "super+d".to_string()]);
        let km = KeyMap::build(&o).unwrap();
        assert_eq!(km.lookup(&Chord::parse("super+d").unwrap()), Some(Action::SplitVertical));
        assert_eq!(km.lookup(&Chord::parse("ctrl+shift+e").unwrap()), None);
        assert_eq!(km.chords_for(Action::SplitVertical).len(), 2);
    }

    #[test]
    fn conflicts_and_unknown() {
        let mut o = BTreeMap::new();
        o.insert("copy".to_string(), vec!["ctrl+k".to_string()]);
        o.insert("paste".to_string(), vec!["ctrl+k".to_string()]);
        assert!(KeyMap::build(&o).is_err());
        let mut o = BTreeMap::new();
        o.insert("frobnicate".to_string(), vec!["ctrl+k".to_string()]);
        assert!(KeyMap::build(&o).is_err());
    }

    #[test]
    fn unbind() {
        let mut o = BTreeMap::new();
        o.insert("copy".to_string(), vec![]);
        let km = KeyMap::build(&o).unwrap();
        assert_eq!(km.lookup(&Chord::parse("ctrl+shift+c").unwrap()), None);
    }

    #[test]
    fn catch_all_matches_unbound_keys_but_never_escape() {
        let mut t: BTreeMap<String, BTreeMap<String, Vec<String>>> = BTreeMap::new();
        t.entry("m".into()).or_default().insert("zoom-pane".into(), vec!["z".into()]);
        t.entry("m".into()).or_default().insert("pop-table".into(), vec!["catch_all".into()]);
        let km = KeyMap::build_with_tables(&BTreeMap::new(), &t).unwrap();
        let ch = |s: &str| Chord::parse(s).unwrap();
        assert_eq!(km.lookup_bound(Some("m"), &ch("z")), Some(Bound::Action(Action::ZoomPane)));
        assert_eq!(km.lookup_bound(Some("m"), &ch("q")), Some(Bound::Pop));
        assert_eq!(km.lookup_bound(Some("m"), &ch("ctrl+shift+x")), Some(Bound::Pop));
        // Escape leaves the table: it is not swallowed by catch_all
        assert_eq!(km.lookup_bound(Some("m"), &ch("escape")), None);
        // outside a table, catch_all does not apply
        assert_eq!(km.lookup_bound(None, &ch("q")), None);
    }

    #[test]
    fn leader_and_tables() {
        let mut o = BTreeMap::new();
        o.insert("split-vertical".to_string(), vec!["leader+v".to_string()]);
        o.insert("table:resize".to_string(), vec!["leader+r".to_string()]);
        let mut t = BTreeMap::new();
        let mut resize = BTreeMap::new();
        resize.insert("resize-left".to_string(), vec!["h".to_string(), "left".to_string()]);
        resize.insert("pop-table".to_string(), vec!["escape".to_string()]);
        t.insert("resize".to_string(), resize);
        let km = KeyMap::build_with_tables(&o, &t).unwrap();
        let lead = |k: &str| Chord::parse(&format!("leader+{k}")).unwrap();
        assert_eq!(km.lookup(&lead("v")), Some(Action::SplitVertical));
        assert_eq!(km.lookup_bound(None, &lead("r")), Some(Bound::Table("resize".into())));
        assert_eq!(km.lookup_bound(Some("resize"), &Chord::parse("h").unwrap()), Some(Bound::Action(Action::ResizeLeft)));
        assert_eq!(km.lookup_bound(Some("resize"), &Chord::parse("escape").unwrap()), Some(Bound::Pop));
        assert_eq!(lead("r").to_string(), "leader+r");
        // a table that does not exist is an error
        let mut bad = BTreeMap::new();
        bad.insert("table:nope".to_string(), vec!["leader+x".to_string()]);
        assert!(KeyMap::build(&bad).is_err());
    }

    #[test]
    fn send_and_spawn_bindings() {
        let mut o = BTreeMap::new();
        o.insert("send:ls -la\\n".to_string(), vec!["ctrl+alt+l".to_string()]);
        o.insert("spawn:htop".to_string(), vec!["ctrl+alt+h".to_string()]);
        let km = KeyMap::build(&o).unwrap();
        assert_eq!(km.lookup_bound(None, &Chord::parse("ctrl+alt+l").unwrap()), Some(Bound::Send("ls -la\\n".into())));
        assert_eq!(km.lookup_bound(None, &Chord::parse("ctrl+alt+h").unwrap()), Some(Bound::Spawn("htop".into())));
        let mut bad = BTreeMap::new();
        bad.insert("spawn:".to_string(), vec!["ctrl+alt+j".to_string()]);
        assert!(KeyMap::build(&bad).is_err());
    }

    #[test]
    fn split_command_bindings() {
        let mut o = BTreeMap::new();
        o.insert("split-right:claude".to_string(), vec!["ctrl+alt+c".to_string()]);
        o.insert("split-down:htop".to_string(), vec!["ctrl+alt+b".to_string()]);
        let km = KeyMap::build(&o).unwrap();
        assert_eq!(km.lookup_bound(None, &Chord::parse("ctrl+alt+c").unwrap()), Some(Bound::SplitRight("claude".into())));
        assert_eq!(km.lookup_bound(None, &Chord::parse("ctrl+alt+b").unwrap()), Some(Bound::SplitDown("htop".into())));
        for empty in ["split-right:", "split-down:"] {
            let mut bad = BTreeMap::new();
            bad.insert(empty.to_string(), vec!["ctrl+alt+j".to_string()]);
            assert!(KeyMap::build(&bad).is_err(), "{empty}");
        }
    }

    #[test]
    fn every_terminator_default_has_an_equivalent() {
        // Terminator's default shortcuts (config.py) map to actions that exist and are bound.
        let km = KeyMap::defaults();
        for (chord, action) in [
            ("ctrl+shift+e", Action::SplitVertical), ("ctrl+shift+o", Action::SplitHorizontal), ("ctrl+shift+t", Action::NewTab),
            ("ctrl+shift+w", Action::ClosePane), ("ctrl+shift+q", Action::Quit), ("ctrl+shift+c", Action::Copy),
            ("ctrl+shift+v", Action::Paste), ("ctrl+shift+f", Action::Search), ("ctrl+shift+s", Action::ToggleScrollbar),
            ("ctrl+shift+x", Action::ZoomPane), ("ctrl+shift+n", Action::FocusNext), ("ctrl+shift+p", Action::FocusPrev),
            ("alt+up", Action::FocusUp), ("ctrl+shift+left", Action::ResizeLeft), ("ctrl+shift+r", Action::ResetTerminal),
            ("ctrl+shift+g", Action::ClearScrollback), ("ctrl+shift+i", Action::NewWindow), ("alt+a", Action::BroadcastAll),
            ("alt+g", Action::BroadcastGroup), ("alt+o", Action::BroadcastOff), ("alt+l", Action::LayoutLauncher),
            ("ctrl+alt+w", Action::RenameWindow), ("ctrl+alt+a", Action::RenameTab), ("ctrl+alt+x", Action::RenamePane),
            ("super+g", Action::GroupAll), ("super+shift+g", Action::UngroupAll), ("super+t", Action::GroupTab),
            ("super+1", Action::InsertNumber), ("super+0", Action::InsertPaddedNumber), ("f11", Action::ToggleFullscreen),
            ("f1", Action::Help), ("ctrl+plus", Action::FontBigger), ("ctrl+minus", Action::FontSmaller), ("ctrl+0", Action::FontReset),
            ("ctrl+pagedown", Action::NextTab), ("ctrl+pageup", Action::PrevTab), ("ctrl+shift+pagedown", Action::MoveTabRight),
            ("ctrl+shift+alt+a", Action::ToggleWindow), ("ctrl+tab", Action::FocusNext), ("shift+pageup", Action::ScrollPageUp),
        ] {
            // On macOS Cmd (`super`) carries the system shortcuts: `apply_macos` moves the group/number chords to `super+ctrl+...`.
            #[cfg(target_os = "macos")]
            let chord = &chord.replacen("super+", "super+ctrl+", 1);
            assert_eq!(km.lookup(&Chord::parse(chord).unwrap()), Some(action), "{chord}");
        }
    }

    #[test]
    fn all_actions_roundtrip() {
        for a in Action::ALL {
            assert_eq!(Action::parse(&a.name()), Some(*a));
            assert!(!a.doc().is_empty());
        }
    }
}
