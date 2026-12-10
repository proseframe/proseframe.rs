use crate::egui::common;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use proseframe::document::Feature;
use proseframe::extension::inline::{InlineGeometry, InlineNodeInfo, InlineNodeView, InlineState};
use proseframe::extension::{Canvas, Extension, Frame, Host, Layer, MeasureText, Painter, Slot};
use proseframe::model::{Document, InlineSpec, InstanceId, Schema, TokenRole, testing};
use proseframe::view::Rect;
use proseframe::view::theme::Color;

type Calls = Rc<RefCell<Vec<(bool, InlineState)>>>;

struct Tinted(Calls);

impl InlineNodeView for Tinted {
    fn token_width(&self, _: &InlineNodeInfo<'_>, _: TokenRole, _: &dyn MeasureText) -> f32 {
        8.0
    }

    fn paint_below(
        &self,
        _: &InlineNodeInfo<'_>,
        state: &InlineState,
        geometry: &InlineGeometry,
        painter: &mut dyn Painter,
    ) {
        self.0.borrow_mut().push((false, *state));
        for row in &geometry.rows {
            painter.fill_rect(row.line, 3.0, Color::rgb(0xeeddaa));
        }
    }

    fn paint_over(
        &self,
        node: &InlineNodeInfo<'_>,
        state: &InlineState,
        geometry: &InlineGeometry,
        painter: &mut dyn Painter,
    ) {
        self.0.borrow_mut().push((true, *state));
        let family = node.typography.family.clone();
        painter.draw_label(
            geometry.open.chrome,
            "(",
            &family,
            geometry.font_size,
            Color::rgb(0x333333),
        );
    }
}

type Seen = Rc<RefCell<(Option<InlineGeometry>, Option<(f32, f32)>)>>;

struct Anchor {
    id: InstanceId,
    seen: Seen,
}

impl Extension for Anchor {
    fn slots(&self) -> Vec<Slot> {
        vec![Layer::AboveText.into()]
    }

    fn prepaint(&mut self, _: &Frame, host: &mut Host<'_>) {
        self.seen.borrow_mut().0 = host.inline_geometry(&self.id);
    }

    fn paint(&mut self, _: Slot, canvas: &mut Canvas<'_>) {
        self.seen.borrow_mut().1 = Some(canvas.painter().origin());
    }
}

fn footnote_doc() -> (Document, InstanceId) {
    let mut schema = Schema::builtin();
    schema
        .add_inline(InlineSpec::container("footnote"))
        .unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    doc.insert(1, "See the note here.").unwrap();
    let id = doc
        .wrap_inline(5..13, "footnote", &BTreeMap::new())
        .unwrap();
    doc.take_changes();
    (doc, id)
}

#[test]
fn a_view_is_anchored_by_the_widget_s_origin() {
    let (doc, id) = footnote_doc();
    let calls: Calls = Rc::default();
    let seen = Rc::default();
    let mut driver = common::Driver::new(doc);
    let made = Rc::clone(&seen);
    driver
        .doc
        .add_feature(
            Feature::new("footnote")
                .inline_view("footnote", Tinted(calls.clone()))
                .extension(move || Anchor {
                    id: id.clone(),
                    seen: Rc::clone(&made),
                }),
        )
        .unwrap();
    driver.pass(Vec::new());
    driver.pass(Vec::new());

    let (geometry, origin) = seen.borrow().clone();
    let geometry = geometry.expect("the footnote's geometry");
    let origin = origin.expect("painted");
    assert_eq!(origin, driver.widget.origin());
    let bounds: Rect = geometry.bounds().unwrap().translated(origin.0, origin.1);
    assert!(bounds.width > 0.0 && bounds.height > 0.0);
    assert!(bounds.x >= origin.0 && bounds.y >= origin.1);
}
