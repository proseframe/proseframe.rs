use std::cell::RefCell;
use std::rc::Rc;

use crate::support::paragraphs;
use gpui::EntityInputHandler;
use gpui::{
    AppContext, Context, Entity, Focusable, InteractiveElement, IntoElement, Modifiers,
    MouseButton, ParentElement, Render, StatefulInteractiveElement, Styled, TestAppContext,
    VisualTestContext, Window, div, point, px,
};
#[cfg(feature = "gpui")]
use proseframe::adapter::front_end::ViewFrontEnd;
use proseframe::adapter::front_end::ScrollAnchor;
use proseframe::document::Feature;
use proseframe::engine::{Command, SurfaceConfig};
use proseframe::extension::{Extension, Frame};
use proseframe::gpui::EditorView;
use proseframe::model::{Document, Mark, builtin};
use proseframe::view::clock::ManualClock;
use proseframe::view::typography::Typography;

use crate::focus::focus;
use crate::mounted::{self, Handle};

fn handle(document: Document) -> Handle {
    mounted::handle(document, SurfaceConfig::rich_text(), &ManualClock::new(0))
}

fn view_over(doc: &Handle, cx: &mut Context<EditorView>) -> EditorView {
    mounted::view(doc, Typography::with_family("Mono", None), cx)
}

struct Host {
    editor: Entity<EditorView>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(div().w(px(600.0)).h(px(300.0)).child(self.editor.clone()))
    }
}

fn open(
    cx: &mut TestAppContext,
    document: Document,
    focus_at_once: bool,
) -> (Entity<EditorView>, &mut VisualTestContext, Handle) {
    let doc = handle(document);
    let mounted = doc.clone();
    let (host, cx) = cx.add_window_view(move |window, cx| {
        let editor = cx.new(|cx| view_over(&mounted, cx));
        if focus_at_once {
            focus(&editor.focus_handle(cx), window, cx);
        }
        Host { editor }
    });
    cx.run_until_parked();
    let view = cx.update(|_, cx| host.read(cx).editor.clone());
    (view, cx, doc)
}

fn block_text(doc: &Handle, index: usize) -> String {
    mounted::model(doc, |d| d.block_text(index).unwrap())
}

fn is_focused(cx: &mut VisualTestContext, view: &Entity<EditorView>) -> bool {
    cx.update(|window, cx| view.focus_handle(cx).is_focused(window))
}

#[gpui::test]
fn focusing_the_view_before_its_first_render_focuses_it(cx: &mut TestAppContext) {
    let (view, cx, doc) = open(cx, paragraphs(&["one"]), true);
    assert!(
        is_focused(cx, &view),
        "the view lost the focus it was given"
    );
    cx.simulate_input("x");
    assert_eq!(block_text(&doc, 0), "xone");
}

#[gpui::test]
fn the_view_has_one_focus_handle(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let doc = handle(paragraphs(&["one"]));
    let view = cx.update(|_, cx| cx.new(|cx| view_over(&doc, cx)));
    let before = cx.update(|_, cx| view.focus_handle(cx));
    assert_eq!(before, cx.update(|_, cx| view.focus_handle(cx)));
    let element = view.clone();
    cx.draw(
        point(px(0.0), px(0.0)),
        gpui::size(px(600.0), px(300.0)),
        |_, _| element.into_any_element(),
    );
    assert_eq!(before, cx.update(|_, cx| view.focus_handle(cx)));
}

#[gpui::test]
fn a_press_focuses_the_view(cx: &mut TestAppContext) {
    let (view, cx, doc) = open(cx, paragraphs(&["one"]), false);
    assert!(!is_focused(cx, &view));
    cx.simulate_input("x");
    assert_eq!(
        block_text(&doc, 0),
        "one",
        "typing reached an unfocused view"
    );
    cx.simulate_click(point(px(100.0), px(40.0)), Modifiers::none());
    cx.run_until_parked();
    assert!(is_focused(cx, &view));
}

