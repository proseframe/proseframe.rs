use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{
    AppContext, Bounds, Entity, EntityInputHandler, IntoElement, ParentElement, Pixels, Styled,
    TestAppContext, VisualTestContext, canvas, div, point, px, size,
};
use proseframe::adapter::front_end::ViewFrontEnd;
use proseframe::engine::{Access, Command, SurfaceConfig};
use proseframe::extension::ViewGeometry;
use proseframe::gpui::{EditorEvent, EditorView};
use proseframe::model::testing;
use proseframe::view::MonoShaper;
use proseframe::view::clock::ManualClock;
use proseframe::view::fit::{FitContent, Sizing};
use proseframe::view::typography::Typography;

const LINE: f32 = 20.0;
const PADDING: f32 = 8.0;

fn typography() -> Typography {
    let mut t = Typography::with_family("Mono", None);
    t.body_size = 10.0;
    t.body_line_height = LINE;
    t.block_gap = 10.0;
    t.padding = PADDING;
    t
}

fn view<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    fit: FitContent,
) -> (
    &'a mut VisualTestContext,
    Entity<EditorView>,
    Rc<RefCell<Vec<EditorEvent>>>,
    crate::mounted::Handle,
) {
    let mut doc = testing::fresh();
    if !text.is_empty() {
        doc.insert(1, text).unwrap();
    }
    doc.take_changes();
    let doc = crate::mounted::handle(doc, SurfaceConfig::rich_text(), &ManualClock::new(0));
    let cx = cx.add_empty_window();
    let view = cx.update(|_, cx| {
        cx.new(|cx| {
            let mut view = crate::mounted::view(&doc, typography(), cx);
            view.style_mut().set_sizing(Sizing::FitContent(fit));
            view
        })
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &EditorEvent, _| {
            seen.borrow_mut().push(event.clone());
        })
        .detach();
    });
    (cx, view, events, doc)
}

fn draw(cx: &mut VisualTestContext, view: &Entity<EditorView>, width: f32) -> Bounds<Pixels> {
    let probe: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::new(Cell::new(None));
    let seen = probe.clone();
    let element = view.clone();
    cx.draw(
        point(px(0.0), px(0.0)),
        size(px(width), px(2000.0)),
        move |_, _| {
            div()
                .flex()
                .flex_col()
                .w(px(width))
                .child(element)
                .child(
                    canvas(move |bounds, _, _| seen.set(Some(bounds)), |_, _, _, _| {})
                        .w_full()
                        .h(px(10.0)),
                )
                .into_any_element()
        },
    );
    cx.run_until_parked();
    probe.get().expect("the probe was laid out")
}

fn read<R>(
    cx: &mut VisualTestContext,
    view: &Entity<EditorView>,
    f: impl FnOnce(&EditorView) -> R,
) -> R {
    cx.update(|_, cx| f(view.read(cx)))
}

fn heights(events: &RefCell<Vec<EditorEvent>>) -> Vec<f32> {
    events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            EditorEvent::HeightChanged(h) => Some(f32::from(*h)),
            _ => None,
        })
        .collect()
}

#[gpui::test]
fn gpui_s_layout_gives_the_view_its_fitted_height_and_lays_out_what_follows_below_it(
    cx: &mut TestAppContext,
) {
    let (cx, view, _, _) = view(cx, "one line", FitContent::new());
    let probe = draw(cx, &view, 400.0);
    let one = PADDING + LINE + PADDING;
    assert_eq!(read(cx, &view, |v| v.viewport_height()), Some(one));
    assert_eq!(f32::from(probe.origin.y), one);
}

#[gpui::test]
fn a_narrower_column_rewraps_and_moves_what_follows_in_the_same_frame(cx: &mut TestAppContext) {
    let text = "one two three four five six seven eight nine ten eleven twelve thirteen";
    let (cx, view, _, _) = view(cx, text, FitContent::new());
    let wide = draw(cx, &view, 2000.0);
    assert_eq!(f32::from(wide.origin.y), PADDING + LINE + PADDING);
    let narrow = draw(cx, &view, 120.0);
    let rows = read(cx, &view, |v| v.layout().block_layout(0).unwrap().rows());
    assert!(rows > 1, "wrapped at 120");
    let height = PADDING + rows as f32 * LINE + PADDING;
    assert_eq!(read(cx, &view, |v| v.viewport_height()), Some(height));
    assert_eq!(f32::from(narrow.origin.y), height);
}

