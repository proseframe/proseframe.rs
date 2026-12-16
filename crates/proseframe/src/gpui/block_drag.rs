//! The GPUI front end of Notion-style block drag
//! ([`crate::view::block_drag`]): the handle beside the hovered block, the
//! lifted run following the pointer, its settle onto its landing, and the
//! commit when it lands. The look is the host's to tune or replace
//! ([`BlockDragLook`]; [`DefaultLook`] is a plain one).
//!
//! A host installs the extension and draws the overlay after the editor,
//! over the same box:
//!
//! ```ignore
//! let drag = BlockDragState::new().shared();
//! view.install(Bundle::new().extension(BlockDrag::new(drag.clone())));
//! view.set_reflow(true); // the blocks slide aside (`reflow` feature)
//! view.reflow_mut().set_tuning(block_drag::rearrange_tuning(&drag.borrow().tuning));
//! // in render:
//! div().relative().size_full()
//!     .child(editor.clone())
//!     .children(proseframe::gpui::block_drag::overlay(&editor, &drag, &look, window, cx))
//! ```
//!
//! The overlay reads the view's layout when it is built, so built after
//! the editor in the same render it is one frame behind the page; the
//! lifted run is drawn from [`NodeImageElement`]s, which read this frame's
//! layout when they paint.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, Entity, Hsla, IntoElement, ParentElement, Styled, Window, deferred,
    div, hsla, prelude::*, px,
};

use crate::engine::{Command, NodeRef};
use crate::view::block_drag::{
    BlockDragState, BlockDragTuning, Finish, Hover, Lifted, Phase, Pose, SharedBlockDrag,
};
use crate::view::presentation::Presentation;

use super::doors::ViewGeometry;
use super::{EditorView, NodeImageElement};

/// What a handle is drawn from.
#[derive(Clone, Debug, PartialEq)]
pub struct HandleLook {
    /// The node it is beside, its frame and its box (document space).
    pub hover: Hover,
    /// The pointer is over it.
    pub over: bool,
    /// It is pressed (not yet dragged).
    pub pressed: bool,
}

/// What a lifted run's surface is drawn from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiftedLook {
    /// The run's size, unscaled.
    pub size: (f32, f32),
    /// Its scale now.
    pub scale: f32,
    /// How far it is lifted, 0..1 (the shadow's strength).
    pub lift: f32,
    /// It is held (not settling).
    pub held: bool,
    /// The place under it refuses it.
    pub refused: bool,
}

/// A host's look for block drag. Every element it returns is placed by the
/// overlay: a handle at its box, a surface under the run's images at the
/// run's scaled frame, a node's chrome over that node's image.
pub trait BlockDragLook {
    /// The handle beside a hovered node, sized to its box.
    fn handle(&self, handle: &HandleLook, window: &mut Window, cx: &mut App) -> AnyElement;