struct ClickHost {
    editor: Entity<EditorView>,
    clicks: std::rc::Rc<std::cell::Cell<usize>>,
}

impl Render for ClickHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let clicks = self.clicks.clone();
        div()
            .id("host")
            .size_full()
            .on_click(move |_, _, _| clicks.set(clicks.get() + 1))
            .child(div().w(px(600.0)).h(px(300.0)).child(self.editor.clone()))
    }
}

#[gpui::test]
fn a_view_that_is_not_interactive_leaves_a_press_to_its_host_and_takes_no_focus(
    cx: &mut TestAppContext,
) {
    for pointer in [true, false] {
        let doc = handle(paragraphs(&["one two three"]));
        let mounted = doc.clone();
        let clicks = std::rc::Rc::new(std::cell::Cell::new(0));
        let counted = clicks.clone();
        let (host, cx) = cx.add_window_view(move |_, cx| {
            let editor = cx.new(|cx| {
                let mut view = view_over(&mounted, cx);
                view.style_mut().set_interactive(pointer);
                view
            });
            ClickHost {
                editor,
                clicks: counted,
            }
        });
        cx.run_until_parked();
        let view = cx.update(|_, cx| host.read(cx).editor.clone());
        cx.simulate_click(point(px(100.0), px(40.0)), Modifiers::none());
        cx.run_until_parked();
        assert_eq!(is_focused(cx, &view), pointer, "interactive: {pointer}");
        assert_eq!(
            clicks.get(),
            usize::from(!pointer),
            "interactive: {pointer}"
        );
    }
}

