//! Application state: shared types (events, panes, mouse), construction, theme, font and layout.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use termira_cli::Cli;
use termira_config::keys::KeyMap;
use termira_config::{Config, Profile, Theme};
use termira_ipc::{BroadcastMode, Request, Response, SpawnOpts};
use termira_layout::{Rect, Separator, Workspace};
use termira_term::hints::{Detector, Hint};
use termira_term::search::{Match, SearchOptions};
use termira_term::session::{PaneEvent, Session, ThemeColors};
use winit::keyboard::ModifiersState;
use winit::event_loop::EventLoopProxy;
use winit::window::Window;

use crate::clipboard::Clipboard;

/// One clipboard handle for the whole process: every window shares it, so a copy in window 1
/// reaches window 2 even on the internal fallback, and the backend is detected once.
pub(crate) fn shared_clipboard() -> std::sync::Arc<Clipboard> {
    static CLIP: std::sync::OnceLock<std::sync::Arc<Clipboard>> = std::sync::OnceLock::new();
    CLIP.get_or_init(|| std::sync::Arc::new(Clipboard::default())).clone()
}
use crate::render::{Frame, Painter, Px};
use crate::ui::{Chrome, Hit, Overlay};

/// Size of each window's pane-identifier range.
pub const ID_SLICE: u64 = 1_000_000;

pub enum UserEvent {
    Pane(u64, PaneEvent),
    Ipc(Request, mpsc::Sender<Response>),
    ConfigChanged,
    /// tmux control-mode event.
    Tmux(termira_tmux::parser::Event),
    /// Answer (or error) of the optional assistant, for the pane that asked.
    Assistant(u64, Result<String, String>),
    /// A mux connection changed state (share request, guests, reconnection).
    Mux,
    /// Files or text dropped on a window (Wayland drop target, see `dnd.rs`): the window's surface, the position in surface
    /// coordinates, and the text to paste (quoted paths).
    FileDrop { surface: u32, x: f64, y: f64, text: String },
    /// A git branch was read in the background (`{git_branch}`): redraw if it changed.
    Git,
}

/// A line kept by a `capture` trigger.
#[derive(Debug, Clone, PartialEq)]
pub struct Captured {
    pub pane: u64,
    pub rule: String,
    pub line: String,
}

/// Captured lines kept in memory.
pub const MAX_CAPTURED: usize = 500;

pub struct SearchState {
    pub query: String,
    pub opts: SearchOptions,
    pub matches: Vec<Match>,
    pub current: usize,
    pub error: Option<String>,
}

pub struct PaneState {
    pub session: Session,
    /// Remote mux pane: speculative echo and state of the link (connected / reconnecting).
    pub remote: Option<std::sync::Arc<super::mux_pane::PaneLink>>,
    /// Temporary files of the shell integration (removed when the pane goes away).
    #[allow(dead_code)] // kept for its Drop (cleanup of temporary files)
    pub shell_plan: Option<termira_shell::SpawnPlan>,
    pub title: String,
    pub custom_title: Option<String>,
    pub group: Option<String>,
    pub profile: String,
    pub readonly: bool,
    pub search: Option<SearchState>,
    pub bell_until: Option<Instant>,
    pub exited: Option<Option<i32>>,
    pub hints: Vec<Hint>,
    pub hints_stale: bool,
    pub cols: u16,
    pub rows: u16,
    /// Something happened while the tab was in the background.
    pub noticed: bool,
    /// Badge set by a script plugin (`set_badge`), replacing the profile badge.
    pub plugin_badge: Option<String>,
    /// Last command block already delivered to the script plugins.
    pub script_done: Option<termira_blocks::BlockId>,
    /// What the script plugins already know of this pane (directory, ssh, output lines) and the plugins attached to it.
    pub script: super::scripting::ScriptPane,
    /// Bookmarks, labels and notes of command blocks.
    pub block_book: termira_blocks::BlockBook,
    /// Block selected by navigation.
    pub block_sel: Option<termira_blocks::BlockId>,
    /// Screen snapshots (Instant Replay), oldest to newest: (time in ms, lines).
    pub replay: std::collections::VecDeque<(u64, Vec<String>)>,
    pub replay_last: Option<Instant>,
    /// Last block whose end has already been notified.
    pub done_notified: Option<termira_blocks::BlockId>,
    /// Profile from the `[[auto_profile]]` rules (overrides included); `None` = the requested profile.
    pub auto_profile: Option<termira_config::Profile>,
    /// Labels of the rules that produced `auto_profile`.
    pub auto_matched: Vec<String>,
    /// Last evaluated context (directory, command line, minute when a rule uses the clock) and time of the evaluation.
    pub auto_seen: Option<(String, String, u64)>,
    pub auto_checked: Option<Instant>,
    /// An evaluation was skipped (too close together): redo it as soon as possible.
    pub auto_pending: bool,
    /// No-wrap view: the grid is `horizontal_scroll_columns` (profile) wide and the pane shows a window of it.
    pub hscroll: bool,
    /// First visible column of the no-wrap view.
    pub hoff: u16,
    /// Cursor column at the last frame: the view follows the cursor when it moves, not when the user scrolled away.
    pub hcur: u16,
    /// Rows taken by the VT320 status line (0 or 1), already deducted from `rows`.
    pub status_rows: u16,
    /// How the pane was started (for `respawn-pane`).
    pub req: SpawnReq,
}

