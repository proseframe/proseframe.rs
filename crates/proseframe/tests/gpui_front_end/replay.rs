use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, TestAppContext,
    VisualTestContext, Window, div, px,
};
use proseframe::adapter::front_end::paint::Part;
use proseframe::document::{EditOptions, Feature};
use proseframe::engine::SurfaceConfig;
use proseframe::extension::{Canvas, Extension, Layer, Slot};
use proseframe::gpui::EditorView;
use proseframe::model::{BlockType, testing};
use proseframe::view::clock::ManualClock;
use proseframe::view::typography::Typography;

use crate::mounted::{self, Handle};
use proseframe::view::{Color, Rect};

const STILL: Slot = Slot::new(Layer::BelowText, 0);
const MOVING: Slot = Slot::new(Layer::BelowText, 1);

#[derive(Default)]
struct Shared {
    still_changes: bool,
    x: f32,
    painted: Vec<Slot>,
}

struct TwoSlots(Rc<RefCell<Shared>>);

impl Extension for TwoSlots {
    fn slots(&self) -> Vec<Slot> {
        vec![STILL, MOVING]
    }

    fn repaints(&self, slot: Slot) -> bool {
        slot == MOVING || self.0.borrow().still_changes
    }

    fn paint(&mut self, slot: Slot, canvas: &mut Canvas<'_>) {
        let x = self.0.borrow().x;
        let rect = if slot == MOVING {
            Rect::new(x, 0.0, 10.0, 10.0)
        } else {
            Rect::new(0.0, 20.0, 40.0, 10.0)
        };
        canvas.painter().fill_rect(rect, 2.0, Color::rgb(0x336699));
        self.0.borrow_mut().painted.push(slot);
    }
}

struct Host {
    editor: Entity<EditorView>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let editor = div().w(px(600.0)).h(px(300.0)).child(self.editor.clone());
        div().size_full().child(editor)
    }
}

fn open(
    cx: &mut TestAppContext,
) -> (
    Entity<EditorView>,
    Rc<RefCell<Shared>>,
    &mut VisualTestContext,
    Handle,
) {
    let shared = Rc::new(RefCell::new(Shared::default()));
    let mut doc = testing::fresh();
    doc.insert(1, "one two").unwrap();
    for _ in 0..40 {
        doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
        doc.insert(doc.len(), "three").unwrap();
    }
    doc.take_changes();
    let doc = mounted::handle(doc, SurfaceConfig::rich_text(), &ManualClock::new(0));
    let extension = shared.clone();
    doc.add_feature(Feature::new("two-slots").extension(move || TwoSlots(extension.clone())))
        .unwrap();
    let mounted = doc.clone();
    let (host, cx) = cx.add_window_view(move |_, cx| {
        let editor = cx.new(|cx| {
            let mut view = mounted::view(&mounted, Typography::with_family("Mono", None), cx);
            view.style_mut().set_replay_unchanged(true);
            view
        });
        Host { editor }
    });
    cx.run_until_parked();
    let view = cx.update(|_, cx| host.read(cx).editor.clone());
    (view, shared, cx, doc)
}

fn frame(cx: &mut VisualTestContext, view: &Entity<EditorView>, shared: &Rc<RefCell<Shared>>) {
    shared.borrow_mut().x += 1.0;
    cx.update(|_, cx| view.update(cx, |_, cx| cx.notify()));
    cx.run_until_parked();
}

fn painted(shared: &Rc<RefCell<Shared>>) -> Vec<Slot> {
    std::mem::take(&mut shared.borrow_mut().painted)
}

fn fresh(
    cx: &mut VisualTestContext,
    view: &Entity<EditorView>,
) -> (Vec<bool>, Option<bool>, Option<bool>) {
    cx.update(|_, cx| {
        let parts = view.read(cx).painted_parts();
        let own = parts
            .iter()
            .filter(|(p, _)| matches!(p, Part::Steps(_)))
            .map(|(_, fresh)| *fresh)
            .collect();
        let slot = |s: Slot| {
            parts.iter().find_map(|(p, fresh)| match p {
                Part::Group { slot, .. } if *slot == s => Some(*fresh),
                _ => None,
            })
        };
        (own, slot(STILL), slot(MOVING))
    })
}

