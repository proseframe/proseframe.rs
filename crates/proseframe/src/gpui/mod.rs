//! The GPUI adapter for the editor: the window half of the view.

pub(crate) mod a11y;
pub mod block_drag;
mod compat;
pub mod convert;
pub(crate) mod doors;
pub mod fonts;
mod glyphs;
pub(crate) mod image;
pub(crate) mod input;
pub(crate) mod node;
pub(crate) mod painter;
mod pasteboard;
mod replay;
pub mod runs;
pub mod shaper;
mod toolkit;
mod view;

pub use doors::{ViewNodes, ViewStyle, ViewStyleMut};
pub(crate) use image::NodeImageElement;
pub(crate) use node::GpuiNodeView;
pub use replay::ReplayTotals;
pub use view::{CaretBlink, EditorEvent, EditorView};
