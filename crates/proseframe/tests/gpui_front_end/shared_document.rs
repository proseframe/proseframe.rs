use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyView, AnyWindowHandle, AppContext, Context, Entity, Focusable, IntoElement, ParentElement,
    Render, StyleRefinement, Styled, TestAppContext, Window, WindowHandle, div, px,
};
use proseframe::Document;
use proseframe::document::testing::Chosen;
use proseframe::document::{EditOptions, Feature, Initial, Profile, Session};
use proseframe::engine::{Command, SurfaceConfig};
use proseframe::extension::{Extension, Frame, Host};
use proseframe::gpui::{CaretBlink, EditorView};
use proseframe::model::{Fragment, Schema};
use proseframe::view::typography::Typography;

use crate::focus::focus;
use proseframe::extension::ViewGeometry;

fn document(lines: &[&str]) -> Document<Chosen> {
    let profile = Profile::new("test-notes", Schema::builtin(), SurfaceConfig::rich_text());
    let content = Fragment::build(|f| {
        for line in lines {
            f.paragraph().text(line);
        }
    });
    let initial = Initial::new().content(content);
    let doc = Document::create(Chosen, profile, Session::new("p-17"), initial).unwrap();
    insert_at(&doc, 1, "");
    doc
}

fn insert_at(doc: &Document<Chosen>, pos: usize, text: &str) {
    doc.execute(Command::MoveTo { pos, extend: false }).unwrap();
    if !text.is_empty() {
        doc.execute(Command::InsertText(text.to_owned())).unwrap();
    }
}

fn block_text(doc: &Document<Chosen>, index: usize) -> String {
    doc.read(|r| r.block_text(index).unwrap()).unwrap()
}

struct Pane {
    views: Vec<Entity<EditorView>>,
}

impl Render for Pane {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut row = div().size_full().flex();
        for view in &self.views {
            row =
                row.child(div().w(px(300.0)).h(px(200.0)).child(
                    AnyView::from(view.clone()).cached(StyleRefinement::default().size_full()),
                ));
        }
        row
    }
}

struct Opened {
    window: WindowHandle<Pane>,
    views: Vec<Entity<EditorView>>,
}

#[derive(Debug, PartialEq, Eq)]
struct Counts {
    wakes: u64,
    frames: u64,
    shaped: usize,
}

fn open(cx: &mut TestAppContext, doc: &Document<Chosen>, views: usize) -> Opened {
    cx.update(|cx| cx.set_global(CaretBlink::Steady));
    let window = cx.add_window(|window, cx| {
        let views: Vec<Entity<EditorView>> = (0..views)
            .map(|_| {
                cx.new(|cx| {
                    let mut view = EditorView::new(doc.clone(), cx);
                    view.style_mut()
                        .set_typography(Typography::with_family("Mono", None));
                    view
                })
            })
            .collect();
        focus(&views[0].focus_handle(cx), window, cx);
        Pane { views }
    });
    cx.run_until_parked();
    let views = window.read_with(cx, |pane, _| pane.views.clone()).unwrap();
    Opened { window, views }
}

impl Opened {
    fn any(&self) -> AnyWindowHandle {
        self.window.into()
    }

    fn counts(&self, cx: &mut TestAppContext, view: usize) -> Counts {
        self.views[view].read_with(cx, |view, _| Counts {
            wakes: view.document_wakes(),
            frames: view.frame_stats().frame,
            shaped: view.frame_stats().blocks_laid_out,
        })
    }

    fn since(&self, cx: &mut TestAppContext, view: usize, before: &Counts) -> Counts {
        let now = self.counts(cx, view);
        Counts {
            wakes: now.wakes - before.wakes,
            frames: now.frames - before.frames,
            shaped: now.shaped,
        }
    }
}

const ONCE: Counts = Counts {
    wakes: 1,
    frames: 1,
    shaped: 1,
};

struct Toolbar {
    doc: Document<Chosen>,
}