#[cfg(feature = "gpui")]
#[gpui::test]
fn tab_reaches_the_view_once_its_host_makes_it_a_stop(cx: &mut TestAppContext) {
    for stop in [false, true] {
        let (view, cx, _doc) = open(cx, paragraphs(&["one"]), false);
        cx.update(|window, cx| {
            view.update(cx, |view, _| view.style_mut().set_tab_stop(stop));
            window.refresh();
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.focus_next(cx));
        assert_eq!(is_focused(cx, &view), stop, "a stop: {stop}");
    }
}

fn long_document() -> Document {
    let lines: Vec<String> = (0..80)
        .map(|i| format!("paragraph {i} with a few words in it"))
        .collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    paragraphs(&refs)
}

fn head(doc: &Handle) -> usize {
    doc.read(|read| read.selection().head()).unwrap()
}

fn anchor(doc: &Handle) -> usize {
    doc.read(|read| read.selection().anchor()).unwrap()
}

fn frames(cx: &mut VisualTestContext, n: usize) {
    for _ in 0..n {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

#[derive(Clone, Default)]
struct Offsets(Rc<RefCell<Vec<f32>>>);

impl Extension for Offsets {
    fn prepaint(&mut self, frame: &Frame, _host: &mut proseframe::extension::Host<'_>) {
        self.0.borrow_mut().push(frame.scroll_y);
    }
}

#[gpui::test]
fn a_view_scrolled_before_it_is_first_drawn_opens_there_with_focus(cx: &mut TestAppContext) {
    let doc = handle(long_document());
    let seen = Offsets::default();
    let extension = seen.clone();
    doc.add_feature(Feature::new("offsets").extension(move || extension.clone()))
        .unwrap();
    let (host, cx) = cx.add_window_view(move |window, cx| {
        let editor = cx.new(|cx| {
            let mut view = view_over(&doc, cx);
            view.set_scroll_y(700.0);
            view
        });
        focus(&editor.focus_handle(cx), window, cx);
        Host { editor }
    });
    cx.run_until_parked();
    let scroll = cx.update(|_, cx| host.read(cx).editor.read(cx).scroll_y());
    assert_eq!(scroll, 700.0);
    let seen = seen.0.borrow();
    assert!(
        !seen.is_empty() && seen.iter().all(|y| *y == 700.0),
        "{seen:?}"
    );
}

fn uneven_document() -> Document {
    let lines: Vec<String> = (0..80)
        .map(|i| format!("paragraph {i} of uneven length ").repeat(1 + i * 7 % 9))
        .collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    paragraphs(&refs)
}

#[gpui::test]
fn a_document_reopened_at_its_anchor_shows_the_same_text_every_time(cx: &mut TestAppContext) {
    let doc = handle(uneven_document());
    for (block, offset, exact) in [(40, 13.0, true), (0, 0.0, true), (79, 5000.0, false)] {
        let mut place = ScrollAnchor { block, offset };
        let mut lands = exact.then_some(place);
        for reopening in 0..4 {
            let mounted = doc.clone();
            let (host, cx) = cx.add_window_view(move |_, cx| {
                let editor = cx.new(|cx| {
                    let mut view = view_over(&mounted, cx);
                    view.set_scroll_anchor(place);
                    view
                });
                Host { editor }
            });
            let editor = cx.update(|_, cx| host.read(cx).editor.clone());
            let shown = editor.update(cx, |view, _| view.scroll_anchor());
            let lands = *lands.get_or_insert(shown);
            assert_eq!(shown, lands, "reopening {reopening} at {block}");
            frames(cx, 3);
            place = editor.update(cx, |view, _| view.scroll_anchor());
            assert_eq!(place, lands, "settled, reopening {reopening} at {block}");
        }
    }
}

#[gpui::test]
fn a_drag_that_leaves_the_view_keeps_selecting_and_autoscrolls(cx: &mut TestAppContext) {
    let (view, cx, doc) = open(cx, long_document(), false);
    let none = Modifiers::none();
    cx.simulate_mouse_down(point(px(100.0), px(60.0)), MouseButton::Left, none);
    let pressed = anchor(&doc);
    cx.simulate_mouse_move(point(px(300.0), px(200.0)), MouseButton::Left, none);
    let inside = head(&doc);
    assert!(inside > pressed, "a drag inside the view selects");

    cx.simulate_mouse_move(point(px(300.0), px(450.0)), MouseButton::Left, none);
    frames(cx, 10);
    let below = head(&doc);
    let scrolled = cx.update(|_, cx| view.read(cx).scroll_y());
    assert!(scrolled > 0.0, "the drag below the view autoscrolled");
    assert!(below > inside, "the selection followed the pointer out");
    assert_eq!(
        anchor(&doc),
        pressed,
        "the anchor stays where it was pressed"
    );

    cx.simulate_mouse_up(point(px(300.0), px(450.0)), MouseButton::Left, none);
    let released = doc.read(|read| read.selection()).unwrap();
    cx.simulate_mouse_move(point(px(300.0), px(100.0)), None, none);
    frames(cx, 3);
    assert_eq!(
        doc.read(|read| read.selection()).unwrap(),
        released,
        "a move after the release changed the selection"
    );
}

#[cfg(feature = "gpui")]
#[gpui::test]
fn a_drag_held_past_the_view_asks_for_frames_until_the_documents_end(cx: &mut TestAppContext) {
    let (view, cx, _doc) = open(cx, long_document(), false);
    let clock = ManualClock::new(0);
    cx.update(|_, cx| view.update(cx, |view, _| view.style_mut().set_clock(clock.clone())));
    let none = Modifiers::none();
    cx.simulate_mouse_down(point(px(100.0), px(60.0)), MouseButton::Left, none);
    cx.simulate_mouse_move(point(px(300.0), px(450.0)), MouseButton::Left, none);
    cx.run_until_parked();
    let mut frames = 0;
    while {
        clock.advance(8);
        let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        asked > 0
    } {
        frames += 1;
        assert!(frames < 2000, "held at the end, it still asks for frames");
    }
    assert!(frames > 3, "{frames}");
    let (scroll, end) = cx.update(|_, cx| {
        let state = view.read(cx).front_end().frame_state();
        (state.scroll_y(), state.max_scroll())
    });
    assert!(end > 0.0 && scroll == end, "{scroll} of {end}");
}

#[gpui::test]
fn a_drag_out_of_the_side_of_the_view_follows_the_rows(cx: &mut TestAppContext) {
    let (view, cx, doc) = open(cx, long_document(), false);
    let none = Modifiers::none();
    cx.simulate_mouse_down(point(px(300.0), px(60.0)), MouseButton::Left, none);
    let pressed = anchor(&doc);
    cx.simulate_mouse_move(point(px(800.0), px(150.0)), MouseButton::Left, none);
    let beside = head(&doc);
    assert!(
        beside > pressed,
        "the drag beside the view selected down to its row"
    );
    assert_eq!(cx.update(|_, cx| view.read(cx).scroll_y()), 0.0);
    cx.simulate_mouse_up(point(px(800.0), px(150.0)), MouseButton::Left, none);
}

#[gpui::test]
#[cfg(feature = "automerge")]
fn the_readme_s_view_takes_a_click_and_typing(cx: &mut TestAppContext) {
    struct Readme {
        editor_view: Entity<EditorView>,
    }
    impl Render for Readme {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.editor_view.clone())
        }
    }
    let doc = proseframe::Document::create(
        proseframe::Automerge,
        proseframe::document::Kit::rich_text().profile("readme"),
        proseframe::document::Session::new("readme"),
        proseframe::document::Initial::new(),
    )
    .unwrap();
    let mounted = doc.clone();
    let (host, cx) = cx.add_window_view(move |_, cx| {
        let editor_view = cx.new(|cx| EditorView::new(mounted, cx));
        Readme { editor_view }
    });
    cx.run_until_parked();
    let view = cx.update(|_, cx| host.read(cx).editor_view.clone());
    cx.simulate_click(point(px(200.0), px(40.0)), Modifiers::none());
    cx.simulate_input("hello");
    assert_eq!(
        doc.with_editor(|e| e.document().block_text(0).unwrap())
            .unwrap(),
        "hello"
    );
    assert!(cx.update(|_, cx| view.read(cx).inherits_fonts()));
}

fn select(
    cx: &mut VisualTestContext,
    view: &Entity<EditorView>,
    doc: &Handle,
    from: usize,
    to: usize,
) {
    let start = mounted::model(doc, |d| d.block(0).unwrap().range.start) + 1;
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.execute(Command::MoveTo {
                pos: start + from,
                extend: false,
            })
            .unwrap();
            view.execute(Command::MoveTo {
                pos: start + to,
                extend: true,
            })
            .unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
}

fn clipboard_text(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

#[gpui::test]
fn copy_cut_and_paste_go_through_the_window_clipboard(cx: &mut TestAppContext) {
    let (view, cx, doc) = open(cx, paragraphs(&["bold and plain"]), true);
    select(cx, &view, &doc, 0, 4);
    cx.simulate_keystrokes(&crate::primary("b"));
    cx.simulate_keystrokes(&crate::primary("c"));
    assert_eq!(clipboard_text(cx).as_deref(), Some("bold"));

    select(cx, &view, &doc, 14, 14);
    cx.simulate_keystrokes(&crate::primary("v"));
    assert_eq!(block_text(&doc, 0), "bold and plainbold");
    let marks = mounted::model(&doc, |d| {
        d.marks_at(d.block(0).unwrap().range.start + 1 + 15)
    });
    assert!(
        marks.contains(&Mark::flag(builtin::BOLD)),
        "the pasted text is still bold: {marks:?}"
    );

    select(cx, &view, &doc, 4, 8);
    cx.simulate_keystrokes(&crate::primary("x"));
    assert_eq!(block_text(&doc, 0), "bold plainbold");
    assert_eq!(clipboard_text(cx).as_deref(), Some(" and"));

    cx.write_to_clipboard(gpui::ClipboardItem::new_string("from elsewhere".to_owned()));
    select(cx, &view, &doc, 7, 7);
    cx.simulate_keystrokes(&crate::primary("v"));
    assert_eq!(block_text(&doc, 0), "bold plfrom elsewhereainbold");
    let marks = mounted::model(&doc, |d| {
        d.marks_at(d.block(0).unwrap().range.start + 1 + 8)
    });
    assert!(marks.is_empty(), "another app's text is plain: {marks:?}");
}

#[gpui::test]
fn the_input_method_s_geometry_is_in_window_coordinates(cx: &mut TestAppContext) {
    let (view, cx, doc) = open(cx, paragraphs(&["hello world"]), true);
    select(cx, &view, &doc, 0, 0);
    let element = gpui::Bounds::new(point(px(0.0), px(0.0)), gpui::size(px(600.0), px(300.0)));
    let bounds = cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.bounds_for_range(2..4, element, window, cx)
        })
    });
    let bounds = bounds.expect("a rectangle for a range in the block");
    assert!(element.contains(&bounds.origin), "{bounds:?}");
    assert!(bounds.size.width > px(0.0));
    let offset = cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.character_index_for_point(bounds.origin + point(px(1.0), px(1.0)), window, cx)
        })
    });
    assert_eq!(offset, Some(2));
}

