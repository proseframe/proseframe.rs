//! Reordering blocks by dragging a grip beside them: the reference host
//! sequence of a node drag, on proseframe's node views, presentation,
//! node images and gestures. Every visual of the drag is this example's;
//! proseframe draws none of it.
//!
//! ```text
//! cargo run -p proseframe-examples --example reorder_blocks
//! cargo run -p proseframe-examples --example reorder_blocks -- --dim
//! ```
//!
//! - **Press a grip** (the dots left of a paragraph, or at a callout's top
//!   left corner): the node is selected and the drag begins.
//! - **Move past a few pixels**: the node lifts. Its image follows the
//!   pointer with a shadow and a slight scale; the source collapses (or,
//!   with `--dim`, dims where it stands) and the page closes behind it.
//! - **Move over the page**: a gap the size of the node opens where it
//!   would land, the flow sliding to make room, with a line across it.
//!   Near the window's top or bottom edge the page scrolls.
//! - **Release**: the node moves there, in the same frame the gap closes,
//!   so nothing jumps. **Escape**, or a release outside the window,
//!   cancels: the source comes back.

use std::cell::RefCell;
use std::rc::Rc;
use std::{env, process};

use gpui::{
    AnyElement, App, Bounds, Context, Entity, MouseButton, Render, TitlebarOptions, Window,
    WindowBounds, WindowOptions, div, point, prelude::*, px, rgb, size,
};
use gpui_platform::application;
use proseframe::document::{Feature, Initial, Kit, Session};
use proseframe::engine::{Command, NodeRef, SurfaceConfig};
use proseframe::extension::node::{Insets, NodeInfo, NodeView};
use proseframe::extension::{
    Autoscroll, Canvas, CursorIcon, Extension, Frame, Gesture, GestureEvent, GpuiNodeView, Host,
    Layer, MeasureText, NodeImageElement, Painter, Slot,
};
use proseframe::gpui::EditorView;
use proseframe::model::{Block, BlockSpec, Fragment, Schema, builtin};
use proseframe::view::Rect;
use proseframe::view::presentation::{Gap, GapHeight, NodeLook, Presentation};
use proseframe::view::theme::Color;
use proseframe::{Automerge, Document};

