use crate::support::paragraphs;
use gpui::{
    AppContext, Bounds, CursorStyle, Entity, TestAppContext, WindowAppearance, point, px, rgb, size,
};
use proseframe::document::Feature;
use proseframe::engine::SurfaceConfig;
use proseframe::extension::InputOwner;
use proseframe::extension::layout::RowRef;
use proseframe::extension::{CursorIcon, Extension, ViewGeometry};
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
        view.prepaint_with(bounds(), Theme::light(), &SHAPER, true);
        assert_eq!(view.style().cursor_style(), CursorStyle::PointingHand);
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
        view.prepaint_with(bounds(), Theme::light(), &SHAPER, true);
        let (far, place) = crate::mounted::model(&doc, |d| {
            let far = d.block(50).unwrap().range;
            let far = Range::new(far.start + 1, far.end);
            (far, d.range_at(far))
        });
        view.reveal(&place).unwrap();
        assert_eq!(view.scroll_y(), 0.0, "not before the frame");

        view.prepaint_with(bounds(), Theme::light(), &SHAPER, true);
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
        view.prepaint_with(bounds(), Theme::default(), &SHAPER, true);
        assert_eq!(view.document_origin(), Some(point(px(40.0), px(40.0))));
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
