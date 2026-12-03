//! # termira-unicode
//!
//! Unicode for a terminal emulator, in pure Rust with no dependencies (std only):
//!
//! * [`graphemes`]: segmentation into extended grapheme clusters (UAX #29), including
//!   ZWJ emoji sequences, flags (regional indicators), Hangul syllables, and
//!   Indic conjuncts (rule GB9c, Unicode 15.1+);
//! * [`cluster_width`]: display width of a cluster in cells (0, 1, or 2);
//! * [`bidi_reorder`]: UAX #9 bidirectional algorithm for one line (Arabic, Hebrew), with
//!   parenthesis mirrors ([`mirror`]);
//! * compact tables generated from the official Unicode database files
//!   (see `docs/UNICODE.md`), version [`UNICODE_VERSION`].
//!
//! MIT license.

pub mod bidi;
pub mod bidi_class;
pub mod bidi_reorder;
pub mod grapheme;
pub mod tables;
pub mod width;

pub use bidi::{resolve_levels, BaseDirection};
pub use bidi_class::{bidi_class, mirror, BidiClass, Level};
pub use bidi_reorder::{
    bidi_reorder, bidi_reorder_clusters, bidi_reorder_with, reorder_levels, visual_string,
};
pub use grapheme::{grapheme_indices, graphemes, GraphemeIndices, Graphemes};
pub use tables::version::UNICODE_VERSION;
pub use width::{char_width, cluster_width, cluster_width_cjk, str_width};
