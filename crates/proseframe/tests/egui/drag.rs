use crate::egui::common;
use crate::support::schema_with_aside;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use common::{Handle, PIXELS_PER_POINT, context};
use proseframe::adapter::front_end::paint::ImageRefusal;
use proseframe::document::Feature;
use proseframe::egui::{EditorWidget, EguiNodeView};
use proseframe::engine::{NodeRef, SurfaceConfig};
use proseframe::extension::Extension;
use proseframe::extension::node::{Insets, NodeInfo, NodeView};
use proseframe::extension::{Autoscroll, Gesture, GestureEvent, Host, MeasureText};
use proseframe::model::{Block, Document, testing};
use proseframe::view::clock::ManualClock;
use proseframe::view::presentation::{NodeLook, Presentation};

const SIZE: [f32; 2] = [700.0, 500.0];

fn three() -> Document {
    let mut doc = testing::fresh_with_schema(schema_with_aside());
    doc.insert(1, "before the aside").unwrap();
    doc.split_block(
        doc.len(),
        Block::new("paragraph").with_parents(["aside:a1"]),
    )
    .unwrap();
    doc.insert(doc.len(), "inside the aside, a line of text")
        .unwrap();
    doc.split_block(doc.len(), Block::new("paragraph")).unwrap();
    doc.insert(doc.len(), "after the aside").unwrap();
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
    pressed: Rc<Cell<bool>>,
    shown: Rc<Cell<usize>>,
}

impl NodeView for Grip {
    fn insets(&self, _node: &NodeInfo<'_>, _text: &dyn MeasureText) -> Insets {
        Insets::new(30.0, 4.0, 4.0, 4.0)
    }
}

impl EguiNodeView for Grip {
    fn ui(&self, _node: &NodeInfo<'_>, ui: &mut egui::Ui, frame: egui::Rect) {
        self.shown.set(self.shown.get() + 1);
        let grip = egui::Rect::from_min_size(frame.min, egui::vec2(20.0, 20.0));
        let response = ui.interact(grip, ui.id().with("grip"), egui::Sense::click_and_drag());
        if response.is_pointer_button_down_on() && ui.input(|i| i.pointer.any_pressed()) {
            self.pressed.set(true);
        }
    }
}

struct Harness {
    ctx: egui::Context,
    doc: Handle,
    widget: EditorWidget,
    heard: Heard,
    pressed: Rc<Cell<bool>>,
    shown: Rc<Cell<usize>>,
    time: f64,
    image: Option<(NodeRef, egui::emath::TSTransform)>,
    painted: Option<Result<(), ImageRefusal>>,
    shapes: usize,
}