#[gpui::test]
fn a_write_from_another_entity_wakes_each_window_once_after_the_borrow_ends(
    cx: &mut TestAppContext,
) {
    let doc = document(&["one", "two", "three"]);
    let left = open(cx, &doc, 1);
    let right = open(cx, &doc, 1);
    let toolbar = cx.new(|_| Toolbar { doc: doc.clone() });
    let before = [left.counts(cx, 0), right.counts(cx, 0)];

    toolbar.update(cx, |toolbar, _| {
        for text in ["a", "b"] {
            toolbar
                .doc
                .execute(Command::InsertText(text.into()))
                .unwrap();
        }
    });
    cx.run_until_parked();

    assert_eq!(block_text(&doc, 0), "abone");
    assert_eq!(left.since(cx, 0, &before[0]), ONCE);
    assert_eq!(right.since(cx, 0, &before[1]), ONCE);
}

#[gpui::test]
fn a_write_inside_the_views_own_update_wakes_it_without_a_double_lease(cx: &mut TestAppContext) {
    let doc = document(&["one"]);
    let left = open(cx, &doc, 1);
    let right = open(cx, &doc, 1);
    let before = [left.counts(cx, 0), right.counts(cx, 0)];

    left.views[0].update(cx, |_, _| {
        doc.execute(Command::InsertText("x".into())).unwrap();
    });
    cx.run_until_parked();

    assert_eq!(block_text(&doc, 0), "xone");
    assert_eq!(left.since(cx, 0, &before[0]).wakes, 1);
    assert_eq!(right.since(cx, 0, &before[1]).wakes, 1);
}

struct WritesWhileDrawn {
    text: Option<String>,
}

impl Extension for WritesWhileDrawn {
    fn prepaint(&mut self, _: &Frame, host: &mut Host<'_>) {
        if let Some(text) = self.text.take() {
            host.execute(Command::InsertText(text)).unwrap();
        }
    }
}

#[gpui::test]
fn a_write_during_a_views_draw_is_shown_by_that_frame_and_wakes_only_the_others(
    cx: &mut TestAppContext,
) {
    let doc = document(&["one", "two"]);
    let left = open(cx, &doc, 1);
    let right = open(cx, &doc, 1);
    doc.add_feature(Feature::new("writes").extension(|| WritesWhileDrawn { text: None }))
        .unwrap();
    cx.run_until_parked();
    let before = [left.counts(cx, 0), right.counts(cx, 0)];

    left.views[0].update(cx, |view, cx| {
        view.extension_mut::<WritesWhileDrawn>().unwrap().text = Some("z".into());
        cx.notify();
    });
    cx.run_until_parked();

    assert_eq!(block_text(&doc, 0), "zone");
    let drawn = left.since(cx, 0, &before[0]);
    assert_eq!((drawn.frames, drawn.wakes), (1, 0));
    assert_eq!(right.since(cx, 0, &before[1]), ONCE);
}

#[gpui::test]
fn one_typed_key_wakes_each_mounted_view_once_and_shapes_one_block_in_each(
    cx: &mut TestAppContext,
) {
    let lines: Vec<String> = (0..40).map(|i| format!("paragraph {i}")).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let doc = document(&lines);
    let left = open(cx, &doc, 2);
    let right = open(cx, &doc, 1);
    cx.simulate_keystrokes(left.any(), "q");
    cx.run_until_parked();
    let before = [left.counts(cx, 0), left.counts(cx, 1), right.counts(cx, 0)];

    cx.simulate_keystrokes(left.any(), "r");
    cx.run_until_parked();

    assert_eq!(block_text(&doc, 0), "qrparagraph 0");
    assert_eq!(left.since(cx, 0, &before[0]), ONCE);
    assert_eq!(left.since(cx, 1, &before[1]), ONCE);
    assert_eq!(right.since(cx, 0, &before[2]), ONCE);
}