#[gpui::test]
fn typing_grows_the_view_up_to_its_maximum_and_then_it_scrolls(cx: &mut TestAppContext) {
    let max = PADDING + 3.0 * LINE + 2.0 * 10.0 + PADDING;
    let (cx, view, events, _) = view(cx, "a", FitContent::new().max_height(max));
    draw(cx, &view, 400.0);
    cx.update(|_, cx| {
        view.update(cx, |view, _| {
            view.execute(Command::MoveTo {
                pos: 2,
                extend: false,
            })
            .unwrap();
        })
    });
    for _ in 0..5 {
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.execute(Command::SplitBlock).unwrap();
                view.replace_text_in_range(None, "b", window, cx);
            })
        });
        draw(cx, &view, 400.0);
    }
    let probe = draw(cx, &view, 400.0);
    assert_eq!(f32::from(probe.origin.y), max);
    assert_eq!(read(cx, &view, |v| v.viewport_height()), Some(max));
    assert!(read(cx, &view, |v| v.max_scroll()) > 0.0, "it scrolls");
    assert!(read(cx, &view, |v| v.scroll_y()) > 0.0, "to the caret");
    let told = heights(&events);
    assert_eq!(told.last(), Some(&max));
    assert!(told.windows(2).all(|w| w[0] < w[1]), "{told:?}");
}

#[gpui::test]
fn the_host_is_told_what_to_scroll_into_view(cx: &mut TestAppContext) {
    let (cx, view, events, _) = view(cx, "one", FitContent::new());
    draw(cx, &view, 400.0);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.execute(Command::MoveTo {
                pos: 4,
                extend: false,
            })
            .unwrap();
            view.execute(Command::SplitBlock).unwrap();
            view.replace_text_in_range(None, "two", window, cx);
        })
    });
    draw(cx, &view, 400.0);
    let reveals: Vec<Bounds<Pixels>> = events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            EditorEvent::Reveal(bounds) => Some(*bounds),
            _ => None,
        })
        .collect();
    let last = reveals.last().expect("a reveal");
    let margin = read(cx, &view, |v| v.layout().typography().caret.reveal_margin);
    assert_eq!(
        f32::from(last.origin.y),
        PADDING + LINE + 10.0 - margin,
        "{reveals:?}"
    );
    assert_eq!(f32::from(last.size.height), LINE + 2.0 * margin);
    let at = read(cx, &view, |v| v.bounds()).expect("drawn");
    assert_eq!(at.origin, point(px(0.0), px(0.0)));
    assert_eq!(
        f32::from(at.size.height),
        PADDING + 2.0 * LINE + 10.0 + PADDING
    );
}

#[gpui::test]
fn the_host_can_measure_a_note_it_has_not_drawn(cx: &mut TestAppContext) {
    let (cx, view, events, doc) = view(cx, "", FitContent::new());
    let shaper = MonoShaper { advance: 10.0 };
    doc.set_access(Access::ReadOnly).unwrap();
    cx.update(|_, cx| {
        view.update(cx, |view, _| {
            view.style_mut()
                .set_empty_hint(Some("Add a note".to_owned()));
            assert_eq!(
                view.measure_with(400.0, &shaper).height,
                PADDING + LINE + PADDING
            );
            assert_eq!(
                view.measure_with(60.0, &shaper).height,
                PADDING + 3.0 * LINE + PADDING
            );
        })
    });
    assert!(events.borrow().is_empty(), "measuring announces nothing");
}

#[gpui::test]
fn a_measurement_with_the_window_s_text_system_is_the_height_the_frame_draws(
    cx: &mut TestAppContext,
) {
    let text = "one two three four five six seven eight nine ten eleven twelve thirteen";
    let (cx, view, events, _) = view(cx, text, FitContent::new());
    let measured = cx.update(|window, cx| view.update(cx, |view, _| view.measure(120.0, window)));
    assert!(measured.height > PADDING + LINE + PADDING, "wrapped at 120");
    assert!(events.borrow().is_empty(), "measuring announces nothing");
    let probe = draw(cx, &view, 120.0);
    assert_eq!(f32::from(probe.origin.y), measured.height);
    assert_eq!(
        read(cx, &view, |v| v.front_end().fitted_height()),
        Some(measured.height)
    );
}

#[gpui::test]
fn a_view_that_fills_its_host_is_unchanged(cx: &mut TestAppContext) {
    let (cx, view, events, _) = view(cx, "one", FitContent::new());
    cx.update(|_, cx| view.update(cx, |view, _| view.style_mut().set_sizing(Sizing::Fill)));
    let element = view.clone();
    cx.draw(
        point(px(0.0), px(0.0)),
        size(px(400.0), px(300.0)),
        move |_, _| element.into_any_element(),
    );
    cx.run_until_parked();
    assert_eq!(read(cx, &view, |v| v.viewport_height()), Some(300.0));
    assert_eq!(read(cx, &view, |v| v.front_end().fitted_height()), None);
    assert!(events.borrow().is_empty());
}
