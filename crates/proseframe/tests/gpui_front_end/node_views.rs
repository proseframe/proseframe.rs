use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Entity, Focusable, InteractiveElement,
    IntoElement, Modifiers, MouseButton, ParentElement, Pixels, Render, StatefulInteractiveElement,
    Styled, TestAppContext, VisualTestContext, Window, canvas, div, point, px,
};
use proseframe::document::Feature;
use proseframe::engine::SurfaceConfig;
#[cfg(feature = "reflow")]
use proseframe::engine::hidden::{HiddenRange, HiddenText};
use proseframe::extension::node::{Insets, NodeInfo, NodeRef, NodeView};
use proseframe::extension::{GpuiNodeView, MeasureText, PointerEvent, nested_editor};
use proseframe::gpui::{EditorEvent, EditorView};
use proseframe::model::{Block, BlockSpec, Contents, Document, Schema, testing};
use proseframe::view::clock::ManualClock;

use crate::focus::focus;
use crate::mounted::{self, Handle, typography};
use proseframe::extension::{Extension, Handled, Host, ViewGeometry};

const WIDTH: f32 = 400.0;
const HEIGHT: f32 = 300.0;

fn schema() -> Schema {
    let mut schema = Schema::builtin();
    schema.add_block(BlockSpec::container("aside")).unwrap();
    schema
}

fn doc(blocks: &[(bool, &str)]) -> Document {
    let mut doc = testing::fresh_with_schema(schema());
    for (i, (aside, text)) in blocks.iter().enumerate() {
        let block = if *aside {
            Block::new("paragraph").within("aside")
        } else {
            Block::new("paragraph")
        };
        if i == 0 {
            doc.set_block_type(0, block).unwrap();
        } else {
            doc.split_block(doc.len(), block).unwrap();
        }
        doc.insert(doc.len(), text).unwrap();
    }
    doc.take_changes();
    doc
}

#[derive(Default, Debug)]
struct Seen {
    built: Vec<usize>,
    bounds: Vec<(usize, Bounds<Pixels>)>,
    presses: usize,
    hovered: Vec<bool>,
    card_hovered: Vec<bool>,
    card_presses: usize,
}

struct Chrome {
    seen: Rc<RefCell<Seen>>,
    nested: Option<Entity<EditorView>>,
}

impl NodeView for Chrome {
    fn insets(&self, _node: &NodeInfo<'_>, _text: &dyn MeasureText) -> Insets {
        let bottom = if self.nested.is_some() { 40.0 } else { 8.0 };
        Insets::new(30.0, 8.0, 24.0, bottom)
    }
}

impl GpuiNodeView for Chrome {
    fn element(
        &self,
        node: &NodeInfo<'_>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<AnyElement> {
        let first = node.blocks.start;
        self.seen.borrow_mut().built.push(first);
        let probe = self.seen.clone();
        let pressed = self.seen.clone();
        let hovered = self.seen.clone();
        let card_hovered = self.seen.clone();
        let card_pressed = self.seen.clone();
        let mut root = div()
            .id("card")
            .size_full()
            .on_hover(move |on, _, _| card_hovered.borrow_mut().card_hovered.push(*on))
            .on_any_mouse_down(move |_, _, _| card_pressed.borrow_mut().card_presses += 1)
            .child(
                canvas(
                    move |bounds, _, _| {
                        let mut seen = probe.borrow_mut();
                        seen.bounds.retain(|(block, _)| *block != first);
                        seen.bounds.push((first, bounds));
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(
                div()
                    .id("hover")
                    .absolute()
                    .size_full()
                    .on_hover(move |on, _, _| hovered.borrow_mut().hovered.push(*on)),
            )
            .child(
                div()
                    .id("button")
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(20.0))
                    .h(px(20.0))
                    .block_mouse_except_scroll()
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        pressed.borrow_mut().presses += 1;
                    }),
            );
        if let Some(nested) = &self.nested {
            let frame = node.frame;
            root = root.child(
                nested_editor(nested)
                    .absolute()
                    .left(px(30.0))
                    .top(px(frame.height - 36.0))
                    .w(px(200.0))
                    .h(px(32.0)),
            );
        }
        Some(root.into_any_element())
    }
}

