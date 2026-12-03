//! Command blocks for termira, built on the OSC 133 marks from `termira-term`.
//!
//! * [`Blocks`]: snapshot of a `Term`'s blocks (list, block under a point, copy, navigation).
//! * [`BlockBook`]: user state (folding, labels, markers, annotations), indexed by [`BlockId`].
//! * [`FoldMap`]: rows hidden by folding.
//! * [`Query`]: search and filter (text or `minire`).
//! * Markdown/text export: see [`ExportOptions`].
//!
//! See `docs/BLOCKS.md` for edge cases (shell without integration, alternate screen, reflow…).
//! Project-specific code, MIT license.

pub mod blocks;
pub mod clock;
pub mod book;
pub mod fold;
pub mod model;
pub mod search;
pub mod share;
pub mod text;

#[cfg(test)]
mod testutil;
#[cfg(test)]
mod tests_edge;
#[cfg(test)]
mod tests_hints;
#[cfg(test)]
mod tests_model;
#[cfg(test)]
mod tests_ops;

pub use blocks::{BlockError, Blocks, CopyKind, Dir, Integration};
pub use book::{BlockBook, Meta};
pub use fold::{FoldMap, Hidden};
pub use model::{Block, BlockId, BlockStatus, Gutter, Pt};
pub use search::{Field, Hit, Pattern, Query, Scope, StatusFilter};
pub use share::{format_duration, ExportOptions};
