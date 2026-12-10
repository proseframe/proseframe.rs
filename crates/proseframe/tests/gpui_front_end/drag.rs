use crate::mounted::typography;
use crate::support::schema_with_aside;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[cfg(feature = "gpui")]
use gpui::ScrollEvent;
use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Entity, Focusable, InteractiveElement,
    IntoElement, Modifiers, MouseButton, ParentElement, Pixels, Render, ScrollDelta, Styled,
    TestAppContext, TouchPhase, VisualTestContext, Window, div, point, px,
};
#[cfg(not(feature = "gpui"))]
#[allow(deprecated)]
type ScrollEvent = gpui::ScrollWheelEvent;
use proseframe::adapter::front_end::ViewFrontEnd;
use proseframe::document::Feature;
use proseframe::engine::{NodeRef, SurfaceConfig};
use proseframe::extension::Extension;
use proseframe::extension::layout::NodeImage;
use proseframe::extension::node::{Insets, NodeInfo, NodeView};
use proseframe::extension::{
    Autoscroll, CursorIcon, Gesture, GestureEvent, GpuiNodeView, Host, MeasureText,
    NodeImageElement,
};
use proseframe::gpui::{EditorEvent, EditorView};
use proseframe::model::{Block, Document, testing};
use proseframe::view::Rect;
use proseframe::view::clock::ManualClock;
use proseframe::view::fit::{FitContent, Sizing};
use proseframe::view::presentation::{NodeLook, Presentation};

const WIDTH: f32 = 400.0;
const HEIGHT: f32 = 300.0;

fn doc(count: usize) -> Document {
    let mut doc = testing::fresh_with_schema(schema_with_aside());
    for i in 0..count {
        let block = if i == 1 {
            Block::new("paragraph").with_parents(["aside:a1"])
        } else {
            Block::new("paragraph")
        };
        if i == 0 {
            doc.set_block_type(0, block).unwrap();
        } else {
            doc.split_block(doc.len(), block).unwrap();
        }
        doc.insert(doc.len(), &format!("paragraph {i}")).unwrap();
    }
    doc.take_changes();
    doc
}

type Heard = Rc<RefCell<Vec<String>>>;

struct Reorder(Heard);

impl Extension for Reorder {
    fn gesture(&mut self, event: GestureEvent, _host: &mut Host<'_>) {
        let line = match event {
            GestureEvent::Move(e) => format!("move inside={}", e.inside),
            GestureEvent::End(_) => "end".to_owned(),
            GestureEvent::Cancel => "cancel".to_owned(),
        };
        self.0.borrow_mut().push(line);
    }
}

struct Grip {
    view: Rc<RefCell<Option<Entity<EditorView>>>>,
    bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    painted: Rc<Cell<usize>>,
}

impl NodeView for Grip {
    fn insets(&self, _node: &NodeInfo<'_>, _text: &dyn MeasureText) -> Insets {
        Insets::new(30.0, 4.0, 4.0, 4.0)
    }

    fn paint(
        &self,
        _node: &NodeInfo<'_>,
        _frame: Rect,
        _painter: &mut dyn proseframe::extension::Painter,
    ) {
        self.painted.set(self.painted.get() + 1);
    }
}

impl GpuiNodeView for Grip {
    fn element(
        &self,
        _node: &NodeInfo<'_>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<AnyElement> {
        let view = self.view.borrow().clone()?;
        let bounds = self.bounds.clone();
        Some(
            div()
                .size_full()
                .child(
                    div()
                        .id("grip")
                        .absolute()
                        .top_0()
                        .left_0()
                        .w(px(20.0))
                        .h(px(20.0))
                        .block_mouse_except_scroll()
                        .child(gpui::canvas(
                            move |b, _, _| *bounds.borrow_mut() = Some(b),
                            |_, _, _, _| {},
                        ))
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            let gesture = Gesture::new(
                                Autoscroll::NearEdge(48.0),
                                Some(CursorIcon::Grabbing),
                            );
                            view.update(cx, |view, cx| {
                                view.begin_gesture::<Reorder>(gesture, window, cx);
                            });
                        }),
                )
                .into_any_element(),
        )
    }
}

