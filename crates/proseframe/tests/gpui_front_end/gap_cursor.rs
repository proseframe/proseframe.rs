use gpui::{AppContext, Bounds, Entity, TestAppContext, VisualTestContext, point, px, size};
use proseframe::engine::{Access, Selection, SurfaceConfig};
use proseframe::extension::ViewGeometry;
use proseframe::gpui::EditorView;
use proseframe::gpui::shaper::GpuiShaper;
use proseframe::model::{Block, builtin, testing};
use proseframe::view::Theme;
use proseframe::view::clock::ManualClock;
use proseframe::view::typography::Typography;

use crate::mounted::Handle;

fn rule_then_text(cx: &mut TestAppContext) -> (Handle, Entity<EditorView>, &mut VisualTestContext) {
    let mut doc = testing::fresh();
    doc.insert(1, "aa").unwrap();
    doc.insert_block_at_start(Block::new(builtin::HORIZONTAL_RULE))
        .unwrap();
    doc.take_changes();
    let doc = crate::mounted::handle(doc, SurfaceConfig::rich_text(), &ManualClock::new(0));
    let window = cx.add_empty_window();
    let view = window.update(|_, cx| {
        cx.new(|cx| crate::mounted::view(&doc, Typography::with_family("Mono", None), cx))
    });
    (doc, view, window)
}

fn frame(view: &Entity<EditorView>, window: &mut VisualTestContext) {
    window.update(|window, cx| {
        let typography = view.read(cx).layout().typography().clone();
        let shaper = GpuiShaper { window, typography };
        view.update(cx, |view, _| {
            let bounds = Bounds {
                origin: point(px(10.0), px(30.0)),
                size: size(px(600.0), px(400.0)),
            };
            view.prepaint_with(bounds, Theme::light(), &shaper, true);
        });
    });
}

#[gpui::test]
fn the_gap_cursors_line_is_reported_in_the_window(cx: &mut TestAppContext) {
    let (doc, view, window) = rule_then_text(cx);
    doc.with_editor(|editor| editor.set_selection(Selection::gap(0, 0)))
        .unwrap()
        .unwrap();
    frame(&view, window);
    let (line, origin) = window.update(|_, cx| {
        view.update(cx, |view, _| {
            (view.gap_cursor_frame(), view.document_origin())
        })
    });
    let line = line.expect("a gap cursor's line");
    let origin = origin.expect("drawn");
    assert_eq!(line.origin, point(origin.x, origin.y - px(2.0)));
    assert_eq!(line.size, size(px(20.0), px(1.0)));
}

#[gpui::test]
fn no_line_without_a_gap_cursor_or_without_input(cx: &mut TestAppContext) {
    let (doc, view, window) = rule_then_text(cx);
    doc.with_editor(|editor| {
        let end = editor.document().len();
        editor.set_selection(Selection::caret(end))
    })
    .unwrap()
    .unwrap();
    frame(&view, window);
    let caret = window.update(|_, cx| view.update(cx, |view, _| view.gap_cursor_frame()));
    assert_eq!(caret, None, "a text caret is no gap cursor");

    doc.with_editor(|editor| editor.set_selection(Selection::gap(0, 0)))
        .unwrap()
        .unwrap();
    doc.set_access(Access::ReadOnly).unwrap();
    frame(&view, window);
    let read_only = window.update(|_, cx| view.update(cx, |view, _| view.gap_cursor_frame()));
    assert_eq!(read_only, None, "a view that takes no input draws none");
}
