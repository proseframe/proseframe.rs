use crate::support::paragraphs;
use gpui::{
    AppContext, Bounds, CursorStyle, Entity, TestAppContext, WindowAppearance, point, px, rgb, size,
};
use proseframe::document::Feature;
use proseframe::engine::{Keystroke, SurfaceConfig};
use proseframe::extension::layout::RowRef;
use proseframe::extension::{
    Canvas, CursorIcon, Extension, GpuiPainter, Handled, Host, InputOwner, Layer, PointerEvent,
    PointerInput, Slot, ViewGeometry,
};
use proseframe::gpui::EditorView;
use proseframe::gpui::convert::color;
use proseframe::model::Range;
use proseframe::view::clock::ManualClock;
use proseframe::view::typography::Typography;
use proseframe::view::{MonoShaper, Theme};

use crate::mounted::Handle;

const SHAPER: MonoShaper = MonoShaper { advance: 10.0 };

fn typography() -> Typography {
    let mut t = Typography::with_family("Mono", None);
    t.body_size = 10.0;
    t.body_line_height = 20.0;
    t.block_gap = 10.0;
    t.padding = 40.0;
    t
}

fn view_over(cx: &mut TestAppContext, texts: &[&str]) -> (Handle, Entity<EditorView>) {
    let doc = crate::mounted::handle(
        paragraphs(texts),
        SurfaceConfig::rich_text(),
        &ManualClock::new(0),
    );
    let view = cx.new(|cx| crate::mounted::view(&doc, typography(), cx));
    (doc, view)
}

fn bounds() -> Bounds<gpui::Pixels> {
    Bounds::new(point(px(0.0), px(0.0)), size(px(280.0), px(400.0)))
}

struct Pointing(CursorIcon);

impl Extension for Pointing {
    fn cursor(&self, _input: InputOwner) -> Option<CursorIcon> {
        Some(self.0)
    }
}

#[gpui::test]
fn the_views_pointer_is_gpuis_cursor(cx: &mut TestAppContext) {
    let (doc, view) = view_over(cx, &["abc"]);
    view.update(cx, |view, _| {
        assert_eq!(view.style().cursor_style(), CursorStyle::IBeam);
        view.style_mut().set_input_owner(InputOwner::Extensions);
        assert_eq!(view.style().cursor_style(), CursorStyle::Arrow);
        doc.add_feature(Feature::new("pointing").extension(|| Pointing(CursorIcon::PointingHand)))
            .unwrap();
        view.draw_with(bounds(), Theme::light(), &SHAPER, true);
        assert_eq!(view.style().cursor_style(), CursorStyle::PointingHand);
    });
}

struct Copying;

impl Extension for Copying {
    fn mouse_down(&mut self, event: &PointerEvent, host: &mut Host<'_>) -> Handled {
        host.write_clipboard(format!("place {}", event.pos));
        Handled::Consumed
    }

    fn key_down(&mut self, key: &Keystroke, host: &mut Host<'_>) -> Handled {
        if key.key != "c" {
            return Handled::Pass;
        }
        host.write_clipboard("key");
        Handled::Consumed
    }
}

#[gpui::test]
fn a_test_can_press_type_and_read_what_the_extensions_answered(cx: &mut TestAppContext) {
    let (doc, view) = view_over(cx, &["abc"]);
    doc.add_feature(Feature::new("copying").extension(|| Copying))
        .unwrap();
    view.update(cx, |view, _| {
        let down = PointerInput::down((20.0, 10.0));
        let early = view.pointer_event(down, &SHAPER);
        assert_eq!(early.handled, Handled::Pass, "no frame yet");
        view.draw_with(bounds(), Theme::light(), &SHAPER, true);

        let pressed = view.pointer_event(down, &SHAPER);
        assert_eq!(pressed.handled, Handled::Consumed);
        assert_eq!(pressed.effects.clipboard(), Some("place 3"));
        for (key, handled, copied) in [
            ("c", Handled::Consumed, Some("key")),
            ("x", Handled::Pass, None),
        ] {
            let answer = view.dispatch_key(&Keystroke::key(key), &SHAPER);
            assert_eq!(answer.handled, handled, "{key}");
            assert_eq!(answer.effects.clipboard(), copied, "{key}");
        }

        assert!(view.insert_from_input(Some(1..2), "xy"));
    });
    let text = crate::mounted::model(&doc, |d| d.text());
    assert!(text.contains("axyc"), "{text:?}");
}

struct PaintingWithGpui;

impl Extension for PaintingWithGpui {
    fn slots(&self) -> Vec<Slot> {
        vec![Slot::new(Layer::BelowText, 0)]
    }

    fn paint(&mut self, _slot: Slot, canvas: &mut Canvas<'_>) {
        GpuiPainter::from(canvas.painter());
    }
}

