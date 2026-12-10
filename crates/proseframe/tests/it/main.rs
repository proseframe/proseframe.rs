//! proseframe's integration tests: every suite that can share a process,
//! as one test binary. Each area is a module (`engine`, `model`, `view`,
//! ..., a directory under `tests/`), and each of its files a module below
//! it. Run one with `cargo test -p proseframe --test it <area>::<module>::`.
//!
//! An area that needs a feature is behind it here, so it is built and run
//! in exactly the builds that have the feature, and the binary needs none.
//!
//! The suites share one process and run on parallel threads, so none may
//! set process-wide state (an environment variable, a global setting, the
//! font builder, the allocator). A suite that has to is a binary of its
//! own, declared in `Cargo.toml`.

#[macro_use]
#[path = "../engine/harness/mod.rs"]
mod harness;

#[path = "../props/mod.rs"]
mod proptest_config;

#[path = "../support/mod.rs"]
mod support;

#[path = "../document/mod.rs"]
mod document;
#[path = "../engine/mod.rs"]
mod engine;
#[path = "../model/mod.rs"]
mod model;
#[path = "../view/mod.rs"]
mod view;

#[path = "../front_end_kit/mod.rs"]
mod front_end_kit;
use model::common::failing;
use view::{common as view_common, drawn_common};

#[cfg(feature = "automerge")]
mod model_copy_to;

#[cfg(feature = "reflow")]
#[path = "../view_reflow/mod.rs"]
mod view_reflow;

#[cfg(all(feature = "automerge", feature = "egui"))]
#[path = "../egui/mod.rs"]
mod egui;

#[cfg(feature = "egui")]
#[path = "../egui/common/mod.rs"]
mod egui_common;

#[cfg(all(feature = "egui", feature = "reflow"))]
mod egui_reflow;

#[cfg(feature = "gpui-fork-runs")]
mod a11y_tree;
