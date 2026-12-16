use crate::support::paragraphs;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{
    AppContext, Bounds, Entity, IntoElement, ParentElement, Pixels, Styled, TestAppContext,
    VisualTestContext, canvas, div, point, px, size,
};
use proseframe::engine::SurfaceConfig;
use proseframe::engine::hidden::{HiddenRange, HiddenText};
use proseframe::gpui::shaper::GpuiShaper;
use proseframe::gpui::{EditorEvent, EditorView};
use proseframe::model::Contents;
use proseframe::view::Drawn;
use proseframe::view::clock::ManualClock;
use proseframe::view::fit::{FitContent, Sizing};
use proseframe::view::reflow::BlockRole;
use proseframe::view::theme::Theme;
use proseframe::view::typography::Typography;

use crate::mounted::{self, Handle};

const WIDTH: f32 = 236.0;

fn typography() -> Typography {
    let mut t = Typography::with_family("Mono", None);
    t.body_size = 10.0;
    t.body_line_height = 20.0;
    t.block_gap = 10.0;
    t.padding = 8.0;
    t
}

struct Switch {
    on: Rc<Cell<bool>>,
    ranges: Rc<RefCell<Vec<HiddenRange>>>,
}

impl HiddenText for Switch {
    fn hidden(&self, _: &Contents) -> Vec<HiddenRange> {
        if self.on.get() {
            self.ranges.borrow().clone()
        } else {
            Vec::new()
        }
    }
}

struct Rig<'a> {
    cx: &'a mut VisualTestContext,
    doc: Handle,
    view: Entity<EditorView>,
    clock: ManualClock,
    on: Rc<Cell<bool>>,
}

fn rig(cx: &mut TestAppContext, fit: bool) -> Rig<'_> {
    let doc = paragraphs(&[
        "so um we went down to the river on uh saturday early",
        "a paragraph that folds away",
        "the mist sat on the water until almost ten",
    ]);
    let mut ranges = Vec::new();
    for word in ["um ", "uh "] {
        let text = doc.block_text(0).unwrap();
        let at = 1 + text.find(word).unwrap();
        ranges.push(HiddenRange::omitted(at..at + word.len()));
    }
    let blocks: Vec<_> = doc.blocks().collect();
    ranges.push(HiddenRange::folded(
        blocks[0].range.end..blocks[1].range.end,
    ));
    let clock = ManualClock::new(1_000);
    let doc = mounted::handle(doc, SurfaceConfig::rich_text(), &clock);
    let on = Rc::new(Cell::new(false));
    let cx = cx.add_empty_window();
    let view = {
        let (clock, on) = (clock.clone(), on.clone());
        cx.update(|_, cx| {
            cx.new(|cx| {
                let mut view = mounted::view(&doc, typography(), cx);
                view.style_mut().set_clock(clock);
                view.style_mut().set_reduced_motion(Some(false));
                doc.with_editor(|editor| {
                    editor.set_hidden_text(
                        "switch",
                        Rc::new(Switch {
                            on,
                            ranges: Rc::new(RefCell::new(ranges)),
                        }),
                    )
                })
                .unwrap();
                if fit {
                    view.style_mut()
                        .set_sizing(Sizing::FitContent(FitContent::new()));
                }
                view.style_mut().set_reflow(true);
                view
            })
        })
    };
    Rig {
        cx,
        doc,
        view,
        clock,
        on,
    }
}

#[derive(Debug)]
struct Seen {
    glyphs: Option<Vec<(f32, f32, f32)>>,
    fading: usize,
    caret: bool,
    selection: bool,
}