#[gpui::test]
fn a_test_can_press_a_scrolled_page_whose_extension_paints_with_gpui(cx: &mut TestAppContext) {
    let (doc, view) = view_over(cx, &["abc"; 60]);
    doc.add_feature(Feature::new("painting").extension(|| PaintingWithGpui))
        .unwrap();
    doc.add_feature(Feature::new("copying").extension(|| Copying))
        .unwrap();
    view.update(cx, |view, _| {
        let mut narrow = typography();
        narrow.max_width = 200.0;
        view.style_mut().set_typography(narrow);
        let far = crate::mounted::model(&doc, |d| {
            let start = d.block(50).unwrap().range.start + 1;
            Range::new(start, start + 1)
        });
        let place = crate::mounted::model(&doc, |d| d.range_at(far));
        view.reveal(&place).unwrap();
        let at = Bounds::new(point(px(100.0), px(50.0)), size(px(600.0), px(400.0)));
        let prepared = view.prepare_with(at, Theme::light(), &SHAPER, true);
        assert_eq!(prepared.viewport.content_width, 200.0);
        assert!(view.scroll_y() > 0.0);

        let letter = view.glyph_rects_for_range_with(far, &SHAPER)[0].rect;
        let left = 100.0 + (600.0 - 200.0) / 2.0;
        let top = 50.0 + typography().padding - view.scroll_y();
        let press = (left + letter.x + 1.0, top + letter.y + 10.0);
        let pressed = view.pointer_event(PointerInput::down(press), &SHAPER);
        let expected = format!("place {}", far.start);
        assert_eq!(pressed.effects.clipboard(), Some(expected.as_str()));
    });
}

#[gpui::test]
fn page_colors_override_only_the_background(cx: &mut TestAppContext) {
    let (_doc, view) = view_over(cx, &["abc"]);
    view.update(cx, |view, _| {
        let light = Theme::light();
        assert_eq!(view.style().effective_theme(WindowAppearance::Light), light);
        view.style_mut()
            .set_page_colors(Some((rgb(0xf9f7f6), rgb(0x292624))));
        let themed = view.style().effective_theme(WindowAppearance::Light);
        assert_eq!(themed.background, color(rgb(0xf9f7f6)));
        assert_eq!(themed.text, light.text);
        let dark = view.style().effective_theme(WindowAppearance::Dark);
        assert_eq!(dark.background, color(rgb(0x292624)));
        assert!(dark.dark);
        view.style_mut().set_page_colors(None);
        assert_eq!(view.style().effective_theme(WindowAppearance::Light), light);
    });
}

#[gpui::test]
fn the_host_can_ask_the_next_frame_to_reveal_a_range(cx: &mut TestAppContext) {
    let texts: Vec<String> = (0..60).map(|i| format!("Block {i}")).collect();
    let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
    let (doc, view) = view_over(cx, &refs);
    view.update(cx, |view, _| {
        view.draw_with(bounds(), Theme::light(), &SHAPER, true);
        let (far, place) = crate::mounted::model(&doc, |d| {
            let far = d.block(50).unwrap().range;
            let far = Range::new(far.start + 1, far.end);
            (far, d.range_at(far))
        });
        view.reveal(&place).unwrap();
        assert_eq!(view.scroll_y(), 0.0, "not before the frame");

        view.draw_with(bounds(), Theme::light(), &SHAPER, true);
        let rects = view.glyph_rects_for_range_with(far, &SHAPER);
        let v_top = view.scroll_y() - typography().padding;
        assert!(
            rects
                .iter()
                .all(|r| r.rect.y >= v_top && r.rect.bottom() <= v_top + 400.0),
            "{rects:?} outside {v_top}..{}",
            v_top + 400.0
        );
    });
}

#[gpui::test]
fn the_view_answers_a_hosts_geometry_queries_with_a_given_shaper(cx: &mut TestAppContext) {
    let (_doc, view) = view_over(
        cx,
        &["Alpha beta gamma delta epsilon zeta eta", "Theta iota"],
    );
    view.update(cx, |view, _| {
        assert_eq!(view.document_origin(), None, "no frame yet");
        view.draw_with(bounds(), Theme::default(), &SHAPER, true);
        assert_eq!(view.document_origin(), Some(point(px(0.0), px(0.0))));
        let (position, _) = view.hit_test_with(38.0, 5.0, &SHAPER);
        assert_eq!(
            position,
            1 + 4,
            "the caret after the fourth character, nearest x 38"
        );
        let first = RowRef { block: 0, row: 0 };
        let row = view.row_range_with(first, &SHAPER);
        assert_eq!(view.hit_test_with(900.0, 5.0, &SHAPER).0, row.end);
        let below = view
            .adjacent_row_with(first, false, 35.0, &SHAPER)
            .expect("the wrapped row");
        assert_eq!(below, RowRef { block: 0, row: 1 });
        assert_eq!(
            view.adjacent_row_with(first, true, 35.0, &SHAPER),
            None,
            "nothing above the first row"
        );
        let layout = view.layout_mut();
        assert_eq!(
            layout.row_range(
                &paragraphs(&["Alpha beta gamma delta epsilon zeta eta", "Theta iota"]),
                first,
                &SHAPER
            ),
            row
        );
    });
}
