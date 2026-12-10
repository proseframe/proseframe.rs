use std::rc::Rc;

use proseframe::extension::Painter;
use proseframe::view::Rect;
use proseframe::view::theme::Color;
use proseframe_cosmic::SkiaPainter;
use tiny_skia::Pixmap;

const INK: Color = Color {
    r: 1.0,
    g: 0.0,
    b: 0.0,
    a: 1.0,
};

fn painter() -> (SkiaPainter, String) {
    let page = proseframe_cosmic::pages::page("article-light").expect("the article page");
    let mut surface = page.surface();
    let prepared = surface.prepare();
    let family = surface.layout.typography().family.clone();
    let painter = SkiaPainter::new(
        surface.size,
        1.0,
        (0.0, 0.0),
        prepared.frame,
        prepared.blocks.clone(),
        Rc::clone(&surface.shaper),
    );
    (painter, family)
}

fn inked_columns(page: &Pixmap) -> Option<(u32, u32)> {
    let mut span: Option<(u32, u32)> = None;
    for y in 0..page.height() {
        for x in 0..page.width() {
            let pixel = page.pixels()[(y * page.width() + x) as usize];
            if pixel.red() > 60 && pixel.blue() < 40 {
                span = Some(match span {
                    Some((a, b)) => (a.min(x), b.max(x)),
                    None => (x, x),
                });
            }
        }
    }
    span
}

#[test]
fn a_measured_label_is_as_wide_as_the_label_drawn() {
    let (mut painter, family) = painter();
    let short = painter.measure_label("Note", &family, 14.0);
    let long = painter.measure_label("A longer note", &family, 14.0);
    assert!(short > 0.0 && long > short, "{short} then {long}");

    painter.draw_label(
        Rect::new(40.0, 40.0, long, 30.0),
        "A longer note",
        &family,
        14.0,
        INK,
    );
    let page = painter.finish();
    let (left, right) = inked_columns(&page).expect("the label was drawn");
    assert!((left as f32) >= 39.0, "starts in the box: {left}");
    assert!(
        (right as f32) <= 40.0 + long + 2.0,
        "ends in the box: {right} against {}",
        40.0 + long
    );
    assert!(
        (right as f32) >= 40.0 + long - 6.0,
        "and fills it: {right} against {}",
        40.0 + long
    );
}