struct Inside(Rc<RefCell<Vec<bool>>>);

impl Extension for Inside {
    fn mouse_move(&mut self, event: &PointerEvent, _host: &mut Host<'_>) -> Handled {
        self.0.borrow_mut().push(event.inside);
        Handled::Pass
    }
}

struct Root {
    editor: Entity<EditorView>,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(div().w(px(WIDTH)).h(px(HEIGHT)).child(self.editor.clone()))
    }
}

struct Rig<'a> {
    cx: &'a mut VisualTestContext,
    doc: Handle,
    view: Entity<EditorView>,
    seen: Rc<RefCell<Seen>>,
}

fn handle(document: Document) -> Handle {
    let mut config = SurfaceConfig::rich_text();
    config.allowed_blocks = SurfaceConfig::every_block_of(document.schema());
    mounted::handle(document, config, &ManualClock::new(0))
}

fn open(cx: &mut TestAppContext, document: Document) -> Rig<'_> {
    open_with(cx, document, |_, _, _| {})
}

fn open_with(
    cx: &mut TestAppContext,
    document: Document,
    setup: impl FnOnce(&mut EditorView, &Rc<RefCell<Seen>>, &Handle) + 'static,
) -> Rig<'_> {
    let seen: Rc<RefCell<Seen>> = Rc::default();
    let chrome = seen.clone();
    let doc = handle(document);
    let mounted = doc.clone();
    let (root, cx) = cx.add_window_view(move |_, cx| {
        let editor = cx.new(|cx| {
            let mut view = mounted::view(&mounted, typography(), cx);
            view.nodes().set_node_view(
                "aside",
                Rc::new(Chrome {
                    seen: chrome.clone(),
                    nested: None,
                }),
            );
            setup(&mut view, &chrome, &mounted);
            view
        });
        Root { editor }
    });
    cx.run_until_parked();
    let view = cx.update(|_, cx| root.read(cx).editor.clone());
    Rig {
        cx,
        doc,
        view,
        seen,
    }
}

impl Rig<'_> {
    fn frame_of(&mut self, block: usize) -> Bounds<Pixels> {
        let view = self.view.clone();
        let pos = mounted::model(&self.doc, |d| d.block(block).unwrap().range.start);
        self.cx.update(|_, cx| {
            view.update(cx, |view, _| {
                view.nodes()
                    .node_frame(&NodeRef::container(pos, 0))
                    .expect("the node has a frame")
            })
        })
    }

    fn laid_out_at(&self, block: usize) -> Option<Bounds<Pixels>> {
        self.seen
            .borrow()
            .bounds
            .iter()
            .find(|(b, _)| *b == block)
            .map(|(_, bounds)| *bounds)
    }

    fn selection(&mut self) -> (usize, usize) {
        let selection = self.doc.read(|read| read.selection()).unwrap();
        (selection.anchor(), selection.head())
    }

    fn focused(&mut self) -> bool {
        let view = self.view.clone();
        self.cx
            .update(|window, cx| view.focus_handle(cx).is_focused(window))
    }

    fn frame(&mut self) {
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
    }

    fn block_start(&mut self, block: usize) -> usize {
        mounted::model(&self.doc, |d| d.block(block).unwrap().range.start + 1)
    }
}

fn center(bounds: Bounds<Pixels>, dx: f32, dy: f32) -> gpui::Point<Pixels> {
    point(bounds.origin.x + px(dx), bounds.origin.y + px(dy))
}

fn three() -> Document {
    doc(&[
        (false, "before the aside"),
        (true, "inside the aside, a line of text"),
        (false, "after the aside"),
    ])
}

#[gpui::test]
fn the_element_is_laid_out_at_the_nodes_frame(cx: &mut TestAppContext) {
    let mut rig = open(cx, three());
    let frame = rig.frame_of(1);
    assert_eq!(rig.laid_out_at(1), Some(frame));
    assert_eq!(rig.seen.borrow().built.last(), Some(&1));
    let hosted = rig.cx.update(|_, cx| rig.view.read(cx).hosted_count());
    assert_eq!(hosted, 1);
}

