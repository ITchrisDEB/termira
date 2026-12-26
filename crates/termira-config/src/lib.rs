//! Configuration for termira.
//!
//! * Plain TOML, one file, every key optional (sane defaults).
//! * A main file plus drop-in files (`profiles/NAME.toml`, `themes/`, `layouts/`, `include`, `extends`).
//! * Unknown keys are rejected with a precise error instead of being ignored.
//! * Several key bindings per action are allowed.
//! * Themes follow the desktop light/dark preference.

pub mod agents;
pub mod assistant;
pub mod import;
pub mod layered;
pub mod legacy;
pub mod keys;
pub mod edit_file;
pub mod migrate;
pub mod schema;
pub mod template;
pub mod theme;
pub mod triggers;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use termira_layout::LayoutSpec;

pub use keys::{Action, Chord, KeyMap, Mods};
pub use schema::auto_profile;
pub use theme::{Rgb, Theme};
pub use triggers::{TriggerAction, TriggerRule};

#[derive(Debug)]
pub enum ConfigError {
    Io(PathBuf, std::io::Error),
    /// Syntax error or decoding error (unknown key, wrong type...) in the file.
    Parse(PathBuf, Box<termira_toml::LoadError>),
    Invalid(String),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::Io(p, e) => write!(f, "cannot read {}: {e}", p.display()),
            ConfigError::Parse(p, e) => write!(f, "{}: {e}", p.display()),
            ConfigError::Invalid(m) => write!(f, "invalid configuration: {m}"),
        }
    }
}

impl std::error::Error for ConfigError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CursorShape {
    #[default]
    Block,
    Beam,
    Underline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorMode {
    /// Follow the desktop light/dark preference.
    #[default]
    Auto,
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BellMode {
    None,
    /// Flash the pane (default; works everywhere including Wayland).
    #[default]
    Visual,
    Urgent,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabBar {
    /// Only when there are two or more tabs.
    #[default]
    Auto,
    Always,
    Never,
}

/// Which library turns characters into glyph bitmaps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextEngine {
    /// `fontdue` rasterisation, shaping and emoji by `termira-font`.
    #[default]
    Fontdue,
    /// `cosmic-text` (shaping, swash rasterisation, colour outlines); needs a build with the `cosmic` feature.
    Cosmic,
}

/// Which renderer to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Renderer {
    /// GPU when the binary was built with the `gpu` feature and an adapter is available, else software.
    #[default]
    Auto,
    Gpu,
    Software,
}

impl Default for General {
    /// The real default values: also the base of a partial `[general]` section (a missing key keeps its default).
    fn default() -> Self {
        General {
            confirm_close: true,
            socket: String::new(),
            single_instance: false,
            watch_config: true,
            replay_snapshots: 120,
            accessibility: AccessibilityMode::Auto,
            file_transfer: true,
            persistence: PersistenceBackend::Keeper,
            file_transfer_password: String::new(),
            share: false,
            share_max_ttl_secs: 3600,
            share_max_guests: 4,
            share_history_lines: 0,
            predict: PredictMode::Adaptive,
            roam_heartbeat_secs: 3,
            roam_timeout_secs: 9,
            mux_tls_listen: String::new(),
            mux_tls_allow_clients: Vec::new(),
        }
    }
}

/// How a profile badge is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BadgeStyle {
    /// Small label in the corner of the pane.
    #[default]
    Tag,
    /// Large, very faint watermark text in the top-right corner (like iTerm2 badges).
    Watermark,
}

/// Persistence engine for persistent panes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PersistenceBackend {
    /// One small daemon per pane (`keeper`).
    #[default]
    Keeper,
    /// The `termira-mux` multiplexer daemon (one daemon per user, scrollback restored).
    Mux,
}

/// Speculative local echo on remote panes (`general.predict`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PredictMode {
    Never,
    /// Only while the measured echo delay is noticeable.
    #[default]
    Adaptive,
    Always,
}

/// Transport of a `[[domains]]` entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DomainKind {
    /// The system `ssh` runs `termira mux proxy` on the host.
    #[default]
    Ssh,
    /// Direct TLS 1.3 connection to a daemon started with `--listen-tls`.
    Tls,
}

/// When to expose the terminal to screen readers (AT-SPI).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AccessibilityMode {
    /// Only when the desktop reports an active screen reader.
    #[default]
    Auto,
    Always,
    Never,
}

/// How a background image is placed in the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackgroundLayout {
    /// Original size, centred.
    Center,
    /// Scaled to fit inside, aspect ratio kept.
    Fit,
    /// Scaled to cover the window, aspect ratio kept, cropped.
    #[default]
    Fill,
    /// Original size, repeated.
    Tile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScrollbarMode {
    #[default]
    Auto,
    Always,
    Never,
}