#[cfg(feature = "gpui")]
mod accessibility {
    use super::*;
    use gpui::accesskit::{Action, ActionData};
    use proseframe::engine::Access;
    use proseframe::extension::InputOwner;

    fn act(
        cx: &mut VisualTestContext,
        view: &Entity<EditorView>,
        action: Action,
        value: &str,
    ) -> bool {
        let data = ActionData::Value(value.into());
        cx.update(|_, cx| view.update(cx, |view, cx| view.a11y_action(action, Some(&data), cx)))
    }

    fn text(doc: &Handle) -> String {
        mounted::model(doc, |d| d.text())
    }

    #[gpui::test]
    fn an_editable_view_takes_a_value_and_a_replacement(cx: &mut TestAppContext) {
        let (view, cx, doc) = open(cx, paragraphs(&["hello world", "more"]), true);
        assert!(act(cx, &view, Action::SetValue, "goodbye\nfor now"));
        assert_eq!(text(&doc), paragraphs(&["goodbye", "for now"]).text());

        cx.simulate_keystrokes(&crate::primary("a"));
        assert!(act(cx, &view, Action::ReplaceSelectedText, "bye"));
        assert_eq!(text(&doc), paragraphs(&["bye"]).text());
    }

    #[gpui::test]
    fn a_view_that_takes_no_typing_refuses_assistive_edits(cx: &mut TestAppContext) {
        let (view, cx, doc) = open(cx, paragraphs(&["hello world"]), true);
        let original = text(&doc);
        for read_only in [true, false] {
            if read_only {
                doc.set_access(Access::ReadOnly).unwrap();
            } else {
                doc.set_access(Access::Writable).unwrap();
                cx.update(|_, cx| {
                    view.update(cx, |view, _| {
                        view.style_mut().set_input_owner(InputOwner::Extensions)
                    })
                });
            }
            for action in [Action::SetValue, Action::ReplaceSelectedText] {
                act(cx, &view, action, "goodbye");
                assert_eq!(text(&doc), original, "{action:?}, read-only {read_only}");
            }
        }
    }

    #[gpui::test]
    fn a_selection_naming_unknown_runs_is_not_taken(cx: &mut TestAppContext) {
        let (view, cx, doc) = open(cx, paragraphs(&["hello world"]), true);
        let before = doc.read(|read| read.selection()).unwrap();
        let position = gpui::accesskit::TextPosition {
            node: gpui::accesskit::NodeId(12345),
            character_index: 1,
        };
        let data = ActionData::SetTextSelection(gpui::accesskit::TextSelection {
            anchor: position,
            focus: position,
        });
        let taken = cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.a11y_action(Action::SetTextSelection, Some(&data), cx)
            })
        });
        assert!(!taken);
        assert_eq!(doc.read(|read| read.selection()).unwrap(), before);
    }
}