#[gpui::test]
fn a_press_on_an_occluding_button_fires_it_and_leaves_the_editor_alone(cx: &mut TestAppContext) {
    let mut rig = open(cx, three());
    let before = rig.selection();
    let frame = rig.frame_of(1);
    rig.cx
        .simulate_click(center(frame, 10.0, 10.0), Modifiers::none());
    rig.cx.run_until_parked();
    assert_eq!(rig.seen.borrow().presses, 1, "the button fired");
    assert!(!rig.focused(), "the editor did not take focus");
    assert_eq!(rig.selection(), before, "nor move its selection");
}

#[gpui::test]
fn a_press_on_the_hover_region_places_the_caret(cx: &mut TestAppContext) {
    let mut rig = open(cx, three());
    let frame = rig.frame_of(1);
    let start = rig.block_start(1);
    let row = point(frame.origin.x + px(60.0), frame.origin.y + px(24.0 + 10.0));
    rig.cx.simulate_click(row, Modifiers::none());
    rig.cx.run_until_parked();
    assert_eq!(rig.seen.borrow().presses, 0);
    assert!(rig.focused(), "the press reached the editor");
    let (anchor, head) = rig.selection();
    assert_eq!(anchor, head);
    assert!(
        head > start && head < start + 32,
        "the caret is in the aside's text: {head} ({start}..)"
    );
}

#[gpui::test]
fn a_move_over_the_element_hovers_it_and_the_view_sees_it_outside(cx: &mut TestAppContext) {
    let inside: Rc<RefCell<Vec<bool>>> = Rc::default();
    let log = inside.clone();
    let mut rig = open_with(cx, three(), move |_, _, doc| {
        doc.add_feature(Feature::new("inside").extension(move || Inside(log.clone())))
            .unwrap();
    });
    let frame = rig.frame_of(1);
    rig.cx
        .simulate_mouse_move(center(frame, 10.0, 10.0), None, Modifiers::none());
    rig.frame();
    assert_eq!(inside.borrow().last(), Some(&false), "over the button");
    rig.cx
        .simulate_mouse_move(center(frame, 120.0, 34.0), None, Modifiers::none());
    rig.frame();
    assert_eq!(
        inside.borrow().last(),
        Some(&true),
        "over the hover region the text still has the pointer"
    );
    assert!(
        rig.seen.borrow().hovered.contains(&true),
        "the hover region heard the pointer"
    );
}

fn long() -> Document {
    let blocks: Vec<(bool, String)> = (0..60)
        .map(|i| (i % 6 == 0, format!("paragraph {i}")))
        .collect();
    let refs: Vec<(bool, &str)> = blocks.iter().map(|(a, t)| (*a, t.as_str())).collect();
    doc(&refs)
}

#[gpui::test]
fn the_element_scrolls_with_the_text_in_the_same_frame(cx: &mut TestAppContext) {
    let mut rig = open(cx, long());
    let before = rig.frame_of(6);
    assert_eq!(rig.laid_out_at(6), Some(before));
    let view = rig.view.clone();
    rig.cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.scroll_by(30.0);
            cx.notify();
        })
    });
    rig.cx.run_until_parked();
    let after = rig.frame_of(6);
    assert_eq!(after.origin.y, before.origin.y - px(30.0));
    assert_eq!(
        rig.laid_out_at(6),
        Some(after),
        "laid out where the text is in this frame"
    );
}

#[gpui::test]
fn a_node_scrolled_off_screen_is_not_built(cx: &mut TestAppContext) {
    let mut rig = open(cx, long());
    assert!(rig.seen.borrow().built.contains(&0));
    let view = rig.view.clone();
    rig.cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.scroll_by(10_000.0);
            cx.notify();
        })
    });
    rig.cx.run_until_parked();
    rig.seen.borrow_mut().built.clear();
    rig.frame();
    let built = rig.seen.borrow().built.clone();
    assert!(!built.is_empty(), "the nodes at the bottom are built");
    assert!(
        built.iter().all(|&block| block > 30),
        "only the nodes on screen: {built:?}"
    );
    let exposed = rig.cx.update(|_, cx| view.read(cx).exposed_nodes().len());
    assert_eq!(rig.cx.update(|_, cx| view.read(cx).hosted_count()), exposed);
}