fn main() {
    let mut dim = false;
    for arg in env::args().skip(1) {
        match arg.as_str() {
            "--dim" => dim = true,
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
            size: size(px(640.0), px(720.0)),
        };
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("reorder blocks".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |_, cx| cx.new(|cx| Page::new(dim, cx)),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

/// The drag under way, shared by the grips that begin it, the extension
/// that runs it and the window that draws the lifted image.
#[derive(Clone, Copy, Debug)]
struct Drag {
    node: NodeRef,
    /// The pointer when it was pressed, and where it is, window points.
    pressed: (f32, f32),
    pointer: (f32, f32),
    /// The pointer's offset into the node's frame when it was pressed.
    grab: (f32, f32),
    lifted: bool,
    target: Option<proseframe::engine::Boundary>,
}

type Shared = Rc<RefCell<Option<Drag>>>;

/// How far the pointer moves before the node lifts.
const THRESHOLD: f32 = 4.0;

/// Runs the drag: what each move, the release and Escape do.
struct Reorder {
    drag: Shared,
    dim: bool,
    /// The open gap's frame as the last frame placed it, for the line.
    gap: Option<Rect>,
}

impl Reorder {
    fn presentation(&self, drag: &Drag) -> Presentation {
        let look = if self.dim {
            NodeLook::faded(0.3)
        } else {
            NodeLook::collapsed()
        };
        let mut presentation = Presentation::new().with_node(drag.node, look);
        if let Some(target) = drag.target {
            presentation = presentation.with_gap(Gap::new(target, GapHeight::Node(drag.node)));
        }
        presentation
    }

    fn cancel(&mut self, host: &mut Host<'_>) {
        *self.drag.borrow_mut() = None;
        host.set_presentation(Presentation::new());
    }
}

impl Extension for Reorder {
    fn slots(&self) -> Vec<Slot> {
        vec![Layer::AboveText.into()]
    }

    fn prepaint(&mut self, _frame: &Frame, host: &mut Host<'_>) {
        self.gap = host.gap_frames().first().map(|(_, frame)| *frame);
    }

    fn paint(&mut self, _slot: Slot, canvas: &mut Canvas<'_>) {
        if let Some(gap) = self.gap {
            let y = gap.y + gap.height / 2.0;
            let line = Rect::new(gap.x, y - 1.0, gap.width, 2.0);
            canvas.fill_rect(line, 1.0, Color::rgb(0x2f6fea));
        }
    }

    fn gesture(&mut self, event: GestureEvent, host: &mut Host<'_>) {
        let Some(mut drag) = *self.drag.borrow() else {
            return;
        };
        match event {
            GestureEvent::Move(event) => {
                drag.pointer = event.window_point;
                let (dx, dy) = (
                    drag.pointer.0 - drag.pressed.0,
                    drag.pointer.1 - drag.pressed.1,
                );
                drag.lifted |= dx.hypot(dy) >= THRESHOLD;
                if drag.lifted {
                    drag.target = host
                        .boundary_at(event.point.0, event.point.1)
                        .map(|line| line.boundary);
                    host.set_presentation(self.presentation(&drag));
                }
                *self.drag.borrow_mut() = Some(drag);
                host.notify();
            }
            GestureEvent::End(event) => {
                if !event.inside || !drag.lifted {
                    self.cancel(host);
                    return;
                }
                // The move and the presentation cleared, in one update.
                if let Some(to) = drag.target {
                    let _ = host.execute(Command::MoveNode {
                        node: drag.node,
                        to,
                    });
                }
                self.cancel(host);
            }
            GestureEvent::Cancel => self.cancel(host),
        }
    }
}

/// A grip in a node's left inset: its press selects the node and begins
/// the drag. Registered for paragraphs (a block node each) and for the
/// callout (its whole run), which also paints a panel.
struct Grip {
    view: Rc<RefCell<Option<Entity<EditorView>>>>,
    drag: Shared,
    callout: bool,
}

impl NodeView for Grip {
    fn insets(&self, _node: &NodeInfo<'_>, _text: &dyn MeasureText) -> Insets {
        if self.callout {
            Insets::new(28.0, 12.0, 12.0, 12.0)
        } else {
            Insets::new(28.0, 0.0, 0.0, 0.0)
        }
    }

    fn paint(&self, node: &NodeInfo<'_>, frame: Rect, painter: &mut dyn Painter) {
        if self.callout {
            let fill = if node.selected {
                Color::rgb(0xdfe9fb)
            } else {
                Color::rgb(0xf1f3f5)
            };
            painter.fill_rect(frame, 8.0, fill);
        }
    }
}

impl GpuiNodeView for Grip {
    fn element(
        &self,
        node: &NodeInfo<'_>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<AnyElement> {
        let view = self.view.borrow().clone()?;
        let drag = self.drag.clone();
        let target = match node.node {
            proseframe::extension::node::NodeRef::Container { pos, level } => NodeRef {
                pos,
                level: Some(level),
            },
            proseframe::extension::node::NodeRef::Block { pos } => NodeRef::block(pos),
            _ => return None,
        };
        // The grip's top on the node's first row.
        let top = node.first_row.map_or(4.0, |row| {
            row.line.y - node.frame.y + (row.line.height - 16.0) / 2.0
        });
        let shown = node.node.clone();
        let opacity = node.opacity;
        Some(
            div()
                .size_full()
                .child(
                    div()
                        .id("grip")
                        .absolute()
                        .left(px(6.0))
                        .top(px(top))
                        .w(px(16.0))
                        .h(px(16.0))
                        .rounded_sm()
                        .opacity(opacity)
                        .cursor(gpui::CursorStyle::OpenHand)
                        .hover(|style| style.bg(rgb(0xe3e6ea)))
                        .block_mouse_except_scroll()
                        .child(
                            div()
                                .text_color(rgb(0x8a9099))
                                .text_size(px(12.0))
                                .child("⠿"),
                        )
                        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                            let pointer =
                                (f32::from(event.position.x), f32::from(event.position.y));
                            view.update(cx, |view, cx| {
                                let _ = view.execute(Command::SelectNode {
                                    pos: target.pos,
                                    level: target.level,
                                });
                                // Where the pointer is in the node's frame,
                                // so the lifted image keeps it there.
                                let at = view.nodes().node_frame(&shown).map_or(pointer, |frame| {
                                    (f32::from(frame.origin.x), f32::from(frame.origin.y))
                                });
                                *drag.borrow_mut() = Some(Drag {
                                    node: target,
                                    pressed: pointer,
                                    pointer,
                                    grab: (pointer.0 - at.0, pointer.1 - at.1),
                                    lifted: false,
                                    target: None,
                                });
                                let gesture = Gesture::new(
                                    Autoscroll::NearEdge(48.0),
                                    Some(CursorIcon::Grabbing),
                                );
                                view.begin_gesture::<Reorder>(gesture, window, cx);
                            });
                        }),
                )
                .into_any_element(),
        )
    }
}

/// The window: the document, and the lifted image over it while a drag
/// runs.
struct Page {
    editor: Entity<EditorView>,
    drag: Shared,
}

impl Page {
    fn new(dim: bool, cx: &mut Context<Self>) -> Page {
        let drag: Shared = Rc::default();
        let slot: Rc<RefCell<Option<Entity<EditorView>>>> = Rc::default();
        let (grips, reorder) = (slot.clone(), drag.clone());
        // The drag is a feature of the document: each view of it runs the
        // drag with an extension of its own over the one shared state.
        let reordering = Feature::new("reorder").extension(move || Reorder {
            drag: reorder.clone(),
            dim,
            gap: None,
        });
        let document = document(reordering);
        let editor = cx.new(|cx| {
            let mut view = EditorView::new(document, cx);
            for (name, callout) in [(builtin::PARAGRAPH, false), ("callout", true)] {
                view.nodes().set_node_view(
                    name,
                    Rc::new(Grip {
                        view: grips.clone(),
                        drag: drag.clone(),
                        callout,
                    }),
                );
            }
            view.style_mut().set_reflow(true);
            view
        });
        *slot.borrow_mut() = Some(editor.clone());
        // The lifted image follows the pointer: redraw with the editor.
        cx.observe(&editor, |_, _, cx| cx.notify()).detach();
        Page { editor, drag }
    }
}

impl Render for Page {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div()
            .size_full()
            .bg(rgb(0xffffff))
            .child(self.editor.clone());
        if let Some(drag) = *self.drag.borrow()
            && drag.lifted
        {
            // The host's lifted card: its own shadow, a slight scale, the
            // node's image inside.
            let (x, y) = (drag.pointer.0 - drag.grab.0, drag.pointer.1 - drag.grab.1);
            root = root.child(
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .rounded_md()
                    .shadow_lg()
                    .bg(rgb(0xffffff))
                    .child(
                        NodeImageElement::new(&self.editor, drag.node)
                            .scale(1.02)
                            .opacity(0.95),
                    ),
            );
        }
        root
    }
}