struct Root {
    editor: Entity<EditorView>,
    image: Option<(NodeRef, f32)>,
    held: Option<Rc<NodeImage>>,
    image_bounds: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    fitted: Option<f32>,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let editor = match self.fitted {
            Some(visible) => div()
                .w(px(WIDTH))
                .h(px(visible))
                .overflow_hidden()
                .child(self.editor.clone()),
            None => div().w(px(WIDTH)).h(px(HEIGHT)).child(self.editor.clone()),
        };
        let mut root = div().size_full().child(editor);
        if let Some((node, scale)) = self.image {
            let bounds = self.image_bounds.clone();
            root = root.child(
                div()
                    .absolute()
                    .top(px(10.0))
                    .left(px(10.0))
                    .on_children_prepainted(move |list, _, _| *bounds.borrow_mut() = list)
                    .child(NodeImageElement::new(&self.editor, node).scale(scale)),
            );
        }
        if let Some(image) = self.held.clone() {
            let bounds = self.image_bounds.clone();
            root = root.child(
                div()
                    .absolute()
                    .top(px(10.0))
                    .left(px(10.0))
                    .on_children_prepainted(move |list, _, _| *bounds.borrow_mut() = list)
                    .child(NodeImageElement::held(&self.editor, image)),
            );
        }
        root
    }
}

struct Rig<'a> {
    cx: &'a mut VisualTestContext,
    doc: crate::mounted::Handle,
    root: Entity<Root>,
    view: Entity<EditorView>,
    heard: Heard,
    grip: Rc<RefCell<Option<Bounds<Pixels>>>>,
    painted: Rc<Cell<usize>>,
}

fn open(cx: &mut TestAppContext, blocks: usize, fitted: Option<f32>) -> Rig<'_> {
    let heard = Heard::default();
    let grip: Rc<RefCell<Option<Bounds<Pixels>>>> = Rc::default();
    let painted: Rc<Cell<usize>> = Rc::default();
    let paints = painted.clone();
    let slot: Rc<RefCell<Option<Entity<EditorView>>>> = Rc::default();
    let (owner, grip_bounds, view_slot) = (heard.clone(), grip.clone(), slot.clone());
    let document = doc(blocks);
    let mut config = SurfaceConfig::rich_text();
    config.allowed_blocks = SurfaceConfig::every_block_of(document.schema());
    let handle = crate::mounted::handle(document, config, &ManualClock::new(0));
    handle
        .add_feature(Feature::new("reorder").extension(move || Reorder(owner.clone())))
        .unwrap();
    let mounted = handle.clone();
    let (root, cx) = cx.add_window_view(move |_, cx| {
        let editor = cx.new(|cx| {
            let mut view = crate::mounted::view(&mounted, typography(), cx);
            view.nodes().set_node_view(
                "aside",
                Rc::new(Grip {
                    view: view_slot.clone(),
                    bounds: grip_bounds,
                    painted: paints,
                }),
            );
            if fitted.is_some() {
                view.style_mut()
                    .set_sizing(Sizing::FitContent(FitContent::default()));
            }
            view
        });
        *view_slot.borrow_mut() = Some(editor.clone());
        Root {
            editor,
            image: None,
            held: None,
            image_bounds: Rc::default(),
            fitted,
        }
    });
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let view = cx.update(|_, cx| root.read(cx).editor.clone());
    Rig {
        cx,
        doc: handle,
        root,
        view,
        heard,
        grip,
        painted,
    }
}

impl Rig<'_> {
    fn frame(&mut self) {
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
    }

    fn grip_center(&self) -> gpui::Point<Pixels> {
        self.grip.borrow().expect("the grip was laid out").center()
    }

    fn running(&mut self) -> bool {
        let view = self.view.clone();
        self.cx
            .update(|_, cx| view.read(cx).front_end().gesture().is_some())
    }

    fn node(&mut self, block: usize) -> NodeRef {
        let pos = crate::mounted::model(&self.doc, |d| d.block(block).unwrap().range.start);
        NodeRef {
            pos,
            level: Some(0),
        }
    }
}