#[cfg(feature = "reflow")]
struct Switch {
    on: Rc<std::cell::Cell<bool>>,
    ranges: Vec<HiddenRange>,
}

#[cfg(feature = "reflow")]
impl HiddenText for Switch {
    fn hidden(&self, _: &Contents) -> Vec<HiddenRange> {
        if self.on.get() {
            self.ranges.clone()
        } else {
            Vec::new()
        }
    }
}

#[cfg(feature = "reflow")]
#[gpui::test]
fn the_element_follows_the_motion_of_hiding_and_showing(cx: &mut TestAppContext) {
    let document = doc(&[
        (false, "above"),
        (false, "a paragraph that folds away"),
        (true, "inside the aside"),
        (false, "below"),
    ]);
    let folded = {
        let blocks: Vec<_> = document.blocks().collect();
        proseframe::model::Range::new(blocks[0].range.end, blocks[1].range.end)
    };
    let on = Rc::new(std::cell::Cell::new(false));
    let clock = ManualClock::new(1_000);
    let mut rig = {
        let (on, clock) = (on.clone(), clock.clone());
        open_with(cx, document, move |view, _, doc| {
            view.style_mut().set_clock(clock);
            view.style_mut().set_reduced_motion(Some(false));
            doc.with_editor(|editor| {
                editor.set_hidden_text(
                    "switch",
                    Rc::new(Switch {
                        on,
                        ranges: vec![HiddenRange::folded(folded)],
                    }),
                )
            })
            .unwrap();
            view.style_mut().set_reflow(true);
        })
    };
    let before = rig.laid_out_at(2).expect("built");
    on.set(true);
    let view = rig.view.clone();
    let doc = rig.doc.clone();
    rig.cx.update(|_, cx| {
        view.update(cx, |_, cx| {
            doc.with_editor(|editor| editor.rehide()).unwrap();
            cx.notify();
        })
    });
    rig.cx.run_until_parked();
    let total = rig.cx.update(|_, cx| {
        view.read(cx)
            .style()
            .reflow()
            .length()
            .expect("a motion runs")
            .as_millis() as u64
            + 1
    });
    clock.advance(total / 2);
    rig.frame();
    let between = rig.laid_out_at(2).expect("built while moving");
    clock.advance(total);
    rig.frame();
    let after = rig.laid_out_at(2).expect("built after");
    assert!(after.origin.y < before.origin.y, "the fold moved it up");
    assert!(
        between.origin.y < before.origin.y && between.origin.y > after.origin.y,
        "{:?} is between {:?} and {:?}",
        between.origin.y,
        after.origin.y,
        before.origin.y
    );
    assert_eq!(after, rig.frame_of(2));
}

struct Nested<'a> {
    rig: Rig<'a>,
    inner: Entity<EditorView>,
    events: Rc<RefCell<Vec<&'static str>>>,
}

fn nested(cx: &mut TestAppContext) -> Nested<'_> {
    let inner_slot: Rc<RefCell<Option<Entity<EditorView>>>> = Rc::default();
    let events: Rc<RefCell<Vec<&'static str>>> = Rc::default();
    let seen: Rc<RefCell<Seen>> = Rc::default();
    let doc = handle(three());
    let inner_doc = mounted::handle(
        testing::fresh(),
        SurfaceConfig::rich_text(),
        &ManualClock::new(0),
    );
    let (root, cx) = {
        let (inner_slot, events, seen) = (inner_slot.clone(), events.clone(), seen.clone());
        let outer_doc = doc.clone();
        cx.add_window_view(move |_, cx| {
            let inner = cx.new(|cx| mounted::view(&inner_doc, typography(), cx));
            *inner_slot.borrow_mut() = Some(inner.clone());
            let editor = cx.new(|cx| {
                let mut view = mounted::view(&outer_doc, typography(), cx);
                view.nodes().set_node_view(
                    "aside",
                    Rc::new(Chrome {
                        seen,
                        nested: Some(inner),
                    }),
                );
                view
            });
            let log = events.clone();
            cx.subscribe(&editor, move |_, _, event: &EditorEvent, _| match event {
                EditorEvent::FocusLeft => log.borrow_mut().push("left"),
                EditorEvent::FocusReturned => log.borrow_mut().push("returned"),
                _ => {}
            })
            .detach();
            Root { editor }
        })
    };
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let view = cx.update(|_, cx| root.read(cx).editor.clone());
    let inner = inner_slot.borrow().clone().expect("made");
    Nested {
        rig: Rig {
            cx,
            doc,
            view,
            seen,
        },
        inner,
        events,
    }
}