/// Paragraphs and a callout, with every block allowed and `feature` on.
fn document(feature: Feature) -> Document<Automerge> {
    let mut schema = Schema::builtin();
    schema
        .add_block(BlockSpec::container("callout").instanced())
        .unwrap();
    let mut config = SurfaceConfig::rich_text();
    config.allowed_blocks = SurfaceConfig::every_block_of(&schema);
    let kit = Kit::new(schema, config).with(feature).unwrap();
    let blocks: [(&[&str], &str); 7] = [
        (&[], "Drag the dots left of a paragraph to move it."),
        (
            &[],
            "The page closes behind the paragraph you lift and opens where it would land.",
        ),
        (
            &["callout:c1"],
            "A callout moves whole by the dots at its corner.",
        ),
        (&["callout:c1"], "Its paragraphs have dots of their own."),
        (
            &[],
            "Release to drop. Escape, or a release outside the window, cancels.",
        ),
        (
            &[],
            "Hold the paragraph near the top or bottom edge to scroll.",
        ),
        (
            &[],
            "Everything you see of the drag is this example's own drawing.",
        ),
    ];
    let content = Fragment::build(|f| {
        for (chain, text) in blocks {
            let block = Block::new(builtin::PARAGRAPH).with_parents(chain.iter().copied());
            f.block(block).text(text);
        }
    });
    Document::create(
        Automerge,
        kit.profile("reorder-blocks"),
        Session::new("reader"),
        Initial::new().content(content),
    )
    .unwrap()
}
