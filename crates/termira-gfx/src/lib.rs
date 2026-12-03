//! `termira-gfx`: terminal graphics protocols (PNG, Kitty, Sixel, iTerm2) for termira.
//!
//! This crate depends only on the standard library and knows nothing about rendering: it decodes,
//! stores images under quotas, and models their placements anchored to stable rows.
//! The terminal feeds it through [`Graphics`] and answers it through the [`GraphicsSink`] trait.

pub mod background;
pub mod base64;
pub mod checksum;
pub mod encode;
pub mod graphics;
pub mod image;
pub mod inflate;
pub mod iterm;
pub mod jpeg;
pub mod kitty;
pub mod kitty_anim;
pub mod kitty_cmd;
pub mod kitty_delete;
pub mod kitty_load;
pub mod placeholder;
pub mod placement;
pub mod png;
pub mod png_filter;
pub mod sink;
pub mod sixel;
pub mod store;

pub use graphics::Graphics;
pub use image::{GfxError, Image};
pub use placement::{Placement, PlacementKey, PlacementTable};
pub use sink::{Geometry, GraphicsSink};
pub use store::{ImageStore, Limits, StoredImage};
