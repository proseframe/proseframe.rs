use proseframe::model::{BlockType, Document, testing};
use proseframe::view::autoscroll::AutoscrollStep;

use super::{Case, Driver, DriverExt, SIZE};

pub(super) const CASES: &[(&str, Case)] = &[
    (
        "a_held_drag_scrolls_as_far_in_the_same_time_at_any_frame_rate",
        a_held_drag_scrolls_as_far_in_the_same_time_at_any_frame_rate,
    ),
    (
        "a_hosts_easing_moves_the_page_and_the_release_stops_it",
        a_hosts_easing_moves_the_page_and_the_release_stops_it,
    ),
];

fn numbered(blocks: usize) -> Document {
    let mut doc = testing::fresh();
    for i in 0..blocks {
        if i > 0 {
            doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
        }
        doc.insert(doc.len(), &format!("block {i}")).unwrap();
    }
    doc.take_changes();
    doc
}

fn scroll(d: &mut dyn Driver) -> f32 {
    d.with_core(|core| core.frame_state().scroll_y())
}

fn drag_past_the_bottom(d: &mut dyn Driver, past: f32) -> (f32, f32) {
    d.open(numbered(600), SIZE);
    let padding = d.with_layout(|layout, _, _| layout.typography().padding);
    let below = (30.0, SIZE.1 - padding + past);
    d.press((30.0, 5.0));
    d.move_held(below);
    d.frame();
    below
}

fn hold(d: &mut dyn Driver, ms: u64, frame_ms: u64) -> f32 {
    let before = scroll(d);
    for _ in 0..ms / frame_ms {
        d.advance_clock(frame_ms);
        d.frame();
    }
    scroll(d) - before
}

pub fn a_held_drag_scrolls_as_far_in_the_same_time_at_any_frame_rate(d: &mut dyn Driver) {
    for (past, speed) in [(4.0, 3840.0), (60.0, 10560.0)] {
        for frame_ms in [4, 8, 16, 32] {
            drag_past_the_bottom(d, past);
            let reached = d.with_editor(|editor| editor.selection().head());
            let went = hold(d, 320, frame_ms);
            let expected = speed * 0.320;
            assert!(
                (went / expected - 1.0).abs() < 0.01,
                "{past} px past, a frame each {frame_ms} ms: {went} of {expected}"
            );
            assert!(
                d.with_editor(|editor| editor.selection().head()) > reached,
                "the selection follows the page under a still pointer"
            );
        }
    }
}

pub fn a_hosts_easing_moves_the_page_and_the_release_stops_it(d: &mut dyn Driver) {
    let below = drag_past_the_bottom(d, 4.0);
    d.with_core(|core| {
        core.set_reduced_motion(false);
        core.set_autoscroll_easing(|| {
            |step: AutoscrollStep| {
                let left = 0.5_f32.powf(step.elapsed.as_secs_f32() / 0.040);
                step.heading + (step.page - step.heading) * left
            }
        });
    });
    let first = hold(d, 8, 8);
    hold(d, 400, 8);
    let settled = hold(d, 8, 8);
    assert!(first < settled / 2.0, "it starts slow: {first}, {settled}");
    assert!(
        (settled / (3840.0 * 0.008) - 1.0).abs() < 0.02,
        "and reaches full speed: {settled}"
    );
    d.release(below);
    assert_eq!(hold(d, 80, 8), 0.0, "the release stops it at once");
}
