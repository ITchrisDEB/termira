//! termira-tmux: parser for the tmux control-mode protocol (`tmux -CC`), with no dependencies.
//! Current state: stream parser (`%begin`/`%end`/`%error` blocks, notifications, octal
//! output decoding, size limits). The client (writing commands, binding to panes) is not
//! written yet.

pub mod commands;
pub mod ids;
pub mod layout;
pub mod limits;
pub mod notify;
pub mod octal;
pub mod parser;
