//! termira-font: fonts for termira, in pure Rust with no dependencies.
//!
//! - safe reading of TrueType/OpenType (sfnt, .ttc; tables head, maxp, hhea, hmtx, cmap 4/12/14,
//!   simple and composite loca/glyf, post, name, OS/2);
//! - outline rasterization (quadratic and cubic) to 8-bit coverage, area antialiasing;
//! - minimal GSUB shaping (types 1, 4, 5, 6, 7; `calt`/`liga`/`clig`) aligned to the cell grid;
//! - discovery of installed fonts, with an optional fallback to `fc-match`.
//!
//! See `docs/FONTS.md`. No public function panics on corrupt data.

pub mod cellwidth;
pub mod cmap;
pub mod color;
pub mod discover;
pub mod error;
pub mod font;
pub mod glyf;
pub mod gsub;
pub mod gsub_apply;
mod gsub_ctx;
pub mod name;
pub mod outline;
pub mod raster;
pub mod reader;
pub mod sfnt;
pub mod shape;
pub mod tables;

pub use cmap::VarGlyph;
pub use discover::{FontInfo, Query};
pub use error::{FontError, Result};
pub use font::{CellMetrics, Font, FontBytes, LineMetrics};
pub use name::Names;
pub use outline::{Outline, Point, Segment};
pub use raster::Bitmap;
pub use shape::{GlyphRun, Shaper};
