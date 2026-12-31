//! proseframe's integration tests: the GPUI front end's suites, as one
//! test binary (`gpui` feature).
//! Run one with `cargo test -p proseframe --features gpui --test gpui_front_end <module>::`.
//!
//! `reflow` needs the `reflow` feature. crates/check-packaged-gpui.sh runs
//! the suites again on the packaged crate and a fresh lock.
//!
//! The suites share one process and run on parallel threads, so none may
//! set process-wide state (an environment variable, a global setting, the
//! font builder, the allocator). A suite that has to is a binary of its
//! own, declared in `Cargo.toml`.

#[path = "../model/common/failing.rs"]
#[allow(dead_code)]
mod failing;
mod focus;
#[path = "../front_end_kit/mod.rs"]
mod front_end_kit;
#[path = "../support/mod.rs"]
mod support;
#[path = "../view/common/mod.rs"]
mod view_common;

mod caret_blink;
mod drag;
#[path = "../view/drawn_common.rs"]
mod drawn_common;
mod extension;
mod fields;
mod fit_content;
mod gap_cursor;
mod inherited_fonts;
mod inline_views;
mod input;
mod kit;
mod layout;
mod mounted;
mod node_views;
mod node_views_perf;
#[cfg(feature = "reflow")]
mod reflow;
mod replay;
mod right_to_left;
mod run_position;
mod shared_document;
mod spacing;

fn primary(key: &str) -> String {
    let modifier = if proseframe::engine::Platform::current().is_mac() {
        "cmd"
    } else {
        "ctrl"
    };
    format!("{modifier}-{key}")
}
