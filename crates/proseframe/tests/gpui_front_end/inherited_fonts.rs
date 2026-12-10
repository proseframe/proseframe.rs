use gpui::{
    AppContext, Entity, IntoElement, ParentElement, Styled, TestAppContext, VisualTestContext, div,
    point, px, size,
};
use proseframe::engine::SurfaceConfig;
use proseframe::extension::ViewGeometry;
use proseframe::gpui::EditorView;
use proseframe::gpui::fonts::{PLATFORM_MONO_FAMILY, SYSTEM_FAMILY};
use proseframe::model::{BlockType, Mark, builtin, testing};
use proseframe::view::clock::ManualClock;
use proseframe::view::typography::Typography;

use crate::mounted::{self, Handle};

fn doc() -> Handle {
    let mut doc = testing::fresh();
    doc.insert(1, "Prose and code").unwrap();
    doc.set_mark(11..15, &Mark::flag(builtin::CODE), true)
        .unwrap();
    doc.split_block(doc.len(), BlockType::CodeBlock).unwrap();
    let end = doc.len();
    doc.insert(end, "let x = 1;").unwrap();
    doc.take_changes();
    mounted::handle(doc, SurfaceConfig::rich_text(), &ManualClock::new(0))
}

#[derive(Debug)]
struct Drawn {
    family: String,
    mono: String,
    layouts: u64,
}

fn draw_in(
    cx: &mut VisualTestContext,
    view: &Entity<EditorView>,
    container: impl FnOnce(gpui::Div) -> gpui::Div,
) -> Drawn {
    let mut element = Some(container(div().size_full()).child(view.clone()));
    cx.draw(
        point(px(0.0), px(0.0)),
        size(px(600.0), px(400.0)),
        |_, _| element.take().unwrap().into_any_element(),
    );
    cx.update(|_, cx| {
        let view = view.read(cx);
        let typography = view.layout().typography();
        Drawn {
            family: typography.family.clone(),
            mono: typography.mono_family.clone(),
            layouts: view.layout().layouts_performed(),
        }
    })
}

#[gpui::test]
fn a_new_view_takes_the_text_style_family_and_the_platform_monospace(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let view = cx.update(|_, cx| cx.new(|cx| EditorView::new(doc(), cx)));
    assert!(cx.update(|_, cx| view.read(cx).inherits_fonts()));

    let plain = draw_in(cx, &view, |div| div);
    assert_eq!(plain.family, SYSTEM_FAMILY);
    assert_eq!(plain.mono, PLATFORM_MONO_FAMILY);
    assert_eq!(plain.layouts, 2, "both blocks laid out once: {plain:?}");

    let again = draw_in(cx, &view, |div| div);
    assert_eq!(again.layouts, plain.layouts);

    let georgia = draw_in(cx, &view, |div| div.font_family("Georgia"));
    assert_eq!(georgia.family, "Georgia");
    assert_eq!(georgia.mono, PLATFORM_MONO_FAMILY);
    assert_eq!(georgia.layouts, plain.layouts + 2);

    let back = draw_in(cx, &view, |div| div);
    assert_eq!(back.family, SYSTEM_FAMILY);
    assert_eq!(back.layouts, georgia.layouts + 2);
}

#[gpui::test]
fn a_view_given_a_typography_keeps_its_families(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let mut named = Typography::with_family("Palatino", None);
    named.mono_family = "Courier New".to_owned();
    let view = cx.update(|_, cx| cx.new(|cx| mounted::view(&doc(), named.clone(), cx)));
    assert!(!cx.update(|_, cx| view.read(cx).inherits_fonts()));
    let first = draw_in(cx, &view, |div| div);
    let georgia = draw_in(cx, &view, |div| div.font_family("Georgia"));
    assert_eq!(
        (georgia.family.as_str(), georgia.mono.as_str()),
        ("Palatino", "Courier New")
    );
    assert_eq!(georgia.layouts, first.layouts, "nothing laid out again");

    let inheriting = cx.update(|_, cx| cx.new(|cx| EditorView::new(doc(), cx)));
    assert_eq!(
        draw_in(cx, &inheriting, |div| div.font_family("Georgia")).family,
        "Georgia"
    );
    cx.update(|_, cx| {
        inheriting.update(cx, |view, _| view.style_mut().set_typography(named.clone()))
    });
    assert!(!cx.update(|_, cx| inheriting.read(cx).inherits_fonts()));
    let set = draw_in(cx, &inheriting, |div| div.font_family("Georgia"));
    assert_eq!(
        (set.family.as_str(), set.mono.as_str()),
        ("Palatino", "Courier New")
    );
}