/// What to do when a broadcast paste contains several lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PasteConfirm {
    Never,
    /// Ask when pasting multi-line text (default: protects against paste-jacking).
    #[default]
    Multiline,
    Always,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub font_family: String,
    pub font_size: f32,
    pub line_height: f32,
    pub cursor_shape: CursorShape,
    pub cursor_blink: bool,
    /// auto follows the desktop light/dark preference; dark or light forces one of the two themes below.
    pub color_mode: ColorMode,
    /// Theme in dark mode (built-in or `[themes.*]`).
    pub dark_theme: String,
    /// Theme in light mode (built-in or `[themes.*]`).
    pub light_theme: String,
    /// Background opacity 0.0..=1.0 (real alpha on Wayland/X11 compositors).
    pub opacity: f32,
    /// Cells with an explicit background colour (Neovim, tmux) follow `opacity` too; off: they stay opaque.
    pub opacity_cells: bool,
    /// Minimum WCAG contrast ratio enforced between text and background (1.0 = off).
    pub minimum_contrast: f32,
    pub scrollback_lines: usize,
    /// Shell program; default `$SHELL`.
    pub shell: Option<String>,
    pub shell_args: Vec<String>,
    pub login_shell: bool,
    /// Working directory for new panes: a path, or `"inherit"` (follow the focused pane via OSC 7).
    pub cwd: String,
    pub env: BTreeMap<String, String>,
    pub bell: BellMode,
    pub copy_on_select: bool,
    /// `copy` also puts a styled `text/html` version of the selection on the clipboard.
    pub copy_rich: bool,
    pub paste_on_middle_click: bool,
    /// Treat OSC 52 clipboard writes from programs as allowed.
    pub osc52_write: bool,
    pub osc52_read: bool,
    pub word_chars: String,
    pub title_template: String,
    /// Keep scrolled position when output arrives.
    pub scroll_on_output: bool,
    pub scroll_on_keystroke: bool,
    /// Dim unfocused panes by this fraction (0 = off).
    pub unfocused_dim: f32,
    /// Allow terminal programs to ask for bold as bright colors.
    pub bold_is_bright: bool,
    pub close_on_exit: CloseOnExit,
    /// Run the terminals of this profile under a keeper daemon so they survive closing the window.
    pub persistent: bool,
    /// Badge shown in a corner of the pane: `{title}`, `{cwd}`, and `{profile}` are replaced (empty = none).
    pub badge: String,
    /// `tag` (a small label) or `watermark` (large faint text).
    pub badge_style: BadgeStyle,
    /// Padding around the terminal grid, in pixels.
    pub padding: f32,
    pub scrollbar: ScrollbarMode,
    /// Width in pixels of the command-block gutter (0 = off).
    pub block_gutter: f32,
    /// Arrival time in the margin of the first line of each block.
    pub block_timestamps: bool,
    /// Time each line was first written, in the right margin.
    pub line_timestamps: bool,
    /// Width in columns of a pane in horizontal-scroll (no-wrap) mode.
    pub horizontal_scroll_columns: u32,
    /// Column of a vertical ruler (0 = none).
    pub ruler_column: u32,
    /// Spread mouse-wheel scrolling over a few frames instead of one jump.
    pub smooth_scroll: bool,
    /// Background image (PNG or baseline JPEG), drawn under the cells; empty = none.
    pub background_image: String,
    pub background_layout: BackgroundLayout,
    /// Weight of the image against the theme background, 0..=1.
    pub background_opacity: f32,
    /// How much of the theme background is laid back over the image, 0..=1 (readability).
    pub background_tint: f32,
    /// Script plugins (`.rhai` file names without the extension) attached to the panes of this profile: they receive the events
    /// of these panes only. A plugin named by no profile receives the events of every pane. Empty = none.
    pub scripts: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CloseOnExit {
    /// Close the pane when the child exits (default).
    #[default]
    Always,
    /// Close only on exit status 0; keep the pane with the error otherwise.
    Clean,
    /// Never close automatically; show "[process exited]" and wait for a key.
    Never,
}

impl Profile {
    /// Same theme in dark and in light mode.
    pub fn set_theme(&mut self, name: &str) {
        self.dark_theme = name.to_string();
        self.light_theme = name.to_string();
    }
}

impl Default for Profile {
    fn default() -> Self {
        Profile {
            font_family: "monospace".into(),
            font_size: 10.0,
            line_height: 1.0,
            cursor_shape: CursorShape::Block,
            cursor_blink: false,
            color_mode: ColorMode::Auto,
            dark_theme: "default-dark".into(),
            light_theme: "default-light".into(),
            opacity: 1.0,
            opacity_cells: false,
            minimum_contrast: 1.0,
            scrollback_lines: 10_000,
            shell: None,
            shell_args: vec![],
            login_shell: false,
            cwd: "inherit".into(),
            env: BTreeMap::new(),
            bell: BellMode::Visual,
            copy_on_select: false,
            copy_rich: false,
            paste_on_middle_click: true,
            osc52_write: true,
            osc52_read: false,
            word_chars: "-,./?%&#:_=+@~".into(),
            title_template: "{title}".into(),
            scroll_on_output: false,
            scroll_on_keystroke: true,
            unfocused_dim: 0.15,
            bold_is_bright: false,
            close_on_exit: CloseOnExit::Always,
            persistent: false,
            badge: String::new(),
            badge_style: BadgeStyle::Tag,
            padding: 2.0,
            scrollbar: ScrollbarMode::Auto,
            block_gutter: 5.0,
            block_timestamps: false,
            line_timestamps: false,
            horizontal_scroll_columns: 240,
            ruler_column: 0,
            smooth_scroll: false,
            background_image: String::new(),
            background_layout: BackgroundLayout::Fill,
            background_opacity: 1.0,
            background_tint: 0.5,
            scripts: vec![],
        }
    }
}

/// Effective background image settings (see [`Config::background`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Background {
    pub path: String,
    pub layout: BackgroundLayout,
    pub opacity: f32,
    pub tint: f32,
}

/// `[window]`: what applies to the whole window, whatever the profile of each pane.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    /// auto | gpu | software (gpu needs a build with `--features gpu`); read when a window opens.
    pub renderer: Renderer,
    /// Which GPU: auto (the one driving the screen) | integrated | discrete | part of the adapter name; read when a window opens.
    pub gpu: String,
    /// fontdue | cosmic (cosmic needs a build with `--features cosmic`); read at start-up.
    pub text_engine: TextEngine,
    pub tab_bar: TabBar,
    pub pane_titlebars: bool,
    pub separator_width: f32,
    /// Colour of the dividers between panes (`#rrggbb`); empty = derived from the theme.
    pub separator_color: String,
    /// Blur the desktop behind a translucent window (when the compositor supports it).
    pub blur: bool,
    pub borderless: bool,
    /// WGSL post-processing shader file (GPU renderer only, `docs/GPU_TESTING.md`); empty = none.
    pub shader: String,
    pub ui_font_size: f32,
    /// Initial size in pixels.
    pub width: u32,
    pub height: u32,
    /// Tab title template (`termira_config::template` variables, for the focused pane of the tab); empty = the title of the
    /// focused pane. A title given by hand (`rename-tab`, `msg set-tab-title`, a layout) still wins.
    pub tab_title_template: String,
    /// `[window.status_bar]`: one line of text at the bottom or top of the window.
    pub status_bar: StatusBar,
}

/// Where the status bar is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StatusBarPosition {
    #[default]
    Bottom,
    Top,
}

/// `[window.status_bar]`: a line of text filled from templates (same variables as the titles), off by default.
#[derive(Debug, Clone, PartialEq)]
pub struct StatusBar {
    pub enabled: bool,
    pub position: StatusBarPosition,
    /// Template of the left part (cut first when space is short).
    pub left: String,
    /// Template of the right part.
    pub right: String,
    /// Refresh period in milliseconds, used only when a template shows `{time}`; otherwise the bar follows events.
    pub refresh_ms: u32,
    /// Text colour (`#rrggbb`); empty = the theme's `status_bar_foreground`, else derived from the theme.
    pub foreground: String,
    /// Background colour (`#rrggbb`); empty = the theme's `status_bar_background`, else derived from the theme.
    pub background: String,
    /// `[window.status_bar.on_click]`: template variable -> what a click on its text does (an action name, `run:COMMAND`,
    /// `spawn:COMMAND`, like a key binding).
    pub on_click: BTreeMap<String, String>,
}

