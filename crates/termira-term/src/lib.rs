//! Terminal core for termira.
//!
//! The emulation core (`vte`, `grid`, `term`, `index`, `selection`, `vi_mode`, `event`) is adapted
//! from the `alacritty_terminal` and `vte` crates (Apache-2.0 / MIT) and the PTY handling from
//! `portable-pty` (MIT), vendored here so that termira depends on none of them.
//! See `third_party/` and `NOTICE` for the licences and the list of changes.

#[macro_use]
extern crate termira_vte as vte_macros;
pub use termira_vte::{memchr, pathdec};
pub mod b64;
#[allow(clippy::all)]
pub mod event;
#[allow(clippy::all)]
pub mod grid;
pub mod hints;
pub mod html;
#[allow(clippy::all)]
pub mod index;
#[cfg(unix)]
pub mod keeper;
pub mod input;
pub mod minire;
pub mod pty;
pub mod search;
#[allow(clippy::all)]
pub mod selection;
pub mod session;
#[allow(clippy::all)]
pub mod term;
#[allow(clippy::all)]
pub mod vi_mode;
pub use termira_vte as vte;
pub mod width;

pub use grid::Grid;
pub use term::Term;