impl Nested<'_> {
    fn inner_point(&mut self) -> gpui::Point<Pixels> {
        let frame = self.rig.frame_of(1);
        point(
            frame.origin.x + px(60.0),
            frame.origin.y + frame.size.height - px(20.0),
        )
    }

    fn inner_focused(&mut self) -> bool {
        let inner = self.inner.clone();
        self.rig
            .cx
            .update(|window, cx| inner.focus_handle(cx).is_focused(window))
    }

    fn outer_text(&mut self) -> String {
        mounted::model(&self.rig.doc, |d| d.block_text(1).unwrap())
    }

    fn select_in_outer(&mut self) -> (usize, usize) {
        let start = self.rig.block_start(1);
        let view = self.rig.view.clone();
        let doc = self.rig.doc.clone();
        self.rig.cx.update(|window, cx| {
            let handle = view.focus_handle(cx);
            focus(&handle, window, cx);
            view.update(cx, |_, cx| {
                doc.with_editor(|editor| {
                    editor.set_selection(proseframe::engine::Selection::new(start + 2, start + 8))
                })
                .unwrap()
                .unwrap();
                cx.notify();
            });
        });
        self.rig.cx.run_until_parked();
        self.rig.selection()
    }
}

#[gpui::test]
fn a_press_in_a_nested_editor_never_reaches_the_outer_one(cx: &mut TestAppContext) {
    let mut n = nested(cx);
    let selected = n.select_in_outer();
    let at = n.inner_point();
    n.rig.cx.simulate_click(at, Modifiers::none());
    n.rig.cx.run_until_parked();
    assert!(n.inner_focused(), "the nested editor took focus");
    assert!(!n.rig.focused(), "the outer one gave it up");
    assert_eq!(n.rig.selection(), selected, "the outer selection is kept");
    assert_eq!(*n.events.borrow(), ["left"]);
}

#[gpui::test]
fn the_nested_editors_slot_keeps_its_hosts_hover_and_stops_presses(cx: &mut TestAppContext) {
    let mut n = nested(cx);
    let inside: Rc<RefCell<Vec<bool>>> = Rc::default();
    let log = inside.clone();
    n.rig
        .doc
        .add_feature(Feature::new("inside").extension(move || Inside(log.clone())))
        .unwrap();
    n.rig.cx.run_until_parked();
    let selected = n.select_in_outer();
    let at = n.inner_point();
    n.rig.cx.simulate_mouse_move(at, None, Modifiers::none());
    n.rig.frame();
    let seen = n.rig.seen.clone();
    assert_eq!(
        seen.borrow().card_hovered.last(),
        Some(&true),
        "the card is hovered over its field"
    );
    assert_eq!(
        seen.borrow().hovered.last(),
        Some(&true),
        "and so is the hover region under the field"
    );
    assert_eq!(
        inside.borrow().last(),
        Some(&true),
        "the outer editor sees it inside"
    );

    n.rig.cx.simulate_click(at, Modifiers::none());
    n.rig.cx.run_until_parked();
    assert!(n.inner_focused(), "the press is the nested editor's");
    assert!(!n.rig.focused(), "not the outer one's");
    assert_eq!(n.rig.selection(), selected, "the outer selection is kept");
    assert_eq!(seen.borrow().card_presses, 0, "the card never heard it");
    assert_eq!(seen.borrow().card_hovered.last(), Some(&true));

    let frame = n.rig.frame_of(1);
    n.rig.cx.simulate_click(
        point(frame.origin.x + px(60.0), frame.origin.y + px(24.0 + 10.0)),
        Modifiers::none(),
    );
    n.rig.cx.run_until_parked();
    assert_eq!(seen.borrow().card_presses, 1);
    assert!(n.rig.focused());
}