impl Rig<'_> {
    fn prepaint(&mut self) -> Seen {
        let view = self.view.clone();
        self.cx.update(|window, cx| {
            let shaper = GpuiShaper {
                window,
                typography: typography(),
            };
            view.update(cx, |view, _| {
                let bounds = Bounds {
                    origin: point(px(0.0), px(0.0)),
                    size: size(px(WIDTH), px(600.0)),
                };
                let theme = Theme::light();
                let drawn = view.draw_with(bounds, theme, &shaper, true);
                let glyphs: Vec<(f32, f32, f32)> = drawn
                    .iter()
                    .filter_map(|d| match d {
                        Drawn::Glyph { at, opacity, .. } => Some((at.0, at.1, *opacity)),
                        _ => None,
                    })
                    .collect();
                let filled = |color| drawn.iter().any(|d| d.fill() == Some(color));
                Seen {
                    glyphs: (!glyphs.is_empty()).then_some(glyphs),
                    fading: view.style().reflow().current().map_or(0, |r| {
                        r.blocks
                            .iter()
                            .filter(|b| matches!(b.role, BlockRole::FadesIn | BlockRole::FadesOut))
                            .count()
                    }),
                    caret: filled(theme.caret),
                    selection: filled(theme.selection),
                }
            })
        })
    }

    fn draw(&mut self) -> Bounds<Pixels> {
        let probe: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::new(Cell::new(None));
        let seen = probe.clone();
        let element = self.view.clone();
        self.cx.draw(
            point(px(0.0), px(0.0)),
            size(px(WIDTH), px(600.0)),
            move |_, _| {
                div()
                    .flex()
                    .flex_col()
                    .w(px(WIDTH))
                    .child(element)
                    .child(
                        canvas(move |bounds, _, _| seen.set(Some(bounds)), |_, _, _, _| {})
                            .w_full()
                            .h(px(10.0)),
                    )
                    .into_any_element()
            },
        );
        self.cx.run_until_parked();
        probe.get().expect("the probe was laid out")
    }

    fn switch(&mut self, on: bool) {
        self.on.set(on);
        let view = self.view.clone();
        let doc = self.doc.clone();
        self.cx.update(|_, cx| {
            view.update(cx, |_, cx| {
                doc.with_editor(|editor| editor.rehide()).unwrap();
                cx.notify();
            });
        });
    }

    fn total_ms(&mut self) -> u64 {
        let view = self.view.clone();
        self.cx.update(|_, cx| {
            view.read(cx)
                .style()
                .reflow()
                .length()
                .expect("a motion runs")
                .as_millis() as u64
                + 1
        })
    }

    fn moving(&mut self) -> bool {
        let view = self.view.clone();
        self.cx
            .update(|_, cx| view.read(cx).style().reflow().is_moving())
    }
}

#[gpui::test]
fn text_moves_with_the_caret_hidden_until_the_motion_ends(cx: &mut TestAppContext) {
    let mut rig = rig(cx, false);
    let still = rig.prepaint();
    assert!(still.glyphs.is_none());
    assert!(still.caret, "the caret before");

    rig.switch(true);
    let start = rig.prepaint();
    let glyphs = start.glyphs.expect("the change moves text");
    assert!(!start.caret && !start.selection);
    assert!(!glyphs.is_empty());
    assert_eq!(start.fading, 1);

    let total = rig.total_ms();
    rig.clock.advance(total / 2);
    let halfway = rig.prepaint().glyphs.expect("still moving halfway");
    assert_ne!(
        halfway, glyphs,
        "the glyphs moved between the start and halfway"
    );

    rig.clock.advance(total);
    let end = rig.prepaint();
    assert!(end.glyphs.is_none(), "ended");
    assert!(end.caret, "the caret is back");
    assert!(!rig.moving());
}

#[gpui::test]
fn a_view_fitted_to_its_content_is_as_tall_as_the_motion_has_it(cx: &mut TestAppContext) {
    let mut rig = rig(cx, true);
    let events: Rc<RefCell<Vec<EditorEvent>>> = Rc::new(RefCell::new(Vec::new()));
    {
        let seen = events.clone();
        let view = rig.view.clone();
        rig.cx.update(|_, cx| {
            cx.subscribe(&view, move |_, event: &EditorEvent, _| {
                seen.borrow_mut().push(event.clone());
            })
            .detach();
        });
    }
    let before = rig.draw().origin.y;
    rig.switch(true);
    let first = rig.draw().origin.y;
    assert_eq!(first, before);
    let total = rig.total_ms();
    let mut last = first;
    let mut heights = Vec::new();
    for _ in 0..10 {
        rig.clock.advance(total / 10);
        let y = rig.draw().origin.y;
        assert!(y <= last, "the box only shrinks: {heights:?} then {y:?}");
        heights.push(y);
        last = y;
    }
    rig.clock.advance(total);
    let after = rig.draw().origin.y;
    assert!(after < before, "{before:?} -> {after:?}");
    assert!(
        heights.iter().any(|y| *y < before && *y > after),
        "a height in between: {heights:?}"
    );
    let events = events.borrow();
    let steps: Vec<f32> = events
        .iter()
        .filter_map(|e| match e {
            EditorEvent::HeightChanged(h) => Some(f32::from(*h)),
            _ => None,
        })
        .collect();
    let settled: Vec<(usize, f32)> = events
        .iter()
        .enumerate()
        .filter_map(|(i, e)| match e {
            EditorEvent::SettledHeightChanged(h) => Some((i, f32::from(*h))),
            _ => None,
        })
        .collect();
    assert!(steps.len() >= 8, "a height a frame: {steps:?}");
    assert_eq!(
        settled.len(),
        2,
        "the first height, then the end: {settled:?}"
    );
    let end = *steps.last().unwrap();
    assert_eq!(settled[1].1, end);
    assert!(steps.iter().any(|h| *h > end + 1.0));
    let first_step_after = events
        .iter()
        .enumerate()
        .filter(|(_, e)| matches!(e, EditorEvent::HeightChanged(_)))
        .map(|(i, _)| i)
        .nth(1)
        .unwrap();
    assert!(
        settled[1].0 < first_step_after,
        "the end is announced first"
    );
}
