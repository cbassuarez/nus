//! nus-render — the compositor. One wgpu surface, layers of instanced quads
//! (solid rects, atlas glyphs, external textures), fonts and shaping, the
//! terminal grid renderer, and the Broadsheet theme tokens.

mod cache;
pub mod dock_icon;
mod frame;
pub mod gpu;
pub mod grid;
pub mod icon;
pub mod mercury;
pub mod oklch;
pub mod policy;
pub mod scene;
pub mod sky;
pub mod space;
pub mod space_motion;
pub mod text;
pub mod theme;

pub use gpu::{Gpu, Target, TextureBinder};
pub use grid::{CursorLook, GridRenderer};
pub use policy::Policy;
pub use scene::{AtomLook, AtomMode, Bind, CarapaceLook, Color, Instance, Layer, Rect, Scene};
pub use sky::{SkyParams, SkyRenderer, SkyStats};
pub use text::{FontId, FontSystem, Metrics, Style};
pub use theme::{Mode, Theme};