#[gpui::test]
fn only_the_part_that_changed_is_painted(cx: &mut TestAppContext) {
    let (view, shared, cx, _) = open(cx);
    frame(cx, &view, &shared);
    frame(cx, &view, &shared);
    painted(&shared);
    let before = cx.update(|_, cx| view.read(cx).replay_totals().clone());
    for _ in 0..5 {
        frame(cx, &view, &shared);
        assert_eq!(
            painted(&shared),
            vec![MOVING],
            "only the moving slot is painted"
        );
        let (own, still, moving) = fresh(cx, &view);
        assert!(
            !own.is_empty() && own.iter().all(|f| !f),
            "the view's own drawing is drawn again: {own:?}"
        );
        assert_eq!((still, moving), (Some(false), Some(true)));
    }
    let after = cx.update(|_, cx| view.read(cx).replay_totals().clone());
    let slot =
        |t: &proseframe::gpui::ReplayTotals, s: Slot| t.slots.get(&s).copied().unwrap_or_default();
    assert_eq!(after.whole, before.whole);
    assert_eq!(
        after.own_painted, before.own_painted,
        "no run of text painted afresh"
    );
    assert!(after.own_replayed > before.own_replayed);
    assert_eq!(slot(&after, STILL).0, slot(&before, STILL).0);
    assert_eq!(slot(&after, STILL).1, slot(&before, STILL).1 + 5);
    assert_eq!(slot(&after, MOVING).0, slot(&before, MOVING).0 + 5);
    shared.borrow_mut().still_changes = true;
    frame(cx, &view, &shared);
    assert_eq!(painted(&shared), vec![STILL, MOVING]);
    let (own, _, _) = fresh(cx, &view);
    assert!(own.iter().all(|f| !f), "{own:?}");
    shared.borrow_mut().still_changes = false;
    frame(cx, &view, &shared);
    frame(cx, &view, &shared);
    painted(&shared);
    frame(cx, &view, &shared);
    assert_eq!(painted(&shared), vec![MOVING]);
}

#[gpui::test]
fn a_change_to_what_the_view_draws_paints_the_whole_frame(cx: &mut TestAppContext) {
    let (view, shared, cx, doc) = open(cx);
    for _ in 0..3 {
        frame(cx, &view, &shared);
    }
    painted(&shared);
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.scroll_by(5.0);
            cx.notify();
        })
    });
    cx.run_until_parked();
    let scrolled = cx.update(|_, cx| view.read(cx).scroll_y());
    assert!(scrolled > 0.0, "the page scrolled");
    assert_eq!(painted(&shared), vec![STILL, MOVING], "scrolled, all of it");
    assert!(fresh(cx, &view).0.iter().all(|f| *f));
    frame(cx, &view, &shared);
    frame(cx, &view, &shared);
    painted(&shared);
    let at = mounted::model(&doc, |d| d.place_at(2));
    doc.edit(EditOptions::undoable("Type"), |w| w.insert(&at, "x"))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(painted(&shared), vec![STILL, MOVING], "edited, all of it");
    assert!(fresh(cx, &view).0.iter().all(|f| *f));
}

#[gpui::test]
fn forgetting_paints_every_part_and_off_paints_whole(cx: &mut TestAppContext) {
    let (view, shared, cx, _) = open(cx);
    for _ in 0..3 {
        frame(cx, &view, &shared);
    }
    painted(&shared);
    cx.update(|_, cx| view.update(cx, |view, _| view.style_mut().forget_replays()));
    frame(cx, &view, &shared);
    assert_eq!(
        painted(&shared),
        vec![STILL, MOVING],
        "forgotten, all of it"
    );
    assert!(fresh(cx, &view).0.iter().all(|f| *f));
    frame(cx, &view, &shared);
    frame(cx, &view, &shared);
    painted(&shared);
    frame(cx, &view, &shared);
    assert_eq!(painted(&shared), vec![MOVING]);
    cx.update(|_, cx| view.update(cx, |view, _| view.style_mut().set_replay_unchanged(false)));
    frame(cx, &view, &shared);
    frame(cx, &view, &shared);
    assert_eq!(painted(&shared), vec![STILL, MOVING, STILL, MOVING]);
    assert!(cx.update(|_, cx| view.read(cx).painted_parts().is_empty()));
}

#[gpui::test]
fn a_draw_frames_the_view_once(cx: &mut TestAppContext) {
    let (view, shared, cx, _) = open(cx);
    cx.update(|_, cx| view.update(cx, |view, _| view.style_mut().set_replay_unchanged(false)));
    frame(cx, &view, &shared);
    let framed = |cx: &mut VisualTestContext| cx.update(|_, cx| view.read(cx).frame_stats().frame);
    let steps: [&dyn Fn(&mut VisualTestContext); 4] = [
        &|cx| cx.simulate_click(gpui::point(px(40.0), px(10.0)), gpui::Modifiers::none()),
        &|cx| cx.simulate_input("x"),
        &|cx| cx.simulate_keystrokes("enter"),
        &|cx| cx.simulate_keystrokes("shift-left"),
    ];
    for (step, act) in steps.iter().enumerate() {
        painted(&shared);
        let before = framed(cx);
        act(cx);
        cx.run_until_parked();
        let draws = painted(&shared).iter().filter(|s| **s == STILL).count() as u64;
        assert!(draws >= 1, "step {step} drew a frame");
        assert_eq!(framed(cx) - before, draws, "step {step}: one frame a draw");
    }
}