    /// What is drawn under a lifted run's images (a card and its
    /// shadow), filling the run's scaled frame. `None`: nothing.
    fn lifted_surface(
        &self,
        lifted: &LiftedLook,
        tuning: &BlockDragTuning,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement>;

    /// What is drawn under one node's image in a lifted run (over the
    /// run's surface), filling its scaled frame: what a host draws under
    /// the node's text on the page and must carry with it, such as other
    /// people's selections. `None`: nothing.
    fn node_underlay(
        &self,
        _node: NodeRef,
        _lifted: &LiftedLook,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<AnyElement> {
        None
    }

    /// What is drawn over one node's image in a lifted run, filling its
    /// scaled frame: a host's inert copy of the chrome its node view hosts
    /// (a hosted element cannot be in two places), or what the host draws
    /// over the node's text on the page (other people's carets). `None`:
    /// nothing.
    fn node_chrome(
        &self,
        _node: NodeRef,
        _lifted: &LiftedLook,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<AnyElement> {
        None
    }
}

/// A plain look: six dots in a rounded box for the handle, a card the
/// page's color with a shadow under a lifted run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DefaultLook {
    /// The dots.
    pub ink: Hsla,
    /// The handle's box under the pointer.
    pub hover_fill: Hsla,
    /// The handle's box pressed.
    pub pressed_fill: Hsla,
    /// The lifted card.
    pub surface: Hsla,
    /// The card's corner radius, px.
    pub radius: f32,
    /// How far the card reaches past the run's text, px (sides, top and
    /// bottom).
    pub outset: (f32, f32),
}

impl Default for DefaultLook {
    fn default() -> DefaultLook {
        DefaultLook {
            ink: hsla(0.0, 0.0, 0.45, 1.0),
            hover_fill: hsla(0.0, 0.0, 0.0, 0.06),
            pressed_fill: hsla(0.0, 0.0, 0.0, 0.1),
            surface: hsla(0.0, 0.0, 1.0, 1.0),
            radius: 6.0,
            outset: (8.0, 4.0),
        }
    }
}

impl BlockDragLook for DefaultLook {
    fn handle(&self, handle: &HandleLook, _window: &mut Window, _cx: &mut App) -> AnyElement {
        let fill = if handle.pressed {
            self.pressed_fill
        } else if handle.over {
            self.hover_fill
        } else {
            hsla(0.0, 0.0, 0.0, 0.0)
        };
        let dot = || div().size(px(3.0)).rounded_full().bg(self.ink);
        let column = || {
            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(dot())
                .child(dot())
                .child(dot())
        };
        div()
            .size_full()
            .rounded(px(4.0))
            .bg(fill)
            .flex()
            .items_center()
            .justify_center()
            .gap(px(3.0))
            .child(column())
            .child(column())
            .into_any_element()
    }

    fn lifted_surface(
        &self,
        lifted: &LiftedLook,
        tuning: &BlockDragTuning,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<AnyElement> {
        let s = lifted.scale;
        let t = lifted.lift.clamp(0.0, 1.0);
        let shadow = super::compat::drop_shadow(
            hsla(0.0, 0.0, 0.0, (tuning.shadow_alpha * t).clamp(0.0, 1.0)),
            tuning.shadow_y_px * t,
            tuning.shadow_blur_px.max(0.0) * t,
            tuning.shadow_spread_px * t,
        );
        let (ox, oy) = (self.outset.0 * s, self.outset.1 * s);
        Some(
            div()
                .absolute()
                .left(px(-ox))
                .top(px(-oy))
                .w(px(lifted.size.0 * s + 2.0 * ox))
                .h(px(lifted.size.1 * s + 2.0 * oy))
                .rounded(px(self.radius * s))
                .bg(self.surface)
                .shadow(shadow)
                .into_any_element(),
        )
    }
}

fn place(pose: &Pose) -> (f32, f32) {
    (pose.x, pose.y)
}

struct Frame {
    lifted: Lifted,
    nodes: Vec<NodeRef>,
    pose: Pose,
    held: bool,
    refused: bool,
    moving: bool,
}

/// The block drag's overlay over `view`: the handle while a node is
/// hovered, the lifted run while one is carried or settling, and a cover
/// that takes the page's hover while a run is in the hand. Put it after
/// the editor, in a box at the editor's origin. Schedules the commit when
/// a settling run lands ([`finish`]). `None` while there is nothing to
/// draw.
pub fn overlay(
    view: &Entity<EditorView>,
    state: &SharedBlockDrag,
    look: &Rc<dyn BlockDragLook>,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let root = view.read(cx).bounds()?.origin;
    let origin = view.read(cx).document_origin()?;
    let (rx, ry) = (f32::from(root.x), f32::from(root.y));
    let (dx, dy) = (f32::from(origin.x), f32::from(origin.y));
    let phase = state.borrow().phase.clone();
    let now = state.borrow().now_ms();
    let tuning = state.borrow().tuning;
    let reduced = state.borrow().reduced;
    let mut layer = div().absolute().inset_0();
    let frame = match phase {
        Phase::Idle | Phase::Pressed(_) => {
            let hover = state.borrow().hover.clone()?;
            if !state.borrow().enabled {
                return None;
            }
            let pressed = matches!(phase, Phase::Pressed(_));
            let handle = HandleLook {
                over: hover.over_handle || pressed,
                pressed,
                hover: hover.clone(),
            };
            let element = look.handle(&handle, window, cx);
            layer = layer.child(
                div()
                    .absolute()
                    .left(px(dx + hover.handle.x - rx))
                    .top(px(dy + hover.handle.y - ry))
                    .w(px(hover.handle.width))
                    .h(px(hover.handle.height))
                    .child(element),
            );
            return Some(deferred(layer).with_priority(1).into_any_element());
        }
        Phase::Held(held) => {
            let presented = view.read(cx).layout().presentation().clone();
            Frame {
                nodes: BlockDragState::presented_nodes(&presented, &held.lifted.nodes),
                pose: held.pose(now, &tuning, reduced),
                held: true,
                refused: held.refused,
                moving: held.lifting(now, &tuning, reduced),
                lifted: held.lifted,
            }
        }
        Phase::Settling(settling) => {
            let (presented, landing, reflowing) = view.update(cx, |view, _| {
                let landing = view
                    .gap_frames()
                    .first()
                    .map(|(_, frame)| (f32::from(frame.origin.x), f32::from(frame.origin.y)));
                (
                    view.layout().presentation().clone(),
                    landing,
                    reflow_moving(view),
                )
            });
            let start = (dx + settling.lifted.frame.x, dy + settling.lifted.frame.y);
            let landing = landing.unwrap_or(start);
            let arrived = settling.arrived(now, &tuning);
            if arrived && !reflowing && !settling.finishing {
                if let Phase::Settling(s) = &mut state.borrow_mut().phase {
                    s.finishing = true;
                }
                let (view, state) = (view.clone(), state.clone());
                window.defer(cx, move |_, cx| {
                    view.update(cx, |view, cx| finish(view, &state, cx));
                });
            }
            Frame {
                nodes: BlockDragState::presented_nodes(&presented, &settling.lifted.nodes),
                pose: settling.pose(now, start, landing, &tuning),
                held: false,
                refused: false,
                moving: !arrived || reflowing,
                lifted: settling.lifted,
            }
        }
    };
    if frame.moving {
        window.request_animation_frame();
    }
    let s = frame.pose.scale;
    let lifted = LiftedLook {
        size: (frame.lifted.frame.width, frame.lifted.frame.height),
        scale: s,
        lift: frame.pose.lift,
        held: frame.held,
        refused: frame.refused,
    };
    let (x, y) = place(&frame.pose);
    let mut run = div()
        .absolute()
        .left(px(x - rx))
        .top(px(y - ry))
        .w(px(lifted.size.0 * s))
        .h(px(lifted.size.1 * s));
    if let Some(surface) = look.lifted_surface(&lifted, &tuning, window, cx) {
        run = run.child(surface);
    }
    let opacity = tuning.opacity.clamp(0.0, 1.0);
    for (i, node) in frame.nodes.iter().enumerate() {
        let (ox, oy) = frame.lifted.offsets.get(i).copied().unwrap_or_default();
        let mut image = div().absolute().left(px(ox * s)).top(px(oy * s));
        if let Some(under) = look.node_underlay(*node, &lifted, window, cx) {
            image = image.child(div().absolute().inset_0().child(under));
        }
        image = image.child(NodeImageElement::new(view, *node).scale(s).opacity(opacity));
        if let Some(chrome) = look.node_chrome(*node, &lifted, window, cx) {
            image = image.child(div().absolute().inset_0().child(chrome));
        }
        run = run.child(image);
    }
    layer = layer.child(run);
    if frame.held {
        layer = layer.child(div().absolute().inset_0().block_mouse_except_scroll());
    }
    Some(deferred(layer).with_priority(1).into_any_element())
}

fn reflow_moving(view: &EditorView) -> bool {
    #[cfg(feature = "reflow")]
    {
        view.view.front_end().reflow().is_moving()
    }
    #[cfg(not(feature = "reflow"))]
    {
        let _ = view;
        false
    }
}

fn clear_still(view: &mut EditorView, cx: &mut Context<EditorView>) {
    #[cfg(feature = "reflow")]
    {
        let on = view.view.front_end().reflow().is_enabled();
        if on {
            view.style_mut().set_reflow(false);
        }
        view.style_mut().set_presentation(Presentation::new(), cx);
        if on {
            view.style_mut().set_reflow(true);
        }
    }
    #[cfg(not(feature = "reflow"))]
    view.style_mut().set_presentation(Presentation::new(), cx);
}

/// The run has landed (or the host lands it now): the move, a kept text
/// selection put back, and the presentation cleared, in one update, so
/// nothing visible changes ([`BlockDragState::finish`]).
pub fn finish(view: &mut EditorView, state: &SharedBlockDrag, cx: &mut Context<EditorView>) {
    let presentation = view.layout().presentation().clone();
    let finished =
        view.read_engine(|editor| state.borrow_mut().finish(editor.document(), &presentation));
    let Some(finish) = finished else {
        return;
    };
    let moved = run_finish(view, &finish);
    if moved {
        view.style_mut().set_presentation(Presentation::new(), cx);
    } else {
        clear_still(view, cx);
    }
    state.borrow_mut().finished(&finish, moved);
    cx.notify();
}

fn run_finish(view: &mut EditorView, finish: &Finish) -> bool {
    let Some(command) = finish.command.clone() else {
        return false;
    };
    let moved = view
        .execute(command)
        .is_ok_and(|outcome| outcome.document_changed());
    if moved && let Some((anchor, head)) = finish.lifted.selection {
        let (first, len) = view.read_engine(|editor| {
            let doc = editor.document();
            (
                doc.block_at(editor.selection().from()).range.start,
                doc.len(),
            )
        });
        let _ = view.execute(Command::MoveTo {
            pos: (first + anchor).min(len),
            extend: false,
        });
        if head != anchor {
            let _ = view.execute(Command::MoveTo {
                pos: (first + head).min(len),
                extend: true,
            });
        }
    }
    moved
}