impl Harness {
    fn new() -> Harness {
        let document = three();
        let mut config = SurfaceConfig::rich_text();
        config.allowed_blocks = SurfaceConfig::every_block_of(document.schema());
        let ctx = context();
        let (doc, widget) = common::mounted(document, config, &ctx);
        let mut widget = widget.id_salt("doc");
        widget.front_end_mut().set_clock(ManualClock::new(0));
        widget.autofocus = false;
        let heard = Heard::default();
        let made = heard.clone();
        doc.add_feature(Feature::new("reorder").extension(move || Reorder(made.clone())))
            .unwrap();
        let (pressed, shown) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(0)));
        widget.nodes().set_node_view(
            "aside",
            Rc::new(Grip {
                pressed: pressed.clone(),
                shown: shown.clone(),
            }),
        );
        let mut harness = Harness {
            ctx,
            doc,
            widget,
            heard,
            pressed,
            shown,
            time: 1.0,
            image: None,
            painted: None,
            shapes: 0,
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
        let image = self.image;
        let mut painted = None;
        let mut output = ctx.run_ui(input, |ui| {
            let rect = ui.max_rect();
            widget.show_in(ui, rect);
            if let Some((node, transform)) = image {
                let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("lifted"));
                let painter = ui.ctx().layer_painter(layer);
                painted = Some(widget.paint_node_image(&painter, node, transform, 0.9));
            }
        });
        self.painted = painted;
        self.shapes = output.shapes.len();
        output.textures_delta.clear();
        let _ = ctx.tessellate(output.shapes, PIXELS_PER_POINT);
        if self.pressed.replace(false) && self.widget.front_end().gesture().is_none() {
            let gesture = Gesture::new(Autoscroll::NearEdge(48.0), None);
            self.widget
                .begin_gesture::<Reorder>(gesture, &self.ctx.clone());
        }
    }

    fn grip(&mut self) -> egui::Pos2 {
        let pos = common::model(&self.doc, |doc| doc.block(1).unwrap().range.start);
        let frame = self
            .widget
            .nodes()
            .node_frame(&proseframe::extension::node::NodeRef::container(pos, 0))
            .expect("the aside has a frame");
        frame.min + egui::vec2(10.0, 10.0)
    }

    fn node(&self) -> NodeRef {
        let pos = common::model(&self.doc, |doc| doc.block(1).unwrap().range.start);
        NodeRef {
            pos,
            level: Some(0),
        }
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
fn a_drag_begun_for_a_nodes_widget_holds_egui_drag_until_the_release() {
    let mut h = Harness::new();
    let grip = h.grip();
    h.pass(vec![egui::Event::PointerMoved(grip), button(grip, true)]);
    assert!(
        h.widget.front_end().gesture().is_some(),
        "the grip's press began the drag"
    );
    let id = h.widget.node_id().unwrap();
    assert_eq!(h.ctx.dragged_id(), Some(id), "the editor holds egui's drag");
    let node = h.node();
    h.widget
        .style_mut()
        .set_presentation(Presentation::new().with_node(node, NodeLook::collapsed()));
    h.pass(Vec::new());
    let shown = h.shown.get();
    h.pass(vec![egui::Event::PointerMoved(egui::pos2(200.0, 200.0))]);
    h.pass(vec![egui::Event::PointerMoved(egui::pos2(900.0, 900.0))]);
    assert_eq!(h.shown.get(), shown, "the grip is not shown any more");
    assert_eq!(
        h.ctx.dragged_id(),
        Some(id),
        "the drag is still the editor's"
    );
    h.pass(vec![button(egui::pos2(900.0, 900.0), false)]);
    let heard = h.heard.borrow().clone();
    assert_eq!(heard.first().map(String::as_str), Some("move inside=true"));
    assert_eq!(heard.last().map(String::as_str), Some("end"));
    assert!(heard.contains(&"move inside=false".to_owned()), "{heard:?}");
    assert!(
        heard[..heard.len() - 1]
            .iter()
            .all(|line| line.starts_with("move"))
    );
    assert!(h.widget.front_end().gesture().is_none());
    h.pass(Vec::new());
    assert_eq!(h.ctx.dragged_id(), None);
}

#[test]
fn escape_cancels_a_drag_on_egui() {
    let mut h = Harness::new();
    let grip = h.grip();
    h.pass(vec![egui::Event::PointerMoved(grip), button(grip, true)]);
    assert!(h.widget.front_end().gesture().is_some());
    h.pass(vec![egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    assert_eq!(h.heard.borrow().as_slice(), ["cancel"]);
    assert!(h.widget.front_end().gesture().is_none());
}

#[test]
fn a_nodes_image_is_painted_on_a_layer_the_host_picks() {
    let mut h = Harness::new();
    h.pass(Vec::new());
    let without = h.shapes;
    let node = h.node();
    let at = egui::emath::TSTransform::new(egui::vec2(40.0, 300.0), 1.05);
    h.image = Some((node, at));
    h.pass(Vec::new());
    assert_eq!(h.painted, Some(Ok(())));
    assert!(h.shapes > without, "the image's shapes were added");
    h.image = Some((
        node,
        egui::emath::TSTransform::new(egui::vec2(40.0, 300.0), f32::NAN),
    ));
    h.pass(Vec::new());
    assert_eq!(h.painted, Some(Err(ImageRefusal::Scale)));
    assert_eq!(h.shapes, without);
}

#[test]
fn a_nodes_room_is_what_collapsing_it_takes_out_of_the_flow() {
    let mut h = Harness::new();
    let node = h.node();
    let ctx = h.ctx.clone();
    let room = h
        .widget
        .nodes()
        .node_room(&ctx, node)
        .expect("the aside is found");
    let after = h.widget.layout_mut().block_top(2);
    h.widget
        .style_mut()
        .set_presentation(Presentation::new().with_node(node, NodeLook::collapsed()));
    h.pass(Vec::new());
    assert!(
        (h.widget.layout_mut().block_top(2) - (after - room)).abs() < 0.01,
        "{room}"
    );
}