impl Default for StatusBar {
    fn default() -> Self {
        StatusBar {
            enabled: false,
            position: StatusBarPosition::Bottom,
            left: "{cwd}".into(),
            right: "{git_branch}  {time}".into(),
            refresh_ms: 1000,
            foreground: String::new(),
            background: String::new(),
            on_click: BTreeMap::new(),
        }
    }
}

impl Default for Window {
    fn default() -> Self {
        Window {
            renderer: Renderer::Auto,
            gpu: "auto".into(),
            text_engine: TextEngine::Fontdue,
            tab_bar: TabBar::Auto,
            pane_titlebars: true,
            separator_width: 3.0,
            separator_color: String::new(),
            blur: false,
            borderless: false,
            shader: String::new(),
            ui_font_size: 11.0,
            width: 1000,
            height: 640,
            tab_title_template: String::new(),
            status_bar: StatusBar::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Broadcast {
    /// Ask before pasting multi-line text into several panes.
    pub paste_confirm: PasteConfirm,
    /// Show a persistent coloured banner on every pane that receives broadcast input.
    pub indicator: bool,
    /// Delay between panes when broadcasting a paste, to avoid flooding (ms).
    pub stagger_ms: u32,
    /// Refuse to broadcast when the focused pane is not in the broadcast set (prevents the
    /// classic "double input" bug of Terminator).
    pub dedupe_input: bool,
}

impl Default for Broadcast {
    fn default() -> Self {
        Broadcast { paste_confirm: PasteConfirm::Multiline, indicator: true, stagger_ms: 0, dedupe_input: true }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    /// Restore tabs and splits (and scrollback if enabled) at start-up.
    pub restore: bool,
    /// With `restore`: reopen each pane in the directory it was last in. Off: each pane starts like a new one, in its
    /// profile's directory (the home directory for `cwd = "inherit"`).
    pub restore_cwd: bool,
    pub save_scrollback: bool,
    /// Auto-save interval in seconds (0 = only on exit).
    pub autosave_secs: u32,
    pub max_saved_lines: usize,
}

impl Default for Session {
    fn default() -> Self {
        Session { restore: false, restore_cwd: false, save_scrollback: true, autosave_secs: 30, max_saved_lines: 2000 }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hints {
    /// Detect URLs, e-mail addresses, file paths with line numbers, git hashes.
    pub enabled: bool,
    /// Modifier required for click-to-open.
    pub open_modifier: String,
    /// Program used to open links (`xdg-open` when empty).
    pub opener: String,
    /// Extra user rules: regex -> command template (`{}` is the match).
    pub rules: Vec<HintRule>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HintRule {
    pub name: String,
    pub regex: String,
    pub command: String,
}

impl Default for Hints {
    fn default() -> Self {
        Hints { enabled: true, open_modifier: "ctrl".into(), opener: String::new(), rules: vec![] }
    }
}

/// `[scripting]`: in-process sandboxed plugin runtime (Rhai scripts, see `docs/PLUGINS.md`).
#[derive(Debug, Clone, PartialEq)]
pub struct Scripting {
    /// Load and run `.rhai` plugins.
    pub enabled: bool,
    /// Directory of the plugins; empty means `<config dir>/plugins`.
    pub dir: String,
    /// Wall-clock budget of one plugin call, in milliseconds.
    pub timeout_ms: u32,
    /// Maximum number of operations of one plugin call.
    pub max_operations: u32,
}

impl Default for Scripting {
    fn default() -> Self {
        Scripting { enabled: true, dir: String::new(), timeout_ms: 250, max_operations: 200_000 }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Quake {
    /// Fraction of the screen height used by the drop-down window.
    pub height: f32,
    pub width: f32,
    pub animate: bool,
}

impl Default for Quake {
    fn default() -> Self {
        Quake { height: 0.45, width: 1.0, animate: false }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct General {
    /// Ask before closing a window/tab/pane that still runs a foreground process.
    pub confirm_close: bool,
    /// Where `termira msg` listens. Empty = `$XDG_RUNTIME_DIR/termira.sock`.
    pub socket: String,
    /// Single-instance mode: a second launch opens a new window/tab in the running instance.
    pub single_instance: bool,
    /// Reload the configuration automatically when the file changes.
    pub watch_config: bool,
    /// Screen snapshots kept per pane for Instant Replay (0 = off).
    pub replay_snapshots: u32,
    /// Exposure to screen readers (AT-SPI): auto, always, never.
    pub accessibility: AccessibilityMode,
    /// Let programs in the terminal transfer files through the TTY (kitty protocol, OSC 5113); the user is asked to confirm each session.
    pub file_transfer: bool,
    /// Persistence engine for persistent panes: `keeper` or `mux`.
    pub persistence: PersistenceBackend,
    /// Shared password that skips the confirmation prompt (empty = never; stored in clear text in this file).
    pub file_transfer_password: String,
    /// Let the multiplexer daemon create invites for collaborative sessions (the host still approves each guest).
    pub share: bool,
    /// Longest validity of an invite and of a guest session, in seconds.
    pub share_max_ttl_secs: u32,
    /// Guests at the same time.
    pub share_max_guests: u32,
    /// History lines a guest receives beyond the visible screen.
    pub share_history_lines: u32,
    /// Underlined local echo of typed characters on remote panes until the server confirms them.
    pub predict: PredictMode,
    /// Seconds of idle link before a heartbeat is sent to a remote daemon.
    pub roam_heartbeat_secs: u32,
    /// Seconds of silence after which a remote link is declared lost and re-established.
    pub roam_timeout_secs: u32,
    /// `host:port` on which the mux daemon accepts TLS 1.3 clients (empty = no TLS listener; `--listen-tls` overrides).
    pub mux_tls_listen: String,
    /// Fingerprints of client certificates that are the owner of the TLS listener (non-empty: a client certificate is mandatory).
    pub mux_tls_allow_clients: Vec<String>,
}

/// Leader key (as in WezTerm): press it, then a `leader+KEY` chord within the timeout.
#[derive(Debug, Clone, PartialEq)]
pub struct Leader {
    pub key: String,
    pub timeout_ms: u32,
}

/// A launcher entry (`launcher` action): a named command, optionally in its own profile.
#[derive(Debug, Clone, PartialEq)]
pub struct LaunchEntry {
    pub name: String,
    /// Command line run through `sh -c`.
    pub command: String,
    pub cwd: Option<String>,
    pub profile: Option<String>,
    pub persistent: bool,
}

/// A remote mux domain reached through the system `ssh` (`[[domains]]`, `termira --domain NAME`): the remote
/// `termira mux proxy` is started with an argv (no shell string); `BatchMode=yes` is always on, so a password is never asked or stored.
#[derive(Debug, Clone, PartialEq)]
pub struct SshDomainSpec {
    pub name: String,
    pub kind: DomainKind,
    /// `host:port` of the daemon (kind `tls`).
    pub address: Option<String>,
    /// Expected server fingerprint (kind `tls`); without it the known-hosts file of the mux decides.
    pub pin: Option<String>,
    /// Present this machine's client certificate (kind `tls`).
    pub client_cert: bool,
    /// Trust and record the fingerprint of a server seen for the first time (kind `tls`).
    pub accept_new: bool,
    pub host: String,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub identity_file: Option<String>,
    /// Command run on the remote side (argv); empty = `termira mux proxy`.
    pub remote_command: Vec<String>,
}

impl SshDomainSpec {
    /// Checks the fields that end up in the `ssh` command line (the names are also shown in the launcher).
    pub fn check(&self) -> Result<(), String> {
        let word = |s: &str| !s.is_empty() && !s.starts_with('-') && !s.contains('@') && !s.chars().any(|c| c.is_whitespace() || c.is_control());
        if self.name.is_empty() || !self.name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) {
            return Err(format!("[[domains]] name {:?}: only letters, digits, `.`, `_` and `-`", self.name));
        }
        if self.kind == DomainKind::Tls {
            let a = self.address.as_deref().unwrap_or("");
            if a.is_empty() || a.starts_with('-') || a.chars().any(|c| c.is_whitespace() || c.is_control()) || !a.contains(':') {
                return Err(format!("[[domains]] {}: a `tls` domain needs `address = \"host:port\"`", self.name));
            }
            if let Some(p) = &self.pin {
                if p.chars().any(|c| !(c.is_ascii_hexdigit() || c == ':') && !p.to_ascii_lowercase().starts_with("sha256:")) {
                    return Err(format!("[[domains]] {}: invalid pin (SHA256:aa:bb:...)", self.name));
                }
            }
            return Ok(());
        }
        if !word(&self.host) || self.user.as_deref().is_some_and(|u| !word(u)) {
            return Err(format!("[[domains]] {}: invalid host or user (no space, no `@`, no leading `-`)", self.name));
        }
        if self.port == Some(0) {
            return Err(format!("[[domains]] {}: port 0", self.name));
        }
        if self.identity_file.as_deref().is_some_and(|f| f.is_empty() || f.starts_with('-') || f.chars().any(char::is_control)) {
            return Err(format!("[[domains]] {}: invalid identity_file", self.name));
        }
        if self.remote_command.iter().any(|a| a.is_empty() || a.chars().any(char::is_control)) {
            return Err(format!("[[domains]] {}: empty or control character in remote_command", self.name));
        }
        Ok(())
    }
}

/// A plugin: a command started in the background (no terminal) with the focused pane's context, launched from the palette
/// (`plugins`) or a key (`run:COMMAND`). It then drives the application through `termira msg`.
#[derive(Debug, Clone, PartialEq)]
pub struct Plugin {
    pub name: String,
    /// Command line run through `sh -c`.
    pub command: String,
    pub description: Option<String>,
    /// Where the command runs: in the background without a terminal (`none`), or in a terminal pane that closes when it ends.
    pub terminal: PluginTerminal,
}

/// `[[plugins]] terminal`: where a plugin command runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PluginTerminal {
    /// In the background, without a terminal (it drives termira through `termira msg`).
    #[default]
    None,
    /// In a new pane split from the focused one.
    Split,
    /// In a new tab.
    Tab,
    /// In a floating pane over the tab.
    Float,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// Show hosts from `~/.ssh/config` in the launcher.
    pub ssh_hosts_in_launcher: bool,
    pub leader: Option<Leader>,
    pub key_tables: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    pub launch_menu: Vec<LaunchEntry>,
    /// Remote mux domains over SSH.
    pub domains: Vec<SshDomainSpec>,
    pub plugins: Vec<Plugin>,
    pub general: General,
    pub window: Window,
    pub broadcast: Broadcast,
    pub session: Session,
    pub hints: Hints,
    pub quake: Quake,
    pub scripting: Scripting,
    pub agents: agents::Agents,
    pub assistant: assistant::Assistant,
    pub profiles: BTreeMap<String, Profile>,
    /// Name of the profile used when none is requested.
    pub default_profile: String,
    pub themes: BTreeMap<String, Theme>,
    /// Action -> list of chords. Overrides/extends the built-in defaults.
    pub keybindings: BTreeMap<String, Vec<String>>,
    pub layouts: BTreeMap<String, LayoutSpec>,
    /// `[[triggers]]` rules (see [`triggers`]).
    pub triggers: Vec<TriggerRule>,
}

impl Default for Config {
    fn default() -> Self {
        let mut profiles = BTreeMap::new();
        profiles.insert("default".to_string(), Profile::default());
        Config {
            ssh_hosts_in_launcher: true,
            leader: None,
            key_tables: BTreeMap::new(),
            launch_menu: vec![],
            domains: vec![],
            plugins: vec![],
            general: General::default(),
            window: Window::default(),
            broadcast: Broadcast::default(),
            session: Session::default(),
            hints: Hints::default(),
            quake: Quake::default(),
            scripting: Scripting::default(),
            agents: agents::Agents::default(),
            assistant: assistant::Assistant::default(),
            profiles,
            default_profile: "default".into(),
            themes: BTreeMap::new(),
            keybindings: BTreeMap::new(),
            layouts: BTreeMap::new(),
            triggers: vec![],
        }
    }
}

impl Config {
    pub fn parse(text: &str) -> Result<Config, termira_toml::LoadError> {
        let doc = termira_toml::Document::parse(text).map_err(termira_toml::LoadError::Parse)?;
        let mut t = doc.value().as_table().cloned().unwrap_or_default();
        // A file of the current format is decoded from the document, so an error gives its line.
        let mut c: Config = if legacy::relocate(&mut t).is_empty() {
            doc.decode().map_err(termira_toml::LoadError::Decode)?
        } else {
            <Config as termira_toml::FromToml>::from_toml(&termira_toml::Value::Table(t)).map_err(termira_toml::LoadError::Decode)?
        };
        if !c.profiles.contains_key("default") {
            c.profiles.insert("default".into(), Profile::default());
        }
        Ok(c)
    }

    /// Load the main file with its drop-in directories (`profiles/`, `themes/`, `layouts/`,
    /// `keybindings.toml`) and `include`s; see [`layered`].
    pub fn load(path: &Path) -> Result<Config, ConfigError> {
        Self::load_with_rules(path).map(|(c, _)| c)
    }

    /// Like [`Config::load`], with the `[[auto_profile]]` rules; `version` and `auto_profile` are
    /// meta-level keys that `Config` does not store. Does not migrate the file (see [`migrate::load_file`]).
    pub fn load_with_rules(path: &Path) -> Result<(Config, Vec<auto_profile::AutoProfile>), ConfigError> {
        let table = layered::load_table(path)?;
        let (table, _version, rules) = migrate::split_meta(table)?;
        let mut c = <Config as termira_toml::FromToml>::from_toml(&termira_toml::Value::Table(table))
            .map_err(|e| ConfigError::Parse(path.to_path_buf(), Box::new(termira_toml::LoadError::Decode(e))))?;
        if !c.profiles.contains_key("default") {
            c.profiles.insert("default".into(), Profile::default());
        }
        c.validate()?;
        auto_profile::validate_rules(&c, &rules).map_err(ConfigError::Invalid)?;
        Ok((c, rules))
    }

    /// Load from `path`, or the default location; a missing default file yields defaults.
    pub fn load_or_default(path: Option<&Path>) -> Result<Config, ConfigError> {
        match path {
            Some(p) => Config::load(p),
            None => {
                let p = default_path();
                if p.exists() {
                    Config::load(&p)
                } else {
                    Ok(Config::default())
                }
            }
        }
    }

    pub fn profile(&self, name: Option<&str>) -> &Profile {
        let n = name.unwrap_or(&self.default_profile);
        self.profiles.get(n).or_else(|| self.profiles.get("default")).expect("default profile exists")
    }

    pub fn theme(&self, name: &str) -> Option<Theme> {
        self.themes.get(name).cloned().or_else(|| theme::builtin(name))
    }

    /// Background image to draw for a pane of `profile` with `theme`: the theme's own settings win over the profile's.
    /// `None` when no image is configured. The path is returned as written (relative paths of a
    /// theme pack are already absolute, see `layered`); `~/` is expanded by the caller.
    pub fn background(&self, profile: &Profile, theme: &Theme) -> Option<Background> {
        let a = profile;
        let path = theme.background_image.clone().unwrap_or_else(|| a.background_image.clone());
        if path.trim().is_empty() {
            return None;
        }
        Some(Background {
            path,
            layout: theme.background_layout.unwrap_or(a.background_layout),
            opacity: theme.background_opacity.unwrap_or(a.background_opacity).clamp(0.0, 1.0),
            tint: theme.background_tint.unwrap_or(a.background_tint).clamp(0.0, 1.0),
        })
    }

    /// Resolve the theme for a profile given whether the desktop prefers dark.
    pub fn resolve_theme(&self, profile: &Profile, prefers_dark: bool) -> Theme {
        let dark = match profile.color_mode {
            ColorMode::Dark => true,
            ColorMode::Light => false,
            ColorMode::Auto => prefers_dark,
        };
        let name = if dark { &profile.dark_theme } else { &profile.light_theme };
        self.theme(name).unwrap_or_else(|| theme::builtin("default-dark").unwrap())
    }

    pub fn keymap(&self) -> Result<KeyMap, ConfigError> {
        KeyMap::build_with_tables(&self.keybindings, &self.key_tables).map_err(ConfigError::Invalid)
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        let bad = |s: String| Err(ConfigError::Invalid(s));
        if !self.profiles.contains_key(&self.default_profile) {
            return bad(format!("default_profile `{}` is not defined in [profiles]", self.default_profile));
        }
        for (n, p) in &self.profiles {
            if !(0.0..=1.0).contains(&p.opacity) {
                return bad(format!("profiles.{n}.opacity must be between 0 and 1"));
            }
            if p.font_size < 4.0 || p.font_size > 200.0 {
                return bad(format!("profiles.{n}.font_size must be between 4 and 200"));
            }
            if p.minimum_contrast < 1.0 || p.minimum_contrast > 21.0 {
                return bad(format!("profiles.{n}.minimum_contrast must be between 1 and 21"));
            }
            for (k, t) in [("dark_theme", &p.dark_theme), ("light_theme", &p.light_theme)] {
                if self.theme(t).is_none() {
                    return bad(format!("profiles.{n}.{k} `{t}` is unknown (see `termira config list-themes`)"));
                }
            }
            for (k, v) in [("background_opacity", p.background_opacity), ("background_tint", p.background_tint)] {
                if !(0.0..=1.0).contains(&v) {
                    return bad(format!("profiles.{n}.{k} must be between 0 and 1"));
                }
            }
        }
        if !(250..=60_000).contains(&self.window.status_bar.refresh_ms) {
            return bad("window.status_bar.refresh_ms must be between 250 and 60000".into());
        }
        for (k, v) in [("separator_color", &self.window.separator_color), ("status_bar.foreground", &self.window.status_bar.foreground), ("status_bar.background", &self.window.status_bar.background)] {
            if !v.is_empty() && Rgb::parse(v).is_none() {
                return bad(format!("window.{k} `{v}` is not a colour (use #rrggbb)"));
            }
        }
        for (var, act) in &self.window.status_bar.on_click {
            if !template::is_variable(var) {
                return bad(format!("window.status_bar.on_click: `{var}` is not a template variable (see docs/CONFIG.md)"));
            }
            match keys::parse_binding(act) {
                Ok(keys::Bound::Table(_) | keys::Bound::Pop) => return bad(format!("window.status_bar.on_click.{var}: key tables are for keys only")),
                Ok(_) => {}
                Err(e) => return bad(format!("window.status_bar.on_click.{var}: {e}")),
            }
        }
        for (n, t) in &self.themes {
            for (k, v) in [("background_opacity", t.background_opacity), ("background_tint", t.background_tint)] {
                if v.is_some_and(|v| !(0.0..=1.0).contains(&v)) {
                    return bad(format!("themes.{n}.{k} must be between 0 and 1"));
                }
            }
        }
        for (n, l) in &self.layouts {
            if l.tabs.is_empty() {
                return bad(format!("layouts.{n} has no [[layouts.{n}.tab]] entry"));
            }
        }
        for h in &self.hints.rules {
            if h.regex.is_empty() {
                return bad(format!("hints rule `{}` has an empty regex", h.name));
            }
        }
        if let Some(l) = &self.leader {
            let c = Chord::parse(&l.key).map_err(|e| ConfigError::Invalid(format!("[leader] key: {e}")))?;
            if c.mods.has(Mods::LEADER) {
                return bad("[leader] key cannot itself use the `leader` modifier".into());
            }
            if l.timeout_ms == 0 {
                return bad("[leader] timeout_ms must be greater than 0".into());
            }
        } else if self.keybindings.values().chain(self.key_tables.values().flat_map(|t| t.values())).flatten().any(|c| c.to_lowercase().contains("leader")) {
            return bad("a binding uses `leader+` but no [leader] key is configured".into());
        }
        for p in &self.plugins {
            if p.name.trim().is_empty() || p.command.trim().is_empty() {
                return bad("every [[plugins]] entry needs a name and a command".into());
            }
        }
        for (n, p) in &self.profiles {
            if let Some(s) = p.scripts.iter().find(|s| s.is_empty() || s.contains(['/', '\\']) || s.ends_with(".rhai") || s.chars().any(|c| c.is_control())) {
                return bad(format!("profiles.{n}.scripts: `{s}` is not a plugin name (the file name without .rhai)"));
            }
        }
        for e in &self.launch_menu {
            if e.name.is_empty() || e.command.is_empty() {
                return bad("every [[launch_menu]] entry needs a name and a command".into());
            }
        }
        for (i, d) in self.domains.iter().enumerate() {
            d.check().map_err(ConfigError::Invalid)?;
            if self.domains[..i].iter().any(|o| o.name == d.name) {
                return bad(format!("[[domains]] name {:?} used twice", d.name));
            }
        }
        let profile_names: Vec<String> = self.profiles.keys().cloned().collect();
        triggers::validate(&self.triggers, &profile_names).map_err(ConfigError::Invalid)?;
        self.agents.check().map_err(ConfigError::Invalid)?;
        self.assistant.check().map_err(ConfigError::Invalid)?;
        self.keymap()?;
        Ok(())
    }

    /// Rewrite `old_text` (the content of a config file) so that it decodes to `self`, changing
    /// only the keys that differ from what `old_text` already says: comments, key order, spacing
    /// and every untouched line stay byte for byte identical. Use it instead of [`Config::to_toml`]
    /// when saving a configuration the user may have commented.
    pub fn to_toml_preserving(&self, old_text: &str) -> Result<String, ConfigError> {
        let named = |p: &str| PathBuf::from(p);
        let mut doc = termira_toml::Document::parse(old_text)
            .map_err(|e| ConfigError::Parse(named("<config>"), Box::new(termira_toml::LoadError::Parse(e))))?;
        let old = Config::parse(old_text).map_err(|e| ConfigError::Parse(named("<config>"), Box::new(e)))?;
        let (new_v, old_v) = (termira_toml::ToToml::to_toml(self), termira_toml::ToToml::to_toml(&old));
        apply_diff(&mut doc, &mut Vec::new(), &new_v, Some(&old_v))?;
        Ok(doc.to_string())
    }

    pub fn to_toml(&self) -> String {
        termira_toml::to_string(&termira_toml::ToToml::to_toml(self))
    }
}

// Decoding/encoding with termira-toml (no serde): field names are the TOML keys, unknown keys are
// rejected with the full path (`profiles.default.fontsize`) and a "did you mean" suggestion,
// missing keys take the struct's `Default` value.
termira_toml::toml_enum!(CursorShape { Block = "block", Beam = "beam", Underline = "underline" });
termira_toml::toml_enum!(ColorMode { Auto = "auto", Dark = "dark", Light = "light" });
termira_toml::toml_enum!(BellMode { None = "none", Visual = "visual", Urgent = "urgent", Both = "both" });
termira_toml::toml_enum!(TabBar { Auto = "auto", Always = "always", Never = "never" });
termira_toml::toml_enum!(TextEngine { Fontdue = "fontdue", Cosmic = "cosmic" });
termira_toml::toml_enum!(Renderer { Auto = "auto", Gpu = "gpu", Software = "software" });
termira_toml::toml_enum!(BadgeStyle { Tag = "tag", Watermark = "watermark" });
termira_toml::toml_enum!(PersistenceBackend { Keeper = "keeper", Mux = "mux" });
termira_toml::toml_enum!(PredictMode { Never = "never", Adaptive = "adaptive", Always = "always" });
termira_toml::toml_enum!(DomainKind { Ssh = "ssh", Tls = "tls" });
termira_toml::toml_enum!(AccessibilityMode { Auto = "auto", Always = "always", Never = "never" });
termira_toml::toml_enum!(BackgroundLayout { Center = "center", Fit = "fit", Fill = "fill", Tile = "tile" });
termira_toml::toml_enum!(ScrollbarMode { Auto = "auto", Always = "always", Never = "never" });
termira_toml::toml_enum!(PasteConfirm { Never = "never", Multiline = "multiline", Always = "always" });
termira_toml::toml_enum!(CloseOnExit { Always = "always", Clean = "clean", Never = "never" });
termira_toml::toml_enum!(StatusBarPosition { Bottom = "bottom", Top = "top" });
termira_toml::toml_enum!(PluginTerminal { None = "none", Split = "split", Tab = "tab", Float = "float" });

termira_toml::toml_struct_default!(Profile {
    font_family: String, font_size: f32, line_height: f32, cursor_shape: CursorShape, cursor_blink: bool,
    color_mode: ColorMode, dark_theme: String, light_theme: String, opacity: f32, opacity_cells: bool, minimum_contrast: f32, scrollback_lines: usize,
    shell: Option<String>, shell_args: Vec<String>, login_shell: bool, cwd: String,
    env: BTreeMap<String, String>, bell: BellMode, copy_on_select: bool, copy_rich: bool, paste_on_middle_click: bool,
    osc52_write: bool, osc52_read: bool, word_chars: String, title_template: String,
    scroll_on_output: bool, scroll_on_keystroke: bool, unfocused_dim: f32, bold_is_bright: bool,
    close_on_exit: CloseOnExit, persistent: bool, badge: String, badge_style: BadgeStyle,
    padding: f32, scrollbar: ScrollbarMode, block_gutter: f32, block_timestamps: bool, line_timestamps: bool,
    horizontal_scroll_columns: u32, ruler_column: u32, smooth_scroll: bool,
    background_image: String, background_layout: BackgroundLayout, background_opacity: f32, background_tint: f32, scripts: Vec<String>,
});
termira_toml::toml_struct_default!(Window {
    renderer: Renderer, gpu: String, text_engine: TextEngine, tab_bar: TabBar, pane_titlebars: bool, separator_width: f32, separator_color: String,
    blur: bool, borderless: bool, shader: String, ui_font_size: f32, width: u32, height: u32, tab_title_template: String,
    status_bar: StatusBar,
});
termira_toml::toml_struct_default!(StatusBar { enabled: bool, position: StatusBarPosition, left: String, right: String, refresh_ms: u32, foreground: String, background: String, on_click: BTreeMap<String, String> });
termira_toml::toml_struct_default!(Broadcast { paste_confirm: PasteConfirm, indicator: bool, stagger_ms: u32, dedupe_input: bool });
termira_toml::toml_struct_default!(Session { restore: bool, restore_cwd: bool, save_scrollback: bool, autosave_secs: u32, max_saved_lines: usize });
termira_toml::toml_struct_default!(Hints { enabled: bool, open_modifier: String, opener: String, rules: Vec<HintRule> });
termira_toml::toml_struct!(HintRule { name: String, regex: String, command: String });
termira_toml::toml_struct_default!(Quake { height: f32, width: f32, animate: bool });
termira_toml::toml_struct_default!(Scripting { enabled: bool, dir: String, timeout_ms: u32, max_operations: u32 });
termira_toml::toml_struct_default!(General { confirm_close: bool, socket: String, single_instance: bool, watch_config: bool, replay_snapshots: u32, accessibility: AccessibilityMode, file_transfer: bool, persistence: PersistenceBackend, file_transfer_password: String, share: bool, share_max_ttl_secs: u32, share_max_guests: u32, share_history_lines: u32, predict: PredictMode, roam_heartbeat_secs: u32, roam_timeout_secs: u32, mux_tls_listen: String, mux_tls_allow_clients: Vec<String> });
termira_toml::toml_struct!(Leader { key: String, timeout_ms: u32 = 1000 });
termira_toml::toml_struct!(Plugin { name: String, command: String, description: Option<String>, terminal: PluginTerminal = PluginTerminal::None });
termira_toml::toml_struct!(LaunchEntry {
    name: String, command: String, cwd: Option<String>, profile: Option<String>, persistent: bool = false,
});
termira_toml::toml_struct!(SshDomainSpec {
    name: String, kind: DomainKind = DomainKind::Ssh, address: Option<String>, pin: Option<String>, client_cert: bool = false, accept_new: bool = false,
    host: String = String::new(), user: Option<String>, port: Option<u16>, identity_file: Option<String>, remote_command: Vec<String> = Vec::new(),
});
termira_toml::toml_struct_default!(Config {
    ssh_hosts_in_launcher: bool, leader: Option<Leader>, key_tables: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    launch_menu: Vec<LaunchEntry>, domains: Vec<SshDomainSpec>, plugins: Vec<Plugin>, general: General, window: Window, broadcast: Broadcast,
    session: Session, hints: Hints, quake: Quake, scripting: Scripting, agents: agents::Agents, assistant: assistant::Assistant,
    profiles: BTreeMap<String, Profile>, default_profile: String, themes: BTreeMap<String, Theme>, keybindings: BTreeMap<String, Vec<String>>,
    layouts: BTreeMap<String, LayoutSpec>, triggers: Vec<TriggerRule>,
});

fn is_array_of_tables(v: &termira_toml::Value) -> bool {
    matches!(v, termira_toml::Value::Array(a) if !a.is_empty() && a.iter().all(|e| matches!(e, termira_toml::Value::Table(_))))
}

/// Apply to `doc` the differences between `new` and `old` (value trees), leaf by leaf.
pub(crate) fn apply_diff(
    doc: &mut termira_toml::Document,
    path: &mut Vec<String>,
    new: &termira_toml::Value,
    old: Option<&termira_toml::Value>,
) -> Result<(), ConfigError> {
    use termira_toml::Value;
    let bad = |e: termira_toml::EditError| ConfigError::Invalid(e.to_string());
    let dotted = |p: &[String]| p.iter().map(|k| termira_toml::ser::key(k)).collect::<Vec<_>>().join(".");
    if let (Value::Table(n), Some(Value::Table(o))) = (new, old) {
        for (k, v) in n {
            path.push(k.to_string());
            apply_diff(doc, path, v, o.get(k))?;
            path.pop();
        }
        for k in o.keys().filter(|k| !n.contains_key(k)) {
            path.push(k.to_string());
            doc.remove(&dotted(path)).map_err(bad)?;
            path.pop();
        }
        return Ok(());
    }
    if old == Some(new) || (old.is_none() && matches!(new, Value::Table(t) if t.is_empty())) {
        return Ok(());
    }
    let p = dotted(path);
    let structural = |v: &Value| matches!(v, Value::Table(_)) || is_array_of_tables(v);
    if old.is_some_and(structural) || (old.is_some() && structural(new)) {
        doc.remove(&p).map_err(bad)?;
    }
    doc.set(&p, new.clone()).map_err(bad)
}

/// `$VAR` if set and absolute, else `$HOME/<fallback>`.
fn xdg(var: &str, fallback: &str) -> PathBuf {
    match std::env::var_os(var).map(PathBuf::from) {
        Some(p) if p.is_absolute() => p,
        _ => std::env::var_os("HOME").map(|h| PathBuf::from(h).join(fallback)).unwrap_or_else(|| PathBuf::from(".")),
    }
}

/// Newest modification time among the config file and its drop-ins (for live reload).
pub fn watch_stamp(path: &Path) -> Option<std::time::SystemTime> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut files = vec![path.to_path_buf(), dir.join("keybindings.toml")];
    for sub in ["profiles", "themes", "layouts"] {
        if let Ok(rd) = std::fs::read_dir(dir.join(sub)) {
            files.extend(rd.flatten().map(|e| e.path()));
        }
    }
    files.iter().filter_map(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok()).max()
}

pub fn config_dir() -> PathBuf {
    if let Ok(p) = std::env::var("TERMIRA_CONFIG_DIR") {
        return PathBuf::from(p);
    }
    xdg("XDG_CONFIG_HOME", ".config").join("termira")
}

pub fn default_path() -> PathBuf {
    if let Ok(p) = std::env::var("TERMIRA_CONFIG") {
        return PathBuf::from(p);
    }
    config_dir().join("config.toml")
}

pub fn state_dir() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state").join("termira")
}

pub fn runtime_socket(cfg: &General) -> PathBuf {
    if !cfg.socket.is_empty() {
        return PathBuf::from(&cfg.socket);
    }
    let base = std::env::var("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    base.join("termira.sock")
}

/// A fully commented starter configuration (written by `config show --effective`/`config init`).
pub const EXAMPLE_CONFIG: &str = include_str!("example.toml");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domains_are_read_and_checked() {
        let ok = "[[domains]]\nname = \"work\"\nhost = \"box.example\"\nuser = \"me\"\nport = 2222\nidentity_file = \"~/.ssh/id\"\n";
        let chk = |t: &str| Config::parse(t).map_err(|e| e.to_string()).and_then(|c| c.validate().map(|_| c).map_err(|e| e.to_string()));
        let c = chk(ok).unwrap();
        assert_eq!(c.domains.len(), 1);
        assert_eq!((c.domains[0].port, c.domains[0].remote_command.len()), (Some(2222), 0));
        for bad in [
            "host = \"-oProxyCommand=x\"",
            "host = \"a b\"",
            "host = \"a@b\"",
            "host = \"h\"\nuser = \"-x\"",
            "host = \"h\"\nport = 0",
            "host = \"h\"\nidentity_file = \"-x\"",
            "host = \"h\"\nremote_command = [\"\"]",
        ] {
            let t = format!("[[domains]]\nname = \"n\"\n{bad}\n");
            assert!(chk(&t).is_err(), "{bad}");
        }
        assert!(chk("[[domains]]\nname = \"a b\"\nhost = \"h\"\n").is_err());
        let t = chk("[[domains]]\nname = \"t\"\nkind = \"tls\"\naddress = \"box.example:7890\"\npin = \"SHA256:aa:bb\"\nclient_cert = true\n").unwrap();
        assert_eq!((t.domains[0].kind, t.domains[0].client_cert), (DomainKind::Tls, true));
        assert!(chk("[[domains]]\nname = \"t\"\nkind = \"tls\"\n").is_err());
        assert!(chk("[[domains]]\nname = \"t\"\nkind = \"tls\"\naddress = \"nocolon\"\n").is_err());
        assert!(chk("[[domains]]\nname = \"t\"\nkind = \"tls\"\naddress = \"h:1\"\npin = \"zz zz\"\n").is_err());
        assert!(chk(&format!("{ok}{ok}")).is_err());
    }

    #[test]
    fn defaults_validate() {
        Config::default().validate().unwrap();
    }

    #[test]
    fn example_parses_and_validates() {
        let c = crate::migrate::load_str(EXAMPLE_CONFIG).unwrap().config;
        c.validate().unwrap();
        assert!(c.layouts.contains_key("dev"));
    }

    #[test]
    fn roundtrip() {
        let c = Config::default();
        let again = Config::parse(&c.to_toml()).unwrap();
        assert_eq!(c, again);
    }

    #[test]
    fn unknown_key_rejected() {
        let e = Config::parse("[window]\nsepartor_width = 3\n").unwrap_err();
        assert!(e.to_string().contains("separtor_width"), "{e}");
    }

    #[test]
    fn unknown_key_error_has_full_path_and_suggestion() {
        let e = Config::parse("[profiles.default]\nfontsize = 3\n").unwrap_err();
        let s = e.to_string();
        assert!(s.contains("profiles.default.fontsize"), "{s}");
        assert!(s.contains("`font_size`"), "{s}");
        assert!(s.contains("ligne 2") || s.contains("line 2"), "{s}");
    }

    #[test]
    fn wrong_type_error_has_path() {
        let e = Config::parse("[profiles.default]\nfont_size = \"big\"\n").unwrap_err();
        assert!(e.to_string().contains("profiles.default.font_size"), "{e}");
    }

    #[test]
    fn bad_enum_value_is_suggested() {
        let e = Config::parse("[window]\nrenderer = \"gpuu\"\n").unwrap_err();
        assert!(e.to_string().contains("\"gpu\""), "{e}");
    }

    #[test]
    fn saving_preserves_comments_and_untouched_lines() {
        let old = "# my config\n\n[window]\nrenderer = \"auto\"  # keep me\nseparator_width = 2.0\n\n[general]\n# ask first\nconfirm_close = true\n";
        let mut c = Config::parse(old).unwrap();
        c.window.renderer = Renderer::Gpu;
        c.profiles.get_mut("default").unwrap().font_size = 14.0;
        let out = c.to_toml_preserving(old).unwrap();
        assert!(out.starts_with("# my config\n\n[window]\nrenderer = \"gpu\"   # keep me\nseparator_width = 2.0\n"), "the comment keeps its column: {out}");
        assert!(out.contains("# ask first\nconfirm_close = true\n"), "{out}");
        assert!(out.contains("[profiles.default]\nfont_size = 14.0\n"), "{out}");
        assert_eq!(Config::parse(&out).unwrap(), c);
    }

    #[test]
    fn saving_unchanged_config_is_identity() {
        // `version` belongs to the loader, not to `Config`.
        let text = EXAMPLE_CONFIG.replacen("version = 2\n", "", 1);
        let c = Config::parse(&text).unwrap();
        assert_eq!(c.to_toml_preserving(&text).unwrap(), text);
    }

    #[test]
    fn saving_removed_and_array_of_tables_changes() {
        let old = "[profiles.default]\ndark_theme = \"nord\"  # c\n\n[[launch_menu]]\nname = \"a\"\ncommand = \"ls\"\n";
        let mut c = Config::parse(old).unwrap();
        c.profiles.get_mut("default").unwrap().dark_theme = "default-dark".into();
        c.launch_menu.push(LaunchEntry { name: "b".into(), command: "top".into(), cwd: None, profile: None, persistent: false });
        let out = c.to_toml_preserving(old).unwrap();
        assert!(!out.contains("nord"), "{out}");
        assert_eq!(Config::parse(&out).unwrap(), c);
    }

    #[test]
    fn bad_profile_values() {
        let c = Config::parse("[profiles.default]\nopacity = 2.0\n").unwrap();
        assert!(c.validate().is_err());
        let c = Config::parse("[profiles.default]\ntheme = \"nope\"\n").unwrap();
        assert!(c.validate().is_err());
    }

    #[test]
    fn theme_follows_mode() {
        let c = Config::default();
        let p = c.profile(None).clone();
        let d = c.resolve_theme(&p, true);
        let l = c.resolve_theme(&p, false);
        assert_ne!(d.background, l.background);
    }
}