#[gpui::test]
fn only_the_focused_view_takes_keys_and_input_method_text(cx: &mut TestAppContext) {
    let doc = document(&["one"]);
    let pane = open(cx, &doc, 2);

    cx.simulate_keystrokes(pane.any(), "a");
    cx.simulate_input(pane.any(), "b");
    cx.run_until_parked();
    assert_eq!(block_text(&doc, 0), "abone");

    pane.window
        .update(cx, |pane, window, cx| {
            focus(&pane.views[1].focus_handle(cx), window, cx);
        })
        .unwrap();
    cx.simulate_keystrokes(pane.any(), "c");
    cx.simulate_input(pane.any(), "d");
    cx.run_until_parked();
    assert_eq!(block_text(&doc, 0), "abcdone");
}

#[gpui::test]
fn a_view_that_takes_no_input_refuses_typing_while_the_applications_edits_still_write(
    cx: &mut TestAppContext,
) {
    let doc = document(&["one"]);
    let pane = open(cx, &doc, 1);
    pane.views[0].update(cx, |view, _| view.style_mut().set_text_input(false));
    cx.simulate_keystrokes(pane.any(), "a backspace enter");
    cx.simulate_input(pane.any(), "b");
    cx.run_until_parked();
    assert_eq!(block_text(&doc, 0), "one");
    assert!(doc.access().unwrap().is_writable());
    doc.edit(EditOptions::undoable("Number the line"), |w| {
        w.insert(&w.read().start(), "1 ")
    })
    .unwrap();
    assert_eq!(block_text(&doc, 0), "1 one");
}

#[gpui::test]
fn dropping_a_view_releases_its_subscription(cx: &mut TestAppContext) {
    let doc = document(&["one"]);
    let observers = doc.observer_count();
    let Opened { window, views } = open(cx, &doc, 2);
    assert_eq!(doc.observer_count(), observers + 2);

    drop(views);
    window
        .update(cx, |pane, _, cx| {
            pane.views.pop();
            cx.notify();
        })
        .unwrap();
    cx.run_until_parked();
    window.update(cx, |_, _, cx| cx.notify()).unwrap();
    cx.run_until_parked();

    assert_eq!(doc.observer_count(), observers + 1);
    doc.execute(Command::InsertText("x".into())).unwrap();
    cx.run_until_parked();
    assert_eq!(block_text(&doc, 0), "xone");
}

type Answers = Rc<RefCell<Vec<(bool, bool)>>>;

struct ReachesThroughAClone {
    doc: Document<Chosen>,
    answers: Answers,
}

impl Extension for ReachesThroughAClone {
    fn prepaint(&mut self, _: &Frame, _: &mut Host<'_>) {
        let read = self.doc.read(|_| ()).is_ok();
        let edit = self
            .doc
            .edit(EditOptions::maintenance("From a callback"), |_| {
                Ok::<_, proseframe::document::Error>(())
            })
            .is_ok();
        self.answers.borrow_mut().push((read, edit));
    }
}

#[gpui::test]
fn a_clone_used_inside_a_views_extension_callback_is_busy_not_a_panic(cx: &mut TestAppContext) {
    let doc = document(&["one"]);
    let opened = open(cx, &doc, 1);
    let answers = Answers::default();

    let (reached, heard) = (doc.clone(), answers.clone());
    doc.add_feature(
        Feature::new("reaches").extension(move || ReachesThroughAClone {
            doc: reached.clone(),
            answers: heard.clone(),
        }),
    )
    .unwrap();
    opened.views[0].update(cx, |_, cx| cx.notify());
    cx.run_until_parked();

    assert_eq!(answers.borrow().first(), Some(&(false, false)));
}

