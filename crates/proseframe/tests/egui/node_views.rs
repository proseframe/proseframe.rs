use crate::egui::common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use common::{Handle, PIXELS_PER_POINT, context, engine, model};
use proseframe::document::Feature;
use proseframe::egui::{EditorWidget, EguiNodeView};
use proseframe::engine::{Access, Selection, SurfaceConfig};
use proseframe::extension::Extension;
use proseframe::extension::node::{HostedFocus, Insets, NodeInfo, NodeRef, NodeView};
use proseframe::extension::{Handled, Host, MeasureText, PointerEvent};
use proseframe::model::{Block, BlockSpec, Document, Schema, testing};
use proseframe::view::clock::ManualClock;

const SIZE: [f32; 2] = [700.0, 500.0];

fn schema() -> Schema {
    let mut schema = Schema::builtin();
    schema.add_block(BlockSpec::container("aside")).unwrap();
    schema
}

fn three() -> Document {
    let mut doc = testing::fresh_with_schema(schema());
    doc.insert(1, "before the aside").unwrap();
    doc.split_block(doc.len(), Block::new("paragraph").within("aside"))
        .unwrap();
    doc.insert(doc.len(), "inside the aside, a line of text")
        .unwrap();
    doc.split_block(doc.len(), Block::new("paragraph")).unwrap();
    doc.insert(doc.len(), "after the aside").unwrap();
    doc.take_changes();
    doc
}

#[derive(Default)]
struct Seen {
    clicks: Cell<usize>,
    hovered: Cell<bool>,
    contains: Cell<bool>,
    shown: Cell<usize>,
}

struct Chrome {
    seen: Rc<Seen>,
    nested: Option<Rc<RefCell<EditorWidget>>>,
}

impl NodeView for Chrome {
    fn insets(&self, _node: &NodeInfo<'_>, _text: &dyn MeasureText) -> Insets {
        let bottom = if self.nested.is_some() { 60.0 } else { 8.0 };
        Insets::new(30.0, 8.0, 24.0, bottom)
    }
}

impl EguiNodeView for Chrome {
    fn ui(&self, _node: &NodeInfo<'_>, ui: &mut egui::Ui, frame: egui::Rect) {
        self.seen.shown.set(self.seen.shown.get() + 1);
        let region = ui.interact(frame, ui.id().with("hover"), egui::Sense::hover());
        self.seen.hovered.set(region.hovered());
        self.seen.contains.set(region.contains_pointer());
        let button = egui::Rect::from_min_size(frame.min, egui::vec2(20.0, 20.0));
        if ui.put(button, egui::Button::new("x")).clicked() {
            self.seen.clicks.set(self.seen.clicks.get() + 1);
        }
        if let Some(nested) = &self.nested {
            let slot = egui::Rect::from_min_size(
                egui::pos2(frame.min.x + 30.0, frame.max.y - 50.0),
                egui::vec2(300.0, 44.0),
            );
            nested.borrow_mut().show_in(ui, slot);
        }
    }
}

struct Inside(Rc<RefCell<Vec<bool>>>);

impl Extension for Inside {
    fn mouse_move(&mut self, event: &PointerEvent, _host: &mut Host<'_>) -> Handled {
        self.0.borrow_mut().push(event.inside);
        Handled::Pass
    }
}

struct Harness {
    ctx: egui::Context,
    doc: Handle,
    widget: EditorWidget,
    seen: Rc<Seen>,
    nested: Option<Rc<RefCell<EditorWidget>>>,
    time: f64,
}

fn editor(document: Document, ctx: &egui::Context) -> (Handle, EditorWidget) {
    let mut config = SurfaceConfig::rich_text();
    config.allowed_blocks = SurfaceConfig::every_block_of(document.schema());
    let (doc, mut widget) = common::mounted(document, config, ctx);
    widget.front_end_mut().set_clock(ManualClock::new(0));
    (doc, widget)
}

