use crate::egui::common;

use common::{Handle, PIXELS_PER_POINT, context, engine, model};
use proseframe::egui::EditorWidget;
use proseframe::engine::SurfaceConfig;
use proseframe_review::ReviewExtension;
use proseframe_review::sample::{self, reviewed_document};

const SIZE: [f32; 2] = [900.0, 760.0];

struct Harness {
    ctx: egui::Context,
    doc: Handle,
    widget: EditorWidget,
    time: f64,
    cursor: egui::CursorIcon,
    clipboard: Option<String>,
    shapes: Vec<egui::epaint::ClippedShape>,
}

impl Harness {
    fn new() -> Harness {
        let ctx = context();
        let sample = reviewed_document();
        let (doc, mut widget) = common::mounted(sample.document, SurfaceConfig::rich_text(), &ctx);
        widget
            .front_end_mut()
            .set_clock(proseframe::view::clock::ManualClock::new(0));
        doc.add_feature(proseframe_review::feature(sample::colors()))
            .unwrap();
        let mut harness = Harness {
            ctx,
            doc,
            widget,
            time: 1.0,
            cursor: egui::CursorIcon::Default,
            clipboard: None,
            shapes: Vec::new(),
        };
        harness.pass(Vec::new());
        harness.pass(Vec::new());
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
        self.cursor = output.platform_output.cursor_icon;
        for command in &output.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = command {
                self.clipboard = Some(text.clone());
            }
        }
        self.shapes = output.shapes.clone();
        let _ = ctx.tessellate(output.shapes, PIXELS_PER_POINT);
    }

    fn review(&self) -> &ReviewExtension {
        self.widget
            .front_end()
            .extension::<ReviewExtension>()
            .expect("the feature made one for the widget")
    }

    fn marker(&self, at: usize) -> egui::Pos2 {
        let markers = self.review().markers();
        let marker = markers.get(at).expect("a comment with a marker");
        let origin = self.widget.origin();
        egui::pos2(
            origin.0 + marker.rect.x + marker.rect.width / 2.0,
            origin.1 + marker.rect.y + marker.rect.height / 2.0,
        )
    }

    fn point_for(&mut self, pos: usize) -> egui::Pos2 {
        let shaper = self.widget.shaper().expect("a pass has run");
        let origin = self.widget.origin();
        let rect = self
            .widget
            .with_layout(|layout, doc| layout.bounds_for_position(&doc, pos, shaper.as_ref()));
        egui::pos2(
            origin.0 + rect.x + 0.5,
            origin.1 + rect.y + rect.height / 2.0,
        )
    }

    fn hover(&mut self, at: egui::Pos2) {
        self.pass(vec![egui::Event::PointerMoved(at)]);
    }

    fn clicks(&mut self, at: egui::Pos2, n: usize) {
        let mut events = vec![egui::Event::PointerMoved(at)];
        for _ in 0..n {
            events.push(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            });
            events.push(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
        }
        self.pass(events);
    }

    fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        self.pass(vec![
            egui::Event::ModifiersChanged(modifiers),
            egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            },
            egui::Event::ModifiersChanged(egui::Modifiers::NONE),
        ]);
    }

    fn select(&mut self, from: usize, to: usize) {
        self.doc
            .execute(proseframe::engine::Command::MoveTo {
                pos: from,
                extend: false,
            })
            .expect("a position in the document");
        self.doc
            .execute(proseframe::engine::Command::MoveTo {
                pos: to,
                extend: true,
            })
            .expect("a position in the document");
    }

    fn comments(&self) -> usize {
        model(&self.doc, |doc| {
            doc.annotations()
                .iter()
                .filter(|a| a.kind() == proseframe_review::COMMENT_KIND)
                .count()
        })
    }

    fn selection(&self) -> (usize, usize) {
        let selection = engine(&self.doc, |editor| editor.selection());
        (selection.anchor(), selection.head())
    }
}

fn cmd_alt() -> egui::Modifiers {
    egui::Modifiers {
        mac_cmd: true,
        command: true,
        alt: true,
        ..egui::Modifiers::NONE
    }
}

#[test]
fn the_extension_measures_a_marker_for_every_comment_in_the_window() {
    let harness = Harness::new();
    assert_eq!(
        harness.review().markers().len(),
        4,
        "one per comment the fixture holds"
    );
    let stacked = harness
        .review()
        .markers()
        .iter()
        .filter(|m| m.stack > 0)
        .count();
    assert_eq!(stacked, 1, "the two comments that share a row are stacked");
}