#[gpui::test]
fn the_views_geometry_calls_take_and_answer_places_and_refuse_a_stale_one(cx: &mut TestAppContext) {
    let doc = document(&["frost line", "late planting"]);
    let opened = open(cx, &doc, 1);
    let late = doc.read(|r| r.find("late").unwrap()).unwrap();
    let view = opened.views[0].clone();
    let geometry = |cx: &mut TestAppContext| {
        cx.update_window(opened.any(), |_, window, cx| {
            view.update(cx, |view, _| {
                let caret = view.bounds_for_place(late.end(), window);
                let hit = caret.and_then(|c| view.place_for_point(c.center(), window));
                (
                    caret,
                    hit,
                    view.rects_for(&late, window).len(),
                    view.reveal(&late),
                )
            })
        })
        .unwrap()
    };
    let (caret, hit, rects, revealed) = geometry(cx);
    assert!(caret.is_some());
    assert_eq!(hit.as_ref(), Some(late.end()));
    assert_eq!((rects, revealed), (1, Ok(())));

    doc.edit(EditOptions::undoable("Stress"), |w| {
        w.insert(late.start(), "very ")
    })
    .unwrap();
    cx.run_until_parked();
    let (caret, _, rects, revealed) = geometry(cx);
    assert_eq!((caret, rects), (None, 0));
    assert!(revealed.is_err());
}

#[gpui::test]
fn a_view_of_a_created_document_scrolls_reveals_and_hits_as_one_of_a_document_built_in_the_model(
    cx: &mut TestAppContext,
) {
    let lines: Vec<String> = (0..40)
        .map(|i| format!("Paragraph {i} {}", "words that wrap ".repeat(i % 7)))
        .collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let doc = document(&lines);
    let mut model = proseframe::model::testing::fresh();
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            model
                .split_block(model.len(), proseframe::model::BlockType::Paragraph)
                .unwrap();
        }
        model.insert(model.len(), line).unwrap();
    }
    let end = model.len();
    let built = crate::mounted::handle(
        model,
        SurfaceConfig::rich_text(),
        &proseframe::view::clock::ManualClock::new(0),
    );
    let mut typography = Typography::with_family("Mono", None);
    typography.body_size = 24.0;
    typography.body_line_height = 36.0;
    typography.block_gap = 20.0;
    cx.update(|cx| cx.set_global(CaretBlink::Steady));
    let window = cx.add_window(|_, cx| {
        let from_model = cx.new(|cx| crate::mounted::view(&built, typography.clone(), cx));
        let created = cx.new(|cx| {
            let mut view = EditorView::new(doc.clone(), cx);
            view.style_mut().set_typography(typography.clone());
            view
        });
        Pane {
            views: vec![from_model, created],
        }
    });
    cx.run_until_parked();
    let views = window.read_with(cx, |pane, _| pane.views.clone()).unwrap();
    let both = |cx: &mut TestAppContext, f: &dyn Fn(&mut EditorView, &Window) -> f32| {
        window
            .update(cx, |_, window, cx| {
                [0, 1].map(|i| views[i].update(cx, |view, _| f(view, window)))
            })
            .unwrap()
    };
    let [from_model, created] = both(cx, &|view, _| view.max_scroll());
    assert_eq!(created, from_model, "the scroll end");

    let at = proseframe::model::Range::new(end - 1, end - 1);
    let targets = [
        crate::mounted::model(&built, |d| d.range_at(at)),
        doc.with_editor(|e| e.document().range_at(at)).unwrap(),
    ];
    for (view, target) in views.iter().zip(&targets) {
        view.update(cx, |view, cx| {
            view.reveal(target).unwrap();
            cx.notify();
        });
    }
    cx.run_until_parked();
    let [from_model, created] = both(cx, &|view, _| view.scroll_y());
    assert_eq!(created, from_model, "the scroll a reveal leaves");

    let [from_model, created] = window
        .update(cx, |_, window, cx| {
            [0, 1].map(|i| {
                views[i].update(cx, |view, _| {
                    let bounds = view.bounds().unwrap();
                    let point = bounds.origin + gpui::point(px(120.0), px(90.0));
                    view.place_for_point(point, window).unwrap()
                })
            })
        })
        .unwrap();
    let from_model = crate::mounted::model(&built, |d| d.position_of(&from_model).unwrap());
    let created = doc
        .with_editor(|e| e.document().position_of(&created).unwrap())
        .unwrap();
    assert_eq!(created, from_model, "the place a point hits");
}