#[derive(Default, Clone)]
pub struct SpawnReq {
    pub profile: Option<String>,
    pub cwd: Option<PathBuf>,
    pub argv: Option<Vec<String>>,
    pub title: Option<String>,
    pub group: Option<String>,
    pub send: Option<String>,
    pub restore_text: Option<String>,
    pub readonly: bool,
    /// Name of an existing keeper to re-attach.
    pub keeper: Option<String>,
    /// Force persistence on/off (default: the profile's setting).
    pub persistent: Option<bool>,
    /// Serial port to display instead of a shell (serial connection).
    pub serial: Option<termira_conn::model::SerialSpec>,
    /// Mirrored tmux pane (control mode).
    pub tmux: Option<super::tmux::TmuxLink>,
    /// Remote mux domain (`[[domains]]`) the pane lives in, through the system `ssh`.
    pub domain: Option<String>,
    /// Pane of the daemon's tab/split tree to attach (restore with `general.persistence = "mux"`).
    pub mux_attach: Option<u64>,
}

impl From<&SpawnOpts> for SpawnReq {
    fn from(o: &SpawnOpts) -> SpawnReq {
        SpawnReq {
            profile: o.profile.clone(),
            cwd: o.cwd.as_ref().map(|c| expand_tilde(c)),
            argv: o.command.as_ref().map(|c| vec!["sh".into(), "-c".into(), c.clone()]),
            title: o.title.clone(),
            group: o.group.clone(),
            ..Default::default()
        }
    }
}

pub fn expand_tilde(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/")
        && let Some(h) = std::env::var_os("HOME") {
            return PathBuf::from(h).join(rest);
        }
    if p == "~"
        && let Some(h) = std::env::var_os("HOME") {
            return PathBuf::from(h);
        }
    PathBuf::from(p)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DragKind {
    None,
    Select(u64),
    TabMove(usize),
    Separator(usize),
    PaneMove(u64),
    Scrollbar(u64),
    /// Slider of the settings window (its track is in the window's state).
    Slider,
}

/// Where a pane dragged by its title bar would land.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DropTarget {
    /// Centre of another pane: the two panes swap places.
    Swap(u64),
    /// Edge of another pane: it is split there (orientation, before = left or top) and the dragged pane takes the new half.
    Split(u64, termira_layout::Orientation, bool),
    /// A tab of the tab bar: the pane joins that tab.
    Tab(usize),
    /// The `+` button: the pane gets a tab of its own.
    NewTab,
    /// Outside the window: another window of termira under the pointer, otherwise a new window.
    Outside,
}

/// What was dropped outside the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dragged {
    Pane(u64),
    Tab(usize),
}

/// A pane or tab released outside its window; `screen` is the pointer on the screen when the platform tells window
/// positions (X11, macOS); Wayland does not, so the drop then always gives a new window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DropOut {
    pub what: Dragged,
    pub screen: Option<(f64, f64)>,
}

pub struct MouseState {
    pub pos: (f32, f32),
    pub left_down: bool,
    pub drag: DragKind,
    /// Where the left button was pressed: a pane or tab drag acts only once the pointer has left it by a few pixels.
    pub press_pos: (f32, f32),
    pub last_click: Option<(Instant, u64, usize, usize, u8)>,
    pub hover_hint: Option<(u64, usize)>,
    pub wheel_accum: f32,
    /// Fraction of a column left over by horizontal wheel scrolling.
    pub hwheel_accum: f32,
}