struct Keys(Rc<RefCell<Vec<String>>>);

impl Extension for Keys {
    fn key_down(&mut self, key: &proseframe::engine::Keystroke, _host: &mut Host<'_>) -> Handled {
        self.0.borrow_mut().push(key.key.clone());
        Handled::Pass
    }
}

#[gpui::test]
fn keys_a_nested_editor_passes_on_do_not_reach_the_outer_one(cx: &mut TestAppContext) {
    let mut n = nested(cx);
    let outer_keys: Rc<RefCell<Vec<String>>> = Rc::default();
    let log = outer_keys.clone();
    let view = n.rig.view.clone();
    n.rig
        .doc
        .add_feature(Feature::new("keys").extension(move || Keys(log.clone())))
        .unwrap();
    n.rig.cx.run_until_parked();
    let selected = n.select_in_outer();
    let text = n.outer_text();
    let at = n.inner_point();
    n.rig.cx.simulate_click(at, Modifiers::none());
    n.rig.cx.run_until_parked();
    assert!(n.inner_focused());
    n.rig
        .cx
        .simulate_keystrokes("backspace left up delete cmd-z escape tab");
    n.rig.cx.run_until_parked();
    assert_eq!(
        *outer_keys.borrow(),
        Vec::<String>::new(),
        "no key reached it"
    );
    assert_eq!(n.outer_text(), text, "the outer text is untouched");
    assert_eq!(n.rig.selection(), selected, "the outer selection is kept");
    n.rig.cx.update(|window, cx| {
        let handle = view.focus_handle(cx);
        focus(&handle, window, cx);
    });
    n.rig.cx.run_until_parked();
    n.rig.cx.simulate_keystrokes("escape");
    assert_eq!(*outer_keys.borrow(), ["escape"]);
}

#[gpui::test]
fn the_outer_editor_says_when_focus_left_for_a_hosted_element_and_returned(
    cx: &mut TestAppContext,
) {
    let mut n = nested(cx);
    let selected = n.select_in_outer();
    let at = n.inner_point();
    n.rig.cx.simulate_click(at, Modifiers::none());
    n.rig.cx.run_until_parked();
    assert_eq!(*n.events.borrow(), ["left"]);
    let view = n.rig.view.clone();
    n.rig.cx.update(|window, cx| {
        let handle = view.focus_handle(cx);
        focus(&handle, window, cx);
    });
    n.rig.cx.run_until_parked();
    assert!(n.rig.focused());
    assert_eq!(*n.events.borrow(), ["left", "returned"]);
    assert_eq!(n.rig.selection(), selected);
    n.rig.cx.simulate_input("x");
    assert_ne!(n.outer_text(), "inside the aside, a line of text");
}

#[derive(Default)]
struct Grown {
    room: std::cell::Cell<f32>,
    wants: std::cell::Cell<f32>,
    painted: RefCell<Vec<f32>>,
    built: std::cell::Cell<usize>,
    invalidator: RefCell<Option<proseframe::extension::node::InsetsInvalidator>>,
}

struct Growing(Rc<Grown>);

impl NodeView for Growing {
    fn insets(&self, _node: &NodeInfo<'_>, _text: &dyn MeasureText) -> Insets {
        Insets::new(0.0, 0.0, 0.0, self.0.room.get())
    }
}

impl GpuiNodeView for Growing {
    fn element(
        &self,
        node: &NodeInfo<'_>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<AnyElement> {
        let grown = self.0.clone();
        grown.built.set(grown.built.get() + 1);
        let measured = grown.clone();
        let painted = grown.clone();
        let which = node.node.clone();
        let height = node.frame.height;
        Some(
            canvas(
                move |_, _, _| {
                    let wants = measured.wants.get();
                    if wants != measured.room.get() {
                        measured.room.set(wants);
                        if let Some(invalidator) = &*measured.invalidator.borrow() {
                            invalidator.invalidate(which.clone());
                        }
                    }
                },
                move |_, _, _, _| painted.painted.borrow_mut().push(height),
            )
            .size_full()
            .into_any_element(),
        )
    }
}