#[gpui::test]
fn a_grips_press_begins_a_drag_that_outlives_its_element(cx: &mut TestAppContext) {
    let mut rig = open(cx, 6, None);
    let grip = rig.grip_center();
    rig.cx
        .simulate_mouse_down(grip, MouseButton::Left, Modifiers::none());
    assert!(rig.running(), "the press began the gesture");
    let view = rig.view.clone();
    let focused = rig
        .cx
        .update(|window, cx| view.focus_handle(cx).is_focused(window));
    assert!(focused, "the view took focus, so Escape arrives");
    let node = rig.node(1);
    rig.cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.style_mut().set_presentation(
                Presentation::new().with_node(node, NodeLook::collapsed()),
                cx,
            );
        })
    });
    rig.frame();
    let hosted = rig.cx.update(|_, cx| view.read(cx).hosted_count());
    assert_eq!(hosted, 0, "the grip's element is gone");
    rig.cx.simulate_mouse_move(
        point(px(100.0), px(100.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    rig.cx.simulate_mouse_move(
        point(px(600.0), px(500.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    rig.cx.simulate_mouse_up(
        point(px(600.0), px(500.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    let heard = rig.heard.borrow().clone();
    let (last, moves) = heard.split_last().expect("the gesture heard the pointer");
    assert_eq!(last, "end", "the release ended it: {heard:?}");
    assert_eq!(moves.first().map(String::as_str), Some("move inside=true"));
    assert!(
        moves.len() > 1 && moves[1..].iter().all(|m| m == "move inside=false"),
        "every move after the element went reached it, outside: {heard:?}"
    );
    assert!(!rig.running());
}

#[gpui::test]
fn escape_cancels_a_drag_in_a_window(cx: &mut TestAppContext) {
    let mut rig = open(cx, 6, None);
    let grip = rig.grip_center();
    rig.cx
        .simulate_mouse_down(grip, MouseButton::Left, Modifiers::none());
    rig.cx.simulate_keystrokes("escape");
    assert_eq!(rig.heard.borrow().as_slice(), ["cancel"]);
    assert!(!rig.running());
    let cursor = rig
        .cx
        .update(|_, cx| rig.view.read(cx).front_end().cursor());
    assert_ne!(cursor, CursorIcon::Grabbing);
}

#[gpui::test]
fn a_hosts_cancel_ends_the_running_drag_and_does_nothing_without_one(cx: &mut TestAppContext) {
    let mut rig = open(cx, 6, None);
    let view = rig.view.clone();
    rig.cx
        .update(|window, cx| view.update(cx, |view, cx| view.cancel_gesture(window, cx)));
    assert!(rig.heard.borrow().is_empty());
    let grip = rig.grip_center();
    rig.cx
        .simulate_mouse_down(grip, MouseButton::Left, Modifiers::none());
    rig.cx
        .update(|window, cx| view.update(cx, |view, cx| view.cancel_gesture(window, cx)));
    assert_eq!(rig.heard.borrow().as_slice(), ["cancel"]);
    assert!(!rig.running());
}

#[gpui::test]
fn a_wheel_scrolls_under_a_drag_and_moves_it(cx: &mut TestAppContext) {
    let mut rig = open(cx, 60, None);
    let grip = rig.grip_center();
    rig.cx
        .simulate_mouse_down(grip, MouseButton::Left, Modifiers::none());
    let at = point(px(100.0), px(150.0));
    rig.cx
        .simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
    rig.heard.borrow_mut().clear();
    rig.cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-80.0))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        ..Default::default()
    });
    let scroll = rig.cx.update(|_, cx| rig.view.read(cx).scroll_y());
    assert!(scroll > 0.0, "the page scrolled");
    assert!(rig.running(), "the drag goes on");
    assert_eq!(rig.heard.borrow().as_slice(), ["move inside=true"]);
}

#[gpui::test]
fn a_view_fitted_to_its_content_asks_its_host_to_scroll(cx: &mut TestAppContext) {
    let mut rig = open(cx, 40, Some(200.0));
    let asked: Rc<RefCell<Vec<f32>>> = Rc::default();
    let seen = asked.clone();
    let view = rig.view.clone();
    let _subscription = rig.cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &EditorEvent, _| {
            if let EditorEvent::AutoscrollRequested { dy } = event {
                seen.borrow_mut().push(f32::from(*dy));
            }
        })
    });
    let grip = rig.grip_center();
    rig.cx
        .simulate_mouse_down(grip, MouseButton::Left, Modifiers::none());
    rig.cx.simulate_mouse_move(
        point(px(100.0), px(190.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    assert!(rig.running(), "the press began the gesture");
    rig.frame();
    let view = rig.view.clone();
    for _ in 0..3 {
        rig.cx
            .update(|window, cx| view.update(cx, |view, cx| view.autoscroll_now(window, cx)));
        rig.cx.run_until_parked();
    }
    let asked = asked.borrow();
    assert!(!asked.is_empty(), "the host was asked to scroll");
    assert!(asked.iter().all(|dy| *dy > 0.0), "down: {asked:?}");
    let scroll = rig.cx.update(|_, cx| rig.view.read(cx).scroll_y());
    assert_eq!(scroll, 0.0, "its own scroll stays");
}

#[gpui::test]
fn a_nodes_image_is_an_element_at_its_size_times_its_scale(cx: &mut TestAppContext) {
    let mut rig = open(cx, 6, None);
    let node = rig.node(1);
    let view = rig.view.clone();
    let size = rig
        .cx
        .update(|window, cx| view.update(cx, |view, _| view.nodes().node_image(node, window)))
        .expect("an image")
        .size();
    let frame = rig
        .cx
        .update(|_, cx| {
            view.update(cx, |view, _| {
                view.nodes()
                    .node_frame(&proseframe::extension::node::NodeRef::container(
                        node.pos, 0,
                    ))
            })
        })
        .unwrap();
    assert_eq!(
        (px(size.0), px(size.1)),
        (frame.size.width, frame.size.height),
        "the image is the node's frame"
    );
    for scale in [1.0_f32, 1.05] {
        let root = rig.root.clone();
        rig.cx.update(|_, cx| {
            root.update(cx, |root, cx| {
                root.image = Some((node, scale));
                cx.notify();
            })
        });
        rig.frame();
        let laid = rig
            .root
            .read_with(rig.cx, |root, _| root.image_bounds.borrow().clone());
        assert_eq!(laid.len(), 1);
        let laid = laid[0];
        assert!((f32::from(laid.size.width) - size.0 * scale).abs() <= 0.5);
        assert!((f32::from(laid.size.height) - size.1 * scale).abs() <= 0.5);
    }
    let root = rig.root.clone();
    rig.cx.update(|_, cx| {
        root.update(cx, |root, cx| {
            root.image = Some((node, f32::NAN));
            cx.notify();
        })
    });
    rig.frame();
    let laid = rig
        .root
        .read_with(rig.cx, |root, _| root.image_bounds.borrow().clone());
    assert_eq!(laid[0].size.width, px(0.0));
    assert!(
        NodeImageElement::new(&rig.view, node)
            .scale(f32::NAN)
            .transform()
            .check(true, false)
            .is_err()
    );
}

#[gpui::test]
fn a_kept_image_is_painted_after_its_node_is_gone(cx: &mut TestAppContext) {
    let mut rig = open(cx, 6, None);
    let node = rig.node(1);
    let view = rig.view.clone();
    let image = rig
        .cx
        .update(|window, cx| view.update(cx, |view, _| view.nodes().node_image(node, window)))
        .map(Rc::new)
        .expect("an image");
    let size = image.size();
    rig.cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.execute(proseframe::engine::Command::SelectNode {
                pos: node.pos,
                level: Some(0),
            })
            .unwrap();
            view.execute(proseframe::engine::Command::DeleteBackward(
                proseframe::engine::Granularity::Grapheme,
            ))
            .unwrap();
            cx.notify();
        })
    });
    rig.frame();
    let gone = crate::mounted::model(&rig.doc, |doc| {
        (0..doc.block_count()).all(|i| doc.block(i).unwrap().block.parents.is_empty())
    });
    assert!(gone, "no aside is left");
    let painted = rig.painted.get();
    let root = rig.root.clone();
    rig.cx.update(|_, cx| {
        root.update(cx, |root, cx| {
            root.held = Some(image.clone());
            cx.notify();
        })
    });
    rig.frame();
    let laid = rig
        .root
        .read_with(rig.cx, |root, _| root.image_bounds.borrow().clone());
    assert_eq!(laid.len(), 1);
    assert!((f32::from(laid[0].size.width) - size.0).abs() <= 0.5);
    assert!((f32::from(laid[0].size.height) - size.1).abs() <= 0.5);
    assert!(
        rig.painted.get() > painted,
        "the node's view painted it, though the document has no aside"
    );
    rig.cx.update(|_, cx| {
        root.update(cx, |root, cx| {
            root.held = None;
            root.image = Some((node, 1.0));
            cx.notify();
        })
    });
    rig.frame();
    let laid = rig
        .root
        .read_with(rig.cx, |root, _| root.image_bounds.borrow().clone());
    assert_eq!(laid[0].size.height, px(0.0));
}