pub struct App {
    pub cli: Cli,
    /// Window index in the process (0 = the first); its panes have identifiers in the range `index * ID_SLICE`.
    pub window_index: u64,
    /// Window requested by the `new-window` action: the main loop creates it (optional working directory).
    pub new_window_request: Option<Option<PathBuf>>,
    /// Tab to move into a new window (`detach-tab` action): the main loop extracts it and hands it to a new window.
    pub detach_request: bool,
    /// Pane to move into the next (`true`) or previous window (`move-pane-to-next-window` / `-prev-window`): the main loop hands it over.
    pub pane_window_request: Option<(u64, bool)>,
    /// Pane or tab dropped outside the window with the mouse, for the main loop.
    pub drop_out: Option<DropOut>,
    /// Landing place of the pane being dragged, drawn during the drag.
    pub drop_target: Option<DropTarget>,
    /// Number of windows open in this process (kept up to date by the main loop; the context menu offers the window moves when > 1).
    pub open_windows: usize,
    /// Tab and panes received from another window, to adopt at its startup instead of opening a shell.
    pub adopt: Option<(termira_layout::Tab, HashMap<u64, PaneState>)>,
    /// Window saved by the last run (`general.persistence = "mux"`) that this window restores instead of opening a shell.
    pub pending_restore: Option<crate::session_file::SavedSession>,
    pub proxy: EventLoopProxy<UserEvent>,
    pub cfg: Config,
    pub cfg_path: PathBuf,
    pub keymap: KeyMap,
    pub detector: Detector,
    pub window: Option<Arc<Window>>,
    pub surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
    pub frame: Frame,
    pub painter: Option<Painter>,
    /// Damage tracking of the software renderer: pixels and row fingerprints of each pane (`render::RowCache`).
    pub row_caches: HashMap<u64, crate::render::RowCache>,
    pub scale: f32,
    pub ws: Workspace,
    pub panes: HashMap<u64, PaneState>,
    pub prefers_dark: bool,
    pub font_delta: f32,
    pub mods: ModifiersState,
    pub mouse: MouseState,
    pub overlay: Overlay,
    pub broadcast: BroadcastMode,
    pub hits: Vec<(Px, Hit)>,
    pub clip: std::sync::Arc<Clipboard>,
    pub chrome: Chrome,
    /// Decoded and composed background image (`background_image` of the profile).
    pub bg_cache: crate::render::BgCache,
    pub blink_on: bool,
    pub last_blink: Instant,
    pub last_autosave: Instant,
    pub fullscreen: bool,
    pub quit: bool,
    pub tab_bar_forced: Option<bool>,
    /// `toggle-status-bar`: shown or hidden against `window.status_bar.enabled` until the next reload changes that key.
    pub status_forced: Option<bool>,
    /// Text given by `msg set-status` or a script, per side; `None` = the template of the configuration. Kept across reloads.
    pub status_set: (Option<String>, Option<String>),
    /// Rectangle of the status bar (empty when hidden).
    pub status_area: Px,
    /// Text last drawn in the status bar (left, right): screen readers are told when it changes.
    pub status_shown: (String, String),
    /// Local minute last shown by a template using `{time}` / `{date}` (redraw when it changes).
    pub clock_minute: u64,
    pub titlebars: bool,
    pub socket_path: PathBuf,
    pub pane_boxes: HashMap<u64, (Px, Px)>,
    pub separators: Vec<(Separator, Px)>,
    pub tab_area: Px,
    pub body_area: Px,
    pub last_text_sent: Option<(String, Instant)>,
    /// Preedit string of the input method being composed (shown at the cursor of the focused pane).
    pub preedit: Option<crate::ime::Preedit>,
    pub redraw: bool,
    pub focused: bool,
    /// Join-request prompts of the shared session: whether this window is the one that shows them, and the answers given here that
    /// the other windows must forget (see `Multi::share_sync`).
    #[cfg(unix)]
    pub share_sync: super::sharing::ShareSync,
    pub window_title: Option<String>,
    pub started: bool,
    /// In-process script plugins (`[scripting]`), created at start-up.
    pub scripts: Option<termira_plugin::Runtime>,
    /// When a script plugin last showed a toast (rate limit).
    pub script_toast_at: Option<Instant>,
    /// Window-level state of the script events (known panes, focus, output-line budget).
    pub script_watch: super::scripting::ScriptWatch,
    /// Git branches of the pane directories, read on a background thread (`{git_branch}` of the templates).
    pub git: std::cell::RefCell<crate::git_head::GitBranches>,
    /// Fixed clock for the tests of `{time}` / `{date}` (milliseconds since the epoch); `None` = the real clock.
    pub clock_ms: Option<u64>,
    pub overlay_hits_from: usize,
    /// Engine for the `[[triggers]]` rules.
    pub triggers: super::triggers::TriggerEngine,
    /// `[[auto_profile]]` rules from the configuration.
    pub auto_rules: Vec<termira_config::auto_profile::AutoProfile>,
    /// Minute (since the epoch) of the last clock check of the `[[auto_profile]]` rules that use `days` or `hours`.
    pub auto_minute: u64,
    /// Agent tracking (opt-in).
    pub agents: super::agents::AgentTracker,
    /// `block-toggle-gutter`, `block-toggle-times`, `toggle-line-times`, `toggle-scrollbar`: what the window shows instead of
    /// each pane's profile, until the configuration is reloaded (`None` = the profile decides).
    pub gutter_forced: Option<bool>,
    pub times_forced: Option<bool>,
    pub line_times_forced: Option<bool>,
    pub scrollbar_forced: Option<termira_config::ScrollbarMode>,
    /// Gutter strip of each pane (empty when it is turned off).
    pub gutter_boxes: HashMap<u64, Px>,
    /// Setting currently being edited in the preferences.
    pub pref_key: Option<String>,
    /// Configuration from before a setting preview.
    pub pref_backup: Option<termira_config::Config>,
    /// Settings window put aside while one of its lists or prompts is open: it comes back when they close.
    pub settings_saved: Option<Box<crate::ui::SettingsState>>,
    /// Page (by title) the settings window opens on next time it is rebuilt: a profile or theme just created.
    pub settings_goto: Option<String>,
    /// Monospace font families installed (settings window), read once.
    pub mono_fonts: Option<Vec<String>>,
    /// Action whose shortcuts are being edited.
    pub shortcut_action: Option<termira_config::keys::Action>,
    /// Fixed agent sidebar (`toggle-agent-sidebar` action, `agents.sidebar` setting).
    pub sidebar_on: bool,
    pub sidebar_area: Px,
    /// Where an agent started from the context menu opens.
    pub agent_place: termira_agent::launch::Place,
    /// The first-run wizard waits for a pane to exist before opening.
    pub wizard_pending: bool,
    /// Smooth scrolling in progress: (pane, lines left to scroll) and time of the last step.
    pub smooth: Option<(u64, i32)>,
    pub smooth_last: Instant,
    /// AT-SPI server (screen readers), started according to `general.accessibility`.
    pub a11y: Option<termira_a11y::server::Handle>,
    /// Next attempt to start the AT-SPI server, and last publication.
    pub a11y_next: Instant,
    pub a11y_last: Instant,
    /// Next refresh of the agents sidebar (its elapsed times), at most once a second.
    pub agents_sidebar_next: Instant,
    /// Last IME cursor area sent to the input method (sent again only when it moves).
    pub ime_area: Option<(i32, i32, i32, i32)>,
    /// Last snapshot published (paused panes, OSC 200, keep their old content).
    pub a11y_prev: termira_a11y::atspi::Snapshot,
    /// File-transfer sessions (OSC 5113), one per pane, and pending approval requests.
    pub xfers: std::collections::HashMap<u64, termira_xfer::Transfer>,
    /// Connection to the multiplexer daemon (`general.persistence = "mux"`), opened at the first persistent pane.
    pub mux: Option<std::sync::Arc<super::mux_pane::MuxHub>>,
    /// Connections to remote mux domains, by domain name.
    pub mux_domains: std::collections::HashMap<String, std::sync::Arc<super::mux_pane::MuxHub>>,
    /// The daemon session mirroring this window's tabs and splits (`general.persistence = "mux"`).
    pub mux_tree: Option<super::mux_tree::MuxTree>,
    pub xfer_asks: std::collections::VecDeque<(u64, String)>,
    /// Attached tmux session (control mode).
    pub tmux: Option<super::tmux::TmuxClient>,
    pub leader_until: Option<Instant>,
    /// Deadline of the implicit table of a chained shortcut (`ctrl+a>c`): once this delay passes without the next key, leave it.
    pub chain_until: Option<Instant>,
    /// Origin of the image-animation clock (Kitty graphics protocol).
    pub gfx_epoch: Instant,
    /// "Passthrough" mode: every key goes to the pane's program, except the one that leaves the mode.
    pub passthrough: bool,
    pub table_stack: Vec<String>,
    pub clip_history: std::collections::VecDeque<String>,
    /// Lines kept by `capture` triggers (oldest first).
    pub captured: std::collections::VecDeque<Captured>,
    pub last_ui_click: Option<(Instant, Hit)>,
    pub last_tab: Option<usize>,
    #[cfg(feature = "gpu")]
    pub gpu: Option<crate::gpu::Gpu>,
    /// Wayland blur (`ext-background-effect-v1`): `None` not tried yet, `Some(None)` unavailable.
    #[cfg(all(unix, not(target_os = "macos")))]
    pub blur: Option<Option<crate::blur::Blur>>,
    /// CPU renderer on Wayland: our own `ARGB8888` presentation (softbuffer has no alpha there); `surface` stays `None` then.
    #[cfg(target_os = "linux")]
    pub shm: Option<crate::shm::ShmPresenter>,
    /// Protocol identifier of the window's Wayland surface (to route drops), `None` elsewhere.
    pub wl_surface: Option<u32>,
}