#[test]
fn hovering_a_margin_marker_changes_the_pointer_shape_the_platform_is_told() {
    let mut harness = Harness::new();
    let over_text = harness.point_for(3);
    harness.hover(over_text);
    assert_eq!(harness.cursor, egui::CursorIcon::Text);

    let marker = harness.marker(0);
    harness.hover(marker);
    assert_eq!(
        harness.cursor,
        egui::CursorIcon::PointingHand,
        "the extension's `cursor` beat the view's default"
    );

    harness.hover(over_text);
    assert_eq!(harness.cursor, egui::CursorIcon::Text);
}

#[test]
fn clicking_a_marker_selects_the_comment_and_the_caret_does_not_also_move() {
    let mut harness = Harness::new();
    let before = harness.selection();
    let marker = harness.marker(0);
    harness.clicks(marker, 1);

    let range = harness.review().markers()[0].range;
    assert_eq!(
        harness.selection(),
        (range.start, range.end),
        "the comment's range, and not a caret in the margin"
    );
    assert_ne!(harness.selection(), before);
}

#[test]
fn a_double_click_on_a_marker_puts_the_comments_text_on_the_clipboard() {
    let mut harness = Harness::new();
    let range = harness.review().markers()[0].range;
    let expected = model(&harness.doc, |doc| doc.text_range(range));
    let marker = harness.marker(0);
    harness.clicks(marker, 2);
    assert_eq!(
        harness.clipboard.as_deref(),
        Some(expected.as_str()),
        "an extension's clipboard write during a pointer event reaches the \
         platform"
    );
}

#[test]
fn the_extensions_key_binding_adds_a_comment_and_is_one_undo_step() {
    let mut harness = Harness::new();
    let before = harness.comments();
    let start = model(&harness.doc, |doc| {
        doc.block(5).expect("the last paragraph").range.start + 1
    });
    harness.select(start, start + 12);

    harness.key(egui::Key::M, cmd_alt());
    assert_eq!(
        harness.comments(),
        before + 1,
        "the extension claimed the key"
    );

    harness
        .doc
        .execute(proseframe::engine::Command::Undo)
        .expect("the annotation is one undo entry");
    assert_eq!(harness.comments(), before);

    assert!(!model(&harness.doc, |doc| doc.text().contains("mm")));
}

#[test]
fn escape_is_consumed_only_while_a_marker_is_hovered() {
    let mut harness = Harness::new();
    harness.key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(
        harness.review().hovered().is_none(),
        "nothing was hovered, so there was nothing to clear"
    );

    let marker = harness.marker(0);
    harness.hover(marker);
    assert!(harness.review().hovered().is_some());

    harness.key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(
        harness.review().hovered().is_none(),
        "escape cleared the hover"
    );
}

#[test]
fn the_squiggle_reaches_egui_as_one_stroked_polyline_per_underlined_row() {
    let mut harness = Harness::new();
    let shaper = harness.widget.shaper().expect("a pass has run");
    let rows: usize = harness
        .widget
        .prepare(shaper.as_ref(), (SIZE[0], SIZE[1]))
        .annotations
        .iter()
        .filter(|a| a.kind == proseframe_review::COMMENT_KIND)
        .map(|a| a.rows.len())
        .sum();
    assert!(rows >= 4, "the fixture underlines several rows: {rows}");

    let lines: Vec<&egui::epaint::PathShape> = harness
        .shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            egui::Shape::Path(path) if !path.closed => Some(path),
            _ => None,
        })
        .collect();
    assert_eq!(lines.len(), rows, "one polyline per underlined row");
    for line in &lines {
        assert!(
            line.points.len() >= 3,
            "a row of wave has a point at every turn: {:?}",
            line.points.len()
        );
        assert!(line.fill.a() == 0, "an underline is a stroke, not a fill");
    }

    for line in lines {
        let mesh = harness.ctx.tessellate(
            vec![egui::epaint::ClippedShape {
                clip_rect: egui::Rect::EVERYTHING,
                shape: egui::Shape::Path(line.clone()),
            }],
            PIXELS_PER_POINT,
        );
        let vertices: usize = mesh
            .iter()
            .map(|primitive| match &primitive.primitive {
                egui::epaint::Primitive::Mesh(mesh) => mesh.vertices.len(),
                egui::epaint::Primitive::Callback(_) => 0,
            })
            .sum();
        assert!(vertices > 0, "the stroke tessellates to real geometry");
    }
}
