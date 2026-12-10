#![allow(missing_docs)]

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AppContext, Context, CornerShape, Entity, IntoElement, ParentElement, Render, Styled,
    TestAppContext, VisualTestContext, Window, div, px,
};
use proseframe::document::Feature;
use proseframe::engine::SurfaceConfig;
use proseframe::extension::{Canvas, Extension, Layer, Slot};
use proseframe::gpui::EditorView;
use proseframe::model::{BlockType, testing};
use proseframe::view::clock::ManualClock;
use proseframe::view::typography::Typography;
use proseframe::view::{Color, Rect};

#[path = "gpui_front_end/mounted.rs"]
#[allow(dead_code)]
mod mounted;
#[path = "support/mod.rs"]
mod support;

const STILL: Slot = Slot::new(Layer::BelowText, 0);
const MOVING: Slot = Slot::new(Layer::BelowText, 1);

struct TwoSlots(Rc<RefCell<f32>>);

impl Extension for TwoSlots {
    fn slots(&self) -> Vec<Slot> {
        vec![STILL, MOVING]
    }

    fn repaints(&self, slot: Slot) -> bool {
        slot == MOVING
    }

    fn paint(&mut self, slot: Slot, canvas: &mut Canvas<'_>) {
        let rect = if slot == MOVING {
            Rect::new(*self.0.borrow(), 0.0, 10.0, 10.0)
        } else {
            Rect::new(0.0, 20.0, 40.0, 10.0)
        };
        canvas.painter().fill_rect(rect, 2.0, Color::rgb(0x336699));
    }
}

struct Host {
    editor: Entity<EditorView>,
    rounded: bool,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let editor = div().w(px(600.0)).h(px(300.0)).child(self.editor.clone());
        if !self.rounded {
            return div().size_full().child(editor);
        }
        div().size_full().child(
            div()
                .overflow_hidden()
                .rounded(px(24.0))
                .corner_shape(CornerShape::superellipse(3.0))
                .child(div().m(px(40.0)).child(editor)),
        )
    }
}

fn open(cx: &mut TestAppContext) -> (Entity<EditorView>, Rc<RefCell<f32>>, &mut VisualTestContext) {
    let x = Rc::new(RefCell::new(0.0));
    let mut doc = testing::fresh();
    doc.insert(1, "one two").unwrap();
    for _ in 0..40 {
        doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
        doc.insert(doc.len(), "three").unwrap();
    }
    doc.take_changes();
    let doc = mounted::handle(doc, SurfaceConfig::rich_text(), &ManualClock::new(0));
    let extension = x.clone();
    doc.add_feature(Feature::new("two-slots").extension(move || TwoSlots(extension.clone())))
        .unwrap();
    let mounted = doc.clone();
    let (host, cx) = cx.add_window_view(move |_, cx| {
        let editor = cx.new(|cx| {
            let mut view = mounted::view(&mounted, Typography::with_family("Mono", None), cx);
            view.style_mut().set_replay_unchanged(true);
            view
        });
        Host {
            editor,
            rounded: false,
        }
    });
    cx.run_until_parked();
    let view = cx.update(|_, cx| host.read(cx).editor.clone());
    (view, x, cx)
}

fn frame(cx: &mut VisualTestContext, view: &Entity<EditorView>, x: &Rc<RefCell<f32>>) {
    *x.borrow_mut() += 1.0;
    cx.update(|_, cx| view.update(cx, |_, cx| cx.notify()));
    cx.run_until_parked();
}

fn quads(cx: &mut VisualTestContext) -> String {
    cx.update(|window, _| format!("{:?}", window.painted_scene().quads))
}

#[gpui::test]
fn a_frame_in_a_rounded_clip_draws_the_same_quads_kept_and_redone(cx: &mut TestAppContext) {
    let (view, x, cx) = open(cx);
    cx.update(|window, cx| {
        let root = window.root::<Host>().flatten().expect("the host");
        root.update(cx, |host, cx| {
            host.rounded = true;
            cx.notify();
        });
    });
    for _ in 0..3 {
        frame(cx, &view, &x);
    }
    let kept = quads(cx);
    assert!(
        kept.contains("exponent: 6.0"),
        "the clip's corners reach the view's quads: {kept}"
    );
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.style_mut().set_replay_unchanged(false);
            cx.notify();
        })
    });
    cx.run_until_parked();
    let redone = quads(cx);
    assert_eq!(
        kept, redone,
        "a frame drawn from kept parts draws the quads of one drawn whole"
    );
}
