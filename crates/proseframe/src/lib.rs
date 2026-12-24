#![doc = include_str!("../README.md")]
#![cfg_attr(docsrs, feature(doc_cfg))]

pub mod adapter;
pub mod document;
#[cfg(feature = "egui")]
#[cfg_attr(docsrs, doc(cfg(feature = "egui")))]
pub mod egui;
pub mod engine;
pub mod extension;
#[cfg(feature = "gpui-crates")]
#[cfg_attr(docsrs, doc(cfg(feature = "gpui-crates")))]
pub mod gpui;
pub mod model;
pub mod store;
mod sums;
pub mod view;

#[cfg(any(feature = "egui", feature = "gpui-crates"))]
#[path = "adapter/front_end/view_adapters.rs"]
mod view_adapters;

#[cfg(any(feature = "egui", feature = "gpui-crates"))]
#[path = "adapter/front_end/tree.rs"]
mod tree;

mod front_end_tree {
    #[cfg(any(feature = "egui", feature = "gpui-crates"))]
    #[cfg_attr(docsrs, doc(cfg(any(feature = "egui", feature = "gpui-crates"))))]
    pub use crate::tree::{Tree, TreeNode};
}

mod gpui_extension {
    #[cfg(feature = "gpui-crates")]
    #[cfg_attr(docsrs, doc(cfg(feature = "gpui-crates")))]
    pub use crate::gpui::{
        doors::ViewGeometry,
        image::{ImagePrepaint, NodeImageElement},
        node::{GpuiNodeView, nested_editor},
        painter::{GpuiPainter, GpuiTarget},
    };
}

mod gpui_front_end {
    #[cfg(all(feature = "gpui-crates", feature = "testing"))]
    pub use crate::gpui::doors::ViewFrontEnd;
    #[cfg(all(feature = "gpui-crates", not(feature = "testing")))]
    #[allow(unused_imports, reason = "only a build with testing reaches the trait")]
    pub(crate) use crate::gpui::doors::ViewFrontEnd;
}

pub use document::{
    Changed, Checkpoint, Delivered, Document, Edit, EditOptions, Feature, Initial, Kit, Look,
    Notice, Packet, Plugin, PluginKey, Profile, Read, Received, Session, Watch, Where,
};
pub use engine::{Command, Outcome, Selection, SurfaceConfig};
pub use model::{
    Annotation, Block, BlockId, BlockRef, BlockType, Fragment, Mark, Place, Schema, TextRange,
};
pub use store::backend::markers::*;
pub use view::{Color, Rect, Theme, Typography};
