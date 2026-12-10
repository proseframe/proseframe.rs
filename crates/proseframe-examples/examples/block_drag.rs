//! Notion-style block drag on proseframe's opt-in extension
//! (`proseframe::view::block_drag`) and its GPUI overlay with the plain
//! default look (`proseframe::gpui::block_drag`).
//!
//! ```text
//! cargo run -p proseframe-examples --example block_drag
//! cargo run -p proseframe-examples --example block_drag -- --reduced
//! ```
//!
//! - **Hover a block**: a handle shows in the gutter beside it (beside a
//!   list item's marker for an item, beside a quote or a table for the
//!   whole of it).
//! - **Drag the handle**: the block lifts and the page makes room where it
//!   will land; move right over a quote or under a list item to nest it,
//!   left to take it out. Release to drop it; Escape, or a release
//!   outside the window, sends it home. A click on the handle selects the
//!   block.
//! - **Select across blocks** and drag any of their handles: all of them
//!   move together.
//! - **Cmd-Shift-↑/↓** (Ctrl-Shift elsewhere) moves the caret's block, or
//!   the selected blocks, one step.
//! - **Cmd-Z** takes a move back in one step.

use std::rc::Rc;
use std::{env, process};

use gpui::{
    App, Bounds, Context, Entity, Render, TitlebarOptions, Window, WindowBounds, WindowOptions,
    div, point, prelude::*, px, rgb, size,
};
use gpui_platform::application;
use proseframe::document::{Feature, Initial, Kit, Session};
use proseframe::engine::SurfaceConfig;
use proseframe::gpui::EditorView;
use proseframe::gpui::block_drag::{self as overlay, BlockDragLook, DefaultLook};
use proseframe::model::{Block, Fragment, Schema, builtin};
use proseframe::view::block_drag::{self, BlockDrag, BlockDragState, SharedBlockDrag};
use proseframe::{Automerge, Document};

fn main() {
    let mut reduced = false;
    for arg in env::args().skip(1) {
        match arg.as_str() {
            "--reduced" => reduced = true,
            other => {
                eprintln!("error: unknown argument {other}");
                process::exit(2);
            }
        }
    }
    application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds {
            origin: point(px(160.0), px(100.0)),
            size: size(px(760.0), px(820.0)),
        };
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("block drag".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |_, cx| cx.new(|cx| Page::new(reduced, cx)),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

/// The window: the document, and the block drag's overlay over it.
struct Page {
    editor: Entity<EditorView>,
    drag: SharedBlockDrag,
    look: Rc<dyn BlockDragLook>,
}

impl Page {
    fn new(reduced: bool, cx: &mut Context<Self>) -> Page {
        let drag = BlockDragState::new().shared();
        let tuning = drag.borrow().tuning;
        let extension = drag.clone();
        // The block drag is a feature of the document: every view of it
        // makes its own extension over the one drag state.
        let block_drag =
            Feature::new("block-drag").extension(move || BlockDrag::new(extension.clone()));
        let document = document(block_drag);
        let editor = cx.new(|cx| {
            let mut view = EditorView::new(document, cx);
            // The blocks slide aside on the reflow motion, timed as the
            // drag's rearrange.
            view.style_mut().set_reflow(true);
            view.style_mut()
                .reflow_mut()
                .set_tuning(block_drag::rearrange_tuning(&tuning));
            if reduced {
                view.style_mut().set_reduced_motion(Some(true));
            }
            view
        });
        // The handle and the lifted run follow the editor's frames.
        cx.observe(&editor, |_, _, cx| cx.notify()).detach();
        Page {
            editor,
            drag,
            look: Rc::new(DefaultLook::default()),
        }
    }
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let overlay = overlay::overlay(&self.editor, &self.drag, &self.look, window, cx);
        div()
            .relative()
            .size_full()
            .bg(rgb(0xffffff))
            .child(self.editor.clone())
            .children(overlay)
    }
}

/// A heading, paragraphs, a quote, a list with a nested item, and a
/// table's worth of text as paragraphs, with every block allowed and
/// `feature` on.
fn document(feature: Feature) -> Document<Automerge> {
    let schema = Schema::builtin();
    let mut config = SurfaceConfig::rich_text();
    config.allowed_blocks = SurfaceConfig::every_block_of(&schema);
    let kit = Kit::new(schema, config).with(feature).unwrap();
    let heading = Block::new(builtin::HEADING).with_attr("level", 1i64);
    let item = || Block::new(builtin::BULLET_ITEM);
    let nested = || Block::new(builtin::BULLET_ITEM).with_parents([builtin::BULLET_ITEM]);
    let quoted = || Block::new(builtin::PARAGRAPH).with_parents([builtin::BLOCKQUOTE]);
    let p = || Block::new(builtin::PARAGRAPH);
    let blocks: Vec<(Block, &str)> = vec![
        (heading, "Drafting by moving blocks"),
        (
            p(),
            "Hover a block: a handle shows in the gutter beside it. Drag it to move the block.",
        ),
        (
            p(),
            "The page makes room where the block will land, and it settles there on release.",
        ),
        (quoted(), "A quote moves whole by the handle beside it."),
        (
            quoted(),
            "Move right over a quote to drop a block inside it.",
        ),
        (item(), "A list item moves with what is nested under it."),
        (nested(), "Like this nested item."),
        (
            item(),
            "Drop an item between two items to put it in the list.",
        ),
        (
            p(),
            "Select across several blocks and drag one of their handles: they move together.",
        ),
        (
            p(),
            "Cmd-Shift-Up and Cmd-Shift-Down move the caret's block one step.",
        ),
        (
            p(),
            "Escape, or a release outside the window, sends a lifted block home.",
        ),
    ];
    let content = Fragment::build(|f| {
        for (block, text) in blocks {
            f.block(block).text(text);
        }
    });
    Document::create(
        Automerge,
        kit.profile("block-drag"),
        Session::new("reader"),
        Initial::new().content(content),
    )
    .unwrap()
}
