//! Resource limits for control mode.
//!
//! Everything that comes from the tmux stream is untrusted (it can be forged by a program that
//! writes `ESC P 1000 p` into a terminal, or by pane contents). Every structure built from the
//! stream is therefore bounded by one of these limits.

/// Bounds applied by the parser, the model, and the client.
#[derive(Debug, Clone)]
pub struct Limits {
    /// Maximum size of a stream line; beyond that, the line is discarded up to `\n`.
    pub max_line: usize,
    /// Maximum body size of a `%begin`..`%end` block; the excess is discarded (block marked truncated).
    pub max_block: usize,
    /// Maximum number of commands sent without a reply.
    pub max_pending: usize,
    /// Maximum length (in characters) of a stored window or session name.
    pub max_name: usize,
    /// Maximum number of tracked windows.
    pub max_windows: usize,
    /// Maximum number of tracked panes (across all layouts).
    pub max_panes: usize,
    /// Maximum length of a layout string.
    pub max_layout_len: usize,
    /// Maximum nesting depth of a layout (v1 and JSON).
    pub max_layout_depth: usize,
    /// Maximum pane width and height (tmux: PANE_MAXIMUM = 10000).
    pub max_dim: u32,
    /// Maximum total number of cells (width x height) of a layout.
    pub max_cells: u64,
    /// Output bytes queued for a pane that is not known yet.
    pub max_early_output: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_line: 256 * 1024,
            max_block: 4 * 1024 * 1024,
            max_pending: 1024,
            max_name: 256,
            max_windows: 512,
            max_panes: 1024,
            max_layout_len: 64 * 1024,
            max_layout_depth: 32,
            max_dim: 10_000,
            max_cells: 8_000_000,
            max_early_output: 256 * 1024,
        }
    }
}