impl Harness {
    fn new(document: Document, nested: bool) -> Harness {
        let ctx = context();
        let seen: Rc<Seen> = Rc::default();
        let nested = nested.then(|| {
            let mut inner = editor(testing::fresh(), &ctx).1.id_salt("inner");
            inner.autofocus = false;
            Rc::new(RefCell::new(inner))
        });
        let (doc, widget) = editor(document, &ctx);
        let mut widget = widget.id_salt("outer");
        widget.autofocus = false;
        widget.nodes().set_node_view(
            "aside",
            Rc::new(Chrome {
                seen: seen.clone(),
                nested: nested.clone(),
            }),
        );
        let mut harness = Harness {
            ctx,
            doc,
            widget,
            seen,
            nested,
            time: 1.0,
        };
        for _ in 0..3 {
            harness.pass(Vec::new());
        }
        harness
    }

    fn pass(&mut self, events: Vec<egui::Event>) {
        self.time += 0.05;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(SIZE[0], SIZE[1]),
            )),
            time: Some(self.time),
            events,
            ..egui::RawInput::default()
        };
        let ctx = self.ctx.clone();
        let widget = &mut self.widget;
        let mut output = ctx.run_ui(input, |ui| {
            let rect = ui.max_rect();
            widget.show_in(ui, rect);
        });
        output.textures_delta.clear();
        let _ = ctx.tessellate(output.shapes, PIXELS_PER_POINT);
    }

    fn click(&mut self, at: egui::Pos2) {
        self.pass(vec![
            egui::Event::PointerMoved(at),
            button(at, true),
            button(at, false),
        ]);
        self.pass(Vec::new());
    }

    fn key(&mut self, key: egui::Key) {
        self.pass(vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
    }

    fn frame(&mut self) -> egui::Rect {
        let pos = model(&self.doc, |doc| doc.block(1).unwrap().range.start);
        self.widget
            .nodes()
            .node_frame(&NodeRef::container(pos, 0))
            .expect("the aside has a frame")
    }

    fn selection(&self) -> (usize, usize) {
        let selection = engine(&self.doc, |editor| editor.selection());
        (selection.anchor(), selection.head())
    }

    fn focused(&self) -> bool {
        let id = self.widget.node_id().expect("shown");
        self.ctx.memory(|memory| memory.has_focus(id))
    }

    fn inner_focused(&self) -> bool {
        let inner = self.nested.as_ref().expect("nested").borrow();
        let id = inner.node_id().expect("shown");
        self.ctx.memory(|memory| memory.has_focus(id))
    }
}

