use proseframe::view::fit::{FitContent, Sizing};

use super::typing::paragraph;
use super::{Case, Driver, DriverExt};

pub(super) const CASES: &[(&str, Case)] = &[
    (
        "a_fitted_view_takes_its_content_s_height_and_tells_each_change_once",
        a_fitted_view_takes_its_content_s_height_and_tells_each_change_once,
    ),
    (
        "a_narrower_fitted_view_wraps_again_and_grows_in_the_same_frame",
        a_narrower_fitted_view_wraps_again_and_grows_in_the_same_frame,
    ),
];

fn open_fitted(d: &mut dyn Driver, text: &str, width: f32) {
    d.open(paragraph(text), (width, 2000.0));
    d.with_core(|core| core.set_sizing(Sizing::FitContent(FitContent::new())));
    d.frame();
}

fn rows_high(d: &mut dyn Driver, rows: usize) -> f32 {
    d.with_layout(|layout, _, _| {
        let t = layout.typography();
        2.0 * t.padding + rows as f32 * t.body_line_height
    })
}

fn rows(d: &mut dyn Driver) -> usize {
    d.with_layout(|layout, _, _| layout.block_layout(0).unwrap().rows())
}

pub fn a_fitted_view_takes_its_content_s_height_and_tells_each_change_once(d: &mut dyn Driver) {
    open_fitted(d, "one line", 600.0);
    let one = rows_high(d, 1);
    assert_eq!(d.with_core(|core| core.fitted_height()), Some(one));
    assert_eq!(d.height_changes(), vec![one], "the first height, once");
    d.frame();
    assert_eq!(
        d.height_changes(),
        Vec::<f32>::new(),
        "drawing again tells nothing"
    );
}

pub fn a_narrower_fitted_view_wraps_again_and_grows_in_the_same_frame(d: &mut dyn Driver) {
    let text = "one two three four five six seven eight nine ten eleven twelve thirteen";
    open_fitted(d, text, 2000.0);
    let one = rows_high(d, 1);
    assert_eq!(d.with_core(|core| core.fitted_height()), Some(one));
    d.height_changes();
    d.resize((200.0, 2000.0));
    d.frame();
    let rows = rows(d);
    assert!(rows > 1, "wrapped at 200");
    let height = rows_high(d, rows);
    assert_eq!(
        d.with_core(|core| core.fitted_height()),
        Some(height),
        "in this frame"
    );
    assert_eq!(d.height_changes(), vec![height], "the change, once");
    assert_eq!(d.measure(200.0), height);
}