#[gpui::test]
fn a_footer_measured_in_the_frame_gets_its_room_in_that_frame(cx: &mut TestAppContext) {
    let grown: Rc<Grown> = Rc::default();
    grown.room.set(8.0);
    grown.wants.set(8.0);
    let view = grown.clone();
    let mut rig = open_with(cx, three(), move |editor, _, _| {
        *view.invalidator.borrow_mut() = Some(editor.insets_invalidator());
        editor
            .nodes()
            .set_node_view("aside", Rc::new(Growing(view.clone())));
    });
    rig.frame();
    let before = rig.frame_of(1);
    let view = rig.view.clone();
    let top_after = |rig: &mut Rig<'_>| {
        rig.cx
            .update(|_, cx| view.update(cx, |view, _| view.layout_mut().block_top(2)))
    };
    let after_text = top_after(&mut rig);
    grown.painted.borrow_mut().clear();
    grown.built.set(0);
    let framed = |rig: &mut Rig<'_>| rig.cx.update(|_, cx| view.read(cx).frame_stats().frame);
    let before_frames = framed(&mut rig);

    grown.wants.set(40.0);
    rig.frame();
    assert_eq!(grown.painted.borrow().len(), 1, "one draw");
    assert_eq!(
        framed(&mut rig) - before_frames,
        2,
        "the view was framed again inside that draw"
    );
    let frame = rig.frame_of(1);
    assert_eq!(
        f32::from(frame.size.height),
        f32::from(before.size.height) + 32.0,
        "the node keeps the new room"
    );
    let painted = grown.painted.borrow().clone();
    assert!(!painted.is_empty(), "the frame painted the element");
    assert!(
        painted.iter().all(|h| *h == f32::from(frame.size.height)),
        "every paint was at the new height, none at the old: {painted:?}"
    );
    assert_eq!(grown.built.get(), 2, "hosted twice in that one frame");
    assert_eq!(
        top_after(&mut rig),
        after_text + 32.0,
        "the block after it moved down by the new room"
    );

    grown.built.set(0);
    let before_frames = framed(&mut rig);
    rig.frame();
    assert_eq!(grown.built.get(), 1);
    assert_eq!(framed(&mut rig) - before_frames, 1, "and once a draw after");
}

#[gpui::test]
fn a_selection_inside_a_node_is_painted_in_its_views_fill(cx: &mut TestAppContext) {
    use proseframe::adapter::front_end::paint::Step;
    use proseframe::engine::Selection;
    use proseframe::view::MonoShaper;
    use proseframe::view::theme::{Color, Theme};

    const TINT: Color = Color::rgb(0x00aa55);
    struct Tinted;
    impl NodeView for Tinted {
        fn selection_color(&self, _node: &NodeInfo<'_>) -> Option<Color> {
            Some(TINT)
        }
    }
    impl GpuiNodeView for Tinted {}

    let doc = handle(doc(&[
        (false, "before"),
        (true, "inside"),
        (false, "after"),
    ]));
    let view = cx.new(|cx| mounted::view(&doc, typography(), cx));
    let (from, to) = mounted::model(&doc, |d| {
        (
            d.block(0).unwrap().range.start + 2,
            d.block(2).unwrap().range.start + 3,
        )
    });
    doc.with_editor(|editor| editor.set_selection(Selection::new(from, to)))
        .unwrap()
        .unwrap();
    let theme = Theme::light();
    let bounds = Bounds::new(point(px(0.0), px(0.0)), gpui::size(px(WIDTH), px(HEIGHT)));
    let pre = view.update(cx, |view, _| {
        view.nodes().set_node_view("aside", Rc::new(Tinted));
        view.prepaint_with(bounds, theme, &MonoShaper { advance: 10.0 }, true)
    });
    let fills: Vec<Color> = pre
        .steps
        .iter()
        .filter_map(|step| match step {
            Step::Quad(quad) if [theme.selection, TINT].contains(&quad.fill) => Some(quad.fill),
            _ => None,
        })
        .collect();
    assert_eq!(fills, vec![theme.selection, TINT, theme.selection]);
}