fn button(at: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

#[test]
fn the_nodes_ui_is_shown_at_its_frame_every_pass() {
    let mut h = Harness::new(three(), false);
    let shown = h.seen.shown.get();
    h.pass(Vec::new());
    assert_eq!(h.seen.shown.get(), shown + 1, "once a pass");
    let frame = h.frame();
    assert_eq!(h.widget.exposed_nodes().len(), 1);
    let node = &h.widget.exposed_nodes()[0];
    let (x, y) = h.widget.origin();
    assert_eq!(frame.min, egui::pos2(x + node.frame.x, y + node.frame.y));
    assert_eq!(frame.width(), node.frame.width);
}

#[test]
fn a_press_on_a_nodes_button_fires_it_and_leaves_the_editor_alone() {
    let mut h = Harness::new(three(), false);
    let before = h.selection();
    let frame = h.frame();
    h.click(frame.min + egui::vec2(10.0, 10.0));
    assert_eq!(h.seen.clicks.get(), 1, "the button fired");
    assert!(!h.focused(), "the editor did not take focus");
    assert_eq!(h.selection(), before, "nor move its selection");
}

#[test]
fn a_press_on_the_hover_region_places_the_caret() {
    let mut h = Harness::new(three(), false);
    let frame = h.frame();
    let start = model(&h.doc, |doc| doc.block(1).unwrap().range.start) + 1;
    h.click(frame.min + egui::vec2(80.0, 24.0 + 10.0));
    assert_eq!(h.seen.clicks.get(), 0);
    assert!(h.focused(), "the press reached the editor");
    let (anchor, head) = h.selection();
    assert_eq!(anchor, head);
    assert!(
        head > start && head < start + 32,
        "the caret is in the aside's text: {head} ({start}..)"
    );
}

#[test]
fn a_move_over_the_nodes_widgets_hovers_them_and_the_view_sees_it_outside() {
    let inside: Rc<RefCell<Vec<bool>>> = Rc::default();
    let mut h = Harness::new(three(), false);
    let made = inside.clone();
    h.doc
        .add_feature(Feature::new("inside").extension(move || Inside(made.clone())))
        .unwrap();
    let frame = h.frame();
    let over_button = frame.min + egui::vec2(10.0, 10.0);
    h.pass(vec![egui::Event::PointerMoved(over_button)]);
    h.pass(vec![egui::Event::PointerMoved(over_button)]);
    assert_eq!(inside.borrow().last(), Some(&false), "over the button");
    let over_text = frame.min + egui::vec2(120.0, 34.0);
    h.pass(vec![egui::Event::PointerMoved(over_text)]);
    h.pass(vec![egui::Event::PointerMoved(over_text)]);
    assert_eq!(
        inside.borrow().last(),
        Some(&true),
        "over the hover region the text still has the pointer"
    );
    assert!(h.seen.hovered.get(), "the hover region heard the pointer");
}

impl Harness {
    fn select_in_outer(&mut self) -> (usize, usize) {
        let start = model(&self.doc, |doc| doc.block(1).unwrap().range.start) + 1;
        let id = self.widget.node_id().expect("shown");
        self.ctx.memory_mut(|memory| memory.request_focus(id));
        engine(&self.doc, |editor| {
            editor.set_selection(Selection::new(start + 2, start + 8))
        })
        .unwrap();
        self.pass(Vec::new());
        assert!(self.focused());
        self.selection()
    }

    fn inner_point(&mut self) -> egui::Pos2 {
        let frame = self.frame();
        egui::pos2(frame.min.x + 60.0, frame.max.y - 28.0)
    }

    fn outer_text(&self) -> String {
        model(&self.doc, |doc| doc.block_text(1).unwrap())
    }
}

#[test]
fn a_press_in_a_nested_editor_never_reaches_the_outer_one() {
    let mut h = Harness::new(three(), true);
    let selected = h.select_in_outer();
    let at = h.inner_point();
    h.click(at);
    assert!(h.inner_focused(), "the nested editor took focus");
    assert!(!h.focused(), "the outer one gave it up");
    assert_eq!(h.selection(), selected, "the outer selection is kept");
    assert_eq!(h.widget.take_hosted_focus(), [HostedFocus::Left]);
}

#[test]
fn a_nodes_region_contains_the_pointer_over_its_nested_editor() {
    let mut h = Harness::new(three(), true);
    let at = h.inner_point();
    h.pass(vec![egui::Event::PointerMoved(at)]);
    h.pass(vec![egui::Event::PointerMoved(at)]);
    assert!(
        h.seen.contains.get(),
        "the node's region contains the pointer"
    );
    assert!(
        !h.seen.hovered.get(),
        "egui hovers only the nested editor, the interactive widget on top"
    );
}

#[test]
fn keys_a_nested_editor_passes_on_do_not_reach_the_outer_one() {
    let mut h = Harness::new(three(), true);
    let selected = h.select_in_outer();
    let text = h.outer_text();
    let at = h.inner_point();
    h.click(at);
    assert!(h.inner_focused());
    for key in [
        egui::Key::Backspace,
        egui::Key::ArrowLeft,
        egui::Key::ArrowUp,
        egui::Key::Delete,
        egui::Key::Escape,
    ] {
        h.key(key);
    }
    assert_eq!(h.outer_text(), text, "the outer text is untouched");
    assert_eq!(h.selection(), selected, "the outer selection is kept");
}

#[test]
fn the_outer_editor_reports_focus_leaving_for_a_nodes_widget_and_returning() {
    let mut h = Harness::new(three(), true);
    let selected = h.select_in_outer();
    assert_eq!(h.widget.take_hosted_focus(), []);
    let at = h.inner_point();
    h.click(at);
    assert_eq!(h.widget.take_hosted_focus(), [HostedFocus::Left]);
    let id = h.widget.node_id().expect("shown");
    h.ctx.memory_mut(|memory| memory.request_focus(id));
    h.pass(Vec::new());
    assert!(h.focused());
    assert_eq!(h.widget.take_hosted_focus(), [HostedFocus::Returned]);
    assert_eq!(h.selection(), selected);
}

#[test]
fn a_footer_measured_in_the_pass_gets_its_room_in_that_frame() {
    use proseframe::extension::node::InsetsInvalidator;
    use std::cell::Cell;

    #[derive(Default)]
    struct Grown {
        room: Cell<f32>,
        wants: Cell<f32>,
        shown: RefCell<Vec<f32>>,
        invalidator: RefCell<Option<InsetsInvalidator>>,
    }
    struct Growing(Rc<Grown>);
    impl NodeView for Growing {
        fn insets(&self, _node: &NodeInfo<'_>, _text: &dyn MeasureText) -> Insets {
            Insets::new(0.0, 0.0, 0.0, self.0.room.get())
        }
    }
    impl EguiNodeView for Growing {
        fn ui(&self, node: &NodeInfo<'_>, _ui: &mut egui::Ui, frame: egui::Rect) {
            self.0.shown.borrow_mut().push(frame.height());
            let wants = self.0.wants.get();
            if wants != self.0.room.get() {
                self.0.room.set(wants);
                if let Some(invalidator) = &*self.0.invalidator.borrow() {
                    invalidator.invalidate(node.node.clone());
                }
            }
        }
    }

    let mut h = Harness::new(three(), false);
    let grown: Rc<Grown> = Rc::default();
    grown.room.set(8.0);
    grown.wants.set(8.0);
    *grown.invalidator.borrow_mut() = Some(h.widget.insets_invalidator());
    h.widget
        .nodes()
        .set_node_view("aside", Rc::new(Growing(grown.clone())));
    h.pass(Vec::new());
    let before = h.frame();
    grown.shown.borrow_mut().clear();

    grown.wants.set(40.0);
    h.pass(Vec::new());
    let after = h.frame();
    assert_eq!(after.height(), before.height() + 32.0);
    let shown = grown.shown.borrow().clone();
    assert_eq!(
        shown,
        [before.height(), after.height()],
        "the pass that asked was run again, in the same frame, at the new height"
    );
}

#[test]
fn a_gap_cursor_between_two_cards_is_drawn_between_their_frames() {
    let mut schema = Schema::builtin();
    schema
        .add_block(BlockSpec::container("card").instanced().isolating())
        .unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    doc.set_block_type(0, Block::new("paragraph").with_parents(["card:c1"]))
        .unwrap();
    doc.insert(doc.len(), "the first card").unwrap();
    doc.split_block(doc.len(), Block::new("paragraph").with_parents(["card:c2"]))
        .unwrap();
    doc.insert(doc.len(), "the second card").unwrap();
    doc.take_changes();
    let ctx = context();
    let (handle, mut widget) = editor(doc, &ctx);
    widget.nodes().set_node_view(
        "card",
        Rc::new(Chrome {
            seen: Rc::default(),
            nested: None,
        }),
    );
    let second = model(&handle, |doc| doc.block(1).unwrap().range.start);
    engine(&handle, |editor| {
        editor.set_selection(Selection::gap(second, 0))
    })
    .unwrap();
    let shaper = common::shaper();
    let prepared = widget.prepare(&shaper, (SIZE[0], SIZE[1]));
    let line = prepared.decorations.gap_cursor.expect("the gap's line");
    let first = widget
        .layout_mut()
        .node_frame(&NodeRef::container(0, 0))
        .expect("the first card's frame");
    let second = widget
        .layout_mut()
        .node_frame(&NodeRef::container(second, 0))
        .expect("the second card's frame");
    let rise = widget.layout().typography().gap_cursor.rise;
    assert!(
        (line.y - (second.y - rise)).abs() < 0.01,
        "{line:?} {second:?}"
    );
    assert!(
        line.y >= first.bottom() && line.bottom() <= second.y,
        "the line {line:?} stands between {first:?} and {second:?}"
    );
    let (x, y) = widget.origin();
    let reported = widget.gap_cursor_frame().expect("the gap's line");
    assert_eq!(reported.min, egui::pos2(x + line.x, y + line.y));
    assert_eq!(reported.size(), egui::vec2(line.width, line.height));
    handle.set_access(Access::ReadOnly).unwrap();
    widget.prepare(&shaper, (SIZE[0], SIZE[1]));
    assert_eq!(widget.gap_cursor_frame(), None, "none without input");
}