pub fn prefers_dark_from(window: &Window) -> bool {
    match window.theme() {
        Some(winit::window::Theme::Light) => false,
        Some(winit::window::Theme::Dark) => true,
        None => std::env::var("GTK_THEME").map(|t| !t.to_lowercase().contains("light")).unwrap_or(true),
    }
}

impl App {
    pub fn new(cli: Cli, proxy: EventLoopProxy<UserEvent>, cfg: Config, cfg_path: PathBuf) -> App {
        Self::new_indexed(cli, proxy, cfg, cfg_path, 0)
    }

    /// Window of index `window_index` (see [`ID_SLICE`]).
    pub fn new_indexed(cli: Cli, proxy: EventLoopProxy<UserEvent>, cfg: Config, cfg_path: PathBuf, window_index: u64) -> App {
        let keymap = cfg.keymap().unwrap_or_else(|_| KeyMap::defaults());
        let rules: Vec<(String, String)> = cfg.hints.rules.iter().map(|r| (r.name.clone(), r.regex.clone())).collect();
        let detector = Detector::new(&rules).unwrap_or_default();
        let theme = cfg.resolve_theme(cfg.profile(None), true);
        let cfg_sidebar_on = cfg.agents.enabled && cfg.agents.sidebar;
        let socket_path = cli.socket.clone().unwrap_or_else(|| termira_config::runtime_socket(&cfg.general));
        let git_proxy = proxy.clone();
        let git = std::cell::RefCell::new(crate::git_head::GitBranches::new(move || {
            let _ = git_proxy.send_event(UserEvent::Git);
        }));
        let pending_restore = if window_index != 0 && cfg.general.persistence == termira_config::PersistenceBackend::Mux { Self::mux_tree_take_pending() } else { None };
        App {
            window_index,
            new_window_request: None,
            detach_request: false,
            pane_window_request: None,
            drop_out: None,
            drop_target: None,
            open_windows: 1,
            adopt: None,
            pending_restore,
            window_title: cli.title.clone(),
            tab_bar_forced: None,
            status_forced: None,
            status_set: (None, None),
            status_area: Px::new(0, 0, 0, 0),
            status_shown: Default::default(),
            clock_minute: 0,
            titlebars: cfg.window.pane_titlebars,
            cli,
            proxy,
            chrome: Chrome::from_theme(&theme),
            bg_cache: Default::default(),
            keymap,
            detector,
            cfg,
            cfg_path,
            window: None,
            surface: None,
            frame: Frame::new(1, 1),
            painter: None,
            row_caches: HashMap::new(),
            scale: 1.0,
            ws: Workspace::empty(),
            panes: HashMap::new(),
            prefers_dark: true,
            font_delta: 0.0,
            mods: ModifiersState::empty(),
            mouse: MouseState { pos: (0.0, 0.0), left_down: false, drag: DragKind::None, press_pos: (0.0, 0.0), last_click: None, hover_hint: None, wheel_accum: 0.0, hwheel_accum: 0.0 },
            overlay: Overlay::None,
            broadcast: BroadcastMode::Off,
            hits: Vec::new(),
            clip: shared_clipboard(),
            blink_on: true,
            last_blink: Instant::now(),
            last_autosave: Instant::now(),
            fullscreen: false,
            quit: false,
            socket_path,
            pane_boxes: HashMap::new(),
            separators: Vec::new(),
            tab_area: Px::new(0, 0, 0, 0),
            body_area: Px::new(0, 0, 1, 1),
            last_text_sent: None,
            preedit: None,
            redraw: true,
            focused: true,
            #[cfg(unix)]
            share_sync: Default::default(),
            started: false,
            scripts: None,
            script_toast_at: None,
            script_watch: Default::default(),
            git,
            clock_ms: None,
            overlay_hits_from: 0,
            triggers: Default::default(),
            auto_rules: Vec::new(),
            auto_minute: 0,
            agents: Default::default(),
            gutter_forced: None,
            times_forced: None,
            line_times_forced: None,
            scrollbar_forced: None,
            gutter_boxes: HashMap::new(),
            pref_key: None,
            pref_backup: None,
            settings_saved: None,
            settings_goto: None,
            mono_fonts: None,
            shortcut_action: None,
            sidebar_on: cfg_sidebar_on,
            agent_place: Default::default(),
            sidebar_area: Px::new(0, 0, 0, 0),
            wizard_pending: false,
            smooth: None,
            smooth_last: Instant::now(),
            a11y: None,
            a11y_next: Instant::now(),
            agents_sidebar_next: Instant::now(),
            ime_area: None,
            a11y_last: Instant::now(),
            a11y_prev: Default::default(),
            xfers: std::collections::HashMap::new(),
            mux: None,
            mux_domains: Default::default(),
            mux_tree: None,
            xfer_asks: std::collections::VecDeque::new(),
            tmux: None,
            leader_until: None,
            chain_until: None,
            gfx_epoch: Instant::now(),
            passthrough: false,
            table_stack: Vec::new(),
            clip_history: std::collections::VecDeque::new(),
            captured: std::collections::VecDeque::new(),
            last_ui_click: None,
            last_tab: None,
            #[cfg(feature = "gpu")]
            gpu: None,
            #[cfg(all(unix, not(target_os = "macos")))]
            blur: None,
            #[cfg(target_os = "linux")]
            shm: None,
            wl_surface: None,
        }
    }

