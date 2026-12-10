use proseframe::extension::frame::MeasuredAnnotation;
use proseframe::view::test_host::{Drawn, TestHost};
use proseframe::view::theme::Theme;
use proseframe_review::ink::MARKER_SIZE;
use proseframe_review::sample::{self, Reviewed, reviewed_document};
use proseframe_review::{COMMENT_KIND, Colors, Palette, ReviewExtension};

fn host() -> (TestHost, Reviewed) {
    let mut sample = reviewed_document();
    let document = std::mem::replace(
        &mut sample.document,
        proseframe::model::Document::in_memory(),
    );
    let mut host = TestHost::new(document);
    host.add_feature(proseframe_review::feature(sample::colors()))
        .expect("the sample's schema has review's names");
    (host, sample)
}

fn palette(theme: &Theme) -> Palette {
    sample::colors().palette(theme)
}

fn review(host: &TestHost) -> &ReviewExtension {
    host.extension::<ReviewExtension>().expect("installed")
}

fn comments(host: &mut TestHost) -> Vec<MeasuredAnnotation> {
    host.prepare()
        .annotations
        .into_iter()
        .filter(|a| a.kind == COMMENT_KIND)
        .collect()
}

fn split_at_first_text(drawn: &[Drawn]) -> (Vec<Drawn>, Vec<Drawn>) {
    let at = drawn
        .iter()
        .position(Drawn::is_text)
        .expect("the document has text");
    (drawn[..at].to_vec(), drawn[at..].to_vec())
}

fn polylines(drawn: &[Drawn], color: proseframe::view::theme::Color) -> Vec<Vec<(f32, f32)>> {
    drawn
        .iter()
        .filter_map(|d| match d {
            Drawn::Polyline {
                points, color: c, ..
            } if *c == color => Some(points.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn the_wash_is_under_the_glyphs_and_the_underline_and_markers_are_over_them() {
    let (mut host, _) = host();
    let drawn = host.draw();
    let palette = palette(&Theme::light());
    let (under, over) = split_at_first_text(&drawn);

    let washes = under
        .iter()
        .filter(|d| d.fill() == Some(palette.highlight))
        .count();
    assert!(washes >= 4, "one wash per row, below the glyphs: {washes}");
    assert!(
        !over.iter().any(|d| d.fill() == Some(palette.highlight)),
        "no wash over the glyphs: a comment's highlight would gray the text"
    );
    let squiggles = polylines(&over, palette.ink).len();
    assert!(
        squiggles >= 4,
        "a stroked polyline per row, over the glyphs"
    );
    assert!(polylines(&under, palette.ink).is_empty());
}

#[test]
fn a_comment_that_wraps_or_crosses_a_block_gets_one_underline_per_visual_row() {
    let (mut host, sample) = host();
    let drawn = host.draw();
    let measured = comments(&mut host);
    let rows: usize = measured.iter().map(|c| c.rows.len()).sum();
    assert_eq!(
        polylines(&drawn, palette(&Theme::light()).ink).len(),
        rows,
        "one underline per measured row"
    );

    let first = measured
        .iter()
        .find(|c| c.id == sample.comments[0])
        .unwrap();
    assert_eq!(first.rows.len(), 1, "inside one row: {:?}", first.rows);
    let last = measured
        .iter()
        .find(|c| c.id == sample.comments[3])
        .unwrap();
    let blocks: Vec<usize> = last.rows.iter().map(|r| r.row.block).collect();
    assert!(
        blocks.windows(2).any(|w| w[0] != w[1]),
        "a comment across two blocks has a row in each: {blocks:?}"
    );
    assert!(last.rows.windows(2).all(|w| w[0].baseline < w[1].baseline));
}

#[test]
fn two_comments_starting_on_one_row_stack_their_markers_instead_of_overlapping() {
    let (mut host, _) = host();
    host.draw();
    let markers = review(&host).markers().to_vec();
    assert_eq!(markers.len(), 4, "a marker per comment: {markers:?}");
    assert_eq!(markers.iter().filter(|m| m.stack > 0).count(), 1);
    for pair in markers.windows(2) {
        if (pair[0].rect.y - pair[1].rect.y).abs() < 1.0 {
            assert!(pair[0].rect.right() <= pair[1].rect.x, "{pair:?}");
        }
    }
}

#[test]
fn every_marker_is_right_of_the_text_column() {
    let (mut host, _) = host();
    let column = host.prepare().viewport.content_width;
    host.draw();
    for marker in review(&host).markers() {
        assert!(marker.rect.x >= column, "{marker:?} against {column}");
        assert_eq!(marker.rect.width, MARKER_SIZE);
    }
}

#[test]
fn a_hovered_comment_is_drawn_stronger_than_one_at_rest() {
    let (mut host, sample) = host();
    let palette = palette(&Theme::light());
    let at_rest = host.draw();
    assert!(
        !at_rest
            .iter()
            .any(|d| d.fill() == Some(palette.highlight_active))
    );

    host.extension_mut::<ReviewExtension>()
        .unwrap()
        .set_hovered(Some(sample.first()));
    let hovered = host.draw();
    assert!(
        hovered
            .iter()
            .any(|d| d.fill() == Some(palette.highlight_active))
    );
    assert!(
        hovered.iter().any(|d| d.fill() == Some(palette.ink_active)),
        "the marker"
    );
    assert!(
        !polylines(&hovered, palette.ink_active).is_empty(),
        "the underline"
    );
    assert!(hovered.iter().any(|d| d.fill() == Some(palette.highlight)));
}

#[test]
fn the_dark_scheme_changes_every_color_and_no_geometry() {
    let (mut host, _) = host();
    let light = host.draw();
    host.set_theme(Theme::dark());
    let dark = host.draw();
    assert_eq!(light.len(), dark.len());
    let rects = |drawn: &[Drawn]| drawn.iter().map(Drawn::rect).collect::<Vec<_>>();
    assert_eq!(rects(&light), rects(&dark));
    assert_ne!(palette(&Theme::light()).ink, palette(&Theme::dark()).ink);
}

#[test]
fn with_no_colors_of_its_own_it_draws_in_the_editors_theme() {
    let mut sample = reviewed_document();
    let document = std::mem::replace(
        &mut sample.document,
        proseframe::model::Document::in_memory(),
    );
    let mut host = TestHost::new(document);
    host.add_feature(proseframe_review::feature(Colors::plain()))
        .expect("the sample's schema has review's names");
    let drawn = host.draw();
    let theme = Theme::light();
    let plain = Palette::plain(&theme);
    assert_eq!(plain.ink, theme.muted);
    assert!(drawn.iter().any(|d| d.fill() == Some(plain.highlight)));
    assert!(!polylines(&drawn, plain.ink).is_empty());
    assert!(
        drawn
            .iter()
            .any(|d| d.fill() == Some(theme.chip_background))
    );
}
