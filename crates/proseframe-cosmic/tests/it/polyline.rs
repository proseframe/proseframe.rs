use std::rc::Rc;

use proseframe::extension::Painter;
use proseframe::view::theme::Color;
use proseframe_cosmic::SkiaPainter;
use tiny_skia::Pixmap;

const INK: Color = Color {
    r: 1.0,
    g: 0.0,
    b: 0.0,
    a: 1.0,
};

fn painter(scale: f32) -> SkiaPainter {
    let page = proseframe_cosmic::pages::page("review-light").expect("the review page");
    let mut surface = page.surface();
    surface.set_scale(scale);
    let prepared = surface.prepare();
    SkiaPainter::new(
        surface.size,
        scale,
        (0.0, 0.0),
        prepared.frame,
        prepared.blocks.clone(),
        Rc::clone(&surface.shaper),
    )
}

fn redness(page: &Pixmap, x: i32, y: i32) -> f32 {
    let i = (y * page.width() as i32 + x) as usize;
    let pixel = page.pixels()[i];
    f32::from(pixel.red()) / 255.0 - f32::from(pixel.blue()) / 255.0
}

#[test]
fn a_stroked_line_puts_ink_on_the_page_where_it_was_asked_to() {
    let mut painter = painter(1.0);
    painter.stroke_polyline(&[(20.0, 40.0), (120.0, 40.0)], 3.0, INK);
    let page = painter.finish();

    for x in [21, 70, 118] {
        assert!(
            redness(&page, x, 40) > 0.9,
            "the stroke is ink at ({x}, 40): {}",
            redness(&page, x, 40)
        );
    }
    assert!(redness(&page, 70, 36) < 0.05, "above the stroke");
    assert!(redness(&page, 70, 44) < 0.05, "below the stroke");
    assert!(redness(&page, 124, 40) < 0.05, "past the last point");
    assert!(redness(&page, 16, 40) < 0.05, "before the first point");
}

#[test]
fn a_corner_is_joined_rather_than_left_open() {
    let mut painter = painter(1.0);
    painter.stroke_polyline(&[(20.0, 60.0), (60.0, 20.0), (100.0, 60.0)], 4.0, INK);
    let page = painter.finish();
    assert!(
        redness(&page, 60, 18) > 0.5,
        "the join covers the outside of the corner: {}",
        redness(&page, 60, 18)
    );
    assert!(redness(&page, 60, 8) < 0.05, "no spike past the limit");
}

#[test]
fn a_two_times_page_strokes_at_device_resolution() {
    let mut painter = painter(2.0);
    painter.stroke_polyline(&[(20.0, 40.0), (120.0, 40.0)], 3.0, INK);
    let page = painter.finish();
    assert!(redness(&page, 140, 80) > 0.9, "the line at 2x");
    assert!(redness(&page, 140, 78) > 0.9, "and it is 6 device px thick");
    assert!(redness(&page, 140, 84) < 0.05, "and no thicker");
}

#[test]
fn the_degenerate_cases_draw_nothing_and_panic_at_nothing() {
    type Case = (&'static str, &'static [(f32, f32)], f32, Color);

    let cases: [Case; 6] = [
        ("no points", &[], 2.0, INK),
        ("one point", &[(20.0, 40.0)], 2.0, INK),
        ("no width", &[(20.0, 40.0), (120.0, 40.0)], 0.0, INK),
        (
            "a point that is not finite",
            &[(20.0, 40.0), (f32::NAN, 40.0)],
            2.0,
            INK,
        ),
        (
            "no ink",
            &[(20.0, 40.0), (120.0, 40.0)],
            2.0,
            Color::TRANSPARENT,
        ),
        (
            "every point the same",
            &[(20.0, 40.0), (20.0, 40.0)],
            2.0,
            INK,
        ),
    ];
    for (what, points, width, color) in cases {
        let mut painter = painter(1.0);
        painter.stroke_polyline(points, width, color);
        let page = painter.finish();
        let inked = (0..page.width() as i32)
            .flat_map(|x| (0..page.height() as i32).map(move |y| (x, y)))
            .filter(|(x, y)| redness(&page, *x, *y) > 0.05)
            .count();
        assert_eq!(inked, 0, "{what} draws nothing");
    }
}
