#[cfg(feature = "automerge")]
use crate::support::paragraphs;
use crate::view_common::Laid;
#[cfg(feature = "automerge")]
use std::rc::Rc;

use gpui::{AppContext, TestAppContext};
#[cfg(feature = "automerge")]
use proseframe::adapter::front_end::a11y;
use proseframe::engine::SurfaceConfig;
use proseframe::extension::ViewGeometry;
#[cfg(feature = "automerge")]
use proseframe::extension::layout::DocumentLayout;
use proseframe::model::{Document, testing};
use proseframe::view::clock::ManualClock;
use proseframe::view::typography::Typography;
use proseframe::view::{MonoShaper, Rect};

const ADVANCE: f32 = 10.0;
const SHAPER: MonoShaper = MonoShaper { advance: ADVANCE };

fn typography() -> Typography {
    let mut t = Typography::with_family("Mono", None);
    t.body_size = 10.0;
    t.body_line_height = 20.0;
    t.heading_sizes = [10.0; 6];
    t.heading_line_heights = [30.0; 6];
    t.block_gap = 10.0;
    t.heading_gap_before = 0.0;
    t.list_indent = 30.0;
    t.quote_inset = 20.0;
    t
}

#[cfg(feature = "automerge")]
fn layout_for(doc: &Document, width: f32) -> DocumentLayout {
    let mut layout = DocumentLayout::new(typography());
    layout.set_width(width);
    layout.sync(doc);
    layout
}

#[test]
#[cfg(feature = "automerge")]
fn accessibility_runs_match_rows() {
    if !testing::skip_unless_store("automerge") {
        return;
    }
    let bytes = std::fs::read(format!(
        "{}/../../fixtures/documents/article.automerge",
        std::env::var("CARGO_MANIFEST_DIR").unwrap()
    ))
    .expect("the article fixture");
    let doc = Document::load(&bytes).expect("a saved document");
    let mut layout = layout_for(&doc, 400.0);
    layout.layout_all(&doc, &SHAPER);
    let blocks: Vec<(
        usize,
        (f32, f32),
        Rc<proseframe::extension::layout::BlockLayout>,
    )> = (0..doc.block_count())
        .map(|i| {
            let top = layout.block_top(i);
            (
                i,
                (100.0, 50.0 + top),
                layout.block_layout(i).unwrap().clone(),
            )
        })
        .collect();
    let runs = a11y::text_runs(&blocks);
    let stats = a11y::stats(&runs);
    assert_eq!(stats.runs, layout.measured_rows());
    assert!(stats.characters > 0);
    for run in &runs {
        let (_, (bx, by), block) = &blocks[run.block];
        let frag = block.fragment_at_row(run.row).unwrap();
        let mut expected = block.text[frag.byte_range.clone()].to_owned();
        if frag.hard_break {
            expected.push('\n');
        }
        if run.block + 1 < blocks.len() && run.row + 1 == block.fragments.len() {
            expected.push('\n');
            assert!(run.ends_paragraph);
        }
        assert_eq!(run.value, expected, "run value is the row text");
        assert_eq!(
            run.character_lengths
                .iter()
                .map(|&l| l as usize)
                .sum::<usize>(),
            run.value.len(),
            "character lengths sum to the value's byte length"
        );
        assert_eq!(
            run.character_lengths.len(),
            run.laid().character_positions.len()
        );
        assert_eq!(
            run.character_lengths.len(),
            run.laid().character_widths.len()
        );
        assert!(
            run.laid()
                .character_positions
                .windows(2)
                .all(|w| w[0] <= w[1]),
            "positions are monotonic"
        );
        assert!(run.word_starts.windows(2).all(|w| w[0] < w[1]));
        assert!(
            run.word_starts
                .iter()
                .all(|&w| (w as usize) < run.character_lengths.len().max(1))
        );
        let block_bounds = Rect::new(*bx, *by, block.width, block.height);
        assert!(
            block_bounds.contains_rect(&run.laid().bounds),
            "run bounds {:?} lie within block bounds {:?}",
            run.laid().bounds,
            block_bounds
        );
    }
    let first = runs
        .iter()
        .find(|r| r.value.starts_with("Section 1: The"))
        .unwrap();
    assert_eq!(&first.word_starts[..3], &[0, 8, 11]);
}

#[gpui::test]
fn the_view_answers_the_place_between_blocks_under_a_point(cx: &mut TestAppContext) {
    let doc = crate::mounted::handle(
        paragraphs(&["one", "two"]),
        SurfaceConfig::rich_text(),
        &ManualClock::new(0),
    );
    let view = cx.new(|cx| crate::mounted::view(&doc, typography(), cx));
    let line = view.update(cx, |view, _| {
        view.layout_mut().set_width(200.0);
        view.layout_all_with(&SHAPER);
        view.boundary_at(5.0, 18.0).unwrap()
    });
    assert_eq!(line.boundary, proseframe::engine::Boundary::new(1, 0));
    assert_eq!(line.y, 25.0);
}

#[gpui::test]
fn a_circle_or_square_marker_is_drawn_to_the_ink_of_the_face_s_own_disc(cx: &mut TestAppContext) {
    use proseframe::adapter::front_end::shaper::{BulletShape, DrawnBullet};
    use proseframe::extension::shaper::Shaper;
    use proseframe::gpui::shaper::GpuiShaper;
    use proseframe::view::theme::Color;

    let window = cx.add_empty_window();
    window.update(|window, _| {
        let shaper = GpuiShaper {
            window,
            typography: typography(),
        };
        let ink = Color::rgb(0x55_55_55);
        let disc = shaper.shape_label("\u{2022}", None, 20.0, ink);
        let line = disc.line.as_ref().expect("the disc has ink");
        assert!(
            line.downcast::<DrawnBullet>().is_none(),
            "the disc is the face's own glyph"
        );
        let shaped = line.downcast::<gpui::ShapedLine>().expect("a GPUI line");
        let bounds = window
            .text_system()
            .typographic_bounds(shaped.runs[0].font_id, gpui::px(20.0), '\u{2022}')
            .expect("the face has a disc");
        for (label, shape) in [
            ("\u{25E6}", BulletShape::Circle),
            ("\u{25AA}", BulletShape::Square),
        ] {
            let marker = shaper.shape_label(label, None, 20.0, ink);
            let drawn = marker
                .line
                .as_ref()
                .and_then(|line| line.downcast::<DrawnBullet>())
                .unwrap_or_else(|| panic!("{label} is drawn as a shape, not a glyph"));
            assert_eq!(drawn.shape, shape);
            assert_eq!(
                (drawn.disc.width, drawn.disc.height),
                (f32::from(bounds.size.width), f32::from(bounds.size.height)),
                "{label} is sized to the disc's ink"
            );
            assert_eq!(marker.width, disc.width, "{label} takes the disc's place");
        }
    });
}