    // ---- small helpers -----------------------------------------------------------------

    pub fn request_redraw(&mut self) {
        self.redraw = true;
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    /// Transient message. Never overwrites an interactive overlay (palette, prompt, confirmation, search…):
    /// a configuration reload, for example, must not dismiss what the user is in the middle of doing.
    pub fn toast(&mut self, text: impl Into<String>) {
        if !matches!(self.overlay, Overlay::None | Overlay::Message { .. }) {
            return;
        }
        self.overlay = Overlay::Message { text: text.into(), until: Instant::now() + Duration::from_secs(3) };
        self.request_redraw();
    }

    pub fn focused_id(&self) -> Option<u64> {
        self.ws.tabs.get(self.ws.active).map(|t| t.focus)
    }

    pub fn focused_pane(&self) -> Option<&PaneState> {
        self.focused_id().and_then(|i| self.panes.get(&i))
    }

    /// Effective profile of a pane: the one from the `[[auto_profile]]` rules if there is one, otherwise the requested profile.
    pub fn profile_of(&self, id: u64) -> Profile {
        match self.panes.get(&id) {
            Some(p) => p.auto_profile.clone().unwrap_or_else(|| self.cfg.profile(Some(&p.profile)).clone()),
            None => self.cfg.profile(None).clone(),
        }
    }

    /// Profile of pane `id` without a copy (the automatic profile when a rule applies; the default one for an unknown pane).
    pub fn profile_ref(&self, id: u64) -> &Profile {
        match self.panes.get(&id) {
            Some(p) => p.auto_profile.as_ref().unwrap_or_else(|| self.cfg.profile(Some(&p.profile))),
            None => self.cfg.profile(None),
        }
    }

    /// Padding around the grid of pane `id`, in pixels.
    pub fn pane_padding(&self, id: u64) -> i32 {
        self.profile_ref(id).padding.round() as i32
    }

    /// Width of the command-block gutter of pane `id` (0 = none).
    pub fn gutter_width(&self, id: u64) -> i32 {
        let w = self.profile_ref(id).block_gutter;
        match self.gutter_forced {
            Some(false) => 0,
            Some(true) if w <= 0.0 => 5,
            _ => (w.round() as i32).clamp(0, 40),
        }
    }

    pub fn block_times_shown(&self, id: u64) -> bool {
        self.times_forced.unwrap_or(self.profile_ref(id).block_timestamps)
    }

    pub fn line_times_shown(&self, id: u64) -> bool {
        self.line_times_forced.unwrap_or(self.profile_ref(id).line_timestamps)
    }

    pub fn scrollbar_mode(&self, id: u64) -> termira_config::ScrollbarMode {
        self.scrollbar_forced.unwrap_or(self.profile_ref(id).scrollbar)
    }

    pub fn theme_for(&self, p: &Profile) -> Theme {
        self.cfg.resolve_theme(p, self.prefers_dark)
    }

    pub fn current_theme(&self) -> Theme {
        let p = self.focused_id().map(|i| self.profile_of(i)).unwrap_or_else(|| self.cfg.profile(None).clone());
        self.theme_for(&p)
    }

    pub(super) fn theme_colors(t: &Theme) -> ThemeColors {
        let mut pal = [[0u8; 3]; 16];
        for (i, c) in t.palette.iter().take(16).enumerate() {
            pal[i] = [c.0, c.1, c.2];
        }
        ThemeColors { fg: [t.foreground.0, t.foreground.1, t.foreground.2], bg: [t.background.0, t.background.1, t.background.2], cursor: [t.cursor.0, t.cursor.1, t.cursor.2], palette: pal }
    }

    pub fn refresh_theme(&mut self) {
        let ids: Vec<u64> = self.panes.keys().copied().collect();
        for id in ids {
            let p = self.profile_of(id);
            let t = self.theme_for(&p);
            if let Some(ps) = self.panes.get(&id) {
                ps.session.set_colors(Self::theme_colors(&t));
            }
        }
        self.chrome = Chrome::from_theme(&self.current_theme());
        // macOS: the title bar takes the theme's background (see `apply_translucency`).
        #[cfg(target_os = "macos")]
        self.apply_translucency();
    }

    pub fn font_pt(&self) -> f32 {
        let p = self.focused_id().map(|i| self.profile_of(i)).unwrap_or_else(|| self.cfg.profile(None).clone());
        (p.font_size + self.font_delta).clamp(4.0, 120.0)
    }

    pub fn apply_font(&mut self) {
        let pt = self.font_pt();
        let (ui, scale, fam, lh) = {
            let p = self.focused_id().map(|i| self.profile_of(i)).unwrap_or_else(|| self.cfg.profile(None).clone());
            (self.cfg.window.ui_font_size, self.scale, p.font_family.clone(), p.line_height)
        };
        let fam = self.cli.font.clone().unwrap_or(fam);
        if let Some(p) = &mut self.painter {
            p.line_height = lh;
            if let Err(e) = p.set_family(&fam) {
                eprintln!("termira: {e}");
            }
            p.set_sizes(pt, ui, scale);
        }
        self.layout();
    }

    // ---- layout ------------------------------------------------------------------------

    pub fn tab_bar_visible(&self) -> bool {
        self.tab_bar_forced.unwrap_or(match self.cfg.window.tab_bar {
            termira_config::TabBar::Always => true,
            termira_config::TabBar::Never => false,
            termira_config::TabBar::Auto => self.ws.tabs.len() > 1,
        })
    }

    /// Recompute pane rectangles and resize terminals.
    pub fn layout(&mut self) {
        let Some(painter) = &self.painter else { return };
        let (w, h) = (self.frame.w as i32, self.frame.h as i32);
        let tb_h = if self.tab_bar_visible() { crate::ui::tab_bar_height(painter) } else { 0 };
        let title_h = if self.titlebars { crate::ui::pane_title_height(painter) } else { 0 };
        let sep = self.cfg.window.separator_width.round().max(1.0);
        let (cw, ch) = (painter.cw as i32, painter.ch as i32);
        self.tab_area = Px::new(0, 0, w, tb_h);
        // Status bar: the whole width, at the bottom, or at the top under the tab bar.
        let sb_h = if self.status_bar_visible() { crate::ui::tab_bar_height(painter).min((h - tb_h - 1).max(0)) } else { 0 };
        let top = self.cfg.window.status_bar.position == termira_config::StatusBarPosition::Top;
        self.status_area = match (sb_h, top) {
            (0, _) => Px::new(0, 0, 0, 0),
            (_, true) => Px::new(0, tb_h, w, sb_h),
            (_, false) => Px::new(0, h - sb_h, w, sb_h),
        };
        let tb_h = if top { tb_h + sb_h } else { tb_h };
        let h = if top { h } else { h - sb_h };
        // Agent sidebar: taken from the right of the body.
        let sw = if self.sidebar_on && self.cfg.agents.enabled { (painter.ui_cw as i32 * 30).clamp(120, (w / 3).max(120)) } else { 0 };
        self.sidebar_area = if sw > 0 { Px::new(w - sw, tb_h, sw, (h - tb_h).max(1)) } else { Px::new(0, 0, 0, 0) };
        let w = w - sw;
        self.body_area = Px::new(0, tb_h, w, (h - tb_h).max(1));
        self.pane_boxes.clear();
        self.gutter_boxes.clear();
        self.separators.clear();
        if let Some(t) = self.ws.tabs.get(self.ws.active) {
            for id in t.panes() {
                if let Some(p) = self.panes.get_mut(&id) {
                    p.noticed = false;
                }
            }
        }
        let Some(tab) = self.ws.tabs.get(self.ws.active) else { return };
        let area = Rect::new(0.0, tb_h as f32, w as f32, (h - tb_h).max(1) as f32);
        let single = tab.root.count() == 1 || tab.zoomed.is_some();
        for (id, r) in tab.rects(area, sep) {
            let full = Px::new(r.x.round() as i32, r.y.round() as i32, r.w.round() as i32, r.h.round() as i32);
            let th = if self.titlebars && !(single && self.cfg.window.tab_bar == termira_config::TabBar::Never && !self.cfg.window.pane_titlebars) { title_h } else { 0 };
            let th = if single && tab.zoomed.is_none() && self.ws.tabs.len() == 1 && tab.root.count() == 1 { 0 } else { th };
            let title = Px::new(full.x, full.y, full.w, th);
            let mut content = Px::new(full.x, full.y + th, full.w, (full.h - th).max(1));
            // Block gutter strip, taken from the left of the content: the rest (grid, mouse, images) follows it.
            let g = self.gutter_width(id);
            if g > 0 && content.w > g * 8 {
                self.gutter_boxes.insert(id, Px::new(content.x, content.y, g, content.h));
                content = Px::new(content.x + g, content.y, content.w - g, content.h);
            }
            self.pane_boxes.insert(id, (title, content));
        }
        for s in tab.separators(area, sep) {
            let r = Px::new(s.rect.x.round() as i32, s.rect.y.round() as i32, s.rect.w.round() as i32, s.rect.h.round() as i32);
            self.separators.push((s, r));
        }
        // Resize terminals to their content area.
        let boxes: Vec<(u64, Px)> = self.pane_boxes.iter().map(|(k, v)| (*k, v.1)).collect();
        self.tmux_client_size();
        for (id, content) in boxes {
            // A tmux pane has the size tmux decided, not that of our rectangle.
            if self.tmux_pane_of(id).is_some() {
                continue;
            }
            let pad = self.pane_padding(id);
            let vis_cols = ((content.w - pad * 2) / cw).max(2) as u16;
            let mut rows = ((content.h - pad * 2) / ch).max(1) as u16;
            let virtual_cols = self.profile_ref(id).horizontal_scroll_columns.clamp(20, 2000) as u16;
            if let Some(p) = self.panes.get_mut(&id) {
                // VT320 status line: one row is taken from the bottom of the pane while the host owns it.
                let status = u16::from(rows > 1 && p.session.term().status_kind() == 2);
                p.status_rows = status;
                rows -= status;
                let cols = if p.hscroll { vis_cols.max(virtual_cols) } else { vis_cols };
                p.hoff = p.hoff.min(cols - vis_cols);
                if p.cols != cols || p.rows != rows {
                    p.cols = cols;
                    p.rows = rows;
                    p.session.resize(cols, rows, cw as u16, ch as u16);
                    p.hints_stale = true;
                }
            }
        }
        self.request_redraw();
    }

    // ---- pane lifecycle ----------------------------------------------------------------
}
