use crate::mounted::typography;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use gpui::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, TestAppContext,
    VisualTestContext, Window, div, px,
};
use proseframe::document::{EditOptions, Feature};
use proseframe::engine::{Selection, SurfaceConfig};
use proseframe::extension::ViewGeometry;
use proseframe::extension::inline::{InlineGeometry, InlineNodeInfo, InlineNodeView, InlineState};
use proseframe::extension::{Canvas, Extension, Frame, Host, Layer, MeasureText, Painter, Slot};
use proseframe::gpui::EditorView;
use proseframe::model::{Document, InlineSpec, InstanceId, Schema, TokenRole, testing};
use proseframe::view::clock::ManualClock;
use proseframe::view::theme::Color;
use proseframe::view::{Drawn, MonoShaper, Theme};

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
    doc.insert(1, "See the note here, and here again, twice over.")
        .unwrap();
    let id = doc
        .wrap_inline(5..34, "footnote", &BTreeMap::new())
        .unwrap();
    doc.take_changes();
    (doc, id)
}

struct Root {
    editor: Entity<EditorView>,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(div().w(px(200.0)).h(px(200.0)).child(self.editor.clone()))
    }
}

struct Rig<'a> {
    cx: &'a mut VisualTestContext,
    doc: crate::mounted::Handle,
    view: Entity<EditorView>,
    id: InstanceId,
    seen: Seen,
}

fn open(cx: &mut TestAppContext) -> Rig<'_> {
    let (doc, id) = footnote_doc();
    let calls: Calls = Rc::default();
    let seen: Seen = Rc::default();
    let (painted, anchor, node) = (calls.clone(), seen.clone(), id.clone());
    let doc = crate::mounted::handle(doc, SurfaceConfig::rich_text(), &ManualClock::new(0));
    doc.add_feature(
        Feature::new("footnote")
            .inline_view("footnote", Tinted(painted))
            .extension(move || Anchor {
                id: node.clone(),
                seen: anchor.clone(),
            }),
    )
    .unwrap();
    let mounted = doc.clone();
    let (root, cx) = cx.add_window_view(move |_, cx| {
        let editor = cx.new(|cx| crate::mounted::view(&mounted, typography(), cx));
        Root { editor }
    });
    cx.run_until_parked();
    let view = cx.update(|_, cx| root.read(cx).editor.clone());
    let mut rig = Rig {
        cx,
        doc,
        view,
        id,
        seen,
    };
    rig.frame();
    rig
}

impl Rig<'_> {
    fn frame(&mut self) {
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
    }
}

#[gpui::test]
fn a_view_is_anchored_by_the_window_s_bounds_for_its_range(cx: &mut TestAppContext) {
    let rig = open(cx);
    let (geometry, origin) = rig.seen.borrow().clone();
    let geometry = geometry.expect("the footnote's geometry");
    let origin = origin.expect("painted");
    assert!(geometry.rows.len() >= 2, "the footnote crosses rows");
    let union = geometry.bounds().unwrap();
    let view = rig.view.clone();
    let id = rig.id.clone();
    let range = rig
        .doc
        .read(|read| read.inline(&id).unwrap().range())
        .unwrap();
    let anchor = rig.cx.update(|window, cx| {
        view.update(cx, |view, _| view.laid_out_bounds_for_range(range, window))
    });
    let anchor = anchor.expect("an anchor");
    let close = |a: f32, b: f32| (a - b).abs() < 0.01;
    assert!(
        close(f32::from(anchor.origin.x), union.x + origin.0)
            && close(f32::from(anchor.origin.y), union.y + origin.1)
            && close(f32::from(anchor.size.width), union.width)
            && close(f32::from(anchor.size.height), union.height),
        "{anchor:?} against {union:?} at {origin:?}"
    );
}

#[gpui::test]
fn a_headless_frame_records_an_inline_view_under_the_selection_and_the_text_and_its_over_paint_above(
    cx: &mut TestAppContext,
) {
    let (doc, id) = footnote_doc();
    let doc = crate::mounted::handle(doc, SurfaceConfig::rich_text(), &ManualClock::new(0));
    doc.add_feature(Feature::new("footnote").inline_view("footnote", Tinted(Rc::default())))
        .unwrap();
    let range = doc.read(|read| read.inline(&id).unwrap().range()).unwrap();
    doc.edit(EditOptions::maintenance("select"), |edit| {
        edit.select(Selection::new(range.start + 2, range.start + 6))
    })
    .unwrap();
    let view = cx.new(|cx| crate::mounted::view(&doc, typography(), cx));
    let theme = Theme::light();
    let bounds = gpui::Bounds::new(
        gpui::point(px(0.0), px(0.0)),
        gpui::size(px(200.0), px(200.0)),
    );
    let drawn = cx.update(|cx| {
        view.update(cx, |view, _| {
            view.draw_with(bounds, theme, &MonoShaper { advance: 10.0 }, true)
        })
    });
    let at = |found: &dyn Fn(&Drawn) -> bool| drawn.iter().position(found);
    let under = at(&|d| d.fill() == Some(Color::rgb(0xeeddaa))).expect("the view's under-paint");
    let selection = at(&|d| d.fill() == Some(theme.selection)).expect("the selection");
    let text = at(&|d| matches!(d, Drawn::Text { block: 0, .. })).expect("the block's text");
    let over =
        at(&|d| matches!(d, Drawn::Label { text, .. } if text == "(")).expect("the over-paint");
    assert!(
        under < selection && selection < text && text < over,
        "under {under}, selection {selection}, text {text}, over {over}"
    );
    let inks = drawn[text].inks().expect("a block's text has inks");
    assert_eq!(inks.first().map(|(_, ink)| *ink), Some(theme.text));
}
